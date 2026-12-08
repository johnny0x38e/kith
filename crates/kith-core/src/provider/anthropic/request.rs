//! Anthropic Messages API request serialization (`POST /v1/messages`).

use crate::provider::{ChatRequest, ReasoningEffort, ThinkingMode};
use kith_protocol::message::{ContentBlock, Message, Role, ThinkingOrigin};
use serde_json::{Map, Value, json};

/// Build the JSON request body for Anthropic's `/v1/messages` endpoint.
pub fn build_body(req: &ChatRequest, provider_id: &str) -> Value {
    let mut body = Map::new();
    body.insert("model".into(), json!(req.model));
    body.insert("max_tokens".into(), json!(req.max_tokens));
    body.insert("stream".into(), json!(true));

    if !req.system.is_empty() {
        body.insert("system".into(), json!(req.system));
    }

    let thinking_enabled = match req.thinking {
        ThinkingMode::Effort(effort) => {
            let desired: u32 = match effort {
                ReasoningEffort::Low => 2_048,
                ReasoningEffort::High => 8_192,
                ReasoningEffort::Max => 16_384,
            };
            // Anthropic requires budget_tokens >= 1024 and strictly less than max_tokens.
            let budget = desired.min(req.max_tokens.saturating_sub(1)).max(1024);
            if req.max_tokens > 1024 {
                body.insert("thinking".into(), json!({ "type": "enabled", "budget_tokens": budget }));
                true
            } else {
                false
            }
        }
        ThinkingMode::Off | ThinkingMode::ProviderDefault => false,
    };

    // Extended thinking is incompatible with custom temperature values on Anthropic.
    if !thinking_enabled && let Some(t) = req.temperature {
        body.insert("temperature".into(), json!(t));
    }

    if let Some(uid) = &req.end_user
        && !uid.is_empty()
    {
        body.insert("metadata".into(), json!({ "user_id": uid }));
    }

    if !req.tools.is_empty() {
        let tools: Vec<Value> = req
            .tools
            .iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "description": t.description,
                    "input_schema": t.input_schema,
                })
            })
            .collect();
        body.insert("tools".into(), Value::Array(tools));
    }

    let target_origin = ThinkingOrigin::new(provider_id, &req.model);
    body.insert("messages".into(), Value::Array(encode_messages(&req.messages, &target_origin)));
    Value::Object(body)
}

fn encode_messages(messages: &[Message], target_origin: &ThinkingOrigin) -> Vec<Value> {
    let mut out: Vec<(Role, Vec<Value>)> = Vec::new();
    for msg in messages {
        let mut blocks = Vec::new();
        for block in &msg.content {
            match block {
                ContentBlock::Text { text } => {
                    blocks.push(json!({ "type": "text", "text": text }));
                }
                ContentBlock::Thinking { text, origin, signature, encrypted } => {
                    // L11: replay thinking blocks only for the exact same (provider, model).
                    if origin.as_ref() != Some(target_origin) {
                        continue;
                    }
                    if let Some(data) = encrypted {
                        blocks.push(json!({ "type": "redacted_thinking", "data": data }));
                    } else if let Some(sig) = signature {
                        blocks.push(json!({
                            "type": "thinking",
                            "thinking": text,
                            "signature": sig,
                        }));
                    }
                }
                ContentBlock::ToolUse { id, name, input } => {
                    blocks.push(json!({
                        "type": "tool_use",
                        "id": id.as_str(),
                        "name": name,
                        "input": input,
                    }));
                }
                ContentBlock::ToolResult { tool_use_id, content, is_error } => {
                    let mut obj = Map::new();
                    obj.insert("type".into(), json!("tool_result"));
                    obj.insert("tool_use_id".into(), json!(tool_use_id.as_str()));
                    obj.insert("content".into(), json!(content));
                    if *is_error {
                        obj.insert("is_error".into(), json!(true));
                    }
                    blocks.push(Value::Object(obj));
                }
            }
        }
        if blocks.is_empty() {
            continue;
        }
        // Anthropic requires strictly alternating `user` / `assistant` roles; merge adjacent runs.
        if let Some((last_role, last_blocks)) = out.last_mut()
            && *last_role == msg.role
        {
            last_blocks.extend(blocks);
        } else {
            out.push((msg.role, blocks));
        }
    }

    out.into_iter()
        .map(|(role, blocks)| {
            let role_str = match role {
                Role::User => "user",
                Role::Assistant => "assistant",
            };
            json!({ "role": role_str, "content": blocks })
        })
        .collect()
}
