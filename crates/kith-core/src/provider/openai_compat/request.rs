//! Request-body construction for OpenAI-style `/chat/completions`, including vendor quirks.

use super::{CompatConfig, ReasoningReplay};
use crate::provider::{ChatRequest, ReasoningEffort, ThinkingMode};
use kith_protocol::message::{ContentBlock, Message, Role};
use serde_json::{Map, Value, json};

/// Tool names must match `[A-Za-z0-9_-]{1,128}` (DeepSeek, OpenAI). Kith namespaces plugin tools as
/// `plugin.tool`, so `.` is encoded as `__` on the way out and decoded on the way back.
pub fn encode_tool_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c.to_string()
            } else if c == '.' {
                "__".into()
            } else {
                "_".into()
            }
        })
        .collect()
}

pub fn decode_tool_name(name: &str) -> String {
    name.replace("__", ".")
}

/// Serialise a tool input for the `arguments` string. Raw text kept by `parse_arguments` for invalid
/// model output is sent back verbatim.
pub fn arguments_string(input: &Value) -> String {
    match input {
        Value::String(s) if serde_json::from_str::<Value>(s).is_err() => s.clone(),
        v => v.to_string(),
    }
}

/// DeepSeek `user_id`: ASCII letters, digits, `_`, `-`; at most 512 bytes.
pub fn sanitize_end_user(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).take(512).collect()
}

/// Whether thinking is on for this request, given the dialect default.
pub fn thinking_enabled(cfg: &CompatConfig, req: &ChatRequest) -> bool {
    match req.thinking {
        ThinkingMode::Off => false,
        ThinkingMode::Effort(ReasoningEffort::None) => false,
        ThinkingMode::On | ThinkingMode::Effort(_) => true,
        ThinkingMode::ProviderDefault => cfg.quirks.thinking_default_on,
    }
}

pub fn build_body(cfg: &CompatConfig, req: &ChatRequest) -> Value {
    let thinking_on = thinking_enabled(cfg, req);
    let replay_reasoning = match cfg.quirks.reasoning_replay {
        ReasoningReplay::Never => false,
        // DeepSeek: with `tools` in the request every earlier assistant turn must carry its
        // reasoning_content (400 otherwise). Without tools it is ignored, so don't pay for the tokens.
        ReasoningReplay::WhenToolsPresent => thinking_on && !req.tools.is_empty(),
    };

    let mut messages = Vec::new();
    if !req.system.is_empty() {
        messages.push(json!({"role": "system", "content": req.system}));
    }
    for m in &req.messages {
        convert_message(m, replay_reasoning.then_some((cfg.id.as_str(), req.model.as_str())), &mut messages);
    }

    let max_tokens = cfg
        .models
        .iter()
        .find(|m| m.id == req.model)
        .filter(|m| m.max_output > 0)
        .map_or(req.max_tokens, |m| req.max_tokens.min(m.max_output));
    let mut body = Map::new();
    body.insert("model".into(), json!(req.model));
    body.insert("messages".into(), Value::Array(messages));
    body.insert("stream".into(), json!(true));
    if cfg.quirks.stream_usage_option {
        body.insert("stream_options".into(), json!({"include_usage": true}));
    }
    body.insert(cfg.quirks.max_tokens_field.into(), json!(max_tokens));

    if !req.tools.is_empty() {
        let tools: Vec<Value> = req
            .tools
            .iter()
            .map(|t| json!({"type": "function", "function": {"name": encode_tool_name(&t.name), "description": t.description, "parameters": t.input_schema}}))
            .collect();
        body.insert("tools".into(), Value::Array(tools));
    }
    // DeepSeek ignores temperature in thinking mode; omit it rather than send a no-op.
    if let Some(t) = req.temperature.filter(|_| !(cfg.quirks.thinking_param && thinking_on)) {
        body.insert("temperature".into(), json!(t));
    }
    if cfg.quirks.thinking_param {
        match req.thinking {
            ThinkingMode::ProviderDefault => {}
            ThinkingMode::On => {
                body.insert("thinking".into(), json!({"type":"enabled"}));
            }
            ThinkingMode::Off | ThinkingMode::Effort(ReasoningEffort::None) => {
                body.insert("thinking".into(), json!({"type": "disabled"}));
            }
            ThinkingMode::Effort(e) => {
                body.insert("thinking".into(), json!({"type": "enabled"}));
                body.insert("reasoning_effort".into(), json!(e));
            }
        }
    } else if req.thinking == ThinkingMode::On {
        body.insert("thinking".into(), json!({"type":"enabled"}));
    } else if let ThinkingMode::Effort(e) = req.thinking {
        let value = if e == ReasoningEffort::None { json!(cfg.quirks.reasoning_effort_none) } else { json!(e) };
        body.insert("reasoning_effort".into(), value);
    }
    if let (Some(field), Some(user)) = (cfg.quirks.end_user_field, &req.end_user) {
        body.insert(field.into(), json!(sanitize_end_user(user)));
    }
    Value::Object(body)
}

fn convert_message(m: &Message, replay_origin: Option<(&str, &str)>, out: &mut Vec<Value>) {
    match m.role {
        Role::User => {
            // Tool results become `role: tool` messages that must directly follow the assistant
            // message that issued the calls, so they go first; user text and images follow.
            let mut text = String::new();
            let mut images = Vec::new();
            for b in &m.content {
                match b {
                    ContentBlock::ToolResult { tool_use_id, content, .. } => {
                        out.push(json!({"role": "tool", "tool_call_id": tool_use_id.as_str(), "content": content}));
                    }
                    ContentBlock::Text { text: t } => text.push_str(t),
                    ContentBlock::Image { media_type, data, .. } => {
                        images.push(json!({
                            "type": "image_url",
                            "image_url": {"url": format!("data:{media_type};base64,{data}")},
                        }));
                    }
                    _ => {}
                }
            }
            if !images.is_empty() {
                let mut content = Vec::with_capacity(images.len() + 1);
                if !text.is_empty() {
                    content.push(json!({"type": "text", "text": text}));
                }
                content.extend(images);
                out.push(json!({"role": "user", "content": content}));
            } else if !text.is_empty() {
                out.push(json!({"role": "user", "content": text}));
            }
        }
        Role::Assistant => {
            let mut text = String::new();
            let mut thinking = String::new();
            let mut calls = Vec::new();
            for b in &m.content {
                match b {
                    ContentBlock::Text { text: t } => text.push_str(t),
                    ContentBlock::Thinking { text: t, origin, .. } => {
                        // Replay reasoning only when it came from the exact same (provider, model) (L11).
                        if let Some((provider, model)) = replay_origin
                            && origin.as_ref().is_some_and(|o| o.matches(provider, model))
                        {
                            thinking.push_str(t);
                        }
                    }
                    ContentBlock::ToolUse { id, name, input } => calls.push(json!({
                        "id": id.as_str(),
                        "type": "function",
                        "function": {"name": encode_tool_name(name), "arguments": arguments_string(input)},
                    })),
                    ContentBlock::ToolResult { .. } | ContentBlock::Image { .. } => {}
                }
            }
            let mut msg = Map::new();
            msg.insert("role".into(), json!("assistant"));
            msg.insert("content".into(), json!(text));
            if !calls.is_empty() {
                msg.insert("tool_calls".into(), Value::Array(calls));
            }
            if replay_origin.is_some() {
                // Present even when empty (turn produced no matching reasoning, e.g. history from
                // another model): DeepSeek requires the field on every assistant turn in this mode.
                msg.insert("reasoning_content".into(), json!(thinking));
            }
            out.push(Value::Object(msg));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::openai_compat::Quirks;

    fn effort_request(effort: ReasoningEffort) -> ChatRequest {
        ChatRequest {
            model: "deepseek/deepseek-v4.1-flash".into(),
            system: String::new(),
            messages: vec![Message::user_text("hi")],
            tools: Vec::new(),
            max_tokens: 512,
            temperature: Some(0.0),
            thinking: ThinkingMode::Effort(effort),
            end_user: None,
            session_id: None,
        }
    }

    #[test]
    fn maps_none_effort_wire_value_per_quirks() {
        let generic = CompatConfig {
            id: "openai".into(),
            base_url: "https://api.openai.com/v1".into(),
            api_key: None,
            models: Vec::new(),
            quirks: Quirks::generic(),
        };
        let commandcode = CompatConfig {
            id: "commandcode".into(),
            quirks: crate::provider::aggregator::COMMANDCODE.chat_quirks,
            ..generic.clone()
        };

        assert_eq!(build_body(&generic, &effort_request(ReasoningEffort::None))["reasoning_effort"], "none");
        assert_eq!(build_body(&commandcode, &effort_request(ReasoningEffort::None))["reasoning_effort"], "off");
        assert_eq!(build_body(&commandcode, &effort_request(ReasoningEffort::Low))["reasoning_effort"], "low");
    }
}
