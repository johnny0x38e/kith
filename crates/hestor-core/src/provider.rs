//! LLM provider abstraction. Adapters (Anthropic, OpenAI-compatible, Gemini, Ollama...) live in
//! separate crates/modules later; core only sees this trait. Streaming-first, tool-call aware.

use async_trait::async_trait;
use futures::stream::BoxStream;
use hestor_protocol::event::Usage;
use hestor_protocol::message::Message;
use hestor_tools::ToolSpec;
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    pub id: String,
    pub context_window: u32,
    pub max_output: u32,
    pub supports_tools: bool,
    pub supports_images: bool,
    pub supports_thinking: bool,
}

#[derive(Debug, Clone)]
pub struct ChatRequest {
    pub model: String,
    pub system: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolSpec>,
    pub max_tokens: u32,
    pub temperature: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderStop {
    EndTurn,
    ToolUse,
    MaxTokens,
}

/// Normalised stream item. Adapters buffer partial tool-call JSON and emit complete `ToolCall`s.
#[derive(Debug, Clone, PartialEq)]
pub enum ProviderEvent {
    TextDelta(String),
    ThinkingDelta(String),
    ToolCall { id: String, name: String, input: Value },
    Usage(Usage),
    Done(ProviderStop),
}

#[derive(Debug, thiserror::Error)]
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
