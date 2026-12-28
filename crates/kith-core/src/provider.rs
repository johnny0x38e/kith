//! LLM provider abstraction. Core only sees the [`Provider`] trait. Streaming-first, tool-call aware.
//!
//! Adapters: [`openai_compat`] (generic OpenAI-style `/chat/completions`), [`deepseek`] (the same
//! implementation plus DeepSeek quirks). Anthropic Messages / Gemini / Ollama are not written yet.

pub mod aggregator;
pub mod anthropic;
pub mod cassette;
pub mod catalog;
pub mod deepseek;
pub mod fake;
pub mod openai_compat;
pub mod registry;
pub mod responses;
pub mod retry;
pub mod sse;

use async_trait::async_trait;
use futures::stream::BoxStream;
use kith_protocol::event::Usage;
use kith_protocol::message::Message;
use kith_tools::ToolSpec;
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::Mutex;

pub use cassette::{Cassette, CassetteExchange, CassetteMode, CassetteProvider, RECORD_ENV};
pub use fake::{FakeOutcome, FakeProvider};
pub use registry::{
    ProviderEntryConfig, ProviderKind, ProviderRegistry, ProvidersConfig, UnconfiguredProvider, parse_model_spec,
};
pub use retry::{RetryPolicy, parse_retry_after};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    pub id: String,
    pub context_window: u32,
    pub max_output: u32,
    pub capabilities: kith_protocol::reasoning::Capabilities,
}

pub use kith_protocol::reasoning::{ReasoningEffort, ThinkingMode};

fn effort_rank(level: ReasoningEffort) -> u8 {
    match level {
        ReasoningEffort::None => 0,
        ReasoningEffort::Minimal => 1,
        ReasoningEffort::Low => 2,
        ReasoningEffort::Medium => 3,
        ReasoningEffort::High => 4,
        ReasoningEffort::Xhigh => 5,
        ReasoningEffort::Max => 6,
    }
}

/// Pick the cheapest thinking mode `model` actually supports for short utility requests
/// (permission classifier, compaction summary, memory extraction, session titles, connection
/// tests). Effort models with a `none` level must use `Effort(None)`: `ThinkingMode::Off` is not a
/// valid selection for them, and providers that send no effort field for `Off` let the model think
/// at its default level until the small output budget is gone.
pub fn cheapest_thinking(model: Option<&ModelInfo>) -> ThinkingMode {
    use kith_protocol::reasoning::Reasoning;
    let Some(reasoning) = model.and_then(|info| info.capabilities.reasoning.value()) else {
        return ThinkingMode::Off;
    };
    match reasoning {
        Reasoning::Toggle { .. } => ThinkingMode::Off,
        Reasoning::Effort { levels, .. } => {
            let choices = levels.choices();
            if choices.contains(&ReasoningEffort::None) {
                ThinkingMode::Effort(ReasoningEffort::None)
            } else {
                choices
                    .iter()
                    .copied()
                    .min_by_key(|level| effort_rank(*level))
                    .map(ThinkingMode::Effort)
                    .unwrap_or(ThinkingMode::Off)
            }
        }
    }
}

/// [`cheapest_thinking`] for `model` on `provider`: uses the provider's live model list first and
/// falls back to the built-in catalog when the model reports no reasoning capability.
pub fn cheapest_thinking_for(provider: &dyn Provider, model: &str) -> ThinkingMode {
    let info = provider.models().into_iter().find(|info| info.id == model).or_else(|| {
        let resolved = catalog::lookup(provider.id(), model);
        resolved.info.capabilities.reasoning.value().is_some().then_some(resolved.info)
    });
    cheapest_thinking(info.as_ref())
}

#[derive(Debug, Clone)]
pub struct ChatRequest {
    pub model: String,
    pub system: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolSpec>,
    pub max_tokens: u32,
    pub temperature: Option<f32>,
    pub thinking: ThinkingMode,
    /// Optional opaque identifier forwarded to providers that support it; never use a name or email.
    pub end_user: Option<String>,
    /// Optional stable identifier for the active conversation thread, sent when a provider requires a session header.
    pub session_id: Option<String>,
}

/// Return a printable-ASCII session identifier (1..=256 bytes) or a fresh UUID v4 when absent or invalid.
pub(crate) fn resolve_session_id(session_id: Option<&str>) -> String {
    if let Some(raw) = session_id {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && trimmed.len() <= 256 && trimmed.bytes().all(|byte| (0x20..=0x7e).contains(&byte)) {
            return trimmed.to_owned();
        }
    }
    uuid::Uuid::new_v4().to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProviderStop {
    #[default]
    EndTurn,
    ToolUse,
    MaxTokens,
}

/// Normalised stream item. Adapters buffer partial tool-call JSON and emit complete `ToolCall`s.
#[derive(Debug, Clone, PartialEq)]
pub enum ProviderEvent {
    TextDelta(String),
    ThinkingDelta(String),
    /// Vendor signature attached to the current turn's thinking block (e.g. Anthropic).
    ThinkingSignature(String),
    /// Encrypted reasoning payload attached to the current turn's thinking block (e.g. OpenAI).
    ThinkingEncrypted(String),
    ToolCall {
        id: String,
        name: String,
        input: Value,
    },
    Usage(Usage),
    Done(ProviderStop),
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum ProviderError {
    #[error("context window exceeded")]
    ContextOverflow,
    #[error("rate limited (retry after {0:?}s)")]
    RateLimited(Option<u64>),
    #[error("auth: {0}")]
    Auth(String),
    #[error("transport: {0}")]
    Transport(String),
    #[error("provider: {0}")]
    Other(String),
}

pub type ProviderStream = BoxStream<'static, Result<ProviderEvent, ProviderError>>;

#[async_trait]
pub trait Provider: Send + Sync {
    /// Stable id used in `provider/model` strings, e.g. "anthropic".
    fn id(&self) -> &str;
    fn models(&self) -> Vec<ModelInfo>;
    async fn stream(&self, req: ChatRequest) -> Result<ProviderStream, ProviderError>;
}

/// Deterministic provider for tests and offline demos: each `stream` call pops one scripted response.
pub struct MockProvider {
    script: Mutex<VecDeque<Vec<ProviderEvent>>>,
    pub window: u32,
}

impl MockProvider {
    pub fn new(script: Vec<Vec<ProviderEvent>>) -> Self {
        Self { script: Mutex::new(script.into()), window: 200_000 }
    }
}

#[async_trait]
impl Provider for MockProvider {
    fn id(&self) -> &str {
        "mock"
    }

    fn models(&self) -> Vec<ModelInfo> {
        vec![ModelInfo {
            id: "mock-1".into(),
            context_window: self.window,
            max_output: 4096,
            capabilities: Default::default(),
        }]
    }

    async fn stream(&self, _req: ChatRequest) -> Result<ProviderStream, ProviderError> {
        let next = self
            .script
            .lock()
            .map_err(|_| ProviderError::Other("poisoned".into()))?
            .pop_front()
            .ok_or_else(|| ProviderError::Other("mock script exhausted".into()))?;
        Ok(Box::pin(futures::stream::iter(next.into_iter().map(Ok))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_session_id_preserves_valid_ascii_and_falls_back_to_uuid() {
        assert_eq!(resolve_session_id(Some("  s-123-abc  ")), "s-123-abc");
        assert_eq!(resolve_session_id(Some("s-1:auto")), "s-1:auto");

        let max_len = "a".repeat(256);
        assert_eq!(resolve_session_id(Some(&max_len)), max_len);

        let too_long = "a".repeat(257);
        for invalid in [None, Some(""), Some("   "), Some("bad\nid"), Some("非ascii"), Some(too_long.as_str())] {
            let resolved = resolve_session_id(invalid);
            assert!(uuid::Uuid::parse_str(&resolved).is_ok(), "expected UUID fallback for {invalid:?}, got {resolved}");
        }

        assert_ne!(resolve_session_id(None), resolve_session_id(None));
    }

    #[test]
    fn cheapest_thinking_picks_lowest_supported_effort() {
        use kith_protocol::reasoning::{Capabilities, Capability, Efforts, Reasoning, Source};
        let info = |reasoning| ModelInfo {
            id: "m".into(),
            context_window: 1000,
            max_output: 1000,
            capabilities: Capabilities { reasoning, ..Default::default() },
        };
        let effort = |levels: Vec<ReasoningEffort>| Capability::Supported {
            source: Source::Catalog,
            value: Reasoning::Effort { levels: Efforts::List(levels), default: None },
        };
        assert_eq!(
            cheapest_thinking(Some(&info(effort(vec![ReasoningEffort::Low, ReasoningEffort::High])))),
            ThinkingMode::Effort(ReasoningEffort::Low)
        );
        assert_eq!(
            cheapest_thinking(Some(&info(effort(vec![ReasoningEffort::None, ReasoningEffort::High])))),
            ThinkingMode::Effort(ReasoningEffort::None)
        );
        assert_eq!(
            cheapest_thinking(Some(&info(Capability::Supported {
                source: Source::Catalog,
                value: Reasoning::Toggle { default: false },
            }))),
            ThinkingMode::Off
        );
        assert_eq!(cheapest_thinking(None), ThinkingMode::Off);
    }

    #[test]
    fn cheapest_thinking_for_reads_provider_models_then_catalog() {
        struct NamedProvider {
            id: &'static str,
            models: Vec<ModelInfo>,
        }
        #[async_trait]
        impl Provider for NamedProvider {
            fn id(&self) -> &str {
                self.id
            }
            fn models(&self) -> Vec<ModelInfo> {
                self.models.clone()
            }
            async fn stream(&self, _req: ChatRequest) -> Result<ProviderStream, ProviderError> {
                Err(ProviderError::Other("unused".into()))
            }
        }

        // Live model list wins: a model that reports effort with `none` gets Effort(None).
        let effort_model = ModelInfo {
            id: "custom/effort".into(),
            context_window: 1000,
            max_output: 1000,
            capabilities: kith_protocol::reasoning::Capabilities {
                reasoning: kith_protocol::reasoning::Capability::Supported {
                    source: kith_protocol::reasoning::Source::Api,
                    value: kith_protocol::reasoning::Reasoning::Effort {
                        levels: kith_protocol::reasoning::Efforts::List(vec![
                            ReasoningEffort::None,
                            ReasoningEffort::High,
                        ]),
                        default: None,
                    },
                },
                ..Default::default()
            },
        };
        let provider = NamedProvider { id: "commandcode", models: vec![effort_model] };
        assert_eq!(cheapest_thinking_for(&provider, "custom/effort"), ThinkingMode::Effort(ReasoningEffort::None));

        // Empty model list falls back to the bundled catalog (effort with `none` on Command Code).
        let catalog_only = NamedProvider { id: "commandcode", models: Vec::new() };
        assert_eq!(
            cheapest_thinking_for(&catalog_only, "deepseek/deepseek-v4.1-flash"),
            ThinkingMode::Effort(ReasoningEffort::None)
        );
        assert_eq!(cheapest_thinking_for(&catalog_only, "unknown/model"), ThinkingMode::Off);
    }
}
