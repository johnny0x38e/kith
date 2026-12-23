#![allow(clippy::unwrap_used, clippy::expect_used)]

use futures::StreamExt;
use kith_core::provider::anthropic::{self, map_http_error, normalise_stream, request};
use kith_core::provider::{
    ChatRequest, ProviderError, ProviderEvent, ProviderRegistry, ProviderStop, ProvidersConfig, ReasoningEffort,
    ThinkingMode,
};
use kith_protocol::event::Usage;
use kith_protocol::ids::ToolCallId;
use kith_protocol::message::{ContentBlock, Message, Role, ThinkingOrigin};
use kith_tools::ToolSpec;
use serde_json::json;

const THINKING_TEXT_SSE: &str = include_str!("fixtures/anthropic/thinking_text.sse");
const THINKING_TOOL_CALLS_SSE: &str = include_str!("fixtures/anthropic/thinking_tool_calls.sse");
const MAX_TOKENS_SSE: &str = include_str!("fixtures/anthropic/max_tokens.sse");
const PROMPT_CACHE_HIT_SSE: &str = include_str!("fixtures/anthropic/prompt_cache_hit.sse");

async fn replay_fixture(raw: &str, chunk_size: usize) -> Vec<Result<ProviderEvent, ProviderError>> {
    let chunks: Vec<Result<Vec<u8>, String>> = raw.as_bytes().chunks(chunk_size).map(|c| Ok(c.to_vec())).collect();
    let stream = normalise_stream(Box::pin(futures::stream::iter(chunks)));
    stream.collect().await
}

#[tokio::test]
async fn streams_thinking_signature_text_and_cache_usage_across_arbitrary_splits() {
    for chunk_size in [1, 7, 64, THINKING_TEXT_SSE.len()] {
        let events: Vec<ProviderEvent> =
            replay_fixture(THINKING_TEXT_SSE, chunk_size).await.into_iter().map(Result::unwrap).collect();

        let thinking: String = events
            .iter()
            .filter_map(|e| match e {
                ProviderEvent::ThinkingDelta(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        let text: String = events
            .iter()
            .filter_map(|e| match e {
                ProviderEvent::TextDelta(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(thinking, "Let me check the answer.");
        assert_eq!(text, "Hello world!");
        assert!(events.contains(&ProviderEvent::ThinkingSignature("sig_abc123".into())));
        // input_tokens (120) + cache_creation (30) + cache_read (50) = 200; read = 50, write = 30.
        assert!(events.contains(&ProviderEvent::Usage(Usage {
            input_tokens: 200,
            output_tokens: 42,
            cache_read_tokens: 50,
            cache_write_tokens: 30,
            reasoning_tokens: 0,
        })));
        assert_eq!(events.last(), Some(&ProviderEvent::Done(ProviderStop::EndTurn)));
    }
}

#[tokio::test]
async fn buffers_fragmented_tool_calls_and_redacted_thinking() {
    let events: Vec<ProviderEvent> =
        replay_fixture(THINKING_TOOL_CALLS_SSE, 5).await.into_iter().map(Result::unwrap).collect();

    assert!(events.contains(&ProviderEvent::ThinkingEncrypted("enc_blob_xyz".into())));
    assert!(events.contains(&ProviderEvent::ToolCall {
        id: "toolu_01".into(),
        name: "read".into(),
        input: json!({ "path": "README.md" }),
    }));
    assert!(events.contains(&ProviderEvent::ToolCall {
        id: "toolu_02".into(),
        name: "glob".into(),
        input: json!({ "pattern": "*.rs" }),
    }));
    assert_eq!(events.last(), Some(&ProviderEvent::Done(ProviderStop::ToolUse)));
}

#[tokio::test]
async fn maps_max_tokens_truncated_stream_and_mid_stream_errors() {
    let events: Vec<ProviderEvent> = replay_fixture(MAX_TOKENS_SSE, 32).await.into_iter().map(Result::unwrap).collect();
    assert_eq!(events.last(), Some(&ProviderEvent::Done(ProviderStop::MaxTokens)));

    // Truncated stream (missing message_stop) surfaces as retryable Transport error.
    let truncated =
        "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":1}}}\n\n";
    let res = replay_fixture(truncated, 16).await;
    assert!(matches!(res.last(), Some(Err(ProviderError::Transport(_)))));

    // Mid-stream overloaded_error maps to HTTP 529 Transport error (retryable).
    let overloaded = "event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n";
    let res = replay_fixture(overloaded, 16).await;
    assert!(matches!(res.last(), Some(Err(ProviderError::Transport(msg))) if msg.contains("529")));
}

#[test]
fn encodes_attached_images_as_base64_sources() {
    use kith_protocol::message::ImageAttachment;

    let req = ChatRequest {
        model: "claude-sonnet-4-5".into(),
        system: String::new(),
        messages: vec![Message::user_input(
            "look",
            vec![ImageAttachment { media_type: "image/png".into(), data: "AAAA".into(), name: None }],
        )],
        tools: Vec::new(),
        max_tokens: 100,
        temperature: None,
        thinking: ThinkingMode::ProviderDefault,
        end_user: None,
        session_id: None,
    };
    let body = request::build_body(&req, "anthropic");
    let blocks = body["messages"][0]["content"].as_array().unwrap();
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[0]["type"], "text");
    assert_eq!(blocks[0]["text"], "look");
    assert_eq!(
        blocks[1],
        json!({ "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "AAAA" } })
    );
}

#[test]
fn replays_thinking_signatures_and_redacted_blocks_only_for_exact_origin() {
    let same_origin = Some(ThinkingOrigin::new("anthropic", "claude-sonnet-4-5"));
    let other_model = Some(ThinkingOrigin::new("anthropic", "claude-opus-4-5"));
    let other_provider = Some(ThinkingOrigin::new("deepseek", "claude-sonnet-4-5"));

    let req = ChatRequest {
        model: "claude-sonnet-4-5".into(),
        system: "Be concise.".into(),
        messages: vec![
            Message::user_text("first"),
            Message::user_text("merged user"),
            Message::assistant(vec![
                ContentBlock::Thinking {
                    text: "valid thought".into(),
                    origin: same_origin.clone(),
                    signature: Some("sig_valid".into()),
                    encrypted: None,
                },
                ContentBlock::Thinking {
                    text: String::new(),
                    origin: same_origin.clone(),
                    signature: None,
                    encrypted: Some("enc_valid".into()),
                },
                // Missing signature -> must be dropped.
                ContentBlock::Thinking {
                    text: "unsigned thought".into(),
                    origin: same_origin,
                    signature: None,
                    encrypted: None,
                },
                // Different model -> must be dropped.
                ContentBlock::Thinking {
                    text: "other model thought".into(),
                    origin: other_model,
                    signature: Some("sig_other_model".into()),
                    encrypted: None,
                },
                // Different provider -> must be dropped.
                ContentBlock::Thinking {
                    text: "other provider thought".into(),
                    origin: other_provider,
                    signature: Some("sig_other_provider".into()),
                    encrypted: None,
                },
                ContentBlock::ToolUse {
                    id: ToolCallId::new("toolu_1"),
                    name: "read".into(),
                    input: json!({ "path": "a.txt" }),
                },
            ]),
            Message {
                role: Role::User,
                content: vec![ContentBlock::tool_result(
                    ToolCallId::new("toolu_1"),
                    "contents",
                    kith_protocol::message::ToolResultStatus::Ok,
                )],
            },
        ],
        tools: vec![ToolSpec {
            name: "read".into(),
            description: "Read a file".into(),
            input_schema: json!({ "type": "object" }),
            read_only: true,
        }],
        max_tokens: 4096,
        temperature: Some(0.5),
        thinking: ThinkingMode::Effort(ReasoningEffort::High),
        end_user: Some("u1".into()),
        session_id: None,
    };

    let mut adaptive = req.clone();
    adaptive.thinking = ThinkingMode::Effort(ReasoningEffort::Xhigh);
    let mapped = request::build_body(&adaptive, "anthropic");
    assert_eq!(mapped["output_config"]["effort"], "xhigh");
    assert_eq!(mapped["thinking"]["type"], "adaptive");
    let body = request::build_body(&req, "anthropic");
    assert_eq!(body["model"], "claude-sonnet-4-5");
    assert_eq!(
        body["system"],
        json!([{ "type": "text", "text": "Be concise.", "cache_control": { "type": "ephemeral" } }])
    );
    assert_eq!(body["thinking"], json!({ "type": "adaptive" }));
    assert_eq!(body["output_config"], json!({ "effort": "high" }));
    // Temperature is omitted when extended thinking is enabled.
    assert!(body.get("temperature").is_none());
    assert_eq!(body["metadata"]["user_id"], "u1");
    assert_eq!(body["tools"][0]["name"], "read");
    assert_eq!(body["tools"][0]["cache_control"], json!({ "type": "ephemeral" }));

    let msgs = body["messages"].as_array().unwrap();
    // Adjacent user messages were merged into one.
    assert_eq!(msgs.len(), 3);
    assert_eq!(msgs[0]["role"], "user");
    assert_eq!(msgs[0]["content"].as_array().unwrap().len(), 2);

    let assistant_blocks = msgs[1]["content"].as_array().unwrap();
    // Only the signed thinking, redacted_thinking, and tool_use survive.
    assert_eq!(assistant_blocks.len(), 3);
    assert_eq!(
        assistant_blocks[0],
        json!({ "type": "thinking", "thinking": "valid thought", "signature": "sig_valid" })
    );
    assert_eq!(assistant_blocks[1], json!({ "type": "redacted_thinking", "data": "enc_valid" }));
    assert_eq!(assistant_blocks[2]["type"], "tool_use");
}

#[test]
fn http_errors_key_redaction_and_registry_discovery() {
    assert!(matches!(map_http_error(401, "bad key", None), ProviderError::Auth(_)));
    assert!(matches!(map_http_error(429, "slow down", Some(12)), ProviderError::RateLimited(Some(12))));
    assert!(matches!(map_http_error(529, "overloaded", None), ProviderError::Transport(_)));
    assert!(matches!(
        map_http_error(400, r#"{"error":{"message":"prompt is too long: 210000 tokens > 200000 maximum"}}"#, None),
        ProviderError::ContextOverflow
    ));

    assert!(anthropic::from_values(None, None).is_err());
    let cfg = anthropic::config("sk-ant-secret".into(), None);
    let dbg = format!("{cfg:?}");
    assert!(!dbg.contains("sk-ant-secret"));
    assert!(dbg.contains("<redacted>"));

    let lookup = |k: &str| (k == "ANTHROPIC_API_KEY").then(|| "sk-ant-test".into());
    let pcfg = ProvidersConfig::from_env_with(lookup);
    let reg = ProviderRegistry::from_config_with_env(&pcfg, lookup).unwrap();
    assert_eq!(reg.default_provider_id(), "anthropic");
    assert_eq!(reg.default_model(), anthropic::MODEL_SONNET);
}

fn count_cache_breakpoints(value: &serde_json::Value) -> usize {
    match value {
        serde_json::Value::Object(map) => {
            usize::from(map.contains_key("cache_control")) + map.values().map(count_cache_breakpoints).sum::<usize>()
        }
        serde_json::Value::Array(items) => items.iter().map(count_cache_breakpoints).sum(),
        _ => 0,
    }
}

#[tokio::test]
async fn replays_prompt_cache_hit_fixture_with_read_and_write_usage() {
    let events: Vec<ProviderEvent> =
        replay_fixture(PROMPT_CACHE_HIT_SSE, 17).await.into_iter().map(Result::unwrap).collect();
    let text: String = events
        .iter()
        .filter_map(|e| match e {
            ProviderEvent::TextDelta(t) => Some(t.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "Cached prefix reused.");
    // uncached (80) + cache_write (350) + cache_read (4200) = 4630.
    assert!(events.contains(&ProviderEvent::Usage(Usage {
        input_tokens: 4630,
        output_tokens: 18,
        cache_read_tokens: 4200,
        cache_write_tokens: 350,
        reasoning_tokens: 0,
    })));
    assert_eq!(events.last(), Some(&ProviderEvent::Done(ProviderStop::EndTurn)));
}

#[test]
fn places_up_to_four_cache_breakpoints_across_tools_system_memory_and_history() {
    let origin = Some(ThinkingOrigin::new("anthropic", "claude-sonnet-4-5"));
    let req = ChatRequest {
        model: "claude-sonnet-4-5".into(),
        system: "Core prompt.\n\n# Project Instructions\nUse Rust.\n\n# Memory\n(Precedence on conflict: project > global)\n- (project) Keep diffs minimal".into(),
        messages: vec![
            Message::user_text("Inspect src/lib.rs"),
            Message::assistant(vec![
                ContentBlock::Text { text: "Checking now.".into() },
                ContentBlock::Thinking {
                    text: "trailing thought".into(),
                    origin,
                    signature: Some("sig_tail".into()),
                    encrypted: None,
                },
            ]),
        ],
        tools: vec![
            ToolSpec {
                name: "read".into(),
                description: "Read file".into(),
                input_schema: json!({ "type": "object" }),
                read_only: true,
            },
            ToolSpec {
                name: "edit".into(),
                description: "Edit file".into(),
                input_schema: json!({ "type": "object" }),
                read_only: false,
            },
        ],
        max_tokens: 4096,
        temperature: None,
        thinking: ThinkingMode::ProviderDefault,
        end_user: None,
        session_id: None,
    };

    let body = request::build_body(&req, "anthropic");
    let ephemeral = json!({ "type": "ephemeral" });

    // Breakpoint 1: last tool only.
    assert!(body["tools"][0].get("cache_control").is_none());
    assert_eq!(body["tools"][1]["cache_control"], ephemeral);

    // Breakpoints 2 & 3: base system + project instructions, and separate memory block.
    let system_blocks = body["system"].as_array().unwrap();
    assert_eq!(system_blocks.len(), 2);
    assert_eq!(system_blocks[0]["text"], "Core prompt.\n\n# Project Instructions\nUse Rust.");
    assert_eq!(system_blocks[0]["cache_control"], ephemeral);
    assert!(system_blocks[1]["text"].as_str().unwrap().starts_with("# Memory\n"));
    assert_eq!(system_blocks[1]["cache_control"], ephemeral);

    // Breakpoint 4: history prefix skips trailing thinking block and marks the text block before it.
    let last_msg_blocks = body["messages"][1]["content"].as_array().unwrap();
    assert_eq!(last_msg_blocks[0]["cache_control"], ephemeral);
    assert!(last_msg_blocks[1].get("cache_control").is_none());

    // Anthropic enforces a maximum of 4 cache_control breakpoints per request.
    assert_eq!(count_cache_breakpoints(&body), 4);
}
