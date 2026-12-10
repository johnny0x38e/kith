//! Turns OpenAI-style `chat.completion.chunk` JSON payloads into normalised [`ProviderEvent`]s.
//!
//! Handles, for every OpenAI-compatible vendor:
//! * text deltas (`delta.content`) and reasoning deltas (`delta.reasoning_content`, or `delta.reasoning`
//!   as OpenRouter names it),
//! * tool calls streamed as fragments keyed by `index` (id/name arrive once, `arguments` in pieces) —
//!   buffered and emitted as complete [`ProviderEvent::ToolCall`]s when the stream finishes,
//! * usage either riding on the last content chunk (DeepSeek) or in a trailing chunk with empty
//!   `choices` (OpenAI `include_usage`).

use super::request::decode_tool_name;
use crate::provider::{ProviderError, ProviderEvent, ProviderStop};
use kith_protocol::event::Usage;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Deserialize)]
struct Chunk {
    #[serde(default)]
    choices: Vec<ChunkChoice>,
    usage: Option<WireUsage>,
    error: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct ChunkChoice {
    #[serde(default)]
    delta: Delta,
    finish_reason: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct Delta {
    content: Option<String>,
    reasoning_content: Option<String>,
    reasoning: Option<String>,
    #[serde(default)]
    tool_calls: Vec<DeltaToolCall>,
}

#[derive(Debug, Deserialize)]
struct DeltaToolCall {
    index: Option<usize>,
    id: Option<String>,
    function: Option<DeltaFunction>,
}

#[derive(Debug, Deserialize)]
struct DeltaFunction {
    name: Option<String>,
    arguments: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WireUsage {
    #[serde(default)]
    prompt_tokens: u64,
    #[serde(default)]
    completion_tokens: u64,
    /// DeepSeek: prompt tokens served from the context cache.
    prompt_cache_hit_tokens: Option<u64>,
    /// OpenAI shape.
    prompt_tokens_details: Option<PromptDetails>,
    completion_tokens_details: Option<CompletionDetails>,
}

#[derive(Debug, Deserialize)]
struct PromptDetails {
    cached_tokens: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct CompletionDetails {
    reasoning_tokens: Option<u64>,
}

impl From<WireUsage> for Usage {
    fn from(u: WireUsage) -> Self {
        let cached =
            u.prompt_cache_hit_tokens.or_else(|| u.prompt_tokens_details.and_then(|d| d.cached_tokens)).unwrap_or(0);
        Usage {
            input_tokens: u.prompt_tokens,
            output_tokens: u.completion_tokens,
            cache_read_tokens: cached,
            cache_write_tokens: 0,
            reasoning_tokens: u.completion_tokens_details.and_then(|d| d.reasoning_tokens).unwrap_or(0),
        }
    }
}

#[derive(Debug, Default)]
struct PartialCall {
    id: String,
    name: String,
    args: String,
}

#[derive(Debug, Default)]
pub struct StreamAccumulator {
    calls: BTreeMap<usize, PartialCall>,
    last_index: Option<usize>,
    finish_reason: Option<String>,
    usage: Option<Usage>,
    done: bool,
}

impl StreamAccumulator {
    pub fn new() -> Self {
        Self::default()
    }

    /// True once `[DONE]` was seen or [`finish`](Self::finish) ran.
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Feed one SSE `data` payload.
    pub fn push_data(&mut self, data: &str) -> Result<Vec<ProviderEvent>, ProviderError> {
        let data = data.trim();
        if data == "[DONE]" {
            return self.finish();
        }
        if self.done || data.is_empty() {
            return Ok(Vec::new());
        }
        let chunk: Chunk = serde_json::from_str(data)
            .map_err(|e| ProviderError::Other(format!("bad stream chunk: {e}: {}", truncate(data, 200))))?;
        if let Some(err) = chunk.error {
            let msg = err.get("message").and_then(Value::as_str).map(str::to_owned).unwrap_or_else(|| err.to_string());
            return Err(ProviderError::Other(format!("stream error: {msg}")));
        }
        let mut out = Vec::new();
        for choice in chunk.choices {
            let d = choice.delta;
            if let Some(t) = d.reasoning_content.or(d.reasoning).filter(|t| !t.is_empty()) {
                out.push(ProviderEvent::ThinkingDelta(t));
            }
            if let Some(t) = d.content.filter(|t| !t.is_empty()) {
                out.push(ProviderEvent::TextDelta(t));
            }
            for tc in d.tool_calls {
                self.push_tool_fragment(tc);
            }
            if let Some(r) = choice.finish_reason {
                self.finish_reason = Some(r);
            }
        }
        if let Some(u) = chunk.usage {
            self.usage = Some(u.into());
        }
        Ok(out)
    }

    fn push_tool_fragment(&mut self, tc: DeltaToolCall) {
        let idx = match (tc.index, &tc.id) {
            (Some(i), _) => i,
            // No index: a fresh id starts a new call, otherwise continue the last one.
            (None, Some(_)) => self.last_index.map_or(0, |i| i + 1),
            (None, None) => self.last_index.unwrap_or(0),
        };
        self.last_index = Some(idx);
        let call = self.calls.entry(idx).or_default();
        if let Some(id) = tc.id.filter(|s| !s.is_empty()) {
            call.id = id;
        }
        if let Some(f) = tc.function {
            if let Some(n) = f.name.filter(|s| !s.is_empty()) {
                call.name.push_str(&n);
            }
            if let Some(a) = f.arguments {
                call.args.push_str(&a);
            }
        }
    }

    /// End of stream: flush buffered tool calls, usage and the stop reason.
    pub fn finish(&mut self) -> Result<Vec<ProviderEvent>, ProviderError> {
        if self.done {
            return Ok(Vec::new());
        }
        self.done = true;
        let reason = self
            .finish_reason
            .take()
            .ok_or_else(|| ProviderError::Transport("stream ended before a finish_reason".into()))?;
        let mut out = Vec::new();
        let has_calls = !self.calls.is_empty();
        for (i, call) in std::mem::take(&mut self.calls) {
            if call.name.is_empty() {
                return Err(ProviderError::Other(format!("tool call #{i} has no function name")));
            }
            let id = if call.id.is_empty() { format!("call_{i}") } else { call.id };
            out.push(ProviderEvent::ToolCall {
                id,
                name: decode_tool_name(&call.name),
                input: parse_arguments(&call.args),
            });
        }
        if let Some(u) = self.usage.take() {
            out.push(ProviderEvent::Usage(u));
        }
        let stop = match reason.as_str() {
            "tool_calls" | "function_call" => ProviderStop::ToolUse,
            "length" => ProviderStop::MaxTokens,
            "stop" => {
                if has_calls {
                    ProviderStop::ToolUse
                } else {
                    ProviderStop::EndTurn
                }
            }
            "content_filter" => {
                return Err(ProviderError::Other("response blocked by the provider's content filter".into()));
            }
            "insufficient_system_resource" => {
                return Err(ProviderError::Transport(
                    "provider ran out of inference resources (insufficient_system_resource); retry".into(),
                ));
            }
            "aborted" => return Err(ProviderError::Transport("provider aborted the generation".into())),
            _ => {
                if has_calls {
                    ProviderStop::ToolUse
                } else {
                    ProviderStop::EndTurn
                }
            }
        };
        out.push(ProviderEvent::Done(stop));
        Ok(out)
    }
}

/// Tool arguments arrive as a JSON *string* that models sometimes get wrong. Empty -> `{}`; valid ->
/// parsed; invalid -> `Value::String(raw)` so the tool layer reports an `InvalidInput` the model can
/// recover from (and `request::arguments_string` round-trips the raw text unchanged).
pub fn parse_arguments(raw: &str) -> Value {
    let t = raw.trim();
    if t.is_empty() {
        return Value::Object(Default::default());
    }
    serde_json::from_str(t).unwrap_or_else(|_| Value::String(raw.to_string()))
}

fn truncate(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}
