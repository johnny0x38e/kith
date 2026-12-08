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
        // input_tokens (120) + cache_creation (30) + cache_read (50) = 200; cache_read = 50.
        assert!(events.contains(&ProviderEvent::Usage(Usage {
            input_tokens: 200,
            output_tokens: 42,
            cache_read_tokens: 50,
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
                content: vec![ContentBlock::ToolResult {
                    tool_use_id: ToolCallId::new("toolu_1"),
                    content: "contents".into(),
                    is_error: false,
                }],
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
        thinking: ThinkingMode::Effort(ReasoningEffort::Low),
        end_user: Some("u1".into()),
    };

    let body = request::build_body(&req, "anthropic");
    assert_eq!(body["model"], "claude-sonnet-4-5");
    assert_eq!(body["system"], "Be concise.");
    assert_eq!(body["thinking"], json!({ "type": "enabled", "budget_tokens": 2048 }));
    // Temperature is omitted when extended thinking is enabled.
    assert!(body.get("temperature").is_none());
    assert_eq!(body["metadata"]["user_id"], "u1");
    assert_eq!(body["tools"][0]["name"], "read");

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
