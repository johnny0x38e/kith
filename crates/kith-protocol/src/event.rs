//! Server -> client event stream (SSE `data:` payloads). `seq` is the per-session event sequence
//! number used for SSE `Last-Event-ID` resumption (separate from `entries.seq`).

use crate::ids::{EntryId, ItemId, QuestionId, SessionId, ToolCallId};
use crate::message::{Message, Role};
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
    /// The model hit its output token cap (`finish_reason: length`) with no tool calls.
    MaxTokens,
    /// A configured token or cost budget for this turn or session was exceeded.
    BudgetExceeded,
    /// The user denied a tool call without providing alternative guidance (L3).
    Denied,
    Interrupted,
    Error,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// Total prompt tokens of the request, **including** `cache_read_tokens` and `cache_write_tokens`.
    pub input_tokens: u64,
    /// Total generated tokens, **including** `reasoning_tokens` when the vendor reports them.
    pub output_tokens: u64,
    /// Subset of `input_tokens` served from the provider's prompt cache (billed cheaper).
    pub cache_read_tokens: u64,
    /// Subset of `input_tokens` written into the provider's prompt cache (e.g. Anthropic cache creation).
    #[serde(default)]
    pub cache_write_tokens: u64,
    /// Subset of `output_tokens` spent on hidden reasoning (0 if not reported).
    #[serde(default)]
    pub reasoning_tokens: u64,
}

impl Usage {
    /// Prompt plus completion tokens. Cache hits and writes are already included in `input_tokens`.
    pub fn total_tokens(&self) -> u64 {
        self.input_tokens.saturating_add(self.output_tokens)
    }

    /// Saturating component-wise add, for turn/session totals.
    pub fn add(&mut self, other: &Usage) {
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.cache_read_tokens = self.cache_read_tokens.saturating_add(other.cache_read_tokens);
        self.cache_write_tokens = self.cache_write_tokens.saturating_add(other.cache_write_tokens);
        self.reasoning_tokens = self.reasoning_tokens.saturating_add(other.reasoning_tokens);
    }
}

/// Status of one item in a session's model-maintained todo list (K-065).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TodoStatus {
    Pending,
    InProgress,
    Completed,
}

/// One task tracked in a session's todo list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoItem {
    pub id: String,
    pub content: String,
    pub status: TodoStatus,
}

/// One interactive question posed by the model via `ask_user` (K-066).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserQuestion {
    pub id: QuestionId,
    pub session_id: SessionId,
    pub question: String,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default = "default_allow_free_text")]
    pub allow_free_text: bool,
}

fn default_allow_free_text() -> bool {
    true
}

/// Persistence classification of an [`AgentEvent`] (L5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventDurability {
    /// Persisted in the session's durable event log and replayed on `Last-Event-ID` reconnect.
    Durable,
    /// Broadcast live only; never written to SQLite.
    Ephemeral,
}

/// Payload carried by [`AgentEvent::ItemStarted`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ItemStart {
    Message { role: Role },
    ToolCall { tool_call_id: ToolCallId, name: String, input: serde_json::Value },
    Compaction,
    Subagent { child: SessionId, name: String, task: String },
}

/// Streaming delta carried by [`AgentEvent::ItemDelta`] (always ephemeral).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ItemDelta {
    Text { text: String },
    Thinking { text: String },
    ToolOutput { chunk: String },
}

/// Final payload carried by [`AgentEvent::ItemCompleted`] (always durable).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ItemDone {
    /// A user/assistant/tool-result message committed to the session entry tree.
    Message {
        entry: EntryId,
        message: Message,
    },
    ToolCall {
        tool_call_id: ToolCallId,
        is_error: bool,
        summary: String,
    },
    Compaction {
        tokens_before: u64,
        tokens_after: u64,
    },
    Subagent {
        child: SessionId,
        summary: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    TurnStarted {
        turn: u32,
    },
    /// An item (message, tool call, compaction, or subagent) began.
    ItemStarted {
        item_id: ItemId,
        item: ItemStart,
    },
    /// Incremental streaming update for an in-progress item (ephemeral; not persisted).
    ItemDelta {
        item_id: ItemId,
        delta: ItemDelta,
    },
    /// An item finished with its canonical durable state.
    ItemCompleted {
        item_id: ItemId,
        item: ItemDone,
    },
    PermissionRequested {
        request: PermissionRequest,
    },
    PermissionResolved {
        request_id: crate::ids::PermissionRequestId,
        allowed: bool,
        by: ResolvedBy,
    },
    /// The model asked the user an interactive question and is waiting for an answer (K-066).
    UserQuestionAsked {
        question: UserQuestion,
    },
    /// A pending `ask_user` question was answered or cancelled (`answer: None`).
    UserQuestionAnswered {
        question_id: QuestionId,
        answer: Option<String>,
    },
    UsageUpdated {
        usage: Usage,
    },
    /// The first message produced an automatic session title (K-135).
    SessionTitleUpdated {
        title: String,
    },
    /// The model updated the session's task checklist (K-065).
    TodoUpdated {
        items: Vec<TodoItem>,
    },
    /// A retryable model-request failure; the loop will wait `delay_ms` then retry.
    /// Clients can show "retrying in Ns (attempt k/max)".
    RetryScheduled {
        /// Upcoming attempt (1-based), e.g. 2 after the first failure.
        attempt: u32,
        max_attempts: u32,
        delay_ms: u64,
    },
    /// The session switched work mode (K-158). Takes effect from the next turn.
    WorkModeChanged {
        mode: crate::work_mode::WorkMode,
    },
    /// A plugin effective for this turn failed to start; the turn continues without it (K-158).
    PluginUnavailable {
        plugin_id: crate::ids::PluginId,
        error: String,
    },
    TurnFinished {
        reason: StopReason,
    },
    Error {
        message: String,
    },
}

impl AgentEvent {
    /// Whether this event is persisted for reconnect replay or broadcast ephemerally (L5).
    pub fn durability(&self) -> EventDurability {
        match self {
            AgentEvent::ItemDelta { .. } => EventDurability::Ephemeral,
            AgentEvent::TurnStarted { .. }
            | AgentEvent::ItemStarted { .. }
            | AgentEvent::ItemCompleted { .. }
            | AgentEvent::PermissionRequested { .. }
            | AgentEvent::PermissionResolved { .. }
            | AgentEvent::UserQuestionAsked { .. }
            | AgentEvent::UserQuestionAnswered { .. }
            | AgentEvent::UsageUpdated { .. }
            | AgentEvent::SessionTitleUpdated { .. }
            | AgentEvent::TodoUpdated { .. }
            | AgentEvent::RetryScheduled { .. }
            | AgentEvent::WorkModeChanged { .. }
            | AgentEvent::PluginUnavailable { .. }
            | AgentEvent::TurnFinished { .. }
            | AgentEvent::Error { .. } => EventDurability::Durable,
        }
    }

    pub fn is_durable(&self) -> bool {
        self.durability() == EventDurability::Durable
    }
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
