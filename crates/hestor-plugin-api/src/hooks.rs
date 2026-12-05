use async_trait::async_trait;
use hestor_protocol::ids::SessionId;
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
    /// Fired right before compaction; memory plugins use it to flush durable facts.
    PreCompact {
        session: SessionId,
    },
    SessionEnd {
        session: SessionId,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum HookDecision {
    Continue,
    /// Only honoured for `PreToolUse`/`UserPromptSubmit`; can only *tighten* permissions, never grant.
    Block {
        reason: String,
    },
    /// Extra text appended to the context for this step.
    AddContext(String),
}

#[async_trait]
pub trait Hook: Send + Sync {
    async fn on_event(&self, event: &HookEvent) -> HookDecision;
}
