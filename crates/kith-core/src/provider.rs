//! LLM provider abstraction. Core only sees the [`Provider`] trait. Streaming-first, tool-call aware.
//!
//! Adapters: [`openai_compat`] (generic OpenAI-style `/chat/completions`), [`deepseek`] (the same
//! implementation plus DeepSeek quirks). Anthropic Messages / Gemini / Ollama are not written yet.

pub mod anthropic;
pub mod cassette;
pub mod deepseek;
pub mod fake;
pub mod openai_compat;
pub mod registry;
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
    pub supports_tools: bool,
    pub supports_images: bool,
    pub supports_thinking: bool,
}

/// Reasoning effort requested from the model. Adapters map it onto what the vendor accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReasoningEffort {
    Low,
    High,
    Max,
}

/// Whether (and how hard) the model should think. Not every model supports it; unsupported
/// settings are ignored by the adapter rather than rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThinkingMode {
    /// Send nothing; the vendor default applies (DeepSeek: thinking on, effort `high`).
    #[default]
    ProviderDefault,
    Off,
    Effort(ReasoningEffort),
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
    /// Opaque, privacy-free id of the end user (use the Kith `UserId`, never a name or email).
    /// Adapters that support it forward it for per-user cache/scheduling isolation (DeepSeek `user_id`).
    pub end_user: Option<String>,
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
            supports_tools: true,
            supports_images: false,
            supports_thinking: false,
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
