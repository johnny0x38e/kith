#![allow(clippy::unwrap_used, clippy::expect_used)]

//! K-158: after a plugin toggle, history can contain calls to tools that are no longer in the
//! request's `tools` list. The request builders must replay those calls and their paired results
//! unchanged. These are offline body checks; they do not prove a real provider accepts the request
//! (that needs API keys and was not run).

use kith_core::provider::anthropic::request as anthropic;
use kith_core::provider::deepseek;
use kith_core::provider::openai_compat::{CompatConfig, Quirks, request as compat};
use kith_core::provider::{ChatRequest, ThinkingMode};
use kith_protocol::ids::ToolCallId;
use kith_protocol::message::{ContentBlock, Message, Role, ThinkingOrigin};
use kith_tools::ToolSpec;
use serde_json::json;

fn tool_spec(name: &str) -> ToolSpec {
    ToolSpec {
        name: name.into(),
        description: "d".into(),
        input_schema: json!({"type": "object", "properties": {}}),
        read_only: true,
    }
}

/// History with a call to `zeta.echo`, which the current request no longer offers.
fn request() -> ChatRequest {
    ChatRequest {
        model: deepseek::MODEL_FLASH.into(),
        system: "sys".into(),
        messages: vec![
            Message::user_text("echo hi"),
            Message::assistant(vec![
                ContentBlock::thinking(
                    "use the plugin",
                    ThinkingOrigin::new(deepseek::PROVIDER_ID, deepseek::MODEL_FLASH),
                ),
                ContentBlock::ToolUse {
                    id: ToolCallId::new("c1"),
                    name: "zeta.echo".into(),
                    input: json!({"text": "hi"}),
                },
            ]),
            Message {
                role: Role::User,
                content: vec![ContentBlock::tool_result(
                    ToolCallId::new("c1"),
                    "hi",
                    kith_protocol::message::ToolResultStatus::Ok,
                )],
            },
            Message::assistant(vec![ContentBlock::Text { text: "done".into() }]),
            Message::user_text("now in office mode"),
        ],
        tools: vec![tool_spec("read")],
        max_tokens: 4096,
        temperature: None,
        thinking: ThinkingMode::ProviderDefault,
        end_user: None,
        session_id: None,
    }
}

#[test]
fn anthropic_replays_calls_to_tools_missing_from_the_request() {
    let body = anthropic::build_body(&request(), "anthropic");
    let tools: Vec<&str> = body["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(tools, ["read"]);
    let msgs = body["messages"].as_array().unwrap();
    let tool_use = msgs[1]["content"].as_array().unwrap().iter().find(|b| b["type"] == "tool_use").unwrap();
    assert_eq!(tool_use["name"], "zeta.echo");
    assert_eq!(tool_use["id"], "c1");
    let result = &msgs[2]["content"][0];
    assert_eq!(result["type"], "tool_result");
    assert_eq!(result["tool_use_id"], "c1");
}

fn generic_cfg() -> CompatConfig {
    CompatConfig {
        id: "openai".into(),
        base_url: "http://localhost".into(),
        api_key: None,
        models: Vec::new(),
        quirks: Quirks::generic(),
    }
}

#[test]
fn openai_compat_replays_calls_to_tools_missing_from_the_request() {
    let body = compat::build_body(&generic_cfg(), &request());
    assert_eq!(body["tools"].as_array().unwrap().len(), 1);
    assert_eq!(body["tools"][0]["function"]["name"], "read");
    let msgs = body["messages"].as_array().unwrap();
    let roles: Vec<_> = msgs.iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["system", "user", "assistant", "tool", "assistant", "user"]);
    assert_eq!(msgs[2]["tool_calls"][0]["id"], "c1");
    assert_eq!(msgs[2]["tool_calls"][0]["function"]["name"], "zeta__echo");
    assert_eq!(msgs[3]["tool_call_id"], "c1");
    assert_eq!(msgs[3]["content"], "hi");
}

#[test]
fn deepseek_replays_calls_and_reasoning_for_tools_missing_from_the_request() {
    let body = compat::build_body(&deepseek::config(Some("k".into()), None), &request());
    let msgs = body["messages"].as_array().unwrap();
    assert_eq!(msgs[2]["tool_calls"][0]["function"]["name"], "zeta__echo");
    assert_eq!(msgs[2]["reasoning_content"], "use the plugin");
    assert_eq!(msgs[3]["tool_call_id"], "c1");
    assert_eq!(msgs[4]["reasoning_content"], "");
    assert_eq!(body["tools"][0]["function"]["name"], "read");
}
