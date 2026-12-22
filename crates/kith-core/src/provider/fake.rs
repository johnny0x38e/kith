//! Offline provider that replays a scripted sequence of outcomes. No network, no API keys.
//!
//! Each conversation `stream` call consumes one [`FakeOutcome`]: either a request-layer error (429, 500, auth)
//! or a stream of events that may itself end in a mid-stream disconnect.
//!
//! Memory-extraction calls are answered with `{"changes":[]}` by default and do not consume the
//! script, so background extraction cannot steal the next turn's reply. Extractor tests that need
//! those calls to use the script should call [`FakeProvider::consume_memory_extraction`].

use super::{ChatRequest, ModelInfo, Provider, ProviderError, ProviderEvent, ProviderStop, ProviderStream};
use async_trait::async_trait;
use kith_protocol::event::Usage;
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::Mutex;

/// One scripted `Provider::stream` call.
#[derive(Debug, Clone)]
pub enum FakeOutcome {
    /// Fail before any event (HTTP / connect layer).
    Fail(ProviderError),
    /// Yield these items in order. An `Err` is a mid-stream failure.
    Stream(Vec<Result<ProviderEvent, ProviderError>>),
}

impl FakeOutcome {
    pub fn text(t: impl Into<String>) -> Self {
        Self::Stream(vec![Ok(ProviderEvent::TextDelta(t.into())), Ok(ProviderEvent::Done(ProviderStop::EndTurn))])
    }

    pub fn text_with_usage(t: impl Into<String>, usage: Usage) -> Self {
        Self::Stream(vec![
            Ok(ProviderEvent::TextDelta(t.into())),
            Ok(ProviderEvent::Usage(usage)),
            Ok(ProviderEvent::Done(ProviderStop::EndTurn)),
        ])
    }

    pub fn tool(id: impl Into<String>, name: impl Into<String>, input: Value) -> Self {
        Self::tools(vec![(id.into(), name.into(), input)])
    }

    pub fn tools(calls: Vec<(String, String, Value)>) -> Self {
        let mut items: Vec<_> =
            calls.into_iter().map(|(id, name, input)| Ok(ProviderEvent::ToolCall { id, name, input })).collect();
        items.push(Ok(ProviderEvent::Done(ProviderStop::ToolUse)));
        Self::Stream(items)
    }

    pub fn tool_with_usage(id: impl Into<String>, name: impl Into<String>, input: Value, usage: Usage) -> Self {
        Self::Stream(vec![
            Ok(ProviderEvent::ToolCall { id: id.into(), name: name.into(), input }),
            Ok(ProviderEvent::Usage(usage)),
            Ok(ProviderEvent::Done(ProviderStop::ToolUse)),
        ])
    }

    pub fn max_tokens_text(t: impl Into<String>) -> Self {
        Self::Stream(vec![Ok(ProviderEvent::TextDelta(t.into())), Ok(ProviderEvent::Done(ProviderStop::MaxTokens))])
    }

    pub fn max_tokens_tool(id: impl Into<String>, name: impl Into<String>, input: Value) -> Self {
        Self::Stream(vec![
            Ok(ProviderEvent::ToolCall { id: id.into(), name: name.into(), input }),
            Ok(ProviderEvent::Done(ProviderStop::MaxTokens)),
        ])
    }

    pub fn rate_limited(retry_after_secs: Option<u64>) -> Self {
        Self::Fail(ProviderError::RateLimited(retry_after_secs))
    }

    pub fn server_error() -> Self {
        Self::Fail(ProviderError::Transport("HTTP 500: internal server error".into()))
    }

    pub fn overloaded() -> Self {
        Self::Fail(ProviderError::Transport("HTTP 529: provider overloaded".into()))
    }

    pub fn auth() -> Self {
        Self::Fail(ProviderError::Auth("HTTP 401: invalid api key".into()))
    }

    pub fn validation() -> Self {
        Self::Fail(ProviderError::Other("HTTP 400: invalid request".into()))
    }

    pub fn disconnect_after_text(t: impl Into<String>) -> Self {
        Self::Stream(vec![
            Ok(ProviderEvent::TextDelta(t.into())),
            Err(ProviderError::Transport("connection reset".into())),
        ])
    }

    pub fn disconnect_after_tool(id: impl Into<String>, name: impl Into<String>, input: Value) -> Self {
        Self::Stream(vec![
            Ok(ProviderEvent::ToolCall { id: id.into(), name: name.into(), input }),
            Err(ProviderError::Transport("connection reset".into())),
        ])
    }
}

/// Records every request so tests can assert tools-disabled summary calls and no step replay.
pub struct FakeProvider {
    outcomes: Mutex<VecDeque<FakeOutcome>>,
    requests: Mutex<Vec<ChatRequest>>,
    pub window: u32,
    consume_memory_extraction: bool,
}

impl FakeProvider {
    pub fn new(outcomes: Vec<FakeOutcome>) -> Self {
        Self {
            outcomes: Mutex::new(outcomes.into()),
            requests: Mutex::new(Vec::new()),
            window: 200_000,
            consume_memory_extraction: false,
        }
    }

    /// Replay scripted outcomes for memory-extraction calls instead of returning empty changes.
    pub fn consume_memory_extraction(mut self) -> Self {
        self.consume_memory_extraction = true;
        self
    }

    pub fn remaining(&self) -> usize {
        self.outcomes.lock().map(|q| q.len()).unwrap_or(0)
    }

    pub fn requests(&self) -> Vec<ChatRequest> {
        self.requests.lock().map(|r| r.clone()).unwrap_or_default()
    }

    pub fn stream_calls(&self) -> usize {
        self.requests.lock().map(|r| r.len()).unwrap_or(0)
    }
}

#[async_trait]
impl Provider for FakeProvider {
    fn id(&self) -> &str {
        "fake"
    }

    fn models(&self) -> Vec<ModelInfo> {
        vec![ModelInfo {
            id: "mock-1".into(),
            context_window: self.window,
            max_output: 4096,
            capabilities: Default::default(),
        }]
    }

    async fn stream(&self, req: ChatRequest) -> Result<ProviderStream, ProviderError> {
        if !self.consume_memory_extraction && req.system == crate::compaction::MEMORY_EXTRACTION_SYSTEM_PROMPT {
            let items = vec![
                Ok(ProviderEvent::TextDelta(r#"{"changes":[]}"#.into())),
                Ok(ProviderEvent::Done(ProviderStop::EndTurn)),
            ];
            return Ok(Box::pin(futures::stream::iter(items)));
        }
        self.requests.lock().map_err(|_| ProviderError::Other("poisoned".into()))?.push(req);
        let next = self
            .outcomes
            .lock()
            .map_err(|_| ProviderError::Other("poisoned".into()))?
            .pop_front()
            .ok_or_else(|| ProviderError::Other("fake script exhausted".into()))?;
        match next {
            FakeOutcome::Fail(e) => Err(e),
            FakeOutcome::Stream(items) => Ok(Box::pin(futures::stream::iter(items))),
        }
    }
}
