//! Line-delimited JSON-RPC 2.0 wire types for `Process` runtime plugins over stdio (docs §9.3).
//!
//! Host -> plugin methods:
//! - `initialize`: handshake (`api_version`, `plugin_id`, granted capabilities) -> subscribed hooks
//! - `tools.list`: enumerate plugin-provided tools and their static risk declarations
//! - `tools.call`: execute one tool call
//! - `hook.<event>`: invoke a lifecycle hook (`pre_tool_use`, `post_tool_use`, `stop`, ...)
//! - `shutdown`: graceful shutdown before the host closes stdin

use crate::hooks::{HookDecision, HookEvent};
use crate::manifest::Capability;
use kith_protocol::message::Message;
use kith_protocol::permission::Risk;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const JSONRPC_VERSION: &str = "2.0";

pub const METHOD_INITIALIZE: &str = "initialize";
pub const METHOD_TOOLS_LIST: &str = "tools.list";
pub const METHOD_TOOLS_CALL: &str = "tools.call";
pub const METHOD_SHUTDOWN: &str = "shutdown";

/// Outbound JSON-RPC 2.0 request (one line of JSON on child stdin).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    pub id: u64,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

impl JsonRpcRequest {
    pub fn new(id: u64, method: impl Into<String>, params: Value) -> Self {
        Self { jsonrpc: JSONRPC_VERSION.into(), id, method: method.into(), params }
    }
}

/// Inbound JSON-RPC 2.0 response (one line of JSON on child stdout).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

impl JsonRpcResponse {
    pub fn ok(id: u64, result: Value) -> Self {
        Self { jsonrpc: JSONRPC_VERSION.into(), id, result: Some(result), error: None }
    }

    pub fn err(id: u64, code: i32, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.into(),
            id,
            result: None,
            error: Some(JsonRpcError { code, message: message.into(), data: None }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i32,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

/// Params for `initialize`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InitializeParams {
    pub api_version: u32,
    pub plugin_id: String,
    pub granted_capabilities: Vec<Capability>,
}

/// Result for `initialize`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InitializeResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Hook event suffixes the plugin wants to receive (e.g. `["pre_tool_use", "stop"]` or `["*"]`).
    #[serde(default)]
    pub hooks: Vec<String>,
    /// Prompt section for the model; overrides the manifest `prompt` (K-158).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
}

/// Tool declaration returned by `tools.list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    #[serde(default)]
    pub read_only: bool,
    /// Permission action verb reported by `Tool::assess` (defaults to the namespaced tool name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// Static risk level; defaults to `ReadOnly` when `read_only` is true, or `Exec` otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub risk: Option<Risk>,
}

impl ProcessToolSpec {
    /// Effective risk enforced by the host. Non-read-only plugin tools can never self-declare `ReadOnly`.
    pub fn effective_risk(&self) -> Risk {
        match (self.read_only, self.risk) {
            (true, Some(r)) => r,
            (true, None) => Risk::ReadOnly,
            (false, Some(Risk::ReadOnly)) | (false, None) => Risk::Exec,
            (false, Some(r)) => r,
        }
    }
}

/// Result for `tools.list`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ToolsListResult {
    #[serde(default)]
    pub tools: Vec<ProcessToolSpec>,
}

/// Params for `tools.call`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolsCallParams {
    /// Tool name as declared by the plugin in `tools.list`.
    pub name: String,
    pub input: Value,
    pub session_id: String,
    pub cwd: String,
}

/// Result for `tools.call`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolsCallResult {
    pub content: String,
    #[serde(default)]
    pub is_error: bool,
}

/// Event suffix used in `hook.<suffix>` JSON-RPC method names and `InitializeResult::hooks`.
pub fn hook_event_name(event: &HookEvent) -> &'static str {
    match event {
        HookEvent::SessionStart { .. } => "session_start",
        HookEvent::UserPromptSubmit { .. } => "user_prompt_submit",
        HookEvent::PreStep { .. } => "pre_step",
        HookEvent::PreToolUse { .. } => "pre_tool_use",
        HookEvent::PostToolUse { .. } => "post_tool_use",
        HookEvent::PostToolBatch { .. } => "post_tool_batch",
        HookEvent::PreCompact { .. } => "pre_compact",
        HookEvent::Stop { .. } => "stop",
        HookEvent::SessionEnd { .. } => "session_end",
    }
}

/// Serializable payload sent as `params` for `hook.<suffix>`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum HookEventPayload {
    SessionStart { session_id: String },
    UserPromptSubmit { session_id: String, text: String },
    PreStep { session_id: String, step: u32 },
    PreToolUse { session_id: String, tool: String, input: Value },
    PostToolUse { session_id: String, tool: String, output: String, is_error: bool },
    PostToolBatch { session_id: String, count: usize, error_count: usize },
    PreCompact { session_id: String, messages: Vec<Message> },
    Stop { session_id: String, step: u32 },
    SessionEnd { session_id: String },
}

impl From<&HookEvent> for HookEventPayload {
    fn from(event: &HookEvent) -> Self {
        match event {
            HookEvent::SessionStart { session } => Self::SessionStart { session_id: session.as_str().into() },
            HookEvent::UserPromptSubmit { session, text } => {
                Self::UserPromptSubmit { session_id: session.as_str().into(), text: text.clone() }
            }
            HookEvent::PreStep { session, step } => Self::PreStep { session_id: session.as_str().into(), step: *step },
            HookEvent::PreToolUse { session, tool, input } => {
                Self::PreToolUse { session_id: session.as_str().into(), tool: tool.clone(), input: input.clone() }
            }
            HookEvent::PostToolUse { session, tool, output, is_error } => Self::PostToolUse {
                session_id: session.as_str().into(),
                tool: tool.clone(),
                output: output.clone(),
                is_error: *is_error,
            },
            HookEvent::PostToolBatch { session, count, error_count } => {
                Self::PostToolBatch { session_id: session.as_str().into(), count: *count, error_count: *error_count }
            }
            HookEvent::PreCompact { session, messages } => {
                Self::PreCompact { session_id: session.as_str().into(), messages: messages.clone() }
            }
            HookEvent::Stop { session, step } => Self::Stop { session_id: session.as_str().into(), step: *step },
            HookEvent::SessionEnd { session } => Self::SessionEnd { session_id: session.as_str().into() },
        }
    }
}

/// Serializable wire format returned by a plugin from `hook.<suffix>`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum HookDecisionWire {
    #[default]
    Continue,
    Block {
        reason: String,
    },
    AddContext {
        text: String,
    },
    UpdateInput {
        input: Value,
    },
}

impl From<HookDecisionWire> for HookDecision {
    fn from(wire: HookDecisionWire) -> Self {
        match wire {
            HookDecisionWire::Continue => Self::Continue,
            HookDecisionWire::Block { reason } => Self::Block { reason },
            HookDecisionWire::AddContext { text } => Self::AddContext(text),
            HookDecisionWire::UpdateInput { input } => Self::UpdateInput(input),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn non_read_only_plugin_tool_cannot_claim_read_only_risk() {
        let mut spec = ProcessToolSpec {
            name: "run".into(),
            description: "run something".into(),
            input_schema: json!({"type": "object"}),
            read_only: false,
            action: None,
            risk: Some(Risk::ReadOnly),
        };
        assert_eq!(spec.effective_risk(), Risk::Exec);

        spec.risk = Some(Risk::LocalWrite);
        assert_eq!(spec.effective_risk(), Risk::LocalWrite);

        spec.read_only = true;
        spec.risk = None;
        assert_eq!(spec.effective_risk(), Risk::ReadOnly);
    }

    #[test]
    fn hook_decision_wire_round_trips() {
        let block: HookDecisionWire = serde_json::from_value(json!({"decision": "block", "reason": "nope"})).unwrap();
        assert_eq!(HookDecision::from(block), HookDecision::Block { reason: "nope".into() });

        let update: HookDecisionWire =
            serde_json::from_value(json!({"decision": "update_input", "input": {"k": 1}})).unwrap();
        assert_eq!(HookDecision::from(update), HookDecision::UpdateInput(json!({"k": 1})));
    }
}
