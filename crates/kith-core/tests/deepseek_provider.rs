#![allow(clippy::unwrap_used, clippy::expect_used)]

//! DeepSeek / OpenAI-compatible adapter tests. No API key and no network: live-captured DeepSeek
//! SSE bodies and edge-case fixtures in `tests/fixtures/deepseek/*.sse` (see the README there) are
//! replayed offline, and a loopback fake HTTP server stands in for api.deepseek.com.

use futures::StreamExt;
use kith_core::agent::{Agent, VecSink};
use kith_core::permission::{DenyAll, PermissionEngine};
use kith_core::provider::deepseek;
use kith_core::provider::openai_compat::{CompatConfig, OpenAiCompatProvider, Quirks, normalise_stream, request};
use kith_core::provider::{
    ChatRequest, Provider, ProviderError, ProviderEvent, ProviderStop, ReasoningEffort, ThinkingMode,
};
use kith_core::session::SessionState;
use kith_protocol::event::{StopReason, Usage};
use kith_protocol::ids::ToolCallId;
use kith_protocol::message::{ContentBlock, Message, Role, ThinkingOrigin};
use kith_tools::{ToolRegistry, ToolSpec};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/deepseek/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// Replay `bytes` as an HTTP body split into `chunk`-byte pieces (splits inside lines and UTF-8 chars).
async fn replay(bytes: Vec<u8>, chunk: usize) -> Vec<Result<ProviderEvent, ProviderError>> {
    let pieces: Vec<Result<Vec<u8>, std::io::Error>> = bytes.chunks(chunk).map(|c| Ok(c.to_vec())).collect();
    normalise_stream(futures::stream::iter(pieces)).collect().await
}

fn ok_events(r: Vec<Result<ProviderEvent, ProviderError>>) -> Vec<ProviderEvent> {
    r.into_iter().map(|e| e.expect("stream error")).collect()
}

fn text_of(evs: &[ProviderEvent]) -> String {
    evs.iter().filter_map(|e| if let ProviderEvent::TextDelta(t) = e { Some(t.as_str()) } else { None }).collect()
}

fn thinking_of(evs: &[ProviderEvent]) -> String {
    evs.iter().filter_map(|e| if let ProviderEvent::ThinkingDelta(t) = e { Some(t.as_str()) } else { None }).collect()
}

#[tokio::test]
async fn streams_reasoning_text_and_cache_usage() {
    // Same result regardless of how the network chunks the bytes (live deepseek-flash capture).
    for chunk in [1, 7, 64, 100_000] {
        let evs = ok_events(replay(fixture("thinking_text.sse"), chunk).await);
        let thinking = thinking_of(&evs);
        assert!(thinking.starts_with("我们需要回答中文问题。"), "chunk={chunk} got={thinking}");
        assert!(thinking.contains("9.11") && thinking.contains("9.8"), "chunk={chunk}");
        assert_eq!(text_of(&evs), "9.8 更大，因为 9.8 = 9.80 > 9.11。", "chunk={chunk}");
        let usage =
            evs.iter().find_map(|e| if let ProviderEvent::Usage(u) = e { Some(u.clone()) } else { None }).unwrap();
        assert_eq!(
            usage,
            Usage {
                input_tokens: 49,
                output_tokens: 106,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
                reasoning_tokens: 83
            }
        );
        assert_eq!(evs.last(), Some(&ProviderEvent::Done(ProviderStop::EndTurn)));
    }
}

#[tokio::test]
async fn buffers_fragmented_parallel_tool_calls() {
    // Live deepseek-flash capture with two parallel tool calls and token-by-token argument chunks.
    let evs = ok_events(replay(fixture("thinking_tool_calls.sse"), 11).await);
    assert!(thinking_of(&evs).contains("parallel"));
    assert_eq!(text_of(&evs), "");
    let calls: Vec<_> = evs.iter().filter(|e| matches!(e, ProviderEvent::ToolCall { .. })).cloned().collect();
    assert_eq!(
        calls,
        vec![
            ProviderEvent::ToolCall {
                id: "call_00_pdrt88hg7VM9V0NxI0sS0284".into(),
                name: "get_date".into(),
                input: json!({})
            },
            // wire name `plugin__weather__get` is decoded back to the registry name
            ProviderEvent::ToolCall {
                id: "call_01_K3xiBphdJOA9b9yoB9bQ9289".into(),
                name: "plugin.weather.get".into(),
                input: json!({"location": "Hangzhou", "date": "2026-04-20"})
            },
        ]
    );
    // Tool calls are emitted only once complete: after all text/thinking, before Usage/Done.
    let first_call = evs.iter().position(|e| matches!(e, ProviderEvent::ToolCall { .. })).unwrap();
    assert!(evs[..first_call].iter().all(|e| !matches!(e, ProviderEvent::Usage(_) | ProviderEvent::Done(_))));
    let usage = evs.iter().find_map(|e| if let ProviderEvent::Usage(u) = e { Some(u.clone()) } else { None }).unwrap();
    assert_eq!(
        usage,
        Usage {
            input_tokens: 365,
            output_tokens: 109,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            reasoning_tokens: 33
        }
    );
    assert!(matches!(evs[evs.len() - 2], ProviderEvent::Usage(_)));
    assert_eq!(evs.last(), Some(&ProviderEvent::Done(ProviderStop::ToolUse)));
}

#[tokio::test]
async fn live_deepseek_length_stop_maps_to_max_tokens() {
    let evs = ok_events(replay(fixture("length_stop.sse"), 9).await);
    assert_eq!(text_of(&evs), "1, 2, 3,");
    let usage = evs.iter().find_map(|e| if let ProviderEvent::Usage(u) = e { Some(u.clone()) } else { None }).unwrap();
    assert_eq!(
        usage,
        Usage { input_tokens: 15, output_tokens: 8, cache_read_tokens: 0, cache_write_tokens: 0, reasoning_tokens: 0 }
    );
    assert_eq!(evs.last(), Some(&ProviderEvent::Done(ProviderStop::MaxTokens)));
}

#[tokio::test]
async fn invalid_tool_arguments_survive_as_raw_text_and_round_trip() {
    let evs = ok_events(replay(fixture("invalid_arguments.sse"), 50).await);
    let ProviderEvent::ToolCall { input, .. } =
        evs.iter().find(|e| matches!(e, ProviderEvent::ToolCall { .. })).unwrap()
    else {
        unreachable!()
    };
    assert_eq!(input, &Value::String("{\"path\": \"/tmp/a".into()));
    // Sent back verbatim (not re-quoted) so the history matches what the model produced.
    assert_eq!(request::arguments_string(input), "{\"path\": \"/tmp/a");
    assert_eq!(request::arguments_string(&json!({"a": 1})), "{\"a\":1}");
}

#[tokio::test]
async fn truncated_stream_is_a_transport_error_after_partial_text() {
    let r = replay(fixture("truncated.sse"), 1000).await;
    assert!(matches!(r[0], Ok(ProviderEvent::TextDelta(_))));
    assert!(matches!(r.last(), Some(Err(ProviderError::Transport(_)))));
}

#[tokio::test]
async fn length_stop_and_trailing_openai_usage_chunk() {
    let evs = ok_events(replay(fixture("length_openai_usage.sse"), 13).await);
    assert!(evs.contains(&ProviderEvent::Usage(Usage {
        input_tokens: 5,
        output_tokens: 2,
        cache_read_tokens: 3,
        cache_write_tokens: 0,
        reasoning_tokens: 0
    })));
    assert_eq!(evs.last(), Some(&ProviderEvent::Done(ProviderStop::MaxTokens)));
}

#[tokio::test]
async fn special_finish_reasons_and_mid_stream_errors_are_errors() {
    let body = |s: &str| {
        format!("data: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"{s}\"}}]}}\n\ndata: [DONE]\n\n").into_bytes()
    };
    for reason in ["content_filter", "insufficient_system_resource", "aborted"] {
        let r = replay(body(reason), 100).await;
        assert!(r.last().unwrap().is_err(), "{reason}");
    }
    let r = replay(b"data: {\"error\":{\"message\":\"boom\"}}\n\n".to_vec(), 100).await;
    assert!(matches!(&r[0], Err(ProviderError::Other(m)) if m.contains("boom")));
}

#[test]
fn http_errors_map_to_normalised_errors() {
    use kith_core::provider::openai_compat::map_http_error as m;
    assert!(matches!(m(401, None, r#"{"error":{"message":"Authentication Fails"}}"#), ProviderError::Auth(_)));
    assert!(matches!(m(402, None, "Insufficient Balance"), ProviderError::Auth(msg) if msg.contains("balance")));
    assert!(matches!(m(429, Some(3), ""), ProviderError::RateLimited(Some(3))));
    assert!(matches!(m(503, None, "overloaded"), ProviderError::Transport(_)));
    assert!(matches!(m(529, None, "overloaded"), ProviderError::Transport(_)));
    assert!(matches!(m(408, None, "timeout"), ProviderError::Transport(_)));
    assert!(matches!(
        m(400, None, r#"{"error":{"message":"This model's maximum context length is 1000000 tokens"}}"#),
        ProviderError::ContextOverflow
    ));
    assert!(matches!(m(400, None, "Invalid format"), ProviderError::Other(_)));
}

#[test]
fn from_values_requires_a_key_and_never_prints_it() {
    assert!(matches!(deepseek::from_values(None, None), Err(ProviderError::Auth(m)) if m.contains("DEEPSEEK_API_KEY")));
    assert!(deepseek::from_values(Some("  ".into()), None).is_err());
    let p = deepseek::from_values(Some("sk-secret".into()), Some("http://localhost:1/".into())).unwrap();
    assert_eq!(p.id(), "deepseek");
    assert!(!format!("{:?}", p.config()).contains("sk-secret"));
    let ids: Vec<_> = p.models().into_iter().map(|m| m.id).collect();
    assert_eq!(ids, ["deepseek-flash", "deepseek-v4-pro"]);
}

// ---- request construction ---------------------------------------------------------------------

#[test]
fn encodes_image_parts_in_user_messages() {
    use kith_protocol::message::ImageAttachment;

    let image = ImageAttachment { media_type: "image/png".into(), data: "AAAA".into(), name: None };
    let body = request::build_body(
        &ds_cfg(),
        &ChatRequest {
            model: deepseek::MODEL_FLASH.into(),
            system: String::new(),
            messages: vec![Message::user_input("look", vec![image])],
            tools: Vec::new(),
            max_tokens: 100,
            temperature: None,
            thinking: ThinkingMode::Off,
            end_user: None,
            session_id: None,
        },
    );
    assert_eq!(
        body["messages"][0]["content"],
        json!([
            { "type": "text", "text": "look" },
            { "type": "image_url", "image_url": { "url": "data:image/png;base64,AAAA" } }
        ])
    );
}

fn tool_spec(name: &str) -> ToolSpec {
    ToolSpec {
        name: name.into(),
        description: "d".into(),
        input_schema: json!({"type": "object", "properties": {}}),
        read_only: true,
    }
}

fn history() -> Vec<Message> {
    vec![
        Message::user_text("weather in Hangzhou?"),
        Message::assistant(vec![
            ContentBlock::thinking("need the date", ThinkingOrigin::new(deepseek::PROVIDER_ID, deepseek::MODEL_FLASH)),
            ContentBlock::Text { text: "checking".into() },
            ContentBlock::ToolUse {
                id: ToolCallId::new("c1"),
                name: "plugin.weather.get".into(),
                input: json!({"city": "Hangzhou"}),
            },
        ]),
        Message {
            role: Role::User,
            content: vec![ContentBlock::tool_result(
                ToolCallId::new("c1"),
                "Cloudy",
                kith_protocol::message::ToolResultStatus::Ok,
            )],
        },
        // a turn that had no reasoning at all (e.g. produced by another provider)
        Message::assistant(vec![ContentBlock::Text { text: "Cloudy, 7-13C.".into() }]),
        Message::user_text("and tomorrow?"),
    ]
}

fn req(tools: Vec<ToolSpec>, thinking: ThinkingMode) -> ChatRequest {
    ChatRequest {
        model: "deepseek-flash".into(),
        system: "sys".into(),
        messages: history(),
        tools,
        max_tokens: 9_999_999,
        temperature: Some(0.3),
        thinking,
        end_user: Some("ws:1/user 7@x.com".into()),
        session_id: None,
    }
}

fn ds_cfg() -> CompatConfig {
    deepseek::config(Some("k".into()), None)
}

#[test]
fn deepseek_replays_reasoning_on_every_assistant_turn_when_tools_present() {
    let body =
        request::build_body(&ds_cfg(), &req(vec![tool_spec("plugin.weather.get")], ThinkingMode::ProviderDefault));
    let msgs = body["messages"].as_array().unwrap();
    let roles: Vec<_> = msgs.iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["system", "user", "assistant", "tool", "assistant", "user"]);
    assert_eq!(msgs[2]["reasoning_content"], "need the date");
    assert_eq!(msgs[2]["content"], "checking");
    assert_eq!(msgs[2]["tool_calls"][0]["function"]["name"], "plugin__weather__get");
    assert_eq!(msgs[2]["tool_calls"][0]["function"]["arguments"], "{\"city\":\"Hangzhou\"}");
    assert_eq!(msgs[3]["tool_call_id"], "c1");
    // even the turn without reasoning / tool calls must carry the field
    assert_eq!(msgs[4]["reasoning_content"], "");
    // user-visible hygiene
    assert_eq!(body["stream"], true);
    assert_eq!(body["stream_options"]["include_usage"], true);
    assert_eq!(body["max_tokens"], 393_216, "clamped to the model's max output");
    assert_eq!(body["user_id"], "ws_1_user_7_x_com", "sanitised to [A-Za-z0-9_-]");
    assert!(body.get("temperature").is_none(), "ignored in thinking mode, so not sent");
    assert!(body.get("thinking").is_none() && body.get("tool_choice").is_none());
    assert_eq!(body["tools"][0]["function"]["name"], "plugin__weather__get");
}

#[test]
fn deepseek_does_not_send_reasoning_without_tools_or_with_thinking_off() {
    let no_tools = request::build_body(&ds_cfg(), &req(vec![], ThinkingMode::ProviderDefault));
    assert!(no_tools["messages"].as_array().unwrap().iter().all(|m| m.get("reasoning_content").is_none()));
    assert!(no_tools.get("tools").is_none());

    let off = request::build_body(&ds_cfg(), &req(vec![tool_spec("read")], ThinkingMode::Off));
    assert_eq!(off["thinking"], json!({"type": "disabled"}));
    assert_eq!(off["temperature"], 0.3_f32);
    assert!(off["messages"].as_array().unwrap().iter().all(|m| m.get("reasoning_content").is_none()));
}

#[test]
fn deepseek_effort_maps_to_thinking_and_reasoning_effort() {
    let body =
        request::build_body(&ds_cfg(), &req(vec![tool_spec("read")], ThinkingMode::Effort(ReasoningEffort::Max)));
    assert_eq!(body["thinking"], json!({"type": "enabled"}));
    assert_eq!(body["reasoning_effort"], "max");
    assert_eq!(body["messages"][2]["reasoning_content"], "need the date");
}

#[test]
fn generic_openai_compat_preserves_effort_without_replaying_thoughts() {
    let cfg = CompatConfig {
        id: "openai".into(),
        base_url: "https://api.openai.com/v1".into(),
        api_key: None,
        models: vec![],
        quirks: Quirks::generic(),
    };
    let body = request::build_body(&cfg, &req(vec![tool_spec("read")], ThinkingMode::Effort(ReasoningEffort::Max)));
    assert!(body["messages"].as_array().unwrap().iter().all(|m| m.get("reasoning_content").is_none()));
    assert!(body.get("thinking").is_none());
    assert_eq!(body["reasoning_effort"], "max");
    assert_eq!(body["temperature"], 0.3_f32);
    assert_eq!(body["max_tokens"], 9_999_999);
    assert!(body.get("user").is_some() && body.get("user_id").is_none());
}

#[test]
fn tool_name_codec_round_trips() {
    for n in ["read", "plugin.memory.remember", "a-b_c"] {
        assert_eq!(request::decode_tool_name(&request::encode_tool_name(n)), n);
    }
    assert!(request::encode_tool_name("we ird!").chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
}

// ---- loopback HTTP ----------------------------------------------------------------------------

struct Reply {
    status: u16,
    headers: Vec<(&'static str, &'static str)>,
    body: Vec<u8>,
}

fn sse(body: impl Into<Vec<u8>>) -> Reply {
    Reply { status: 200, headers: vec![("Content-Type", "text/event-stream")], body: body.into() }
}

type Captured = Arc<Mutex<Vec<(String, Value)>>>;

/// Serves one scripted reply per connection and records (raw headers, JSON body) of each request.
async fn fake_server(replies: Vec<Reply>) -> (String, Captured) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let captured: Captured = Arc::default();
    let cap = captured.clone();
    let replies = Arc::new(Mutex::new(replies.into_iter().collect::<std::collections::VecDeque<_>>()));
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { return };
            let (cap, replies) = (cap.clone(), replies.clone());
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let header_end = loop {
                    let n = sock.read(&mut tmp).await.unwrap();
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break p + 4;
                    }
                };
                let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
                let len: usize = head
                    .lines()
                    .find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap()))
                    .unwrap_or(0);
                while buf.len() < header_end + len {
                    let n = sock.read(&mut tmp).await.unwrap();
                    buf.extend_from_slice(&tmp[..n]);
                }
                let body: Value = serde_json::from_slice(&buf[header_end..header_end + len]).unwrap_or(Value::Null);
                cap.lock().unwrap().push((head, body));
                let reply = replies.lock().unwrap().pop_front().expect("fake server: no scripted reply left");
                let mut out = format!("HTTP/1.1 {} X\r\nConnection: close\r\n", reply.status);
                for (k, v) in reply.headers {
                    out.push_str(&format!("{k}: {v}\r\n"));
                }
                out.push_str("\r\n");
                sock.write_all(out.as_bytes()).await.unwrap();
                // Write in small pieces so the client really sees a chunked stream.
                for piece in reply.body.chunks(37) {
                    sock.write_all(piece).await.unwrap();
                    sock.flush().await.unwrap();
                }
                let _ = sock.shutdown().await;
            });
        }
    });
    (base, captured)
}

async fn collect(p: &OpenAiCompatProvider, r: ChatRequest) -> Result<Vec<ProviderEvent>, ProviderError> {
    let mut s = p.stream(r).await?;
    let mut out = Vec::new();
    while let Some(e) = s.next().await {
        out.push(e?);
    }
    Ok(out)
}

#[tokio::test]
async fn http_round_trip_sends_auth_and_body_and_parses_stream() {
    let (base, cap) = fake_server(vec![sse(fixture("thinking_text.sse"))]).await;
    let p = OpenAiCompatProvider::new(deepseek::config(Some("sk-test".into()), Some(base)));
    let evs = collect(&p, req(vec![], ThinkingMode::ProviderDefault)).await.unwrap();
    assert_eq!(text_of(&evs), "9.8 更大，因为 9.8 = 9.80 > 9.11。");
    assert_eq!(evs.last(), Some(&ProviderEvent::Done(ProviderStop::EndTurn)));
    let (head, body) = cap.lock().unwrap()[0].clone();
    assert!(head.starts_with("POST /chat/completions "), "{head}");
    assert!(head.to_lowercase().contains("authorization: bearer sk-test"));
    assert_eq!(body["model"], "deepseek-flash");
}

#[tokio::test]
async fn aggregator_discovers_routes_caches_and_sends_bearer_auth() {
    use kith_core::provider::aggregator::AggregatorProvider;
    let list = br#"{"data":[{"id":"claude-test","context_length":200000,"supported_endpoints":["/messages"]},{"id":"vendor/chat","supported_endpoints":["/chat/completions"]}]}"#;
    let messages = include_bytes!("fixtures/anthropic/thinking_tool_calls.sse");
    let (base, cap) = fake_server(vec![
        Reply { status: 200, headers: vec![("Content-Type", "application/json")], body: list.to_vec() },
        sse(fixture("thinking_tool_calls.sse")),
        sse(messages.to_vec()),
        Reply { status: 503, headers: vec![], body: Vec::new() },
    ])
    .await;
    let tmp = tempfile::tempdir().unwrap();
    let cache = tmp.path().join("commandcode.json");
    let p = Arc::new(
        AggregatorProvider::new(
            "commandcode".into(),
            format!("{base}/provider/v1"),
            "test-key".into(),
            Default::default(),
            Some(cache.clone()),
        )
        .with_headers(vec![("x-test-provider".into(), "custom".into())]),
    );
    let tape = tmp.path().join("recording.json");
    let recorder = kith_core::provider::CassetteProvider::record(p.clone(), &tape, vec!["test-key".into()]);
    let mut recorded = Vec::new();
    for model in ["vendor/chat", "claude-test"] {
        let mut request = req(vec![], ThinkingMode::Off);
        request.model = model.into();
        let events: Vec<_> = recorder.stream(request).await.unwrap().collect().await;
        assert!(events.iter().any(|event| matches!(event, Ok(ProviderEvent::ToolCall { .. }))));
        recorded.push(events.into_iter().map(Result::unwrap).collect::<Vec<_>>());
    }
    let replay = kith_core::provider::CassetteProvider::replay(&tape).unwrap();
    assert!(!std::fs::read_to_string(&tape).unwrap().contains("test-key"));
    for (index, model) in ["vendor/chat", "claude-test"].into_iter().enumerate() {
        let mut request = req(vec![], ThinkingMode::Off);
        request.model = model.into();
        let events = replay
            .stream(request)
            .await
            .unwrap()
            .collect::<Vec<_>>()
            .await
            .into_iter()
            .map(Result::unwrap)
            .collect::<Vec<_>>();
        assert_eq!(events, recorded[index]);
    }
    assert!(cache.exists());
    assert_eq!(p.refresh_models(true).await.len(), 2);
    let requests = cap.lock().unwrap();
    assert!(requests[0].0.starts_with("GET /provider/v1/models "));
    assert!(!requests[0].0.to_lowercase().contains("authorization:"));
    assert!(requests[1].0.starts_with("POST /provider/v1/chat/completions "));
    assert!(requests[2].0.starts_with("POST /provider/v1/messages "));
    for (headers, _) in &requests[1..3] {
        assert!(headers.to_lowercase().contains("authorization: bearer test-key"));
        assert!(headers.to_lowercase().contains("x-test-provider: custom"));
        assert!(!headers.to_lowercase().contains("x-api-key:"));
    }
}

fn header_value(raw_head: &str, name: &str) -> Option<String> {
    let prefix = format!("{}:", name.to_ascii_lowercase());
    raw_head.lines().find_map(|line| {
        let lower = line.to_ascii_lowercase();
        lower.starts_with(&prefix).then(|| line[prefix.len()..].trim().to_owned())
    })
}

#[tokio::test]
async fn aggregator_sends_session_id_header_on_chat_and_messages() {
    use kith_core::provider::aggregator::{AggregatorProvider, COMMANDCODE};
    let list = br#"{"data":[{"id":"claude-test","context_length":200000,"supported_endpoints":["/messages"]},{"id":"vendor/chat","supported_endpoints":["/chat/completions"]}]}"#;
    let messages = include_bytes!("fixtures/anthropic/thinking_tool_calls.sse");
    let (base, cap) = fake_server(vec![
        Reply { status: 200, headers: vec![("Content-Type", "application/json")], body: list.to_vec() },
        sse(fixture("thinking_tool_calls.sse")),
        sse(messages.to_vec()),
        sse(fixture("thinking_tool_calls.sse")),
        sse(messages.to_vec()),
    ])
    .await;
    let tmp = tempfile::tempdir().unwrap();
    let cache = tmp.path().join("commandcode.json");
    let p = AggregatorProvider::new(
        "commandcode".into(),
        format!("{base}/provider/v1"),
        "test-key".into(),
        Default::default(),
        Some(cache),
    )
    .with_session_id_header(COMMANDCODE.session_id_header.map(str::to_owned));

    for model in ["vendor/chat", "claude-test"] {
        let mut request = req(vec![], ThinkingMode::Off);
        request.model = model.into();
        request.session_id = Some("s-thread-1".into());
        let events: Vec<_> = p.stream(request).await.unwrap().collect().await;
        assert!(events.iter().all(Result::is_ok));
    }
    for model in ["vendor/chat", "claude-test"] {
        let mut request = req(vec![], ThinkingMode::Off);
        request.model = model.into();
        request.session_id = None;
        let events: Vec<_> = p.stream(request).await.unwrap().collect().await;
        assert!(events.iter().all(Result::is_ok));
    }

    let requests = cap.lock().unwrap();
    assert!(requests[0].0.starts_with("GET /provider/v1/models "));
    assert!(header_value(&requests[0].0, "commandcode-session-id").is_none());
    assert!(requests[1].0.starts_with("POST /provider/v1/chat/completions "));
    assert_eq!(header_value(&requests[1].0, "commandcode-session-id").as_deref(), Some("s-thread-1"));
    assert!(requests[2].0.starts_with("POST /provider/v1/messages "));
    assert_eq!(header_value(&requests[2].0, "commandcode-session-id").as_deref(), Some("s-thread-1"));

    let fallback_chat = header_value(&requests[3].0, "commandcode-session-id").unwrap();
    let fallback_messages = header_value(&requests[4].0, "commandcode-session-id").unwrap();
    assert!(!fallback_chat.is_empty());
    assert!(!fallback_messages.is_empty());
    assert_ne!(fallback_chat, fallback_messages);
}

#[tokio::test]
async fn agent_reuses_session_id_across_steps_for_commandcode() {
    use kith_core::provider::aggregator::{AggregatorProvider, COMMANDCODE};
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "hello from a.txt").unwrap();
    let list = br#"{"data":[{"id":"vendor/chat","supported_endpoints":["/chat/completions"]}]}"#;
    let step1 = [
        sse_chunk(
            json!({"tool_calls": [{"index": 0, "id": "call_1", "type": "function", "function": {"name": "read", "arguments": "{\"path\":\"a.txt\"}"}}]}),
            None,
            Value::Null,
        ),
        sse_chunk(json!({}), Some("tool_calls"), Value::Null),
        "data: [DONE]\n\n".into(),
    ]
    .concat();
    let step2 = [
        sse_chunk(json!({"content": "Done."}), None, Value::Null),
        sse_chunk(json!({}), Some("stop"), Value::Null),
        "data: [DONE]\n\n".into(),
    ]
    .concat();
    let step3 = [
        sse_chunk(json!({"content": "Second session."}), None, Value::Null),
        sse_chunk(json!({}), Some("stop"), Value::Null),
        "data: [DONE]\n\n".into(),
    ]
    .concat();
    let (base, cap) = fake_server(vec![
        Reply { status: 200, headers: vec![("Content-Type", "application/json")], body: list.to_vec() },
        sse(step1),
        sse(step2),
        sse(step3),
    ])
    .await;

    let cache = dir.path().join("commandcode.json");
    let provider = Arc::new(
        AggregatorProvider::new(
            "commandcode".into(),
            format!("{base}/provider/v1"),
            "test-key".into(),
            Default::default(),
            Some(cache),
        )
        .with_session_id_header(COMMANDCODE.session_id_header.map(str::to_owned)),
    );
    let sink = Arc::new(VecSink::default());
    let mut agent = Agent::new(provider, ToolRegistry::with_builtin(), Arc::new(DenyAll), sink);
    agent.config.model = "vendor/chat".into();

    let mut session1 = SessionState::new("s-kith-42", dir.path(), PermissionEngine::default());
    let reason1 = agent.run_turn(&mut session1, "read a.txt".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(reason1, StopReason::EndTurn);

    let mut session2 = SessionState::new("s-kith-99", dir.path(), PermissionEngine::default());
    let reason2 = agent.run_turn(&mut session2, "say hi".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(reason2, StopReason::EndTurn);

    let requests = cap.lock().unwrap();
    assert!(requests[0].0.starts_with("GET /provider/v1/models "));
    assert_eq!(header_value(&requests[1].0, "commandcode-session-id").as_deref(), Some("s-kith-42"));
    assert_eq!(header_value(&requests[2].0, "commandcode-session-id").as_deref(), Some("s-kith-42"));
    assert_eq!(header_value(&requests[3].0, "commandcode-session-id").as_deref(), Some("s-kith-99"));
}

#[tokio::test]
async fn http_error_statuses_surface_as_provider_errors() {
    let err = |status, headers| Reply { status, headers, body: br#"{"error":{"message":"nope"}}"#.to_vec() };
    let (base, _) = fake_server(vec![err(401, vec![]), err(402, vec![]), err(429, vec![("Retry-After", "7")])]).await;
    let p = OpenAiCompatProvider::new(deepseek::config(Some("k".into()), Some(base)));
    let r = || req(vec![], ThinkingMode::ProviderDefault);
    assert!(matches!(p.stream(r()).await, Err(ProviderError::Auth(_))));
    assert!(matches!(p.stream(r()).await, Err(ProviderError::Auth(m)) if m.contains("balance")));
    assert!(matches!(p.stream(r()).await, Err(ProviderError::RateLimited(Some(7)))));
}

fn sse_chunk(delta: Value, finish: Option<&str>, usage: Value) -> String {
    format!("data: {}\n\n", json!({"choices": [{"index": 0, "delta": delta, "finish_reason": finish}], "usage": usage}))
}

#[tokio::test]
async fn agent_loop_sends_reasoning_back_on_the_follow_up_request() {
    let dir = std::env::temp_dir().join("kith-ds-agent-test");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.txt"), "hello from a.txt").unwrap();

    let step1 = [
        sse_chunk(json!({"role": "assistant", "content": null, "reasoning_content": "I should read a.txt."}), None, Value::Null),
        sse_chunk(json!({"tool_calls": [{"index": 0, "id": "call_1", "type": "function", "function": {"name": "read", "arguments": "{\"path\":"}}]}), None, Value::Null),
        sse_chunk(json!({"tool_calls": [{"index": 0, "function": {"arguments": " \"a.txt\"}"}}]}), None, Value::Null),
        sse_chunk(json!({}), Some("tool_calls"), json!({"prompt_tokens": 50, "completion_tokens": 9, "prompt_cache_hit_tokens": 0, "prompt_cache_miss_tokens": 50})),
        "data: [DONE]\n\n".into(),
    ]
    .concat();
    let step2 = [
        sse_chunk(json!({"reasoning_content": "Got it."}), None, Value::Null),
        sse_chunk(json!({"content": "The file says hello."}), None, Value::Null),
        sse_chunk(
            json!({}),
            Some("stop"),
            json!({"prompt_tokens": 80, "completion_tokens": 7, "prompt_cache_hit_tokens": 48, "prompt_cache_miss_tokens": 32}),
        ),
        "data: [DONE]\n\n".into(),
    ]
    .concat();
    let (base, cap) = fake_server(vec![sse(step1), sse(step2)]).await;

    let provider = Arc::new(OpenAiCompatProvider::new(deepseek::config(Some("k".into()), Some(base))));
    let sink = Arc::new(VecSink::default());
    let mut agent = Agent::new(provider, ToolRegistry::with_builtin(), Arc::new(DenyAll), sink);
    agent.config.model = deepseek::MODEL_FLASH.into();
    let mut session = SessionState::new("s1", &dir, PermissionEngine::default());
    let reason = agent.run_turn(&mut session, "what is in a.txt?".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(reason, StopReason::EndTurn);

    // The reasoning was kept in history (Thinking block first) with its (provider, model) origin...
    assert_eq!(
        &session.messages[1].content[0],
        &ContentBlock::thinking(
            "I should read a.txt.",
            ThinkingOrigin::new(deepseek::PROVIDER_ID, deepseek::MODEL_FLASH),
        )
    );
    // ...and the second request carries it back on that assistant message, followed by the tool result.
    let reqs = cap.lock().unwrap();
    assert_eq!(reqs.len(), 2);
    let msgs = reqs[1].1["messages"].as_array().unwrap();
    let assistant = msgs.iter().find(|m| m["role"] == "assistant").unwrap();
    assert_eq!(assistant["reasoning_content"], "I should read a.txt.");
    assert_eq!(assistant["tool_calls"][0]["id"], "call_1");
    assert_eq!(assistant["tool_calls"][0]["function"]["arguments"], "{\"path\":\"a.txt\"}"); // re-serialised compactly
    let tool_msg = msgs.iter().find(|m| m["role"] == "tool").unwrap();
    assert_eq!(tool_msg["tool_call_id"], "call_1");
    assert!(tool_msg["content"].as_str().unwrap().contains("hello from a.txt"));
    assert_eq!(session.messages.last().unwrap().text(), "The file says hello.");
}

#[test]
fn deepseek_replays_thinking_only_for_exact_same_provider_and_model() {
    let msgs = vec![
        Message::user_text("hi"),
        // Same provider + same model -> replayed
        Message::assistant(vec![
            ContentBlock::thinking(
                "same-model reasoning",
                ThinkingOrigin::new(deepseek::PROVIDER_ID, deepseek::MODEL_FLASH),
            ),
            ContentBlock::Text { text: "a1".into() },
        ]),
        Message::user_text("next"),
        // Same provider, different model -> dropped
        Message::assistant(vec![
            ContentBlock::thinking("pro reasoning", ThinkingOrigin::new(deepseek::PROVIDER_ID, deepseek::MODEL_PRO)),
            ContentBlock::Text { text: "a2".into() },
        ]),
        Message::user_text("next2"),
        // Different provider -> dropped
        Message::assistant(vec![
            ContentBlock::Thinking {
                text: "anthropic reasoning".into(),
                origin: Some(ThinkingOrigin::new("anthropic", "claude-sonnet-4")),
                signature: Some("sig_abc".into()),
                encrypted: None,
            },
            ContentBlock::Text { text: "a3".into() },
        ]),
        Message::user_text("next3"),
        // Missing origin (legacy) -> dropped
        Message::assistant(vec![
            ContentBlock::Thinking { text: "unknown origin".into(), origin: None, signature: None, encrypted: None },
            ContentBlock::Text { text: "a4".into() },
        ]),
        Message::user_text("go"),
    ];
    let mut r = req(vec![tool_spec("read")], ThinkingMode::ProviderDefault);
    r.messages = msgs;
    let body = request::build_body(&ds_cfg(), &r);
    let assistants: Vec<&Value> =
        body["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "assistant").collect();
    assert_eq!(assistants.len(), 4);
    assert_eq!(assistants[0]["reasoning_content"], "same-model reasoning");
    assert_eq!(assistants[1]["reasoning_content"], "");
    assert_eq!(assistants[2]["reasoning_content"], "");
    assert_eq!(assistants[3]["reasoning_content"], "");
}
