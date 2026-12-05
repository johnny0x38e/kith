//! Server -> client event stream (SSE `data:` payloads). `seq` is per-session and gapless so a client
//! can resume with `Last-Event-ID`.

use crate::ids::{EntryId, SessionId, ToolCallId};
use crate::message::Message;
use crate::permission::PermissionRequest;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventEnvelope {
    pub session_id: SessionId,
    pub seq: u64,
    /// Unix millis.
    pub ts: i64,
    pub event: AgentEvent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    EndTurn,
    MaxSteps,
    Interrupted,
    Error,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// Total prompt tokens of the request, **including** `cache_read_tokens`.
    pub input_tokens: u64,
    /// Total generated tokens, **including** `reasoning_tokens` when the vendor reports them.
    pub output_tokens: u64,
    /// Subset of `input_tokens` served from the provider's prompt cache (billed cheaper).
    pub cache_read_tokens: u64,
    /// Subset of `output_tokens` spent on hidden reasoning (0 if not reported).
    #[serde(default)]
    pub reasoning_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    TurnStarted {
        turn: u32,
    },
    /// A user/assistant/tool-result message was committed to the session tree.
    MessageCommitted {
        entry: EntryId,
        message: Message,
    },
    TextDelta {
        text: String,
    },
    ThinkingDelta {
        text: String,
    },
    ToolCallStarted {
        id: ToolCallId,
        name: String,
        input: serde_json::Value,
    },
    ToolCallOutput {
        id: ToolCallId,
        chunk: String,
    },
    ToolCallFinished {
        id: ToolCallId,
        is_error: bool,
        summary: String,
    },
    PermissionRequested {
        request: PermissionRequest,
    },
    PermissionResolved {
        request_id: crate::ids::PermissionRequestId,
        allowed: bool,
        by: ResolvedBy,
    },
    CompactionStarted,
    CompactionFinished {
        tokens_before: u64,
        tokens_after: u64,
    },
    SubagentStarted {
        child: SessionId,
        name: String,
        task: String,
    },
    SubagentFinished {
        child: SessionId,
        summary: String,
    },
    UsageUpdated {
        usage: Usage,
    },
    TurnFinished {
        reason: StopReason,
    },
    Error {
        message: String,
    },
}

/// Who answered a permission prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolvedBy {
    Rule,
    Mode,
    Classifier,
    Human,
}
