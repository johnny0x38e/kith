//! Server -> client event stream (SSE `data:` payloads). `seq` is the per-session event sequence
//! number used for SSE `Last-Event-ID` resumption (separate from `entries.seq`).

pub mod timing;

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

    /// Cache hits as a percent of prompt tokens. Cache writes count as input, not as hits.
    pub fn cache_hit_percent(&self) -> Option<u8> {
        if self.input_tokens == 0 {
            return None;
        }
        let pct = (self.cache_read_tokens.saturating_mul(100) + self.input_tokens / 2) / self.input_tokens;
        Some(u8::try_from(pct.min(100)).unwrap_or(100))
    }
}

/// Usage of the last completed turn, summed from persisted `UsageUpdated` events.
pub fn last_completed_turn_usage<'a>(events: impl IntoIterator<Item = &'a AgentEvent>) -> Usage {
    let mut current = Usage::default();
    let mut last = Usage::default();
    let mut in_turn = false;
    let mut finished = false;
    for event in events {
        match event {
            AgentEvent::TurnStarted { .. } => {
                current = Usage::default();
                in_turn = true;
            }
            AgentEvent::UsageUpdated { usage } if in_turn => current.add(usage),
            AgentEvent::TurnFinished { .. } => {
                last = current.clone();
                in_turn = false;
                finished = true;
            }
            _ => {}
        }
    }
    if finished { last } else { Usage::default() }
}

/// Input tokens of the latest model request, unless a later compaction made that count stale.
pub fn last_request_input_tokens<'a>(events: impl IntoIterator<Item = &'a AgentEvent>) -> Option<u64> {
    let mut last = None;
    for event in events {
        match event {
            AgentEvent::UsageUpdated { usage } if usage.input_tokens > 0 => last = Some(usage.input_tokens),
            AgentEvent::ItemCompleted { item: ItemDone::Compaction { .. }, .. } => last = None,
            _ => {}
        }
    }
    last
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

/// Where a background shell job stands (K-179).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShellJobStatus {
    /// The process is still running.
    Running,
    /// The process exited with code 0.
    Completed,
    /// The process exited with a non-zero code or signal.
    Failed,
    /// The owner stopped it (graceful request, then forced kill).
    Stopped,
}

/// One background shell owned by a session (`shell` with `background: true`, a promoted
/// foreground `shell`, or a job started by a `shell_job` call) (K-179).
///
/// Jobs live in memory for the session's lifetime and are listed by `GET /v1/sessions/{id}/jobs`
/// and the session snapshot. Output chunks stream as `ShellJobOutput` events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellJob {
    /// Stable job handle the model passes to `shell_job`.
    pub id: String,
    pub command: String,
    pub status: ShellJobStatus,
    /// Exit code once finished; `None` while running or when killed by a signal.
    #[serde(default)]
    pub exit_code: Option<i32>,
    /// Unix milliseconds.
    pub started_at: i64,
    /// Unix milliseconds when the job finished.
    #[serde(default)]
    pub finished_at: Option<i64>,
    /// Whether the job was promoted from a foreground `shell` that hit its timeout.
    #[serde(default)]
    pub backgrounded: bool,
}

/// Response from `GET /v1/sessions/{id}/jobs` (K-179).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellJobList {
    pub jobs: Vec<ShellJobView>,
}

/// One background shell job together with the recent output kept in memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellJobView {
    pub job: ShellJob,
    /// The most recent output kept in memory (at most 30,000 characters).
    #[serde(default)]
    pub output: String,
}

/// A running subagent task (`task` call) of a session, for the task panel (K-213).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubagentTask {
    /// The child session running the task.
    pub child: SessionId,
    pub name: String,
    /// The delegation prompt.
    pub task: String,
    /// The `task` tool call that started it, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<ToolCallId>,
    /// Unix milliseconds.
    #[serde(default)]
    pub started_at: i64,
}

/// View of one subagent child session for the task detail tab (K-213).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubagentDetail {
    pub child: SessionId,
    pub parent: SessionId,
    pub name: String,
    pub task: String,
    pub messages: Vec<Message>,
    /// Unix millisecond timestamps aligned with `messages`.
    #[serde(default)]
    pub message_timestamps: Vec<i64>,
    /// The child's last assistant text, when it produced one.
    #[serde(default)]
    pub summary: Option<String>,
    /// How the child's latest turn ended, when known.
    #[serde(default)]
    pub stop_reason: Option<StopReason>,
}

/// Response from `GET /v1/sessions/{id}/subagents` (K-213).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubagentTaskList {
    pub tasks: Vec<SubagentTask>,
}

/// Response from `POST /v1/sessions/{id}/subagents/{child}/stop` (K-213).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubagentStopResult {
    pub child: SessionId,
    pub stopped: bool,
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
    Message {
        role: Role,
    },
    ToolCall {
        tool_call_id: ToolCallId,
        name: String,
        input: serde_json::Value,
    },
    Compaction,
    /// A `task` call started a child session. `tool_call_id` links it to the `task` tool row.
    Subagent {
        child: SessionId,
        name: String,
        task: String,
        #[serde(default)]
        tool_call_id: Option<ToolCallId>,
    },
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
        /// How the call ended; keeps the UI from treating a stop or denial as a failure (K-261).
        #[serde(default)]
        status: crate::message::ToolResultStatus,
        summary: String,
    },
    Compaction {
        tokens_before: u64,
        tokens_after: u64,
    },
    Subagent {
        child: SessionId,
        summary: String,
        #[serde(default)]
        tool_call_id: Option<ToolCallId>,
        /// How the child's turn ended; `Interrupted` means it was stopped (K-213).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stop_reason: Option<StopReason>,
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
        /// Tool call this resolution applies to, used by clients to annotate classifier verdicts.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool_call_id: Option<ToolCallId>,
        allowed: bool,
        by: ResolvedBy,
        /// The owner's reply when `by` is `Human`, so clients can show the choice later (K-173).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reply: Option<crate::permission::PermissionReply>,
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
    /// Memory changes are waiting for the owner because write mode is `ask`.
    MemoryProposalAsked {
        proposal: crate::memory::MemoryProposal,
    },
    /// A pending memory proposal was accepted or declined.
    MemoryProposalResolved {
        proposal_id: String,
        accepted: bool,
    },
    UsageUpdated {
        usage: Usage,
    },
    /// The first message produced an automatic session title (K-135).
    SessionTitleUpdated {
        title: String,
    },
    /// Whether automatic or manual session title generation is currently running.
    SessionTitleGenerating {
        generating: bool,
    },
    /// The model updated the session's task checklist (K-065).
    TodoUpdated {
        items: Vec<TodoItem>,
    },
    /// A background shell job was registered (K-179).
    ShellJobStarted {
        job: ShellJob,
    },
    /// A background shell job gained output (ephemeral; the UI and `shell_job` read it).
    ShellJobOutput {
        job_id: String,
        chunk: String,
    },
    /// A background shell job finished, failed, or was stopped (K-179).
    ShellJobFinished {
        job: ShellJob,
    },
    /// One or more artifacts were recorded for this session (K-212).
    ArtifactsRecorded {
        artifacts: Vec<crate::artifact::Artifact>,
    },
    /// A retryable model-request failure; the loop will wait `delay_ms` then retry.
    /// Clients can show "retrying in Ns (attempt k/max)".
    RetryScheduled {
        /// Upcoming attempt (1-based), e.g. 2 after the first failure.
        attempt: u32,
        max_attempts: u32,
        delay_ms: u64,
    },
    /// A plugin enabled for this turn failed to start; the turn continues without it (K-158).
    PluginUnavailable {
        plugin_id: crate::ids::PluginId,
        error: String,
    },
    TurnFinished {
        reason: StopReason,
    },
    /// The file comparison for a completed turn is available to clients.
    TurnFilesReady {
        turn: u32,
    },
    /// The session's active branch was rewound (e.g. edited message); connected and reconnecting
    /// clients must reload the session snapshot before applying subsequent turns (durable).
    SessionRewound,
    Error {
        message: String,
    },
}

impl AgentEvent {
    /// Whether this event is persisted for reconnect replay or broadcast ephemerally (L5).
    pub fn durability(&self) -> EventDurability {
        match self {
            AgentEvent::ItemDelta { .. }
            | AgentEvent::SessionTitleGenerating { .. }
            | AgentEvent::ShellJobStarted { .. }
            | AgentEvent::ShellJobOutput { .. }
            | AgentEvent::ShellJobFinished { .. } => EventDurability::Ephemeral,
            AgentEvent::TurnStarted { .. }
            | AgentEvent::ItemStarted { .. }
            | AgentEvent::ItemCompleted { .. }
            | AgentEvent::PermissionRequested { .. }
            | AgentEvent::PermissionResolved { .. }
            | AgentEvent::UserQuestionAsked { .. }
            | AgentEvent::UserQuestionAnswered { .. }
            | AgentEvent::MemoryProposalAsked { .. }
            | AgentEvent::MemoryProposalResolved { .. }
            | AgentEvent::UsageUpdated { .. }
            | AgentEvent::SessionTitleUpdated { .. }
            | AgentEvent::TodoUpdated { .. }
            | AgentEvent::ArtifactsRecorded { .. }
            | AgentEvent::RetryScheduled { .. }
            | AgentEvent::PluginUnavailable { .. }
            | AgentEvent::TurnFinished { .. }
            | AgentEvent::TurnFilesReady { .. }
            | AgentEvent::SessionRewound
            | AgentEvent::Error { .. } => EventDurability::Durable,
        }
    }

    pub fn is_durable(&self) -> bool {
        self.durability() == EventDurability::Durable
    }
}

/// A finished approval or question, rebuilt from durable events for the session snapshot (K-173).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PromptRecord {
    Permission {
        request: crate::permission::PermissionRequest,
        allowed: bool,
        by: ResolvedBy,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reply: Option<crate::permission::PermissionReply>,
    },
    Question {
        question: UserQuestion,
        /// `None` when the question was cancelled.
        answer: Option<String>,
    },
    Memory {
        proposal: crate::memory::MemoryProposal,
        accepted: bool,
    },
}

/// Pair durable `*Requested` / `*Asked` events with their resolutions, oldest first. Requests that
/// are still open are skipped; the snapshot lists those as pending.
pub fn resolved_prompts<'a>(events: impl IntoIterator<Item = &'a AgentEvent>) -> Vec<PromptRecord> {
    let mut open_requests = Vec::new();
    let mut open_questions = Vec::new();
    let mut open_memory = Vec::new();
    let mut done = Vec::new();
    let mut last_visible_entry = None;
    for event in events {
        if let Some(entry) = visible_message_entry(event) {
            last_visible_entry = Some(entry.clone());
        }
        match event {
            AgentEvent::PermissionRequested { request } => open_requests.push(request.clone()),
            AgentEvent::PermissionResolved { request_id, allowed, by, reply, .. } => {
                if let Some(ix) =
                    open_requests.iter().position(|r: &crate::permission::PermissionRequest| &r.id == request_id)
                {
                    let request = open_requests.remove(ix);
                    done.push(PromptRecord::Permission { request, allowed: *allowed, by: *by, reply: reply.clone() });
                }
            }
            AgentEvent::UserQuestionAsked { question } => open_questions.push(question.clone()),
            AgentEvent::UserQuestionAnswered { question_id, answer } => {
                if let Some(ix) = open_questions.iter().position(|q: &UserQuestion| &q.id == question_id) {
                    let question = open_questions.remove(ix);
                    done.push(PromptRecord::Question { question, answer: answer.clone() });
                }
            }
            AgentEvent::MemoryProposalAsked { proposal } => {
                let mut proposal = proposal.clone();
                if proposal.after_entry.is_none() {
                    proposal.after_entry.clone_from(&last_visible_entry);
                }
                open_memory.push(proposal);
            }
            AgentEvent::MemoryProposalResolved { proposal_id, accepted } => {
                if let Some(ix) = open_memory.iter().position(|p: &crate::memory::MemoryProposal| &p.id == proposal_id)
                {
                    let proposal = open_memory.remove(ix);
                    done.push(PromptRecord::Memory { proposal, accepted: *accepted });
                }
            }
            _ => {}
        }
    }
    done
}

/// Entry containing a user prompt or assistant message, excluding tool results.
pub fn visible_message_entry(event: &AgentEvent) -> Option<&EntryId> {
    match event {
        AgentEvent::ItemCompleted { item: ItemDone::Message { entry, message }, .. }
            if message.role == Role::Assistant || crate::history::is_user_prompt(message) =>
        {
            Some(entry)
        }
        _ => None,
    }
}

/// Map each classifier-resolved tool call to whether it was allowed (`true`) or blocked (`false`).
pub fn classifier_decisions<'a>(
    events: impl IntoIterator<Item = &'a AgentEvent>,
) -> std::collections::BTreeMap<ToolCallId, bool> {
    let mut out = std::collections::BTreeMap::new();
    for event in events {
        if let AgentEvent::PermissionResolved { tool_call_id: Some(id), allowed, by: ResolvedBy::Classifier, .. } =
            event
        {
            out.insert(id.clone(), *allowed);
        }
    }
    out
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{PermissionRequestId, QuestionId, SessionId, ToolCallId};
    use crate::permission::{PermissionReply, PermissionRequest, Risk};

    fn request(id: &str) -> PermissionRequest {
        PermissionRequest {
            id: PermissionRequestId::new(id),
            session_id: SessionId::new("s"),
            tool_call_id: ToolCallId::new("c"),
            tool: "shell".into(),
            action: "shell.exec".into(),
            resource: "ls".into(),
            risk: Risk::Exec,
            protected: false,
            summary: "run ls".into(),
            subagent: None,
        }
    }

    fn question(id: &str) -> UserQuestion {
        UserQuestion {
            id: QuestionId::new(id),
            session_id: SessionId::new("s"),
            question: "which?".into(),
            options: vec![],
            allow_free_text: true,
        }
    }

    #[test]
    fn resolved_prompts_pair_requests_with_their_answers_in_order() {
        let events = vec![
            AgentEvent::PermissionRequested { request: request("p1") },
            AgentEvent::UserQuestionAsked { question: question("q1") },
            AgentEvent::PermissionRequested { request: request("p2") },
            AgentEvent::UserQuestionAnswered { question_id: QuestionId::new("q1"), answer: None },
            AgentEvent::PermissionResolved {
                request_id: PermissionRequestId::new("p1"),
                tool_call_id: Some(ToolCallId::new("c")),
                allowed: false,
                by: ResolvedBy::Human,
                reply: Some(PermissionReply::Deny { reason: Some("no".into()) }),
            },
        ];
        let records = resolved_prompts(&events);
        assert_eq!(records.len(), 2, "p2 is still open");
        assert!(
            matches!(&records[0], PromptRecord::Question { question, answer: None } if question.id.as_str() == "q1")
        );
        assert!(matches!(
            &records[1],
            PromptRecord::Permission { request, allowed: false, reply: Some(PermissionReply::Deny { .. }), .. }
                if request.id.as_str() == "p1"
        ));
    }

    #[test]
    fn memory_record_recovers_its_position_from_the_request_event() {
        use crate::memory::{MemoryProposal, MemoryProposalReason};

        let message = |id, text| AgentEvent::ItemCompleted {
            item_id: ItemId::new(id),
            item: ItemDone::Message { entry: EntryId::new(id), message: Message::user_text(text) },
        };
        let proposal = MemoryProposal {
            id: "memory".into(),
            session_id: SessionId::new("s"),
            reason: MemoryProposalReason::Turn,
            after_entry: None,
            changes: vec![],
        };
        let events = [
            message("first", "Remember this"),
            AgentEvent::MemoryProposalAsked { proposal },
            message("second", "Continue"),
            AgentEvent::MemoryProposalResolved { proposal_id: "memory".into(), accepted: true },
        ];
        assert!(matches!(
            resolved_prompts(&events).as_slice(),
            [PromptRecord::Memory { proposal, accepted: true }]
                if proposal.after_entry.as_ref() == Some(&EntryId::new("first"))
        ));
    }

    #[test]
    fn older_resolved_events_without_a_reply_still_parse() {
        let raw = r#"{"type":"permission_resolved","request_id":"p","allowed":true,"by":"rule"}"#;
        let event: AgentEvent = serde_json::from_str(raw).unwrap();
        assert!(matches!(
            event,
            AgentEvent::PermissionResolved { tool_call_id: None, reply: None, by: ResolvedBy::Rule, .. }
        ));
    }

    #[test]
    fn classifier_decisions_collect_only_classifier_verdicts_with_tool_call_id() {
        let events = vec![
            AgentEvent::PermissionResolved {
                request_id: PermissionRequestId::new("p1"),
                tool_call_id: Some(ToolCallId::new("c1")),
                allowed: true,
                by: ResolvedBy::Classifier,
                reply: None,
            },
            AgentEvent::PermissionResolved {
                request_id: PermissionRequestId::new("p2"),
                tool_call_id: Some(ToolCallId::new("c2")),
                allowed: false,
                by: ResolvedBy::Classifier,
                reply: None,
            },
            AgentEvent::PermissionResolved {
                request_id: PermissionRequestId::new("p3"),
                tool_call_id: Some(ToolCallId::new("c3")),
                allowed: true,
                by: ResolvedBy::Human,
                reply: Some(PermissionReply::AllowOnce),
            },
            AgentEvent::PermissionResolved {
                request_id: PermissionRequestId::new("p4"),
                tool_call_id: None,
                allowed: true,
                by: ResolvedBy::Classifier,
                reply: None,
            },
        ];
        let decisions = classifier_decisions(&events);
        assert_eq!(decisions.len(), 2);
        assert_eq!(decisions.get(&ToolCallId::new("c1")), Some(&true));
        assert_eq!(decisions.get(&ToolCallId::new("c2")), Some(&false));
    }

    #[test]
    fn cache_hit_percent_uses_cache_reads_over_input() {
        let usage = Usage { input_tokens: 200, cache_read_tokens: 150, cache_write_tokens: 20, ..Default::default() };
        assert_eq!(usage.cache_hit_percent(), Some(75));
        assert_eq!(Usage::default().cache_hit_percent(), None);
    }

    #[test]
    fn last_completed_turn_usage_ignores_the_turn_still_running() {
        let events = [
            AgentEvent::TurnStarted { turn: 1 },
            AgentEvent::UsageUpdated {
                usage: Usage { input_tokens: 100, cache_read_tokens: 40, ..Default::default() },
            },
            AgentEvent::TurnFinished { reason: crate::event::StopReason::EndTurn },
            AgentEvent::TurnStarted { turn: 2 },
            AgentEvent::UsageUpdated { usage: Usage { input_tokens: 80, cache_read_tokens: 10, ..Default::default() } },
        ];
        let last = last_completed_turn_usage(&events);
        assert_eq!(last.input_tokens, 100);
        assert_eq!(last.cache_read_tokens, 40);
    }

    #[test]
    fn last_request_input_tokens_drops_after_compaction() {
        let events = [
            AgentEvent::UsageUpdated { usage: Usage { input_tokens: 80_000, ..Default::default() } },
            AgentEvent::ItemCompleted {
                item_id: crate::ids::ItemId::new("c1"),
                item: ItemDone::Compaction { tokens_before: 80_000, tokens_after: 12_000 },
            },
        ];
        assert_eq!(last_request_input_tokens(&events), None);
        let events = [AgentEvent::UsageUpdated { usage: Usage { input_tokens: 22_840, ..Default::default() } }];
        assert_eq!(last_request_input_tokens(&events), Some(22_840));
    }
}
