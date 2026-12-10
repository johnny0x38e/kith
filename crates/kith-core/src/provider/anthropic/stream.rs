//! Pure SSE frame normaliser for Anthropic's `/v1/messages` streaming protocol.

use crate::provider::{ProviderError, ProviderEvent, ProviderStop};
use kith_protocol::event::Usage;
use serde_json::{Value, json};
use std::collections::BTreeMap;

struct PartialTool {
    id: String,
    name: String,
    json_buf: String,
}

/// Stateful decoder turning Anthropic SSE `data:` JSON payloads into [`ProviderEvent`]s.
#[derive(Default)]
pub struct StreamNormaliser {
    tools: BTreeMap<usize, PartialTool>,
    usage: Usage,
    saw_usage: bool,
    stop: ProviderStop,
    finished: bool,
}

impl StreamNormaliser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed one SSE `data` payload (JSON object with a `"type"` discriminator).
    pub fn push_data(&mut self, data: &str) -> Result<Vec<ProviderEvent>, ProviderError> {
        let trimmed = data.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let val: Value = serde_json::from_str(trimmed)
            .map_err(|e| ProviderError::Transport(format!("invalid Anthropic SSE JSON: {e}")))?;
        let kind = val.get("type").and_then(Value::as_str).unwrap_or("");
        let mut events = Vec::new();

        match kind {
            "ping" => {}
            "message_start" => {
                if let Some(u) = val.pointer("/message/usage") {
                    self.record_input_usage(u);
                }
            }
            "content_block_start" => {
                let index = val.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                if let Some(block) = val.get("content_block") {
                    match block.get("type").and_then(Value::as_str).unwrap_or("") {
                        "text" => {
                            if let Some(t) = block.get("text").and_then(Value::as_str)
                                && !t.is_empty()
                            {
                                events.push(ProviderEvent::TextDelta(t.to_string()));
                            }
                        }
                        "thinking" => {
                            if let Some(t) = block.get("thinking").and_then(Value::as_str)
                                && !t.is_empty()
                            {
                                events.push(ProviderEvent::ThinkingDelta(t.to_string()));
                            }
                            if let Some(sig) = block.get("signature").and_then(Value::as_str)
                                && !sig.is_empty()
                            {
                                events.push(ProviderEvent::ThinkingSignature(sig.to_string()));
                            }
                        }
                        "redacted_thinking" => {
                            if let Some(d) = block.get("data").and_then(Value::as_str)
                                && !d.is_empty()
                            {
                                events.push(ProviderEvent::ThinkingEncrypted(d.to_string()));
                            }
                        }
                        "tool_use" => {
                            let id = block.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                            let name = block.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                            let initial_json = match block.get("input") {
                                Some(Value::Object(map)) if !map.is_empty() => Value::Object(map.clone()).to_string(),
                                _ => String::new(),
                            };
                            self.tools.insert(index, PartialTool { id, name, json_buf: initial_json });
                        }
                        _ => {}
                    }
                }
            }
            "content_block_delta" => {
                let index = val.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                if let Some(delta) = val.get("delta") {
                    match delta.get("type").and_then(Value::as_str).unwrap_or("") {
                        "text_delta" => {
                            if let Some(t) = delta.get("text").and_then(Value::as_str)
                                && !t.is_empty()
                            {
                                events.push(ProviderEvent::TextDelta(t.to_string()));
                            }
                        }
                        "thinking_delta" => {
                            if let Some(t) = delta.get("thinking").and_then(Value::as_str)
                                && !t.is_empty()
                            {
                                events.push(ProviderEvent::ThinkingDelta(t.to_string()));
                            }
                        }
                        "signature_delta" => {
                            if let Some(sig) = delta.get("signature").and_then(Value::as_str)
                                && !sig.is_empty()
                            {
                                events.push(ProviderEvent::ThinkingSignature(sig.to_string()));
                            }
                        }
                        "input_json_delta" => {
                            if let Some(partial) = delta.get("partial_json").and_then(Value::as_str)
                                && let Some(tool) = self.tools.get_mut(&index)
                            {
                                tool.json_buf.push_str(partial);
                            }
                        }
                        _ => {}
                    }
                }
            }
            "content_block_stop" => {
                let index = val.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                if let Some(tool) = self.tools.remove(&index) {
                    events.push(finish_tool(tool));
                }
            }
            "message_delta" => {
                if let Some(reason) = val.pointer("/delta/stop_reason").and_then(Value::as_str) {
                    self.stop = match reason {
                        "tool_use" => ProviderStop::ToolUse,
                        "max_tokens" => ProviderStop::MaxTokens,
                        _ => ProviderStop::EndTurn,
                    };
                }
                if let Some(u) = val.get("usage") {
                    if let Some(out) = u.get("output_tokens").and_then(Value::as_u64) {
                        self.usage.output_tokens = out;
                        self.saw_usage = true;
                    }
                    self.record_input_usage(u);
                }
            }
            "message_stop" => {
                self.finished = true;
                for (_, tool) in std::mem::take(&mut self.tools) {
                    events.push(finish_tool(tool));
                }
                if self.saw_usage {
                    events.push(ProviderEvent::Usage(self.usage.clone()));
                }
                events.push(ProviderEvent::Done(self.stop));
            }
            "error" => {
                let err_type = val.pointer("/error/type").and_then(Value::as_str).unwrap_or("api_error");
                let err_msg = val.pointer("/error/message").and_then(Value::as_str).unwrap_or("unknown error");
                return Err(map_stream_error(err_type, err_msg));
            }
            _ => {}
        }

        Ok(events)
    }

    /// Signal EOF on the underlying HTTP stream. Fails if `message_stop` was never received.
    pub fn finish(&mut self) -> Result<Vec<ProviderEvent>, ProviderError> {
        if self.finished {
            return Ok(Vec::new());
        }
        Err(ProviderError::Transport("truncated Anthropic SSE stream before message_stop".into()))
    }

    fn record_input_usage(&mut self, u: &Value) {
        let base_in = u.get("input_tokens").and_then(Value::as_u64);
        let cache_read = u.get("cache_read_input_tokens").and_then(Value::as_u64);
        let cache_create = u.get("cache_creation_input_tokens").and_then(Value::as_u64);
        if base_in.is_some() || cache_read.is_some() || cache_create.is_some() {
            let uncached = base_in.unwrap_or(0);
            let read = cache_read.unwrap_or(0);
            let created = cache_create.unwrap_or(0);
            // Kith `Usage::input_tokens` includes cache reads and cache writes.
            self.usage.input_tokens = uncached.saturating_add(read).saturating_add(created);
            self.usage.cache_read_tokens = read;
            self.usage.cache_write_tokens = created;
            self.saw_usage = true;
        }
        if let Some(out) = u.get("output_tokens").and_then(Value::as_u64) {
            self.usage.output_tokens = self.usage.output_tokens.max(out);
            self.saw_usage = true;
        }
    }
}

fn finish_tool(tool: PartialTool) -> ProviderEvent {
    let trimmed = tool.json_buf.trim();
    let input = if trimmed.is_empty() {
        json!({})
    } else {
        serde_json::from_str(trimmed).unwrap_or_else(|_| json!({ "_raw": tool.json_buf }))
    };
    ProviderEvent::ToolCall { id: tool.id, name: tool.name, input }
}

fn map_stream_error(err_type: &str, err_msg: &str) -> ProviderError {
    match err_type {
        "overloaded_error" => ProviderError::Transport(format!("HTTP 529: {err_msg}")),
        "rate_limit_error" => ProviderError::RateLimited(None),
        "authentication_error" | "permission_error" => ProviderError::Auth(err_msg.to_string()),
        "api_error" => ProviderError::Transport(format!("HTTP 500: {err_msg}")),
        _ => {
            let lower = err_msg.to_ascii_lowercase();
            if lower.contains("prompt is too long") || lower.contains("context") && lower.contains("exceed") {
                ProviderError::ContextOverflow
            } else {
                ProviderError::Other(format!("{err_type}: {err_msg}"))
            }
        }
    }
}
