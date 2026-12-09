use async_trait::async_trait;
use kith_protocol::ids::SessionId;
use kith_protocol::message::Message;
use serde_json::Value;

/// Lifecycle points a plugin can observe. Kept deliberately small (Pi/Claude Code hook style).
#[derive(Debug, Clone)]
pub enum HookEvent {
    SessionStart {
        session: SessionId,
    },
    UserPromptSubmit {
        session: SessionId,
        text: String,
    },
    /// Fired at the end of `between_steps()` right before a model request (L1).
    PreStep {
        session: SessionId,
        step: u32,
    },
    PreToolUse {
        session: SessionId,
        tool: String,
        input: Value,
    },
    PostToolUse {
        session: SessionId,
        tool: String,
        output: String,
        is_error: bool,
    },
    /// Fired once after an entire step's tool batch has completed.
    PostToolBatch {
        session: SessionId,
        count: usize,
        error_count: usize,
    },
    /// Fired right before compaction; carries the messages about to be compacted (with thinking
    /// blocks stripped) so memory plugins can extract durable facts before summarization.
    PreCompact {
        session: SessionId,
        messages: Vec<Message>,
    },
    /// Fired right before a turn ends normally (`EndTurn`); returning `Block { reason }` injects
    /// `reason` and keeps the loop running for another step.
    Stop {
        session: SessionId,
        step: u32,
    },
    SessionEnd {
        session: SessionId,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum HookDecision {
    Continue,
    /// Honoured for `PreToolUse`, `UserPromptSubmit`, and `Stop`; can only *tighten* permissions
    /// or keep the loop working, never grant tool permissions.
    Block {
        reason: String,
    },
    /// Extra text appended to the context for this step.
    AddContext(String),
    /// Only honoured for `PreToolUse`: replace the tool's JSON input before execution. The loop
    /// re-runs `Tool::assess` and `PermissionEngine::evaluate` on the updated input; deny still
    /// takes precedence and `Ask` / `Deny` are never skipped.
    UpdateInput(Value),
}

#[async_trait]
pub trait Hook: Send + Sync {
    async fn on_event(&self, event: &HookEvent) -> HookDecision;
}
