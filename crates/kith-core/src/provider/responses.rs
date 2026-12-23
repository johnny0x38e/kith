//! Stateless Responses requests and incremental stream decoding for ChatGPT plans.
use super::openai_compat::{
    request::{arguments_string, decode_tool_name, encode_tool_name},
    stream::parse_arguments,
};
use super::{
    ChatRequest, ProviderError, ProviderEvent, ProviderStop, ProviderStream, ReasoningEffort, ThinkingMode,
    sse::SseParser,
};
use futures::{Stream, StreamExt};
use kith_protocol::{
    event::Usage,
    message::{ContentBlock, Role},
};
use serde_json::{Value, json};
use std::collections::VecDeque;

pub fn body(req: &ChatRequest) -> Value {
    body_for("openai", req)
}

pub fn body_for(provider_id: &str, req: &ChatRequest) -> Value {
    let mut input = Vec::new();
    for message in &req.messages {
        for block in &message.content {
            match block {
                ContentBlock::Text { text } => input.push(json!({"role": message.role, "content": text})),
                ContentBlock::Thinking { origin: Some(origin), encrypted: Some(payload), .. }
                    if message.role == Role::Assistant && origin.matches(provider_id, &req.model) =>
                {
                    if let Ok(items) = serde_json::from_str::<Vec<Value>>(payload) {
                        input.extend(
                            items
                                .into_iter()
                                .filter(|v| v["type"] == "reasoning" && v["encrypted_content"].is_string()),
                        );
                    }
                }
                ContentBlock::Thinking { .. } => {}
                ContentBlock::ToolUse { id, name, input: args } => input.push(json!({
                    "type": "function_call",
                    "namespace": "kith",
                    "call_id": id,
                    "name": encode_tool_name(name),
                    "arguments": arguments_string(args)
                })),
                ContentBlock::ToolResult { tool_use_id, content, .. } => input.push(json!({
                    "type": "function_call_output",
                    "call_id": tool_use_id,
                    "output": content
                })),
                ContentBlock::Image { media_type, data, .. } => input.push(json!({
                    "role": message.role,
                    "content": [{
                        "type": "input_image",
                        "image_url": format!("data:{media_type};base64,{data}"),
                    }]
                })),
            }
        }
    }
    let mut body = json!({
        "model": req.model,
        "input": input,
        "stream": true,
        "store": false,
        "include": ["reasoning.encrypted_content"]
    });
    if !req.system.is_empty() {
        body["instructions"] = json!(req.system);
    }
    if let ThinkingMode::Effort(level) = req.thinking {
        body["reasoning"] = if level == ReasoningEffort::None {
            json!({"effort": level})
        } else {
            json!({"effort": level, "summary": "auto"})
        };
    }
    if !req.tools.is_empty() {
        let tools: Vec<_> = req
            .tools
            .iter()
            .map(|t| {
                json!({
                    "type": "function",
                    "name": encode_tool_name(&t.name),
                    "description": t.description,
                    "parameters": t.input_schema,
                    "strict": false
                })
            })
            .collect();
        body["tools"] =
            json!([{"type": "namespace", "name": "kith", "description": "Local workspace tools", "tools": tools}]);
    }
    body
}

#[derive(Default)]
struct Decoder {
    parser: SseParser,
    queue: VecDeque<Result<ProviderEvent, ProviderError>>,
    reasoning: Vec<Value>,
    tools: bool,
    finished: bool,
}

fn invalid() -> ProviderError {
    ProviderError::Transport("invalid Responses stream".into())
}

impl Decoder {
    fn push(&mut self, data: &str) {
        if self.finished {
            return;
        }
        if let Err(err) = self.event(data) {
            self.finished = true;
            self.queue.push_back(Err(err));
        }
    }

    fn event(&mut self, data: &str) -> Result<(), ProviderError> {
        let v: Value = serde_json::from_str(data).map_err(|_| invalid())?;
        let string = |v: &Value| v.as_str().map(str::to_owned).ok_or_else(invalid);
        let event = match v["type"].as_str().ok_or_else(invalid)? {
            "response.output_text.delta" | "response.refusal.delta" => ProviderEvent::TextDelta(string(&v["delta"])?),
            "response.reasoning_summary_text.delta" => ProviderEvent::ThinkingDelta(string(&v["delta"])?),
            "response.output_item.done" if v["item"]["type"] == "function_call" => {
                let item = &v["item"];
                let args = parse_arguments(&string(&item["arguments"])?);
                self.tools = true;
                ProviderEvent::ToolCall {
                    id: string(&item["call_id"])?,
                    name: decode_tool_name(&string(&item["name"])?),
                    input: args,
                }
            }
            "response.output_item.done"
                if v["item"]["type"] == "reasoning" && v["item"]["encrypted_content"].is_string() =>
            {
                self.reasoning.push(v["item"].clone());
                return Ok(());
            }
            "response.completed" | "response.incomplete" => {
                let response = &v["response"];
                let stop = if v["type"] == "response.incomplete" {
                    if response["incomplete_details"]["reason"] != "max_output_tokens" {
                        return Err(ProviderError::Other("incomplete Responses result".into()));
                    }
                    ProviderStop::MaxTokens
                } else if self.tools {
                    ProviderStop::ToolUse
                } else {
                    ProviderStop::EndTurn
                };
                if !self.reasoning.is_empty() {
                    self.queue.push_back(Ok(ProviderEvent::ThinkingEncrypted(json!(self.reasoning).to_string())));
                }
                let u = &response["usage"];
                if u.is_object() {
                    self.queue.push_back(Ok(ProviderEvent::Usage(Usage {
                        input_tokens: u["input_tokens"].as_u64().unwrap_or_default(),
                        output_tokens: u["output_tokens"].as_u64().unwrap_or_default(),
                        cache_read_tokens: u["input_tokens_details"]["cached_tokens"].as_u64().unwrap_or_default(),
                        reasoning_tokens: u["output_tokens_details"]["reasoning_tokens"].as_u64().unwrap_or_default(),
                        cache_write_tokens: 0,
                    })));
                }
                self.finished = true;
                ProviderEvent::Done(stop)
            }
            "response.failed" | "error" => {
                if v["response"]["error"]["code"] == "context_length_exceeded" || v["code"] == "context_length_exceeded"
                {
                    return Err(ProviderError::ContextOverflow);
                }
                let detail = v["response"]["error"]["message"]
                    .as_str()
                    .or_else(|| v["error"]["message"].as_str())
                    .or_else(|| v["message"].as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                return Err(ProviderError::Other(match detail {
                    Some(msg) => format!("Responses request failed: {}", msg.chars().take(400).collect::<String>()),
                    None => "Responses request failed".into(),
                }));
            }
            _ => return Ok(()),
        };
        self.queue.push_back(Ok(event));
        Ok(())
    }
}

pub fn stream<S, B, E>(bytes: S) -> ProviderStream
where
    S: Stream<Item = Result<B, E>> + Send + 'static,
    B: AsRef<[u8]> + Send + 'static,
    E: Send + 'static,
{
    Box::pin(futures::stream::unfold((Box::pin(bytes), Decoder::default()), |(mut bytes, mut decoder)| async move {
        loop {
            if let Some(item) = decoder.queue.pop_front() {
                return Some((item, (bytes, decoder)));
            }
            if decoder.finished {
                return None;
            }
            match bytes.next().await {
                Some(Ok(chunk)) => {
                    for data in decoder.parser.push(chunk.as_ref()) {
                        decoder.push(&data);
                    }
                }
                other => {
                    if other.is_none() {
                        for data in decoder.parser.finish() {
                            decoder.push(&data);
                        }
                    }
                    if !decoder.finished {
                        decoder.finished = true;
                        decoder.queue.push_back(Err(ProviderError::Transport("Responses stream cut short".into())));
                    }
                }
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::ReasoningEffort;
    use kith_protocol::{
        ids::ToolCallId,
        message::{Message, ThinkingOrigin},
    };
    use kith_tools::ToolSpec;

    #[test]
    fn plan_request_omits_unsupported_options() {
        let req = ChatRequest {
            model: "example".into(),
            system: "instructions".into(),
            messages: vec![Message::user_text("hello")],
            tools: Vec::new(),
            max_tokens: 20,
            temperature: Some(0.5),
            thinking: ThinkingMode::Effort(ReasoningEffort::Xhigh),
            end_user: Some("unused".into()),
            session_id: None,
        };
        let b = body(&req);
        assert_eq!(b["store"], false);
        assert_eq!(b["stream"], true);
        assert_eq!(b["reasoning"]["effort"], "xhigh");
        assert_eq!(b["reasoning"]["summary"], "auto");
        assert_eq!(b["input"][0]["role"], "user");
        for key in ["temperature", "max_output_tokens", "user", "previous_response_id"] {
            assert!(b.get(key).is_none());
        }
        let mut none_req = req;
        none_req.thinking = ThinkingMode::Effort(ReasoningEffort::None);
        let b_none = body(&none_req);
        assert_eq!(b_none["reasoning"], json!({"effort": "none"}));
    }

    #[test]
    fn encodes_image_inputs_as_data_urls() {
        use kith_protocol::message::ImageAttachment;

        let req = ChatRequest {
            model: "gpt-5.2".into(),
            system: String::new(),
            messages: vec![Message::user_input(
                "look",
                vec![ImageAttachment { media_type: "image/png".into(), data: "AAAA".into(), name: None }],
            )],
            tools: Vec::new(),
            max_tokens: 20,
            temperature: None,
            thinking: ThinkingMode::ProviderDefault,
            end_user: None,
            session_id: None,
        };
        let b = body(&req);
        assert_eq!(b["input"][0], json!({"role": "user", "content": "look"}));
        assert_eq!(
            b["input"][1],
            json!({
                "role": "user",
                "content": [{ "type": "input_image", "image_url": "data:image/png;base64,AAAA" }]
            })
        );
    }

    #[test]
    fn replays_same_origin_encrypted_reasoning_and_encodes_tools() {
        let reasoning_items = json!([
            {"type": "reasoning", "id": "rs_1", "summary": [], "encrypted_content": "enc_blob"},
            {"type": "reasoning", "id": "rs_ignored", "summary": []}
        ])
        .to_string();
        let req = ChatRequest {
            model: "gpt-5.2".into(),
            system: String::new(),
            messages: vec![
                Message::user_text("check file"),
                Message::assistant(vec![
                    ContentBlock::Thinking {
                        text: "same".into(),
                        origin: Some(ThinkingOrigin::new("openai", "gpt-5.2")),
                        signature: None,
                        encrypted: Some(reasoning_items.clone()),
                    },
                    ContentBlock::Thinking {
                        text: "other model".into(),
                        origin: Some(ThinkingOrigin::new("openai", "gpt-5.1")),
                        signature: None,
                        encrypted: Some(reasoning_items.clone()),
                    },
                    ContentBlock::Thinking {
                        text: "other provider".into(),
                        origin: Some(ThinkingOrigin::new("deepseek", "gpt-5.2")),
                        signature: None,
                        encrypted: Some(reasoning_items),
                    },
                    ContentBlock::ToolUse {
                        id: ToolCallId::new("call_1"),
                        name: "plugin.read".into(),
                        input: json!({"path": "a.txt"}),
                    },
                ]),
                Message {
                    role: Role::User,
                    content: vec![ContentBlock::tool_result(
                        ToolCallId::new("call_1"),
                        "contents",
                        kith_protocol::message::ToolResultStatus::Ok,
                    )],
                },
            ],
            tools: vec![ToolSpec {
                name: "plugin.read".into(),
                description: "Read a file".into(),
                input_schema: json!({"type": "object"}),
                read_only: true,
            }],
            max_tokens: 100,
            temperature: None,
            thinking: ThinkingMode::ProviderDefault,
            end_user: None,
            session_id: None,
        };
        let b = body(&req);
        let input = b["input"].as_array().unwrap();
        assert_eq!(input.len(), 4);
        assert_eq!(input[1]["type"], "reasoning");
        assert_eq!(input[1]["encrypted_content"], "enc_blob");
        assert_eq!(input[2]["type"], "function_call");
        assert_eq!(input[2]["namespace"], "kith");
        assert_eq!(input[2]["name"], "plugin__read");
        assert_eq!(input[3]["type"], "function_call_output");
        assert_eq!(input[3]["call_id"], "call_1");
        assert_eq!(b["tools"][0]["type"], "namespace");
        assert_eq!(b["tools"][0]["tools"][0]["name"], "plugin__read");
        assert_eq!(b["tools"][0]["tools"][0]["strict"], false);
        assert!(b.get("reasoning").is_none());
    }

    #[tokio::test]
    async fn split_frames_tool_and_terminal_usage() {
        let wire = r#"data: {"type":"response.reasoning_summary_text.delta","delta":"think "}

data: {"type":"response.output_item.done","item":{"type":"reasoning","id":"rs_1","summary":[],"encrypted_content":"enc_1"}}

data: {"type":"response.output_text.delta","delta":"好"}

data: {"type":"response.output_item.done","item":{"type":"function_call","name":"test__read","call_id":"c","arguments":"{}"}}

data: {"type":"response.completed","response":{"usage":{"input_tokens":7,"output_tokens":2}}}"#;
        let events: Vec<_> = stream(futures::stream::iter(wire.bytes().map(|b| Ok::<_, ()>([b])))).collect().await;
        assert!(matches!(&events[0], Ok(ProviderEvent::ThinkingDelta(s)) if s == "think "));
        assert!(matches!(&events[1], Ok(ProviderEvent::TextDelta(s)) if s == "好"));
        assert!(matches!(&events[2], Ok(ProviderEvent::ToolCall { id, name, .. }) if id == "c" && name == "test.read"));
        assert!(matches!(&events[3], Ok(ProviderEvent::ThinkingEncrypted(s)) if s.contains("enc_1")));
        assert!(matches!(&events[4], Ok(ProviderEvent::Usage(Usage { input_tokens: 7, .. }))));
        assert!(matches!(&events[5], Ok(ProviderEvent::Done(ProviderStop::ToolUse))));
        let mut truncated = stream(futures::stream::empty::<Result<Vec<u8>, ()>>());
        assert!(matches!(truncated.next().await, Some(Err(ProviderError::Transport(_)))));
    }

    #[tokio::test]
    async fn maps_incomplete_max_tokens_and_stream_errors() {
        let max_wire =
            r#"data: {"type":"response.incomplete","response":{"incomplete_details":{"reason":"max_output_tokens"}}}"#;
        let events: Vec<_> =
            stream(futures::stream::iter(vec![Ok::<_, ()>(max_wire.as_bytes().to_vec())])).collect().await;
        assert!(matches!(events.as_slice(), [Ok(ProviderEvent::Done(ProviderStop::MaxTokens))]));

        let overflow_wire = r#"data: {"type":"response.failed","response":{"error":{"code":"context_length_exceeded","message":"too long"}}}"#;
        let events: Vec<_> =
            stream(futures::stream::iter(vec![Ok::<_, ()>(overflow_wire.as_bytes().to_vec())])).collect().await;
        assert!(matches!(events.as_slice(), [Err(ProviderError::ContextOverflow)]));

        let err_wire = r#"data: {"type":"error","message":"upstream hiccup"}"#;
        let events: Vec<_> =
            stream(futures::stream::iter(vec![Ok::<_, ()>(err_wire.as_bytes().to_vec())])).collect().await;
        assert!(matches!(&events[0], Err(ProviderError::Other(msg)) if msg.contains("upstream hiccup")));
    }
}
