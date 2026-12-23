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
}
