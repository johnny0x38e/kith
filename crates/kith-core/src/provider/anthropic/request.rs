//! Anthropic Messages API request serialization (`POST /v1/messages`).

use crate::provider::{ChatRequest, ReasoningEffort, ThinkingMode};
use kith_protocol::message::{ContentBlock, Message, Role, ThinkingOrigin};
use serde_json::{Map, Value, json};

const MEMORY_BLOCK_SEPARATOR: &str = "\n\n# Memory\n";

fn ephemeral_cache_control() -> Value {
    json!({ "type": "ephemeral" })
}

/// Build the JSON request body for Anthropic's `/v1/messages` endpoint.
pub fn build_body(req: &ChatRequest, provider_id: &str) -> Value {
    let mut body = Map::new();
    body.insert("model".into(), json!(req.model));
    body.insert("max_tokens".into(), json!(req.max_tokens));
    body.insert("stream".into(), json!(true));

    if !req.system.is_empty() {
        body.insert("system".into(), Value::Array(encode_system(&req.system)));
    }

    let thinking_enabled = match req.thinking {
        ThinkingMode::Effort(ReasoningEffort::None) => {
            body.insert("thinking".into(), json!({"type":"disabled"}));
            false
        }
        ThinkingMode::On | ThinkingMode::Effort(_) => {
            body.insert("thinking".into(), json!({"type":"adaptive"}));
            if let ThinkingMode::Effort(level) = req.thinking {
                body.insert("output_config".into(), json!({"effort":level}));
            }
            true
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
        let mut tools: Vec<Value> = req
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
        if let Some(Value::Object(last)) = tools.last_mut() {
            last.insert("cache_control".into(), ephemeral_cache_control());
        }
        body.insert("tools".into(), Value::Array(tools));
    }

    let target_origin = ThinkingOrigin::new(provider_id, &req.model);
    let mut messages = encode_messages(&req.messages, &target_origin);
    mark_history_cache_breakpoint(&mut messages);
    body.insert("messages".into(), Value::Array(messages));
    Value::Object(body)
}

fn encode_system(system: &str) -> Vec<Value> {
    if let Some((base, memory_tail)) = system.split_once(MEMORY_BLOCK_SEPARATOR) {
        let mut blocks = Vec::with_capacity(2);
        if !base.is_empty() {
            blocks.push(json!({
                "type": "text",
                "text": base,
                "cache_control": ephemeral_cache_control(),
            }));
        }
        let memory = format!("# Memory\n{memory_tail}");
        blocks.push(json!({
            "type": "text",
            "text": memory,
            "cache_control": ephemeral_cache_control(),
        }));
        blocks
    } else {
        vec![json!({
            "type": "text",
            "text": system,
            "cache_control": ephemeral_cache_control(),
        })]
    }
}

/// Place one ephemeral breakpoint on the last cacheable content block in `messages`.
/// Thinking and redacted-thinking blocks are skipped because Anthropic rejects `cache_control`
/// on them.
fn mark_history_cache_breakpoint(messages: &mut [Value]) {
    for msg in messages.iter_mut().rev() {
        let Some(Value::Array(blocks)) = msg.get_mut("content") else {
            continue;
        };
        for block in blocks.iter_mut().rev() {
            let Some(obj) = block.as_object_mut() else {
                continue;
            };
            let kind = obj.get("type").and_then(Value::as_str).unwrap_or("");
            if matches!(kind, "text" | "tool_use" | "tool_result") {
                obj.insert("cache_control".into(), ephemeral_cache_control());
                return;
            }
        }
    }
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
                ContentBlock::ToolResult { tool_use_id, content, is_error, .. } => {
                    let mut obj = Map::new();
                    obj.insert("type".into(), json!("tool_result"));
                    obj.insert("tool_use_id".into(), json!(tool_use_id.as_str()));
                    obj.insert("content".into(), json!(content));
                    if *is_error {
                        obj.insert("is_error".into(), json!(true));
                    }
                    blocks.push(Value::Object(obj));
                }
                ContentBlock::Image { media_type, data, .. } => {
                    blocks.push(json!({
                        "type": "image",
                        "source": {"type": "base64", "media_type": media_type, "data": data},
                    }));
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
