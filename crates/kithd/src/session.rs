//! Session lifecycle manager for `kithd`.
//!
//! Owns active sessions in memory, runs turns in detached Tokio tasks so work continues after
//! clients disconnect, persists durable events to SQLite while broadcasting all events to live
//! subscribers, and bridges interactive permission prompts.

mod title;

use crate::plugins::{ActivePluginSnapshot, PluginManager, PluginManagerConfig};
use async_trait::async_trait;
use kith_core::agent::{Agent, AgentConfig, AgentError, EventSink};
use kith_core::audit::now_ms;
use kith_core::checkpoint::{RestorePlan, apply_restore_with_undo, plan_restore, staged_git_files};
use kith_core::compaction::{CompactionPolicy, MemoryExtractor, ProviderMemoryExtractor, ProviderSummarizer};
use kith_core::extensions::ExtensionRegistry;
use kith_core::permission::{Approver, AutoApprover, PermissionEngine, ProviderAutoApprover, Rule};
use kith_core::plugin_catalog::{PluginCatalogEntry, loaded_plugins};
use kith_core::provider::{
    ChatRequest, ModelInfo, Provider, ProviderError, ProviderRegistry, ProviderStream, ThinkingMode,
};
use kith_core::session::{Entry, EntryKind, MessageQueue, SessionState, SessionStore};
use kith_core::subagent::tighten;
use kith_plugin_api::manifest::PluginLoad;
use kith_plugin_api::memory::{MemoryContext, MemoryProvider};
use kith_plugin_api::{Hook, Plugin};
use kith_protocol::checkpoint::{CheckpointSummary, RestoreCheckpointResult};
use kith_protocol::command::{BusyMode, QueueAction, QueuedKind, QueuedMessage};
use kith_protocol::config::{Config, SaveConfigRequest};
use kith_protocol::context::{
    ContextPlugin, ContextSegment, ContextTokenParts, ContextTokens, ContextTool, SessionContext, approx_tokens,
    segment_tokens, split_message_tokens,
};
use kith_protocol::event::{AgentEvent, EventEnvelope, StopReason, UserQuestion};
use kith_protocol::extensions::SessionExtensions;
use kith_protocol::ids::{
    CheckpointId, EntryId, PermissionRequestId, ProjectId, QuestionId, RuleId, SessionId, ToolCallId,
};
use kith_protocol::memory::{MemoryProposal, MemoryWriteMode};
use kith_protocol::message::{ImageAttachment, Message};
use kith_protocol::permission::{Effect, PermissionMode, PermissionReply, PermissionRequest, RuleScope};
use kith_protocol::usage::{UsageReport, UsageSummary};
use kith_store::layout::DataLayout;
use kith_store::permission_repo::{NewPermissionRule, PermissionRuleRepository};
use kith_store::project_repo::ProjectRepository;
use kith_store::session_repo::{NewSessionRecord, SessionRecord, SessionRepository};
use kith_store::{
    BuiltinMemoryPlugin, EventSequencer, MemoryProposalBroker, MemoryWriteControl, SessionStatus, StoreError,
    StoreHandle, StoreToolAudit,
};
use kith_tools::{ToolError, ToolRegistry, UserQuestionBroker};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use tokio::sync::{Notify, broadcast, oneshot};
use tokio_util::sync::CancellationToken;

/// Default bounded capacity of each session's live broadcast channel.
pub const DEFAULT_EVENT_CHANNEL_CAPACITY: usize = 256;

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("{0} not found")]
    NotFound(&'static str),
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("busy: {0}")]
    Busy(&'static str),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("{0}")]
    Provider(String),
}

/// Parameters for creating a new top-level session.
#[derive(Debug, Clone, Default)]
pub struct CreateSessionParams {
    pub expected_project_id: Option<ProjectId>,
    pub cwd: Option<PathBuf>,
    pub model: Option<String>,
    pub permission_mode: Option<PermissionMode>,
}

/// Whether an accepted user prompt started a new runner immediately or was queued behind an active
/// turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SendDisposition {
    Started,
    Queued,
}

/// Brief summary of one entry in a session's active branch (for fork point selection).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntrySummary {
    pub id: EntryId,
    pub kind: String,
    pub preview: String,
    /// Full message text for restoring a forked prompt. Empty for non-message entries.
    #[serde(default)]
    pub text: String,
    /// Unix timestamp in milliseconds when the entry was created.
    #[serde(default)]
    pub created_at: i64,
}

/// Outcome of a manual compaction request (`POST /v1/sessions/{id}/compact`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactOutcome {
    pub session_id: SessionId,
    pub compacted: bool,
    pub tokens_before: u64,
    pub tokens_after: u64,
}

/// Point-in-time view of a session returned to clients (`GET /v1/sessions/{id}`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSnapshot {
    pub id: SessionId,
    pub project_id: Option<ProjectId>,
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub title_generating: bool,
    pub cwd: Option<String>,
    #[serde(with = "kith_protocol::provider::identity")]
    pub model: Option<String>,
    pub permission_mode: PermissionMode,
    pub status: SessionStatus,
    pub leaf_entry_id: Option<EntryId>,
    pub last_event_seq: u64,
    #[serde(default)]
    pub generation: Option<String>,
    pub messages: Vec<Message>,
    /// Unix millisecond timestamps aligned with `messages`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub message_timestamps: Vec<i64>,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub history_cursor: Option<kith_protocol::history::HistoryCursor>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history_outline: Vec<kith_protocol::history::HistoryPrompt>,
    #[serde(default)]
    pub todo_items: Option<Vec<kith_protocol::event::TodoItem>>,
    #[serde(default)]
    pub entries: Vec<EntrySummary>,
    #[serde(default)]
    pub usage: UsageSummary,
    #[serde(default)]
    pub project_usage: UsageSummary,
    pub pending_permissions: Vec<PermissionRequest>,
    #[serde(default)]
    pub pending_questions: Vec<UserQuestion>,
    #[serde(default)]
    pub pending_memory_proposals: Vec<MemoryProposal>,
    /// Approvals and questions already answered, oldest first (K-173).
    #[serde(default)]
    pub resolved_prompts: Vec<kith_protocol::event::PromptRecord>,
    /// Tool calls decided by the auto classifier (`true` = allowed, `false` = blocked).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub classifier_decisions: std::collections::BTreeMap<kith_protocol::ids::ToolCallId, bool>,
    #[serde(default)]
    pub process_timings: kith_protocol::event::timing::ProcessTimings,
    /// Background shell jobs of this session, with their recent output (K-179).
    #[serde(default)]
    pub shell_jobs: Vec<kith_protocol::event::ShellJobView>,
}

impl SessionSnapshot {
    pub(crate) fn into_tail(mut self) -> Self {
        if let Some(leaf) = self.leaf_entry_id.clone() {
            let before = self.messages.len();
            let (page, outline) = tail_history_page(
                std::mem::take(&mut self.messages),
                std::mem::take(&mut self.message_timestamps),
                leaf,
                before,
            );
            self.messages = page.messages;
            self.message_timestamps = page.message_timestamps;
            self.truncated = page.truncated;
            self.history_cursor = page.history_cursor;
            self.history_outline = outline;
        }
        self
    }
}

const HISTORY_PAGE_MESSAGES: usize = 50;

fn history_start(messages: &[Message], before: usize, from: Option<usize>) -> usize {
    let raw = before.saturating_sub(HISTORY_PAGE_MESSAGES);
    let raw = from.map_or(raw, |target| raw.min(target));
    if raw == 0 { 0 } else { messages[..=raw].iter().rposition(kith_protocol::history::is_user_prompt).unwrap_or(0) }
}

fn build_history_page(
    mut messages: Vec<Message>,
    mut timestamps: Vec<i64>,
    leaf: EntryId,
    before: usize,
    start: usize,
) -> kith_protocol::history::HistoryPage {
    use kith_protocol::history::{HistoryCursor, HistoryPage};
    use kith_protocol::message::ContentBlock;

    let history_cursor = (start > 0).then(|| HistoryCursor {
        leaf,
        before: start,
        skipped_questions: messages[..start]
            .iter()
            .flat_map(|message| &message.content)
            .filter(|block| matches!(block, ContentBlock::ToolUse { name, .. } if name == "ask_user"))
            .count(),
    });
    messages.truncate(before);
    let messages = messages.split_off(start);
    timestamps.resize(before, 0);
    let message_timestamps = timestamps.split_off(start);
    HistoryPage { messages, message_timestamps, truncated: history_cursor.is_some(), history_cursor }
}

fn history_page(
    messages: Vec<Message>,
    timestamps: Vec<i64>,
    leaf: EntryId,
    before: usize,
    from: Option<usize>,
) -> kith_protocol::history::HistoryPage {
    let start = history_start(&messages, before, from);
    build_history_page(messages, timestamps, leaf, before, start)
}

fn tail_history_page(
    messages: Vec<Message>,
    mut timestamps: Vec<i64>,
    leaf: EntryId,
    before: usize,
) -> (kith_protocol::history::HistoryPage, Vec<kith_protocol::history::HistoryPrompt>) {
    let start = history_start(&messages, before, None);
    timestamps.resize(messages.len(), 0);
    let outline = kith_protocol::history::outline_with_timestamps(&messages[..start], &timestamps[..start]);
    (build_history_page(messages, timestamps, leaf, before, start), outline)
}

/// Errors returned while reading from an [`EventSubscription`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SubscriptionError {
    /// The subscriber fell behind the bounded live channel and missed `skipped` events; clients
    /// should re-fetch the session snapshot and reconnect.
    #[error("subscriber lagged behind by {skipped} events; resync required")]
    ResyncRequired { skipped: u64 },
    /// The session event hub was shut down.
    #[error("event stream closed")]
    Closed,
}

/// Per-client event stream that replays durable SQLite events (when requested) and then yields
/// live broadcast events without gaps or duplicates.
pub struct EventSubscription {
    replay: VecDeque<EventEnvelope>,
    replayed_through: u64,
    rx: broadcast::Receiver<EventEnvelope>,
}

impl EventSubscription {
    /// Receive the next event envelope in strict sequence order.
    pub async fn recv(&mut self) -> Result<EventEnvelope, SubscriptionError> {
        if let Some(env) = self.replay.pop_front() {
            return Ok(env);
        }
        loop {
            match self.rx.recv().await {
                Ok(env) if env.seq <= self.replayed_through => continue,
                Ok(env) => return Ok(env),
                Err(broadcast::error::RecvError::Lagged(skipped)) => {
                    return Err(SubscriptionError::ResyncRequired { skipped });
                }
                Err(broadcast::error::RecvError::Closed) => return Err(SubscriptionError::Closed),
            }
        }
    }
}

struct EventHubInner {
    sequencer: EventSequencer,
    tx: broadcast::Sender<EventEnvelope>,
}

/// Per-session [`EventSink`] implementation: assigns monotonic sequence numbers, enqueues durable
/// events to SQLite, and fans out every event to live subscribers.
///
/// Sequence assignment, SQLite job enqueueing, and broadcast send all happen under a short
/// non-blocking mutex so durable writes and live broadcasts observe identical ordering, and a
/// subscriber joining with `after_seq` never misses an event between replay and live handoff.
pub struct EventHub {
    preview_root: Option<(String, Option<PathBuf>)>,
    previews: Mutex<VecDeque<(ToolCallId, Option<String>)>>,
    artifact_ctx: Option<crate::artifacts::ArtifactContext>,
    self_ref: std::sync::OnceLock<std::sync::Weak<EventHub>>,
    session_id: SessionId,
    store: StoreHandle,
    inner: Mutex<EventHubInner>,
    summary: Option<broadcast::Sender<SummaryChange>>,
}

impl EventHub {
    pub fn new(session_id: SessionId, last_seq: u64, store: StoreHandle, capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(capacity.max(1));
        Self {
            session_id: session_id.clone(),
            preview_root: None,
            previews: Mutex::default(),
            artifact_ctx: None,
            self_ref: std::sync::OnceLock::new(),
            store,
            inner: Mutex::new(EventHubInner { sequencer: EventSequencer::new(session_id, last_seq), tx }),
            summary: None,
        }
    }

    /// Enable K-212 artifact tracking for this session.
    pub fn with_artifacts(mut self, ctx: crate::artifacts::ArtifactContext) -> Self {
        self.artifact_ctx = Some(ctx);
        self
    }

    pub fn set_self_ref(&self, weak: std::sync::Weak<EventHub>) {
        let _ = self.self_ref.set(weak);
    }

    /// Report list-visible changes of this session to the service summary streams.
    pub fn with_summary(mut self, summary: broadcast::Sender<SummaryChange>) -> Self {
        self.summary = Some(summary);
        self
    }

    /// Subscribe to live events starting now, without replaying past events.
    pub fn subscribe_live(&self) -> EventSubscription {
        let guard = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let rx = guard.tx.subscribe();
        EventSubscription { replay: VecDeque::new(), replayed_through: 0, rx }
    }

    /// Subscribe to durable events strictly after `after_seq` (`Last-Event-ID`), then seamlessly
    /// follow the live stream.
    pub async fn subscribe_after(&self, after_seq: u64) -> Result<EventSubscription, StoreError> {
        // Subscribe before querying SQLite. Any durable event emitted prior to `subscribe()` is
        // already queued ahead of `list_events_after` on `StoreHandle`'s FIFO worker thread; any
        // event emitted afterwards arrives on `rx` (and is deduplicated via `replayed_through`).
        let rx = {
            let guard = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.tx.subscribe()
        };
        let sid = self.session_id.clone();
        let replay = self.store.call(move |s| s.list_events_after(&sid, after_seq)).await?;
        let replayed_through = replay.last().map(|e| e.seq).unwrap_or(after_seq);
        Ok(EventSubscription { replay: VecDeque::from(replay), replayed_through, rx })
    }

    fn broadcast_only(&self, event: AgentEvent) {
        let guard = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let envelope = guard.sequencer.wrap(event, now_ms());
        if envelope.event.is_durable() {
            let to_store = envelope.clone();
            if !self.store.send(move |store| {
                if let Err(err) = store.record_event(&to_store) {
                    tracing::warn!(session_id = %to_store.session_id, seq = to_store.seq, %err, "failed to persist session event");
                }
            }) {
                tracing::warn!(session_id = %self.session_id, "store worker closed before persisting event");
            }
        }
        // Ignore SendError when no subscriber is attached: background turns must keep running.
        let _ = guard.tx.send(envelope.clone());
        drop(guard);
        if let Some(summary) = &self.summary
            && let Some(change) = SummaryChange::of(&envelope.event)
        {
            let _ = summary.send(SummaryChange { session_id: self.session_id.clone(), ..change });
        }
    }

    fn spawn_persist_artifacts(&self, candidates: Vec<crate::artifacts::ArtifactCandidate>) {
        if candidates.is_empty() {
            return;
        }
        let (Ok(handle), Some(weak)) = (tokio::runtime::Handle::try_current(), self.self_ref.get().cloned()) else {
            return;
        };
        let store = self.store.clone();
        let sid = self.session_id.clone();
        let pid = self.artifact_ctx.as_ref().and_then(|ctx| ctx.project_id.clone());
        handle.spawn(async move {
            match crate::artifacts::persist_candidates(&store, &sid, pid.as_ref(), candidates).await {
                Ok(artifacts) if !artifacts.is_empty() => {
                    if let Some(hub) = weak.upgrade() {
                        hub.broadcast_only(AgentEvent::ArtifactsRecorded { artifacts });
                    }
                }
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!(session_id = %sid, %err, "failed to persist session artifacts");
                }
            }
        });
    }
}

impl EventSink for EventHub {
    fn emit(&self, mut event: AgentEvent) {
        kith_core::redact::redact_event(&mut event);
        // A client receiving the SSE event can already be too late to read the old file.
        // Keep a small in-memory window outside the event log and the sequencer lock.
        if let Some((cwd, home)) = &self.preview_root
            && let AgentEvent::ItemStarted {
                item: kith_protocol::event::ItemStart::ToolCall { name, input, tool_call_id },
                ..
            } = &event
            && name == "write"
            && let Some(path) = input.get("path").and_then(serde_json::Value::as_str)
        {
            let req = kith_protocol::files::Browse::Preview { session: self.session_id.clone(), path: path.to_owned() };
            let result = crate::files::browse(req, Some(cwd), home.as_deref());
            let mut cache = self.previews.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            cache.retain(|(id, _)| id != tool_call_id);
            if let Ok(kith_protocol::files::Contents::Text { text }) = result {
                cache.push_front((tool_call_id.clone(), text));
                cache.truncate(8);
            }
        }
        let candidates = self.artifact_ctx.as_ref().map(|ctx| ctx.observe_event(&event)).unwrap_or_default();
        self.broadcast_only(event);
        self.spawn_persist_artifacts(candidates);
    }
}

/// Routes background shell job lifecycle notices to a session's event hub (K-179).
struct HubJobNotifier {
    hub: Arc<EventHub>,
}

impl kith_tools::ShellJobNotifier for HubJobNotifier {
    fn started(&self, job: &kith_protocol::event::ShellJob) {
        self.hub.emit(AgentEvent::ShellJobStarted { job: job.clone() });
    }

    fn output(&self, job_id: &str, chunk: &str) {
        self.hub.emit(AgentEvent::ShellJobOutput { job_id: job_id.to_owned(), chunk: chunk.to_owned() });
    }

    fn finished(&self, job: &kith_protocol::event::ShellJob) {
        self.hub.emit(AgentEvent::ShellJobFinished { job: job.clone() });
    }
}

/// One list-visible change of a session, pushed on the service summary stream (K-230).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SummaryChange {
    pub session_id: SessionId,
    pub kind: SummaryChangeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<StopReason>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SummaryChangeKind {
    /// A turn started or the session status otherwise changed.
    Status,
    /// A permission request or question is waiting for the user.
    Approval,
    /// A pending permission request or question was answered.
    ApprovalResolved,
    /// A turn ended.
    TurnFinished,
    Title,
    List,
}

impl SummaryChange {
    fn of(event: &AgentEvent) -> Option<Self> {
        let kind = match event {
            AgentEvent::TurnStarted { .. } => SummaryChangeKind::Status,
            AgentEvent::PermissionRequested { .. }
            | AgentEvent::UserQuestionAsked { .. }
            | AgentEvent::MemoryProposalAsked { .. } => SummaryChangeKind::Approval,
            AgentEvent::PermissionResolved { .. }
            | AgentEvent::UserQuestionAnswered { .. }
            | AgentEvent::MemoryProposalResolved { .. } => SummaryChangeKind::ApprovalResolved,
            AgentEvent::TurnFinished { .. } => SummaryChangeKind::TurnFinished,
            AgentEvent::SessionTitleUpdated { .. } | AgentEvent::SessionTitleGenerating { .. } => {
                SummaryChangeKind::Title
            }
            _ => return None,
        };
        let stop_reason = match event {
            AgentEvent::TurnFinished { reason } => Some(*reason),
            _ => None,
        };
        Some(Self { session_id: SessionId::new(""), kind, stop_reason })
    }

    pub fn list(session_id: SessionId) -> Self {
        Self { session_id, kind: SummaryChangeKind::List, stop_reason: None }
    }
}

struct PendingApproval {
    request: PermissionRequest,
    tx: oneshot::Sender<PermissionReply>,
}

struct RunControl {
    running: bool,
    finishing: bool,
    status: SessionStatus,
    active_cancel: Option<CancellationToken>,
}

struct FinalizingSink {
    inner: Arc<dyn EventSink>,
    control: Arc<Mutex<RunControl>>,
}

impl EventSink for FinalizingSink {
    fn emit(&self, event: AgentEvent) {
        if matches!(event, AgentEvent::TurnFinished { .. }) {
            self.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).finishing = true;
        }
        self.inner.emit(event);
    }
}

// Signal on the store thread before the next queue read can consume the promoted row.
fn cancel_active(control: &Mutex<RunControl>) {
    let ctrl = control.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(cancel) = &ctrl.active_cancel {
        cancel.cancel();
    }
}

impl RunControl {
    fn set_status(&mut self, store: &StoreHandle, session_id: &SessionId, status: SessionStatus) {
        self.status = status;
        let sid = session_id.clone();
        let now = now_ms();
        if !store.send(move |s| {
            if let Err(err) = s.set_session_status(&sid, status, now) {
                tracing::warn!(session_id = %sid, %err, "failed to update session status");
            }
        }) {
            tracing::warn!(session_id = %session_id, "store worker closed before updating session status");
        }
    }
}

/// Interactive [`Approver`] bridge for one session.
struct SessionApprover {
    session_id: SessionId,
    store: StoreHandle,
    control: Arc<Mutex<RunControl>>,
    pending: Mutex<HashMap<PermissionRequestId, PendingApproval>>,
}

struct ApprovalGuard<'a> {
    approver: &'a SessionApprover,
    request_id: PermissionRequestId,
}

impl Drop for ApprovalGuard<'_> {
    fn drop(&mut self) {
        let now_empty = {
            let mut pending = self.approver.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            pending.remove(&self.request_id);
            pending.is_empty()
        };
        if now_empty {
            let mut ctrl = self.approver.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if ctrl.running && ctrl.status == SessionStatus::WaitingPermission {
                ctrl.set_status(&self.approver.store, &self.approver.session_id, SessionStatus::Running);
            }
        }
    }
}

impl SessionApprover {
    fn new(session_id: SessionId, store: StoreHandle, control: Arc<Mutex<RunControl>>) -> Self {
        Self { session_id, store, control, pending: Mutex::new(HashMap::new()) }
    }

    fn resolve(&self, request_id: &PermissionRequestId, reply: PermissionReply) -> Result<(), SessionError> {
        let entry = {
            let mut pending = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            pending.remove(request_id)
        };
        let Some(entry) = entry else {
            return Err(SessionError::NotFound("permission request"));
        };
        entry.tx.send(reply).map_err(|_| SessionError::NotFound("permission request"))
    }

    fn list_pending(&self) -> Vec<PermissionRequest> {
        let pending = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        pending.values().map(|p| p.request.clone()).collect()
    }
}

#[async_trait]
impl Approver for SessionApprover {
    async fn ask(&self, request: PermissionRequest) -> PermissionReply {
        let request_id = request.id.clone();
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            pending.insert(request_id.clone(), PendingApproval { request, tx });
        }
        {
            let mut ctrl = self.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if ctrl.running {
                ctrl.set_status(&self.store, &self.session_id, SessionStatus::WaitingPermission);
            }
        }
        let _guard = ApprovalGuard { approver: self, request_id };
        match rx.await {
            Ok(reply) => reply,
            // The approval wait ended without a reply (cancelled or interrupted); same wording as kith-core.
            Err(_) => PermissionReply::Deny { reason: Some(kith_core::agent::CANCELLED_APPROVAL_REASON.into()) },
        }
    }
}

struct PendingQuestion {
    question: UserQuestion,
    tx: oneshot::Sender<String>,
}

struct SessionQuestionBroker {
    pending: Mutex<HashMap<QuestionId, PendingQuestion>>,
}

struct QuestionGuard<'a> {
    broker: &'a SessionQuestionBroker,
    question_id: QuestionId,
}

impl Drop for QuestionGuard<'_> {
    fn drop(&mut self) {
        let mut pending = self.broker.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        pending.remove(&self.question_id);
    }
}

impl SessionQuestionBroker {
    fn new() -> Self {
        Self { pending: Mutex::new(HashMap::new()) }
    }

    fn answer(&self, question_id: &QuestionId, answer: String) -> Result<(), SessionError> {
        let entry = {
            let mut pending = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            pending.remove(question_id)
        };
        let Some(entry) = entry else {
            return Err(SessionError::NotFound("question"));
        };
        entry.tx.send(answer).map_err(|_| SessionError::NotFound("question"))
    }

    fn list_pending(&self) -> Vec<UserQuestion> {
        let pending = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        pending.values().map(|p| p.question.clone()).collect()
    }
}

struct PendingMemoryProposal {
    proposal: MemoryProposal,
    tx: oneshot::Sender<bool>,
}

struct SessionMemoryBroker {
    hub: Arc<EventHub>,
    pending: Mutex<HashMap<String, PendingMemoryProposal>>,
}

impl SessionMemoryBroker {
    fn new(hub: Arc<EventHub>) -> Self {
        Self { hub, pending: Mutex::new(HashMap::new()) }
    }

    fn answer(&self, proposal_id: &str, accepted: bool) -> Result<(), SessionError> {
        let entry = {
            let mut pending = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            pending.remove(proposal_id)
        };
        let Some(entry) = entry else {
            return Err(SessionError::NotFound("memory proposal"));
        };
        self.hub.emit(AgentEvent::MemoryProposalResolved { proposal_id: proposal_id.to_owned(), accepted });
        entry.tx.send(accepted).map_err(|_| SessionError::NotFound("memory proposal"))
    }

    fn list_pending(&self) -> Vec<MemoryProposal> {
        let pending = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        pending.values().map(|item| item.proposal.clone()).collect()
    }
}

#[async_trait]
impl MemoryProposalBroker for SessionMemoryBroker {
    async fn confirm(&self, proposal: MemoryProposal, cancel: &CancellationToken) -> Result<bool, String> {
        let proposal_id = proposal.id.clone();
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            pending.insert(proposal_id.clone(), PendingMemoryProposal { proposal: proposal.clone(), tx });
        }
        self.hub.emit(AgentEvent::MemoryProposalAsked { proposal });
        let accepted = tokio::select! {
            _ = cancel.cancelled() => false,
            res = rx => res.unwrap_or(false),
        };
        let still_pending = {
            let mut pending = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            pending.remove(&proposal_id).is_some()
        };
        if still_pending {
            self.hub.emit(AgentEvent::MemoryProposalResolved { proposal_id, accepted });
        }
        Ok(accepted)
    }
}

#[async_trait]
impl UserQuestionBroker for SessionQuestionBroker {
    async fn ask_user(&self, question: UserQuestion, cancel: &CancellationToken) -> Result<String, ToolError> {
        let question_id = question.id.clone();
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            pending.insert(question_id.clone(), PendingQuestion { question, tx });
        }
        let _guard = QuestionGuard { broker: self, question_id };
        tokio::select! {
            _ = cancel.cancelled() => Err(ToolError::Cancelled),
            res = rx => res.map_err(|_| ToolError::Cancelled),
        }
    }
}

struct LiveSessionInputs {
    messages: Vec<Message>,
    project_root: PathBuf,
    resumed: bool,
    rules: Vec<Rule>,
    max_checkpoint_turn: u32,
    sandbox_override: Option<bool>,
    memory_layers: kith_protocol::memory::MemoryLayers,
    known_artifacts: Vec<PathBuf>,
}

struct TurnAgent {
    agent: Agent,
    /// Keeps the turn-start plugin snapshot leases alive until the turn completes so replaced or
    /// disabled plugin instances drain only after the turn finishes.
    plugin_snapshot: ActivePluginSnapshot,
}

struct LiveSession {
    id: SessionId,
    project_id: Option<ProjectId>,
    project_root: PathBuf,
    kith_home: Option<PathBuf>,
    store: StoreHandle,
    hub: Arc<EventHub>,
    approvals: Arc<SessionApprover>,
    questions: Arc<SessionQuestionBroker>,
    memory_proposals: Arc<SessionMemoryBroker>,
    memory_extractor: Option<Arc<ProviderMemoryExtractor>>,
    memory_provider: Option<Arc<kith_store::StoreMemoryProvider>>,
    memory_ctx: Option<MemoryContext>,
    /// Base agent with built-in/memory tools and config hooks; dynamic plugin tools and hooks are
    /// attached from a fresh turn-start [`ActivePluginSnapshot`] via [`Self::turn_agent`].
    base_agent: Agent,
    providers: Arc<RwLock<ProviderRegistry>>,
    selection: tokio::sync::Mutex<Option<(Arc<dyn Provider>, String)>>,
    memory_pre_compact_hook: Option<Arc<dyn Hook>>,
    plugins: Arc<PluginManager>,
    title_started: AtomicBool,
    title_revision: AtomicU64,
    title_generating_revision: AtomicU64,
    title_turn_finished: Notify,
    control: Arc<Mutex<RunControl>>,
    /// Shared with `state.shell_jobs`: background shell jobs must stay readable and stoppable
    /// while a turn holds the state lock (K-179).
    jobs: kith_tools::ShellJobs,
    /// Shared with `base_agent.subagent_cancels`: lets the owner stop one running subagent
    /// without stopping its turn (K-213).
    subagents: kith_core::agent::SubagentCancels,
    state: tokio::sync::Mutex<SessionState>,
    /// Shared with `state.permissions` so a mode switch applies on the next evaluation even while
    /// a turn holds `state`.
    mode_slot: Arc<Mutex<PermissionMode>>,
    /// Shared with `base_agent.sandbox`. Refreshed at turn start and when settings change.
    sandbox_slot: Arc<Mutex<kith_sandbox::SandboxRuntime>>,
    /// Permission changes still waiting for an entry because a turn held `state`.
    pending_modes: Mutex<Vec<EntryKind>>,
    mode_seq: AtomicU64,
    idle_notify: Notify,
}

impl LiveSession {
    pub(super) fn is_title_generating(&self) -> bool {
        let active = self.title_generating_revision.load(Ordering::Acquire);
        active != 0 && active == self.title_revision.load(Ordering::Acquire)
    }

    async fn begin_exclusive(&self, busy_message: &'static str) -> Result<(), SessionError> {
        loop {
            let notified = self.idle_notify.notified();
            {
                let mut ctrl = self.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if !ctrl.running {
                    ctrl.running = true;
                    ctrl.set_status(&self.store, &self.id, SessionStatus::Running);
                    return Ok(());
                }
                if !ctrl.finishing {
                    return Err(SessionError::Invalid(busy_message.into()));
                }
            }
            notified.await;
        }
    }

    async fn refresh_sandbox(&self) {
        let prefs = match self.kith_home.as_deref() {
            Some(home) => crate::load_config(home).map(|config| config.sandbox).unwrap_or_default(),
            None => kith_protocol::config::SandboxPrefs::default(),
        };
        let project_id = self.project_id.clone();
        let Ok(project_override) = self
            .store
            .call(move |store| {
                let Some(project_id) = project_id else { return Ok(None) };
                Ok(ProjectRepository::new(&store.conn).get(&project_id)?.and_then(|project| project.sandbox))
            })
            .await
        else {
            return;
        };
        let runtime = kith_sandbox::SandboxRuntime::from_prefs(
            prefs,
            project_override,
            kith_sandbox::discover_helper(),
            self.kith_home.clone(),
        );
        *self.sandbox_slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = runtime;
    }

    fn turn_classifier(&self, agent: &Agent, spec: Option<&str>) -> Option<Arc<dyn AutoApprover>> {
        let (provider, model) = match spec.map(str::trim).filter(|s| !s.is_empty()) {
            None => (Arc::clone(&agent.provider), agent.config.model.clone()),
            Some(spec) => {
                let registry = self.providers.read().unwrap_or_else(std::sync::PoisonError::into_inner);
                match registry.resolve(Some(spec)) {
                    Ok((provider, model, _)) => (provider, model),
                    Err(err) => {
                        tracing::warn!(
                            classifier_model = spec,
                            error = %err,
                            "classifier model unavailable; asking the user"
                        );
                        return None;
                    }
                }
            }
        };
        Some(Arc::new(ProviderAutoApprover::new(provider, model)))
    }

    /// Build the agent for one turn (`announce = true`) or for a manual compaction.
    async fn turn_agent(&self, state: &mut SessionState, announce: bool) -> TurnAgent {
        self.refresh_sandbox().await;
        let effective = self.plugins.effective_ids(state.project_id.as_ref()).await;
        if announce {
            // Start effective plugins on demand; a failed start only drops that plugin.
            for id in &effective {
                if let Err(err) = self.plugins.ensure_active_for(id, Some(&self.project_root)).await {
                    tracing::warn!(session_id = %self.id, plugin = %id, error = %err, "plugin unavailable this turn");
                    self.hub.emit(AgentEvent::PluginUnavailable { plugin_id: id.clone(), error: err.to_string() });
                }
            }
        }
        let plugin_snap = self.plugins.snapshot_for(&effective, Some(&self.project_root));
        let skill_project = state.project_id.clone();
        let skill_prefs = self
            .store
            .call(move |s| {
                let repo = kith_store::skill_prefs_repo::SkillPrefsRepository::new(&s.conn);
                Ok((
                    repo.global_overrides()?,
                    skill_project.as_ref().map(|id| repo.project_overrides(id)).transpose()?.unwrap_or_default(),
                ))
            })
            .await
            .unwrap_or_default();
        state.skill_global_overrides = skill_prefs.0;
        state.skill_project_overrides = skill_prefs.1;
        state.plugin_skill_dirs = plugin_snap
            .plugins
            .iter()
            .filter_map(|slice| {
                slice.skill_dir.as_ref().map(|dir| (dir.clone(), format!("plugin:{}/skills", slice.manifest.id)))
            })
            .collect();
        let mut agent = self.base_agent.clone();
        if let Some((provider, model)) = &*self.selection.lock().await {
            agent.provider = Arc::clone(provider);
            agent.config.model.clone_from(model);
            agent.config.pricing = kith_core::TokenPricing::for_model(model);
        }
        let prefs = match self.kith_home.as_deref() {
            Some(home) => crate::load_config(home).map(|config| config.model),
            None => Ok(state.config.model.clone()),
        };
        if announce {
            // A session can switch to Auto mid-turn. Keep the same reviewer until the turn ends.
            agent.auto = match &prefs {
                Ok(prefs) => self.turn_classifier(&agent, prefs.classifier_model.as_deref()),
                Err(err) => {
                    tracing::warn!(error = %err, "cannot read classifier settings; asking the user");
                    None
                }
            };
        }
        let prefs = prefs.as_ref().unwrap_or(&state.config.model);
        let provider = agent.provider.id();
        let model = &agent.config.model;
        let mut resolved = kith_core::provider::catalog::lookup(provider, model);
        if let Some(mut info) = agent.provider.models().into_iter().find(|m| m.id == *model) {
            if info.context_window == 0 {
                info.context_window = resolved.info.context_window;
            }
            if info.max_output == 0 {
                info.max_output = resolved.info.max_output;
            }
            resolved.info = info;
        }
        let user_max_output =
            prefs.overrides.get(provider).and_then(|models| models.get(model)).and_then(|opts| opts.max_output);
        if let Some(opts) = prefs.overrides.get(provider).and_then(|models| models.get(model)) {
            resolved.apply(opts, kith_protocol::reasoning::Source::User);
        }
        let info = resolved.info;
        agent.config.thinking = prefs.choice(provider, model, info.capabilities.reasoning.value());
        if agent.config.thinking == ThinkingMode::Off {
            agent.config.thinking = ThinkingMode::Effort(kith_core::provider::ReasoningEffort::None);
        }
        if info.context_window > 0 {
            agent.config.context_window = Some(info.context_window);
        }
        agent.config.max_tokens = effective_max_tokens(agent.config.max_tokens, info.max_output, user_max_output);
        tracing::debug!(
            session = %self.id,
            provider,
            model = %agent.config.model,
            max_tokens = agent.config.max_tokens,
            model_max_output = info.max_output,
            user_max_output,
            "resolved turn max_tokens"
        );
        let sandbox_snapshot = self.sandbox_slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        agent.environment_prompt = kith_core::render_environment_block(
            &state.cwd,
            state.project_root.as_deref(),
            state.project_id.is_some(),
            &sandbox_snapshot,
        );
        let mut catalog = Vec::new();
        let mut prompts = Vec::new();
        for slice in &plugin_snap.plugins {
            for tool in &slice.tools {
                agent.tools.register(Arc::clone(tool));
            }
            agent.hooks.extend(slice.hooks.iter().cloned());
            if slice.manifest.load == PluginLoad::OnDemand && !slice.tools.is_empty() {
                catalog.push(PluginCatalogEntry {
                    id: slice.manifest.id.to_string(),
                    description: slice.manifest.description.clone(),
                    tools: slice.tools.iter().map(|t| t.spec().name).collect(),
                    prompt: slice.prompt.clone(),
                });
            } else if !slice.prompt.is_empty() {
                prompts.push(format!("## Plugin {}\n{}", slice.manifest.id, slice.prompt));
            }
        }
        agent.set_plugin_catalog(catalog);
        agent.plugin_prompt = prompts.join("\n\n");
        if let Some(hook) = &self.memory_pre_compact_hook {
            agent.hooks.push(Arc::clone(hook));
        }
        TurnAgent { agent, plugin_snapshot: plugin_snap }
    }
}

/// Global sandbox policy for plugin and MCP child processes (K-180).
fn plugin_sandbox_runtime(layout: Option<&DataLayout>) -> kith_sandbox::SandboxRuntime {
    let Some(layout) = layout else {
        return kith_sandbox::SandboxRuntime::off();
    };
    let prefs = crate::load_config(layout.home()).map(|config| config.sandbox).unwrap_or_default();
    kith_sandbox::SandboxRuntime::from_prefs(
        prefs,
        None,
        kith_sandbox::discover_helper(),
        Some(layout.home().to_path_buf()),
    )
}

/// Project roots a plugin process may write: the shared workspace and every registered project.
fn roots_from_paths(paths: impl IntoIterator<Item = String>, workspace: Option<PathBuf>) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(workspace) = workspace {
        roots.push(workspace);
    }
    for root in paths {
        let path = PathBuf::from(root);
        if path.is_dir() && !roots.contains(&path) {
            roots.push(path);
        }
    }
    roots
}

/// Synchronous variant used while `SessionManager::new` builds; reads the SQLite file directly.
fn plugin_sandbox_roots_sync(layout: &DataLayout) -> Vec<PathBuf> {
    let workspace = layout.ensure_workspace_dir().ok();
    let projects = kith_store::Store::open(layout.db_path())
        .ok()
        .and_then(|store| ProjectRepository::new(&store.conn).list().ok())
        .unwrap_or_default();
    roots_from_paths(projects.into_iter().map(|p| p.root_path), workspace)
}

fn plugin_sandbox_roots(layout: &DataLayout, store: &kith_store::Store) -> Vec<PathBuf> {
    let workspace = layout.ensure_workspace_dir().ok();
    let projects = ProjectRepository::new(&store.conn).list().unwrap_or_default();
    roots_from_paths(projects.into_iter().map(|p| p.root_path), workspace)
}

fn current_mode(live: &LiveSession) -> PermissionMode {
    *live.mode_slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn set_mode_slot(live: &LiveSession, mode: PermissionMode) {
    *live.mode_slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = mode;
}

fn push_pending_mode(live: &LiveSession, kind: EntryKind) {
    live.pending_modes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(kind);
}

fn take_pending_modes(live: &LiveSession) -> Vec<EntryKind> {
    std::mem::take(&mut *live.pending_modes.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
}

fn has_pending_modes(live: &LiveSession) -> bool {
    !live.pending_modes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
}

async fn append_mode_entry(live: &LiveSession, state: &mut SessionState, kind: EntryKind) -> Result<(), SessionError> {
    let n = live.mode_seq.fetch_add(1, Ordering::Relaxed) + 1;
    let id = EntryId::new(format!("mode-{}-{n}", live.id));
    let parent = state.leaf.clone();
    let sid = live.id.clone();
    live.store.append(&sid, Entry { id: id.clone(), parent, kind }).await.map_err(SessionError::Invalid)?;
    state.leaf = Some(id);
    Ok(())
}

async fn flush_pending_modes(live: &LiveSession, state: &mut SessionState) -> Result<(), SessionError> {
    let modes = take_pending_modes(live);
    for (i, kind) in modes.iter().cloned().enumerate() {
        if let Err(err) = append_mode_entry(live, state, kind).await {
            let mut pending = live.pending_modes.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut restored = modes[i..].to_vec();
            restored.append(&mut pending);
            *pending = restored;
            return Err(err);
        }
    }
    Ok(())
}

/// Append a mode change entry now, or queue it until the running turn releases `state`.
async fn record_mode_entry(live: &LiveSession, kind: EntryKind) -> Result<(), SessionError> {
    let Ok(mut state) = live.state.try_lock() else {
        push_pending_mode(live, kind);
        return Ok(());
    };
    if let Err(err) = flush_pending_modes(live, &mut state).await {
        push_pending_mode(live, kind);
        return Err(err);
    }
    if let Err(err) = append_mode_entry(live, &mut state, kind.clone()).await {
        push_pending_mode(live, kind);
        return Err(err);
    }
    Ok(())
}

/// Provider handle stored by a live session. It resolves `spec` against the manager's current
/// registry on every call, so provider settings saved while kithd runs (a new API key, another
/// default model) apply to sessions that are already loaded, without a restart.
///
/// `fallback` is the adapter resolved when the session was loaded; it is only used if the spec no
/// longer resolves (for example the provider was removed from the configuration).
struct RegistryProvider {
    registry: Arc<RwLock<ProviderRegistry>>,
    /// `provider/model` this handle follows. The `unconfigured/...` sentinel resolves to the
    /// current default once a real provider is configured.
    spec: String,
    fallback: Arc<dyn Provider>,
}

impl RegistryProvider {
    fn current(&self) -> Option<(Arc<dyn Provider>, String)> {
        let registry = self.registry.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        registry.resolve(Some(&self.spec)).ok().map(|(provider, model, _)| (provider, model))
    }

    fn sentinel(&self) -> bool {
        let provider = self.spec.split_once('/').map(|(name, _)| name).unwrap_or(self.spec.as_str());
        provider == "unconfigured"
    }
}

#[async_trait]
impl Provider for RegistryProvider {
    fn id(&self) -> &str {
        // The id is only informational; report the adapter chosen when the session was loaded.
        self.fallback.id()
    }

    fn models(&self) -> Vec<ModelInfo> {
        self.current().map(|(provider, _)| provider.models()).unwrap_or_else(|| self.fallback.models())
    }

    async fn stream(&self, mut req: ChatRequest) -> Result<ProviderStream, ProviderError> {
        let Some((provider, model)) = self.current() else {
            return self.fallback.stream(req).await;
        };
        // A session loaded before any provider existed still sends the sentinel model name.
        if self.sentinel() && req.model == "unconfigured" {
            req.model = model;
        }
        provider.stream(req).await
    }
}

/// Shared runtime configuration for [`SessionManager`].
#[derive(Clone)]
pub struct SessionManagerConfig {
    pub providers: ProviderRegistry,
    pub tools: ToolRegistry,
    pub default_agent_config: AgentConfig,
    pub compaction_policy: CompactionPolicy,
    pub hooks: Vec<Arc<dyn Hook>>,
    pub default_cwd: PathBuf,
    /// User home directory scanned for compat skill dirs (`~/.claude/skills`, `~/.agents/skills`).
    pub user_home: Option<PathBuf>,
    pub data_layout: Option<DataLayout>,
    pub plugin_config: PluginManagerConfig,
    pub event_channel_capacity: usize,
    /// Allow background title requests to the provider. Scripted turn tests can disable them.
    pub generate_session_titles: bool,
}

impl SessionManagerConfig {
    pub fn new(provider: Arc<dyn Provider>) -> Self {
        let default_agent_config = AgentConfig::default();
        let providers = ProviderRegistry::single(provider, default_agent_config.model.clone());
        Self::with_providers(providers)
    }

    pub fn with_providers(providers: ProviderRegistry) -> Self {
        let default_agent_config =
            AgentConfig { model: providers.default_model().to_string(), ..AgentConfig::default() };
        Self {
            providers,
            tools: ToolRegistry::with_builtin(),
            default_agent_config,
            compaction_policy: CompactionPolicy::default(),
            hooks: Vec::new(),
            default_cwd: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            user_home: None,
            data_layout: None,
            plugin_config: PluginManagerConfig::default(),
            event_channel_capacity: DEFAULT_EVENT_CHANNEL_CAPACITY,
            generate_session_titles: true,
        }
    }

    pub fn without_model_titles(mut self) -> Self {
        self.generate_session_titles = false;
        self
    }
}

struct ManagerInner {
    store: StoreHandle,
    config: SessionManagerConfig,
    /// Current provider registry. Replaced after provider settings are saved so new turns and
    /// sessions created before any key existed pick up the new configuration without a restart.
    providers: Arc<RwLock<ProviderRegistry>>,
    memory_plugin: Arc<BuiltinMemoryPlugin>,
    plugins: Arc<PluginManager>,
    sessions: Mutex<HashMap<SessionId, Arc<LiveSession>>>,
    title_updates: tokio::sync::Mutex<()>,
    /// Wakes service-level summary streams when a session's list entry may have changed (K-230).
    summary: broadcast::Sender<SummaryChange>,
}

/// Manages session creation, background turn execution, event persistence/fan-out, and interactive
/// control commands (`send_message`, `steer`, `send_now`, `interrupt`, `resolve_permission`,
/// `set_permission_mode`).
#[derive(Clone)]
pub struct SessionManager {
    inner: Arc<ManagerInner>,
}

impl SessionManager {
    pub(crate) fn before_write(&self, session: &SessionId, tool: &ToolCallId) -> Option<Option<String>> {
        let live =
            self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(session).cloned()?;
        live.hub
            .previews
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .find(|(id, _)| id == tool)
            .map(|(_, text)| text.clone())
    }

    pub fn home(&self) -> Option<std::path::PathBuf> {
        self.inner.config.data_layout.as_ref().map(|layout| layout.home().to_path_buf())
    }

    pub fn user_home(&self) -> Option<std::path::PathBuf> {
        self.inner.config.user_home.clone()
    }

    /// Count sessions with an active turn (including those waiting for permission or user input).
    pub fn running_session_count(&self) -> usize {
        self.inner
            .sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .filter(|live| live.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).running)
            .count()
    }

    /// IDs of loaded sessions with an in-flight automatic or manual title generation request.
    pub fn generating_title_sessions(&self) -> std::collections::HashSet<SessionId> {
        self.inner
            .sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|(_, live)| live.is_title_generating())
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Sessions with unanswered permission, question or memory requests, including idle sessions.
    pub fn attention_sessions(&self) -> std::collections::HashSet<SessionId> {
        self.inner
            .sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|(_, live)| {
                !live.approvals.list_pending().is_empty()
                    || !live.questions.list_pending().is_empty()
                    || !live.memory_proposals.list_pending().is_empty()
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Snapshot of the current provider registry.
    pub(crate) fn providers(&self) -> ProviderRegistry {
        self.inner.providers.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Replace the provider registry used by new sessions and by every loaded session from its
    /// next provider call on.
    pub fn set_providers(&self, providers: ProviderRegistry) {
        tracing::info!(
            default_model = %providers.default_spec(),
            providers = ?providers.provider_ids(),
            "reloaded provider registry"
        );
        *self.inner.providers.write().unwrap_or_else(std::sync::PoisonError::into_inner) = providers;
    }

    /// Current default provider/model spec (unconfigured/unconfigured when no key is set).
    pub fn default_model_spec(&self) -> String {
        self.providers().default_spec()
    }

    pub async fn usage_report(
        &self,
        session_id: Option<SessionId>,
        project_id: Option<ProjectId>,
    ) -> Result<UsageReport, SessionError> {
        let project_id = match (&session_id, project_id) {
            (Some(session_id), _) => {
                let sid = session_id.clone();
                let meta = self
                    .inner
                    .store
                    .call(move |store| {
                        SessionRepository::new(&store.conn).get(&sid)?.ok_or(StoreError::NotFound("session"))
                    })
                    .await?;
                meta.project_id
            }
            (None, project_id) => project_id,
        };
        let session = session_id;
        self.inner
            .store
            .call(move |store| {
                let repo = kith_store::usage_repo::UsageRepository::new(&store.conn);
                Ok(UsageReport {
                    session: session.as_ref().map(|session| repo.session_summary(session, 0)).transpose()?,
                    project: project_id.as_ref().map(|project| repo.project_summary(project, 0)).transpose()?,
                    overall: Some(repo.overall_summary(0)?),
                })
            })
            .await
            .map_err(Into::into)
    }

    pub async fn config(&self) -> Result<Config, SessionError> {
        let home = self.inner.config.data_layout.as_ref().map(|layout| layout.home().to_path_buf());
        tokio::task::spawn_blocking(move || match home {
            Some(home) => {
                crate::load_config(&home).map_err(|_| SessionError::Invalid("could not load owner settings".into()))
            }
            None => Ok(Config::default()),
        })
        .await
        .map_err(|err| SessionError::Invalid(err.to_string()))?
    }

    /// Persist owner settings. Existing sessions reload model preferences at turn start.
    ///
    /// `request.previous` must equal the stored settings; otherwise the save is rejected with a
    /// conflict and the stored file is left untouched. The provider registry is rebuilt inside the
    /// same lock whenever the outbound proxy changed, so a concurrent provider save cannot be
    /// overwritten by an older configuration.
    pub async fn save_config(&self, request: SaveConfigRequest) -> Result<Config, SessionError> {
        let home = self
            .inner
            .config
            .data_layout
            .as_ref()
            .map(|layout| layout.home().to_path_buf())
            .ok_or_else(|| SessionError::Invalid("owner settings unavailable".into()))?;
        crate::validate_proxy_url(request.config.proxy_url.as_deref())
            .map_err(|err| SessionError::Invalid(err.to_string()))?;
        let saved = request.config.clone();
        let manager = self.clone();
        tokio::task::spawn_blocking(move || {
            crate::with_config_lock(&home, || {
                let current = crate::load_config(&home)
                    .map_err(|_| SessionError::Invalid("could not load owner settings".into()))?;
                if current != request.previous {
                    return Err(SessionError::Conflict("owner settings changed; reload before saving".into()));
                }
                let proxy_changed = current.proxy_url.as_deref().map(str::trim).filter(|s| !s.is_empty())
                    != request.config.proxy_url.as_deref().map(str::trim).filter(|s| !s.is_empty());
                // Prepare before touching disk: a failed registry build leaves all settings unchanged.
                let registry = if proxy_changed {
                    Some(crate::load_provider_registry_with_config(&home, &request.config).map_err(|_| {
                        SessionError::Invalid("could not reload provider registry; owner settings not saved".into())
                    })?)
                } else {
                    None
                };
                crate::write_config(&home, &request.config)
                    .map_err(|_| SessionError::Invalid("could not save owner settings".into()))?;
                if let Some(registry) = registry {
                    manager.set_providers(registry);
                }
                Ok::<(), SessionError>(())
            })
        })
        .await
        .map_err(|err| SessionError::Invalid(err.to_string()))??;
        self.refresh_live_sandboxes().await;
        Ok(saved)
    }

    async fn refresh_live_sandboxes(&self) {
        self.sync_plugin_sandbox().await;
        let sessions: Vec<Arc<LiveSession>> = {
            let map = self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            map.values().cloned().collect()
        };
        for live in sessions {
            live.refresh_sandbox().await;
        }
    }

    /// Push the global sandbox switch and every registered project root to the plugin manager,
    /// so plugin and MCP child processes start under the same OS sandbox as `shell` (K-180).
    async fn sync_plugin_sandbox(&self) {
        let Some(layout) = self.inner.config.data_layout.as_ref() else {
            return;
        };
        let runtime = plugin_sandbox_runtime(Some(layout));
        let layout = layout.clone();
        let roots =
            self.inner.store.call(move |store| Ok(plugin_sandbox_roots(&layout, store))).await.unwrap_or_default();
        self.inner.plugins.set_sandbox(runtime, roots);
    }

    pub fn new(store: StoreHandle, config: SessionManagerConfig) -> Self {
        let memory_plugin = Arc::new(BuiltinMemoryPlugin::new(store.clone(), config.data_layout.clone()));
        let plugins_dir = config.data_layout.as_ref().map(DataLayout::plugins_dir);
        let plugins = Arc::new(PluginManager::with_config(plugins_dir, config.plugin_config.clone()));
        // Plugin child processes use the global sandbox switch and every project root (K-180).
        // `new` is sync, so read projects directly from the store file; `refresh_live_sandboxes`
        // keeps the slots current whenever settings or projects change.
        if let Some(layout) = config.data_layout.as_ref() {
            plugins.set_sandbox(plugin_sandbox_runtime(Some(layout)), plugin_sandbox_roots_sync(layout));
        }
        plugins
            .register_builtin_active(memory_plugin.manifest().clone(), Arc::clone(&memory_plugin) as Arc<dyn Plugin>);
        plugins.set_prefs(Arc::new(store.clone()));
        plugins.discover_sync();
        if tokio::runtime::Handle::try_current().is_ok() {
            let registry = Arc::clone(&plugins);
            tokio::spawn(async move { registry.sync_registry().await });
        }
        if let Err(err) = plugins.start_watching() {
            tracing::warn!(error = %err, "failed to start plugin directory watcher");
        }
        Self {
            inner: Arc::new(ManagerInner {
                store,
                providers: Arc::new(RwLock::new(config.providers.clone())),
                config,
                memory_plugin,
                plugins,
                sessions: Mutex::new(HashMap::new()),
                title_updates: tokio::sync::Mutex::new(()),
                summary: broadcast::channel(256).0,
            }),
        }
    }

    pub fn store(&self) -> &StoreHandle {
        &self.inner.store
    }

    pub fn plugins(&self) -> &Arc<PluginManager> {
        &self.inner.plugins
    }

    pub(crate) fn next_rule_id() -> Result<RuleId, SessionError> {
        let mut random = [0u8; 12];
        getrandom::fill(&mut random)
            .map_err(|err| StoreError::Io(std::io::Error::other(format!("OS RNG failed: {err}"))))?;
        let mut suffix = String::with_capacity(24);
        for byte in random {
            use std::fmt::Write as _;
            let _ = write!(suffix, "{byte:02x}");
        }
        Ok(RuleId::new(format!("r-{}-{suffix}", now_ms())))
    }

    fn next_session_id() -> Result<SessionId, SessionError> {
        let mut random = [0u8; 12];
        getrandom::fill(&mut random)
            .map_err(|err| StoreError::Io(std::io::Error::other(format!("OS RNG failed: {err}"))))?;
        let mut suffix = String::with_capacity(24);
        for byte in random {
            use std::fmt::Write as _;
            let _ = write!(suffix, "{byte:02x}");
        }
        Ok(SessionId::new(format!("s-{}-{suffix}", now_ms())))
    }

    /// Create and persist a session, then register its live runtime state.
    pub async fn create_session(&self, params: CreateSessionParams) -> Result<SessionRecord, SessionError> {
        let session_id = Self::next_session_id()?;
        let assigned = params.cwd.is_some();
        let layout = self.inner.config.data_layout.clone();
        let fallback = self.inner.config.default_cwd.clone();
        let home = self.inner.config.data_layout.as_ref().map(|layout| layout.home().to_path_buf());
        let (root, cwd, config) = tokio::task::spawn_blocking(move || {
            let cwd = match (params.cwd, layout) {
                (Some(path), _) => path,
                (None, Some(layout)) => {
                    layout.ensure_workspace_dir().map_err(|err| SessionError::Invalid(err.to_string()))?
                }
                (None, None) => fallback,
            }
            .canonicalize()
            .map_err(|err| SessionError::Invalid(err.to_string()))?;
            let root = if assigned {
                crate::project::project_root(&cwd).map_err(|err| SessionError::Invalid(err.to_string()))?
            } else {
                cwd.clone()
            };
            let config = match home {
                Some(home) => crate::load_config(&home).map_err(|err| SessionError::Invalid(err.to_string()))?,
                None => Config::default(),
            };
            Ok::<_, SessionError>((root, cwd, config))
        })
        .await
        .map_err(|err| SessionError::Invalid(err.to_string()))??;
        let permission_mode = params.permission_mode.unwrap_or(config.permissions.mode);
        let requested_model = params.model.or_else(|| config.model.default.clone());
        let (provider, bare_model, canonical_model) = self
            .providers()
            .resolve(requested_model.as_deref())
            .map_err(|err| SessionError::Invalid(err.to_string()))?;
        if !config.model.enabled(provider.id(), &bare_model, provider.id() != "commandcode") {
            return Err(SessionError::Invalid("model disabled".into()));
        }
        let root_str =
            root.to_str().ok_or_else(|| SessionError::Invalid("project path is not UTF-8".into()))?.to_owned();
        let project_name = root.file_name().and_then(|name| name.to_str()).unwrap_or(&root_str).to_owned();
        let cwd_str =
            cwd.to_str().ok_or_else(|| SessionError::Invalid("working directory is not UTF-8".into()))?.to_owned();
        let project_id = kith_protocol::ids::ProjectId::new(format!("p-{}", session_id.as_str()));
        let sid_create = session_id.clone();
        let expected_project_id = params.expected_project_id;
        let session_config = config.clone();
        let now = now_ms();
        let (meta, sandbox_override, memory_layers) = self
            .inner
            .store
            .call(move |s| {
                let tx = s.conn.unchecked_transaction()?;
                let project = assigned
                    .then(|| ProjectRepository::new(&tx).register(&project_id, &root_str, &project_name, now))
                    .transpose()?;
                if let Some(expected) = expected_project_id
                    && project.as_ref().map(|p| &p.id) != Some(&expected)
                {
                    return Err(StoreError::Invalid(format!(
                        "project root now belongs to a different project: {expected}"
                    )));
                }
                let repo = SessionRepository::new(&tx);
                repo.create(NewSessionRecord {
                    id: &sid_create,
                    project_id: project.as_ref().map(|p| &p.id),
                    parent_session_id: None,
                    subagent: None,
                    cwd: Some(&cwd_str),
                    model: Some(&canonical_model),
                    permission_mode,
                    config: session_config,
                    created_at: now,
                })?;
                let meta = repo.get(&sid_create)?.ok_or(StoreError::NotFound("session"))?;
                tx.commit()?;
                let layers =
                    kith_protocol::memory::MemoryLayers { project: meta.memory_project, global: meta.memory_global };
                Ok((meta, project.and_then(|p| p.sandbox), layers))
            })
            .await?;

        let rules = self.load_rules(meta.project_id.as_ref(), &meta.id).await?;
        let live = self.build_live_session(
            &config,
            &meta,
            provider,
            bare_model,
            LiveSessionInputs {
                messages: Vec::new(),
                project_root: root,
                resumed: false,
                rules,
                max_checkpoint_turn: 0,
                sandbox_override,
                memory_layers,
                known_artifacts: Vec::new(),
            },
        );
        {
            let mut map = self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            map.insert(session_id.clone(), live);
        }
        // A newly registered project root must reach the plugin sandbox snapshot, or plugin
        // processes started later cannot write inside it (K-180). The sessions lock is scoped
        // above so its (non-Send) guard never crosses this await.
        self.sync_plugin_sandbox().await;
        self.notify_summary(SummaryChange::list(session_id));
        Ok(meta)
    }

    /// Register a project root without creating a session (K-170).
    ///
    /// The path must be absolute (a leading `~` expands to the home directory) and an existing
    /// directory. A Git subdirectory or linked worktree registers its main worktree, the same rule
    /// as session creation. Returns the project and whether it was newly registered.
    pub async fn add_project(&self, path: &str) -> Result<(kith_protocol::model::Project, bool), SessionError> {
        let raw = path.trim();
        if raw.is_empty() {
            return Err(SessionError::Invalid("project path is empty".into()));
        }
        let expanded = expand_home(raw);
        if !expanded.is_absolute() {
            return Err(SessionError::Invalid("project path must be absolute".into()));
        }
        let root = tokio::task::spawn_blocking(move || {
            let cwd = expanded.canonicalize().map_err(|err| SessionError::Invalid(err.to_string()))?;
            crate::project::project_root(&cwd).map_err(|err| SessionError::Invalid(err.to_string()))
        })
        .await
        .map_err(|err| SessionError::Invalid(err.to_string()))??;
        let root_str =
            root.to_str().ok_or_else(|| SessionError::Invalid("project path is not UTF-8".into()))?.to_owned();
        let name = root.file_name().and_then(|name| name.to_str()).unwrap_or(&root_str).to_owned();
        let id = Self::next_project_id()?;
        let now = now_ms();
        let (project, created) = self
            .inner
            .store
            .call(move |s| {
                let repo = ProjectRepository::new(&s.conn);
                if let Some(existing) = repo.get_by_root(&root_str)? {
                    return Ok((existing, false));
                }
                repo.create(&id, &root_str, &name, now)?;
                let project = repo.get(&id)?.ok_or(StoreError::NotFound("project"))?;
                Ok((project, true))
            })
            .await
            .map_err(SessionError::from)?;
        if created {
            self.sync_plugin_sandbox().await;
        }
        Ok((project, created))
    }

    fn next_project_id() -> Result<ProjectId, SessionError> {
        let mut random = [0u8; 12];
        getrandom::fill(&mut random)
            .map_err(|err| StoreError::Io(std::io::Error::other(format!("OS RNG failed: {err}"))))?;
        let mut suffix = String::with_capacity(24);
        for byte in random {
            use std::fmt::Write as _;
            let _ = write!(suffix, "{byte:02x}");
        }
        Ok(ProjectId::new(format!("p-{}-{suffix}", now_ms())))
    }

    /// List top-level sessions, optionally filtered by project, overlaying live status.
    pub async fn list_sessions(
        &self,
        project_id: Option<ProjectId>,
        limit: usize,
    ) -> Result<Vec<SessionRecord>, SessionError> {
        self.list_sessions_with_archived(project_id, false, limit).await
    }

    pub async fn list_sessions_with_archived(
        &self,
        project_id: Option<ProjectId>,
        include_archived: bool,
        limit: usize,
    ) -> Result<Vec<SessionRecord>, SessionError> {
        let mut metas = self
            .inner
            .store
            .call(move |s| {
                SessionRepository::new(&s.conn).list_with_archived(project_id.as_ref(), include_archived, limit)
            })
            .await?;
        for meta in &mut metas {
            let sid = meta.id.clone();
            self.rewrite_unconfigured_model(&sid, &mut meta.model).await?;
        }

        let map = self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for meta in &mut metas {
            if let Some(live) = map.get(&meta.id) {
                meta.status = live.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).status;
                meta.permission_mode = current_mode(live);
            }
        }
        Ok(metas)
    }

    /// Return the canonical session snapshot (metadata, committed active-branch messages, and any
    /// currently pending permission prompts). Does not block on an in-progress turn.
    pub async fn snapshot(&self, session_id: &SessionId) -> Result<SessionSnapshot, SessionError> {
        let sid = session_id.clone();
        let (
            meta,
            messages,
            message_timestamps,
            entries,
            usage,
            project_usage,
            resolved_prompts,
            memory_anchors,
            classifier_decisions,
            todo_items,
            mut process_timings,
        ) = self
            .inner
            .store
            .call(move |s| {
                let events = s.list_events_after(&sid, 0)?;
                let mut process_timings = kith_protocol::event::timing::ProcessTimings::default();
                let mut memory_anchors = HashMap::new();
                let mut last_visible_entry = None;
                for event in &events {
                    process_timings.apply(event);
                    if let Some(entry) = kith_protocol::event::visible_message_entry(&event.event) {
                        last_visible_entry = Some(entry.clone());
                    }
                    if let AgentEvent::MemoryProposalAsked { proposal } = &event.event
                        && let Some(entry) = &last_visible_entry
                    {
                        memory_anchors.insert(proposal.id.clone(), entry.clone());
                    }
                }
                let resolved_prompts =
                    kith_protocol::event::resolved_prompts(events.iter().map(|envelope| &envelope.event));
                let classifier_decisions =
                    kith_protocol::event::classifier_decisions(events.iter().map(|envelope| &envelope.event));
                let todo_items = events.iter().rev().find_map(|envelope| match &envelope.event {
                    AgentEvent::TodoUpdated { items } => Some(items.clone()),
                    _ => None,
                });
                let meta = SessionRepository::new(&s.conn).get(&sid)?.ok_or(StoreError::NotFound("session"))?;
                let (messages, message_timestamps, entries) = match &meta.leaf_entry_id {
                    Some(leaf) => {
                        let raw = s.load_branch_entries_timed(&sid, leaf)?;
                        let (messages, timestamps) =
                            kith_core::session::rebuild_branch_timed(&raw).map_err(StoreError::Invalid)?;
                        let entries = raw.iter().map(|(entry, ts)| summarize_entry(entry, *ts)).collect();
                        (messages, timestamps, entries)
                    }
                    None => (Vec::new(), Vec::new(), Vec::new()),
                };
                let usage = kith_store::usage_repo::UsageRepository::new(&s.conn).session_summary(&sid, 0)?;
                let project_usage = meta
                    .project_id
                    .as_ref()
                    .map(|id| kith_store::usage_repo::UsageRepository::new(&s.conn).project_summary(id, 0))
                    .transpose()?
                    .unwrap_or_default();
                Ok((
                    meta,
                    messages,
                    message_timestamps,
                    entries,
                    usage,
                    project_usage,
                    resolved_prompts,
                    memory_anchors,
                    classifier_decisions,
                    todo_items,
                    process_timings,
                ))
            })
            .await?;

        let mut meta = meta;
        let sid = meta.id.clone();
        self.rewrite_unconfigured_model(&sid, &mut meta.model).await?;

        let (
            status,
            pending_permissions,
            pending_questions,
            mut pending_memory_proposals,
            live_mode,
            title_generating,
            shell_jobs,
        ) = {
            let map = self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(live) = map.get(session_id) {
                let st = live.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).status;
                let jobs = live.jobs.list();
                (
                    st,
                    live.approvals.list_pending(),
                    live.questions.list_pending(),
                    live.memory_proposals.list_pending(),
                    Some(current_mode(live)),
                    live.is_title_generating(),
                    jobs,
                )
            } else {
                (meta.status, Vec::new(), Vec::new(), Vec::new(), None, false, Vec::new())
            }
        };

        for proposal in &mut pending_memory_proposals {
            if proposal.after_entry.is_none() {
                proposal.after_entry = memory_anchors.get(&proposal.id).cloned();
            }
        }

        process_timings.now_ms = now_ms().max(process_timings.now_ms);
        Ok(SessionSnapshot {
            id: meta.id,
            project_id: meta.project_id,
            title: meta.title,
            title_generating,
            cwd: meta.cwd,
            model: meta.model,
            permission_mode: live_mode.unwrap_or(meta.permission_mode),
            status,
            leaf_entry_id: meta.leaf_entry_id,
            last_event_seq: meta.last_event_seq,
            generation: None,
            messages,
            message_timestamps,
            truncated: false,
            history_cursor: None,
            history_outline: Vec::new(),
            todo_items,
            entries,
            usage,
            project_usage,
            pending_permissions,
            pending_questions,
            pending_memory_proposals,
            resolved_prompts,
            classifier_decisions,
            process_timings,
            shell_jobs,
        })
    }

    pub async fn history_page(
        &self,
        session: &SessionId,
        leaf: EntryId,
        before: usize,
        from: Option<usize>,
    ) -> Result<kith_protocol::history::HistoryPage, SessionError> {
        let session = session.clone();
        let page = self
            .inner
            .store
            .call(move |store| {
                let (messages, timestamps) = store.load_branch_timed(&session, &leaf)?;
                if before == 0 || before > messages.len() || from.is_some_and(|target| target >= before) {
                    return Err(StoreError::Invalid("invalid history cursor".into()));
                }
                Ok(history_page(messages, timestamps, leaf, before, from))
            })
            .await?;
        Ok(page)
    }

    /// Discover skills, custom subagents, and custom slash commands visible to a project (or
    /// global-only when `project_id` is `None`). Disabled skills are filtered out.
    pub async fn extensions_for_project(
        &self,
        project_id: Option<&ProjectId>,
    ) -> Result<SessionExtensions, SessionError> {
        let project_id = project_id.cloned();
        let project_root = match project_id.clone() {
            None => None,
            Some(id) => {
                self.inner
                    .store
                    .call(move |s| {
                        let project =
                            ProjectRepository::new(&s.conn).get(&id)?.ok_or(StoreError::NotFound("project"))?;
                        Ok(Some(PathBuf::from(project.root_path)))
                    })
                    .await?
            }
        };
        let kith_home = self.home();
        let user_home = self.user_home();
        let prefs = self
            .store()
            .call(move |s| {
                let repo = kith_store::skill_prefs_repo::SkillPrefsRepository::new(&s.conn);
                Ok((
                    repo.global_overrides()?,
                    project_id.as_ref().map(|id| repo.project_overrides(id)).transpose()?.unwrap_or_default(),
                ))
            })
            .await
            .unwrap_or_default();
        tokio::task::spawn_blocking(move || {
            let mut registry =
                ExtensionRegistry::discover(kith_home.as_deref(), user_home.as_deref(), project_root.as_deref());
            registry.retain_skills(|name| {
                prefs.1.get(name).copied().or_else(|| prefs.0.get(name).copied()).unwrap_or(true)
            });
            registry.summary()
        })
        .await
        .map_err(|err| SessionError::Invalid(err.to_string()))
    }

    /// Discover skills, custom subagents, and custom slash commands visible to `session_id` (K-141).
    pub async fn session_extensions(&self, session_id: &SessionId) -> Result<SessionExtensions, SessionError> {
        let sid = session_id.clone();
        let project_id = self
            .inner
            .store
            .call(move |s| {
                let meta = SessionRepository::new(&s.conn).get(&sid)?.ok_or(StoreError::NotFound("session"))?;
                Ok(meta.project_id)
            })
            .await?;
        self.extensions_for_project(project_id.as_ref()).await
    }

    async fn expand_user_prompt(&self, live: &LiveSession, text: String) -> String {
        if !text.trim_start().starts_with('/') {
            return text;
        }
        let kith_home = self.home();
        let user_home = self.user_home();
        let project_id = live.project_id.clone();
        let project_root = live.project_id.as_ref().map(|_| live.project_root.clone());
        let prefs = self
            .store()
            .call(move |s| {
                let repo = kith_store::skill_prefs_repo::SkillPrefsRepository::new(&s.conn);
                Ok((
                    repo.global_overrides()?,
                    project_id.as_ref().map(|id| repo.project_overrides(id)).transpose()?.unwrap_or_default(),
                ))
            })
            .await
            .unwrap_or_default();
        let input = text.clone();
        tokio::task::spawn_blocking(move || {
            let mut reg =
                ExtensionRegistry::discover(kith_home.as_deref(), user_home.as_deref(), project_root.as_deref());
            reg.retain_skills(|name| prefs.1.get(name).copied().or_else(|| prefs.0.get(name).copied()).unwrap_or(true));
            reg.expand_slash_command(&input).map(|expanded| expanded.prompt).unwrap_or(input)
        })
        .await
        .unwrap_or(text)
    }

    /// Submit a user message. Starts a background turn immediately when the session is idle, or
    /// persists it in the follow-up queue when a turn is already running (L4).
    pub async fn send_message(&self, session_id: &SessionId, text: String) -> Result<SendDisposition, SessionError> {
        self.send_with_mode(session_id, text, BusyMode::FollowUp).await
    }

    pub async fn send_with_mode(
        &self,
        session_id: &SessionId,
        text: String,
        mode: BusyMode,
    ) -> Result<SendDisposition, SessionError> {
        self.send_with_mode_and_images(session_id, text, Vec::new(), mode).await
    }

    pub async fn send_with_mode_and_images(
        &self,
        session_id: &SessionId,
        text: String,
        images: Vec<ImageAttachment>,
        mode: BusyMode,
    ) -> Result<SendDisposition, SessionError> {
        let live = self.get_or_load(session_id).await?;
        let text = self.expand_user_prompt(&live, text).await;
        let prompt = UserPrompt { text, images };

        let started_now = {
            let mut ctrl = live.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !ctrl.running {
                ctrl.running = true;
                ctrl.set_status(&live.store, &live.id, SessionStatus::Running);
                true
            } else {
                false
            }
        };
        if started_now {
            spawn_turn_runner(self.clone(), live, Some(prompt));
            return Ok(SendDisposition::Started);
        }

        self.enqueue(live, prompt, mode).await
    }

    pub async fn steer(&self, session_id: &SessionId, text: String) -> Result<SendDisposition, SessionError> {
        let live = self.get_or_load(session_id).await?;
        let text = self.expand_user_prompt(&live, text).await;
        self.enqueue(live, UserPrompt { text, images: Vec::new() }, BusyMode::Steer).await
    }

    pub async fn send_now(&self, session_id: &SessionId, text: String) -> Result<SendDisposition, SessionError> {
        let live = self.get_or_load(session_id).await?;
        let text = self.expand_user_prompt(&live, text).await;
        self.enqueue(live, UserPrompt { text, images: Vec::new() }, BusyMode::SendNow).await
    }

    async fn enqueue(
        &self,
        live: Arc<LiveSession>,
        prompt: UserPrompt,
        mode: BusyMode,
    ) -> Result<SendDisposition, SessionError> {
        let kind = match mode {
            BusyMode::Steer | BusyMode::SendNow => QueuedKind::Steer,
            BusyMode::FollowUp => QueuedKind::FollowUp,
        };
        let sid = live.id.clone();
        let control = live.control.clone();
        live.store
            .call(move |s| {
                s.enqueue_message(&sid, kind, &prompt.text, &prompt.images, now_ms())?;
                if mode == BusyMode::SendNow {
                    cancel_active(&control);
                }
                Ok(())
            })
            .await?;
        Ok(self.resume_queue(live))
    }

    pub async fn list_queued(&self, id: &SessionId) -> Result<Vec<QueuedMessage>, SessionError> {
        let sid = id.clone();
        Ok(self
            .inner
            .store
            .call(move |s| {
                SessionRepository::new(&s.conn).get(&sid)?.ok_or(StoreError::NotFound("session"))?;
                s.list_queued(&sid)
            })
            .await?)
    }

    pub async fn update_queued(&self, id: &SessionId, row: i64, action: QueueAction) -> Result<(), SessionError> {
        let live = self.get_or_load(id).await?;
        let action = match action {
            QueueAction::Edit { text } if text.trim().is_empty() => {
                return Err(SessionError::Invalid("message text must not be empty".into()));
            }
            QueueAction::Edit { text } => QueueAction::Edit { text: self.expand_user_prompt(&live, text).await },
            other => other,
        };
        let now = action == QueueAction::SendNow;
        let sid = id.clone();
        let control = live.control.clone();
        live.store
            .call(move |s| {
                s.update_queued(&sid, row, action)?;
                if now {
                    cancel_active(&control);
                }
                Ok(())
            })
            .await?;
        if now {
            self.resume_queue(live);
        }
        Ok(())
    }

    // The previous runner may have finished while the store was writing the message.
    fn resume_queue(&self, live: Arc<LiveSession>) -> SendDisposition {
        {
            let mut ctrl = live.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if ctrl.running {
                return SendDisposition::Queued;
            }
            ctrl.running = true;
            ctrl.set_status(&live.store, &live.id, SessionStatus::Running);
        }
        spawn_turn_runner(self.clone(), live, None);
        SendDisposition::Started
    }

    /// Cancel the active turn for `session_id`, including any in-flight permission prompt. Returns
    /// `true` if a running turn was signalled.
    pub async fn interrupt(&self, session_id: &SessionId) -> Result<bool, SessionError> {
        let live = self.get_or_load(session_id).await?;
        let ctrl = live.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(cancel) = &ctrl.active_cancel {
            cancel.cancel();
            return Ok(true);
        }
        Ok(false)
    }

    async fn load_rules(&self, project: Option<&ProjectId>, session: &SessionId) -> Result<Vec<Rule>, SessionError> {
        let project = project.cloned();
        let session = session.clone();
        let rules = self
            .inner
            .store
            .call(move |store| PermissionRuleRepository::new(&store.conn).list_for_session(project.as_ref(), &session))
            .await?;
        Ok(rules.into_iter().map(|rule| Rule::new(rule.effect, rule.scope, &rule.action, &rule.resource)).collect())
    }

    pub async fn select_model(
        &self,
        session_id: &SessionId,
        provider: String,
        model: String,
    ) -> Result<(), SessionError> {
        if provider.is_empty() || provider.contains('/') || !kith_protocol::provider::is_valid_model_id(&model) {
            return Err(SessionError::Invalid("invalid model".into()));
        }
        let spec = format!("{provider}/{model}");
        let (adapter, _, _) =
            self.providers().resolve(Some(&spec)).map_err(|e| SessionError::Invalid(e.to_string()))?;
        let prefs = self.config().await?.model;
        if !prefs.enabled(&provider, &model, provider != "commandcode") {
            return Err(SessionError::Invalid("model disabled".into()));
        }
        let live = self.get_or_load(session_id).await?;
        let mut selection = live.selection.lock().await;
        if live.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).running {
            return Err(SessionError::Busy("session"));
        }
        let id = session_id.clone();
        let saved = spec.clone();
        self.inner.store.call(move |s| s.set_session_model(&id, &saved, now_ms())).await?;
        let provider = RegistryProvider { registry: Arc::clone(&self.inner.providers), spec, fallback: adapter };
        *selection = Some((Arc::new(provider), model));
        Ok(())
    }

    pub async fn rename_session(&self, session_id: &SessionId, title: String) -> Result<(), SessionError> {
        let title = title.trim();
        if title.is_empty() || title.chars().count() > 200 {
            return Err(SessionError::Invalid("session title must be 1-200 characters".into()));
        }
        let _guard = self.inner.title_updates.lock().await;
        let live =
            self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(session_id).cloned();
        if let Some(live) = &live {
            live.title_revision.fetch_add(1, Ordering::AcqRel);
        }
        let sid = session_id.clone();
        let title = title.to_string();
        let saved = title.clone();
        let now = now_ms();
        let changed = self.inner.store.call(move |s| SessionRepository::new(&s.conn).rename(&sid, &saved, now)).await?;
        if !changed {
            return Err(SessionError::NotFound("session"));
        }
        if let Some(live) = live {
            let was_generating = live.title_generating_revision.swap(0, Ordering::AcqRel) != 0;
            live.hub.emit(AgentEvent::SessionTitleUpdated { title });
            if was_generating {
                live.hub.emit(AgentEvent::SessionTitleGenerating { generating: false });
            }
        } else {
            self.notify_summary(SummaryChange {
                session_id: session_id.clone(),
                kind: SummaryChangeKind::Title,
                stop_reason: None,
            });
        }
        Ok(())
    }

    pub async fn set_session_archived(&self, session_id: &SessionId, archived: bool) -> Result<(), SessionError> {
        let sid = session_id.clone();
        let now = now_ms();
        let archived_at = archived.then_some(now);
        let changed = self
            .inner
            .store
            .call(move |s| SessionRepository::new(&s.conn).set_archived(&sid, archived_at, now))
            .await?;
        if !changed {
            return Err(SessionError::NotFound("session"));
        }
        self.notify_summary(SummaryChange::list(session_id.clone()));
        Ok(())
    }

    pub async fn set_session_pinned(&self, session_id: &SessionId, pinned: bool) -> Result<(), SessionError> {
        let sid = session_id.clone();
        let pinned_at = pinned.then_some(now_ms());
        let changed =
            self.inner.store.call(move |s| SessionRepository::new(&s.conn).set_pinned(&sid, pinned_at)).await?;
        if !changed {
            return Err(SessionError::NotFound("session"));
        }
        self.notify_summary(SummaryChange::list(session_id.clone()));
        Ok(())
    }

    pub async fn delete_session(&self, session_id: &SessionId) -> Result<(), SessionError> {
        {
            let ctrl = {
                let map = self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                map.get(session_id)
                    .map(|live| live.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).running)
            };
            if ctrl == Some(true) {
                return Err(SessionError::Invalid("interrupt the session before deleting it".into()));
            }
        }
        let sid = session_id.clone();
        let deleted_project = self
            .inner
            .store
            .call(move |s| {
                let repo = SessionRepository::new(&s.conn);
                let project_id = repo.get(&sid)?.map(|meta| meta.project_id);
                let deleted = repo.delete(&sid)?;
                Ok(deleted.then_some(project_id.flatten()))
            })
            .await?;
        let Some(project_id) = deleted_project else {
            return Err(SessionError::NotFound("session"));
        };
        let mut map = self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        map.remove(session_id);
        drop(map);
        if let Some(layout) = &self.inner.config.data_layout
            && let Ok(log_path) = layout.session_shell_log(project_id.as_ref(), session_id)
        {
            let _ = std::fs::remove_file(&log_path);
            if let Some(parent) = log_path.parent() {
                // Only removes the per-session directory when empty; never touches sibling/forked sessions.
                let _ = std::fs::remove_dir(parent);
            }
        }
        self.notify_summary(SummaryChange::list(session_id.clone()));
        Ok(())
    }

    pub async fn delete_project(&self, project_id: &ProjectId) -> Result<(), SessionError> {
        let pid = project_id.clone();
        let candidate_ids = self.inner.store.call(move |s| ProjectRepository::new(&s.conn).session_ids(&pid)).await?;
        {
            let map = self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let any_running = candidate_ids.iter().any(|sid| {
                map.get(sid)
                    .is_some_and(|live| live.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).running)
            });
            if any_running {
                return Err(SessionError::Invalid(
                    "interrupt running sessions in this project before removing it".into(),
                ));
            }
        }
        let pid = project_id.clone();
        let root_path =
            self.inner.store.call(move |s| Ok(ProjectRepository::new(&s.conn).get(&pid)?.map(|p| p.root_path))).await?;
        let pid = project_id.clone();
        let Some(deleted_sessions) =
            self.inner.store.call(move |s| ProjectRepository::new(&s.conn).delete(&pid)).await?
        else {
            return Err(SessionError::NotFound("project"));
        };
        if let Some(root_path) = root_path {
            self.inner.plugins.stop_stdio_for_cwd(std::path::Path::new(&root_path), None).await;
        }
        {
            let mut map = self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for sid in &deleted_sessions {
                map.remove(sid);
            }
        }
        if let Some(layout) = &self.inner.config.data_layout
            && let Ok(dir) = layout.project_dir(project_id)
        {
            let _ = std::fs::remove_dir_all(dir);
        }
        // The removed root must leave the plugin sandbox snapshot too.
        self.sync_plugin_sandbox().await;
        Ok(())
    }

    /// Answer a pending permission prompt for `session_id`.
    pub async fn resolve_permission(
        &self,
        session_id: &SessionId,
        request_id: &PermissionRequestId,
        reply: PermissionReply,
    ) -> Result<(), SessionError> {
        let live = self.get_or_load(session_id).await?;
        let pending = {
            let approvals = live.approvals.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            approvals.get(request_id).map(|approval| approval.request.clone())
        };
        if let Some(request) = pending
            && let PermissionReply::AllowAlways { rule_scope, pattern } = &reply
        {
            let session = session_id.clone();
            let meta = self
                .inner
                .store
                .call(move |store| {
                    SessionRepository::new(&store.conn).get(&session)?.ok_or(StoreError::NotFound("session"))
                })
                .await?;
            let (scope, scope_id) = match rule_scope {
                RuleScope::Global => (RuleScope::Global, None),
                RuleScope::Project => (
                    RuleScope::Project,
                    Some(
                        meta.project_id
                            .ok_or_else(|| SessionError::Invalid("session has no project".into()))?
                            .as_str()
                            .to_owned(),
                    ),
                ),
                RuleScope::Session => (RuleScope::Session, Some(session_id.as_str().to_owned())),
            };
            let id = Self::next_rule_id()?;
            let action = request.action;
            let resource = pattern.clone();
            self.inner
                .store
                .call(move |store| {
                    PermissionRuleRepository::new(&store.conn).insert(NewPermissionRule {
                        id: &id,
                        scope,
                        scope_id: scope_id.as_deref(),
                        effect: Effect::Allow,
                        action: &action,
                        resource: &resource,
                        origin: "user",
                        created_at: now_ms(),
                    })?;
                    Ok(())
                })
                .await?;
        }

        live.approvals.resolve(request_id, reply)
    }

    /// Answer an active `ask_user` question waiting on `session_id`.
    pub async fn answer_question(
        &self,
        session_id: &SessionId,
        question_id: &QuestionId,
        answer: String,
    ) -> Result<(), SessionError> {
        let sid = session_id.clone();
        self.inner
            .store
            .call(move |s| SessionRepository::new(&s.conn).get(&sid)?.ok_or(StoreError::NotFound("session")))
            .await?;

        let live = {
            let map = self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            map.get(session_id).cloned()
        };
        let Some(live) = live else {
            return Err(SessionError::NotFound("question"));
        };
        live.questions.answer(question_id, answer)
    }

    /// Accept or decline a pending memory proposal.
    pub async fn resolve_memory_proposal(
        &self,
        session_id: &SessionId,
        proposal_id: &str,
        accepted: bool,
    ) -> Result<(), SessionError> {
        let sid = session_id.clone();
        self.inner
            .store
            .call(move |s| SessionRepository::new(&s.conn).get(&sid)?.ok_or(StoreError::NotFound("session")))
            .await?;
        let live = {
            let map = self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            map.get(session_id).cloned()
        };
        let Some(live) = live else {
            return Err(SessionError::NotFound("memory proposal"));
        };
        live.memory_proposals.answer(proposal_id, accepted)
    }

    /// Manually compact `session_id`'s active history into a summary entry (K-139).
    ///
    /// Rejects compaction while a turn is actively running on the session.
    pub async fn compact_session(&self, session_id: &SessionId) -> Result<CompactOutcome, SessionError> {
        let live = self.get_or_load(session_id).await?;
        live.begin_exclusive("cannot compact while a turn is running").await?;

        struct CompactGuard<'a>(&'a LiveSession);
        impl Drop for CompactGuard<'_> {
            fn drop(&mut self) {
                let mut ctrl = self.0.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                ctrl.running = false;
                ctrl.set_status(&self.0.store, &self.0.id, SessionStatus::Idle);
                drop(ctrl);
                self.0.idle_notify.notify_waiters();
            }
        }
        let _guard = CompactGuard(&live);

        let mut state = live.state.lock().await;
        let turn = live.turn_agent(&mut state, false).await;
        match turn.agent.compact_now(&mut state).await {
            Ok(Some((tokens_before, tokens_after))) => {
                Ok(CompactOutcome { session_id: session_id.clone(), compacted: true, tokens_before, tokens_after })
            }
            Ok(None) => Ok(CompactOutcome {
                session_id: session_id.clone(),
                compacted: false,
                tokens_before: 0,
                tokens_after: 0,
            }),
            Err(err) => Err(SessionError::Invalid(err.to_string())),
        }
    }

    /// List active (unrestored) per-turn file checkpoints for `session_id`, newest first (K-140).
    pub async fn list_checkpoints(&self, session_id: &SessionId) -> Result<Vec<CheckpointSummary>, SessionError> {
        let sid = session_id.clone();
        self.inner
            .store
            .call(move |s| {
                SessionRepository::new(&s.conn).get(&sid)?.ok_or(StoreError::NotFound("session"))?;
                kith_store::checkpoint_repo::CheckpointRepository::new(&s.conn).list_active(&sid)
            })
            .await
            .map_err(Into::into)
    }

    /// Background shell jobs of a session, with their recent output (K-179). Read-only and
    /// in-memory only: a non-resident session reports no jobs instead of being loaded.
    pub async fn list_shell_jobs(
        &self,
        session_id: &SessionId,
    ) -> Result<Vec<kith_protocol::event::ShellJobView>, SessionError> {
        Ok(self.resident(session_id).map_or_else(Vec::new, |live| live.jobs.list()))
    }

    /// Stop one running subagent of a session (K-213). Returns whether such a subagent was running.
    pub async fn stop_subagent(&self, session_id: &SessionId, child: &SessionId) -> Result<bool, SessionError> {
        let live = self.get_or_load(session_id).await?;
        Ok(live.subagents.stop(child))
    }

    /// Running subagent tasks of a session (K-213): children currently registered as running.
    /// Read-only and in-memory only, like `list_shell_jobs`.
    pub async fn list_subagent_tasks(
        &self,
        session_id: &SessionId,
    ) -> Result<Vec<kith_protocol::event::SubagentTask>, SessionError> {
        let Some(live) = self.resident(session_id) else {
            return Ok(Vec::new());
        };
        let running = live.subagents.running_with_tool_calls();
        if running.is_empty() {
            return Ok(Vec::new());
        }
        let sid = session_id.clone();
        let rows = self
            .inner
            .store
            .call(move |store| {
                let repo = SessionRepository::new(&store.conn);
                let mut out = Vec::new();
                for (child, tool_call_id) in &running {
                    let Some(row) = repo.get(child)? else { continue };
                    if row.parent_session_id.as_ref() != Some(&sid) {
                        continue;
                    }
                    out.push((
                        child.clone(),
                        tool_call_id.clone(),
                        row.subagent.unwrap_or_else(|| "general".into()),
                        row.created_at,
                    ));
                }
                Ok(out)
            })
            .await?;
        let mut tasks = Vec::new();
        for (child, tool_call_id, name, created_at) in rows {
            // The delegation prompt is the child's first user message.
            let task = self.child_first_prompt(&child).await;
            tasks.push(kith_protocol::event::SubagentTask { child, name, task, tool_call_id, started_at: created_at });
        }
        Ok(tasks)
    }

    /// First user message of a child session (its delegation prompt), when persisted.
    async fn child_first_prompt(&self, child: &SessionId) -> String {
        let child = child.clone();
        self.inner
            .store
            .call(move |store| {
                let repo = SessionRepository::new(&store.conn);
                let Some(row) = repo.get(&child)? else { return Ok(String::new()) };
                let Some(leaf) = row.leaf_entry_id else { return Ok(String::new()) };
                let messages = store.load_branch(&child, &leaf)?;
                Ok(messages
                    .into_iter()
                    .find(|m| m.role == kith_protocol::message::Role::User)
                    .map(|m| m.text())
                    .unwrap_or_default())
            })
            .await
            .unwrap_or_default()
    }

    /// Process and result of one subagent child session, for the task detail tab (K-213).
    pub async fn subagent_detail(
        &self,
        session_id: &SessionId,
        child: &SessionId,
    ) -> Result<kith_protocol::event::SubagentDetail, SessionError> {
        let sid = session_id.clone();
        let child_id = child.clone();
        let detail = self
            .inner
            .store
            .call(move |store| {
                let repo = SessionRepository::new(&store.conn);
                let Some(row) = repo.get(&child_id)? else { return Ok(None) };
                if row.parent_session_id.as_ref() != Some(&sid) {
                    return Ok(None);
                }
                let (messages, timestamps) = match &row.leaf_entry_id {
                    Some(leaf) => {
                        let raw = store.load_branch_entries_timed(&child_id, leaf)?;
                        let (messages, timestamps) =
                            kith_core::session::rebuild_branch_timed(&raw).map_err(StoreError::Invalid)?;
                        (messages, timestamps)
                    }
                    None => (Vec::new(), Vec::new()),
                };
                // Child sessions have no event log of their own; the parent records how the
                // `task` call ended (K-213).
                let stop_reason = store.list_events_after(&sid, 0)?.into_iter().rev().find_map(|env| match env.event {
                    AgentEvent::ItemCompleted {
                        item: kith_protocol::event::ItemDone::Subagent { child, tool_call_id, stop_reason, .. },
                        ..
                    } if child == child_id && tool_call_id.is_some() => stop_reason,
                    _ => None,
                });
                let summary = messages
                    .iter()
                    .rev()
                    .find(|m| m.role == kith_protocol::message::Role::Assistant && !m.text().is_empty())
                    .map(|m| m.text());
                let task = messages
                    .iter()
                    .find(|m| m.role == kith_protocol::message::Role::User)
                    .map(|m| m.text())
                    .unwrap_or_default();
                Ok(Some(kith_protocol::event::SubagentDetail {
                    child: child_id.clone(),
                    parent: sid.clone(),
                    name: row.subagent.unwrap_or_else(|| "general".into()),
                    task,
                    message_timestamps: timestamps,
                    messages,
                    summary,
                    stop_reason,
                }))
            })
            .await?;
        detail.ok_or(SessionError::NotFound("subagent"))
    }

    /// Stop one background shell job of a session (K-213). Returns its final state.
    pub async fn stop_shell_job(
        &self,
        session_id: &SessionId,
        job_id: &str,
    ) -> Result<kith_protocol::event::ShellJob, SessionError> {
        let live = self.get_or_load(session_id).await?;
        let Some(slot) = live.jobs.slot_of(job_id) else {
            return Err(SessionError::NotFound("job"));
        };
        live.jobs.stop_slot(&slot, kith_tools::jobs::JOB_STOP_GRACE).await;
        Ok(slot.meta())
    }

    /// Preview (`dry_run = true`) or apply (`dry_run = false`) a file checkpoint restore to the
    /// state immediately before `checkpoint_id`'s turn (K-140).
    ///
    /// Never overwrites external user edits: if any affected file differs from the agent's last
    /// recorded write, returns `applied = false` with the full conflict list without writing disk.
    pub async fn restore_checkpoint(
        &self,
        session_id: &SessionId,
        checkpoint_id: &CheckpointId,
        dry_run: bool,
    ) -> Result<RestoreCheckpointResult, SessionError> {
        let live = self.get_or_load(session_id).await?;

        struct RestoreGuard<'a>(&'a LiveSession);
        impl Drop for RestoreGuard<'_> {
            fn drop(&mut self) {
                let mut ctrl = self.0.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                ctrl.running = false;
                ctrl.set_status(&self.0.store, &self.0.id, SessionStatus::Idle);
                drop(ctrl);
                self.0.idle_notify.notify_waiters();
            }
        }

        let _guard = if !dry_run {
            live.begin_exclusive("cannot restore checkpoint while a turn is running").await?;
            Some(RestoreGuard(&live))
        } else {
            None
        };

        let plan = self.plan_checkpoint_restore(session_id, checkpoint_id).await?;

        if dry_run || !plan.conflicts.is_empty() {
            return Ok(plan.to_result(dry_run, false));
        }

        let state = live.state.lock().await;
        let restored_paths: Vec<PathBuf> = plan.actions.iter().map(|a| a.path.clone()).collect();
        let plan_for_apply = plan.clone();
        let undo = tokio::task::spawn_blocking(move || apply_restore_with_undo(&plan_for_apply))
            .await
            .map_err(|err| SessionError::Invalid(err.to_string()))?
            .map_err(|err| SessionError::Invalid(format!("failed to restore files: {err}")))?;

        for path in &restored_paths {
            state.read_tracker.clear_path(path);
        }
        drop(state);

        let sid = session_id.clone();
        let cid = checkpoint_id.clone();
        let now = now_ms();
        if let Err(err) = self
            .inner
            .store
            .call(move |s| {
                kith_store::checkpoint_repo::CheckpointRepository::new(&s.conn).mark_restored_from(&sid, &cid, now)
            })
            .await
        {
            let _ = tokio::task::spawn_blocking(move || undo.rollback()).await;
            return Err(err.into());
        }

        Ok(plan.to_result(false, true))
    }

    async fn plan_checkpoint_restore(
        &self,
        session_id: &SessionId,
        checkpoint_id: &CheckpointId,
    ) -> Result<RestorePlan, SessionError> {
        let sid = session_id.clone();
        let cid = checkpoint_id.clone();
        let records = self
            .inner
            .store
            .call(move |s| kith_store::checkpoint_repo::CheckpointRepository::new(&s.conn).load_active_from(&sid, &cid))
            .await?
            .ok_or(SessionError::NotFound("checkpoint"))?;

        let repo_dir = {
            let sid = session_id.clone();
            self.inner
                .store
                .call(move |s| {
                    let meta = SessionRepository::new(&s.conn).get(&sid)?.ok_or(StoreError::NotFound("session"))?;
                    Ok(meta.cwd.map(PathBuf::from))
                })
                .await?
                .unwrap_or_else(|| self.inner.config.default_cwd.clone())
        };

        tokio::task::spawn_blocking(move || {
            let staged = staged_git_files(&repo_dir);
            plan_restore(&records, &staged)
        })
        .await
        .map_err(|err| SessionError::Invalid(err.to_string()))?
        .ok_or(SessionError::NotFound("checkpoint"))
    }

    /// Rewind `session_id`'s active branch to before `entry_id` (preserving the old branch in
    /// SQLite) and immediately send the edited prompt text with the original image attachments.
    pub async fn edit_message(
        &self,
        session_id: &SessionId,
        entry_id: EntryId,
        text: String,
    ) -> Result<SendDisposition, SessionError> {
        self.edit_message_with_restore(session_id, entry_id, text, None).await
    }

    /// Rewind `session_id`'s active branch to before `entry_id`, optionally restoring a checkpoint
    /// atomically under the same exclusive turn lock, and immediately send the edited prompt text.
    ///
    /// When `restore_checkpoint` is `Some`, both the edit target and the checkpoint restore plan
    /// are validated before any file on disk or SQLite row is modified.
    pub async fn edit_message_with_restore(
        &self,
        session_id: &SessionId,
        entry_id: EntryId,
        text: String,
        restore_checkpoint: Option<CheckpointId>,
    ) -> Result<SendDisposition, SessionError> {
        let live = self.get_or_load(session_id).await?;

        struct EditGuard<'a> {
            live: &'a LiveSession,
            armed: bool,
        }
        impl Drop for EditGuard<'_> {
            fn drop(&mut self) {
                if !self.armed {
                    return;
                }
                let mut ctrl = self.live.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                ctrl.running = false;
                ctrl.set_status(&self.live.store, &self.live.id, SessionStatus::Idle);
                drop(ctrl);
                self.live.idle_notify.notify_waiters();
            }
        }

        live.begin_exclusive("cannot edit message while a turn is running").await?;
        let mut guard = EditGuard { live: &live, armed: true };

        let require_images = text.trim().is_empty();
        let now = now_ms();

        // When restoring a checkpoint together with editing, validate both the edit target and
        // the restore plan before touching disk or SQLite.
        let restore_undo = if let Some(cid) = restore_checkpoint.as_ref() {
            let sid_validate = session_id.clone();
            let eid_validate = entry_id.clone();
            self.inner
                .store
                .call(move |s| s.validate_rewind_before(&sid_validate, &eid_validate, require_images))
                .await?;

            let plan = self.plan_checkpoint_restore(session_id, cid).await?;
            if !plan.conflicts.is_empty() {
                return Err(SessionError::Invalid(
                    "cannot restore checkpoint: one or more files have external changes".into(),
                ));
            }

            let state_guard = live.state.lock().await;
            let plan_for_apply = plan.clone();
            let undo = tokio::task::spawn_blocking(move || apply_restore_with_undo(&plan_for_apply))
                .await
                .map_err(|err| SessionError::Invalid(err.to_string()))?
                .map_err(|err| SessionError::Invalid(format!("failed to restore files: {err}")))?;
            drop(state_guard);
            Some(undo)
        } else {
            None
        };

        let sid = session_id.clone();
        let cid_for_tx = restore_checkpoint.clone();
        let (new_leaf, rebuilt_messages, original_images) = match self
            .inner
            .store
            .call(move |s| {
                s.rewind_session_before_with_restore(&sid, &entry_id, require_images, cid_for_tx.as_ref(), now)
            })
            .await
        {
            Ok(rewound) => rewound,
            Err(err) => {
                if let Some(undo) = restore_undo {
                    let _ = tokio::task::spawn_blocking(move || undo.rollback()).await;
                }
                return Err(err.into());
            }
        };

        {
            let mut state = live.state.lock().await;
            state.leaf = new_leaf;
            let user_turns =
                rebuilt_messages.iter().filter(|m| kith_protocol::history::is_user_prompt(m)).count() as u32;
            state.turn = state.turn.max(user_turns);
            state.messages = rebuilt_messages;
            // Rebuild in-memory checklist from the remaining branch and reset read-file tracking
            // so discarded-branch state does not leak into the new turn.
            let restored_todos = kith_core::session::restore_todo_list(&state.messages);
            state.todo_list.replace(restored_todos);
            state.read_tracker.clear();
        }

        let expanded = self.expand_user_prompt(&live, text).await;
        let prompt = UserPrompt { text: expanded, images: original_images };

        guard.armed = false;
        drop(guard);
        {
            let mut ctrl = live.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            ctrl.running = true;
            ctrl.set_status(&live.store, &live.id, SessionStatus::Running);
        }
        // Tell connected and reconnecting clients on this session to reload the rewound branch
        // before the new turn streams in. Durable so clients resuming via Last-Event-ID also see it.
        live.hub.emit(AgentEvent::SessionRewound);
        self.notify_summary(SummaryChange::list(session_id.clone()));
        spawn_turn_runner(self.clone(), live, Some(prompt));
        Ok(SendDisposition::Started)
    }

    /// Fork `session_id` at `from_entry` (or its current leaf when `None`), returning the new
    /// independent session's metadata (K-139).
    ///
    /// `before` clones the history before `from_entry` instead of through it.
    pub async fn fork_session(
        &self,
        session_id: &SessionId,
        from_entry: Option<EntryId>,
        before: bool,
    ) -> Result<SessionRecord, SessionError> {
        let source_id = session_id.clone();
        let new_id = Self::next_session_id()?;
        let now = now_ms();
        let meta = self
            .inner
            .store
            .call(move |s| s.fork_session(&source_id, from_entry.as_ref(), before, &new_id, now))
            .await?;
        self.notify_summary(SummaryChange::list(meta.id.clone()));
        Ok(meta)
    }

    /// Switch the session's permission mode. A child session cannot become looser than its parent.
    /// The new mode applies to the next permission check, including a turn that is already running.
    pub async fn set_permission_mode(
        &self,
        session_id: &SessionId,
        requested: PermissionMode,
    ) -> Result<PermissionMode, SessionError> {
        let live = self.get_or_load(session_id).await?;
        let effective = self.effective_mode(session_id, requested).await?;
        let current = current_mode(&live);
        if effective == current {
            if let Ok(mut state) = live.state.try_lock() {
                flush_pending_modes(&live, &mut state).await?;
            }
            return Ok(effective);
        }

        set_mode_slot(&live, effective);
        let sid = session_id.clone();
        let now = now_ms();
        if let Err(err) = self.inner.store.call(move |s| s.set_session_permission_mode(&sid, effective, now)).await {
            set_mode_slot(&live, current);
            return Err(err.into());
        }

        record_mode_entry(&live, EntryKind::ModeChange(effective)).await?;
        Ok(effective)
    }

    /// Set or clear a project's sandbox override. `Inherit` follows the global switch.
    pub async fn set_project_sandbox(
        &self,
        project_id: &ProjectId,
        setting: kith_protocol::config::ProjectSandboxSetting,
    ) -> Result<kith_protocol::model::Project, SessionError> {
        let pid = project_id.clone();
        let value = setting.override_value();
        let project = self
            .inner
            .store
            .call(move |s| {
                let repo = ProjectRepository::new(&s.conn);
                if !repo.set_sandbox_override(&pid, value)? {
                    return Err(StoreError::NotFound("project"));
                }
                repo.get(&pid)?.ok_or(StoreError::NotFound("project"))
            })
            .await?;
        self.refresh_live_sandboxes().await;
        Ok(project)
    }

    /// Turn a project's memory layer on or off. Running sessions keep the layers they started with.
    pub async fn set_project_memory_enabled(
        &self,
        project_id: &ProjectId,
        enabled: bool,
    ) -> Result<kith_protocol::model::Project, SessionError> {
        let pid = project_id.clone();
        self.inner
            .store
            .call(move |s| {
                let repo = ProjectRepository::new(&s.conn);
                if !repo.set_memory_enabled(&pid, enabled)? {
                    return Err(StoreError::NotFound("project"));
                }
                repo.get(&pid)?.ok_or(StoreError::NotFound("project"))
            })
            .await
            .map_err(SessionError::from)
    }

    /// Set or clear whether a project uses the global memory layer.
    pub async fn set_project_use_global_memory(
        &self,
        project_id: &ProjectId,
        value: Option<bool>,
    ) -> Result<kith_protocol::model::Project, SessionError> {
        let pid = project_id.clone();
        self.inner
            .store
            .call(move |s| {
                let repo = ProjectRepository::new(&s.conn);
                if !repo.set_use_global_memory(&pid, value)? {
                    return Err(StoreError::NotFound("project"));
                }
                repo.get(&pid)?.ok_or(StoreError::NotFound("project"))
            })
            .await
            .map_err(SessionError::from)
    }

    /// Pin or unpin a project without changing `last_used_at`.
    pub async fn set_project_pinned(
        &self,
        project_id: &ProjectId,
        pinned: bool,
    ) -> Result<kith_protocol::model::Project, SessionError> {
        let pid = project_id.clone();
        let pinned_at = pinned.then_some(now_ms());
        let project = self
            .inner
            .store
            .call(move |s| {
                let repo = ProjectRepository::new(&s.conn);
                if !repo.set_pinned(&pid, pinned_at)? {
                    return Err(StoreError::NotFound("project"));
                }
                repo.get(&pid)?.ok_or(StoreError::NotFound("project"))
            })
            .await?;
        self.notify_summary(SummaryChange::list(SessionId::new("")));
        Ok(project)
    }

    /// What the next turn would send to the model: tool schemas, system prompt sections, skills,
    /// effective plugins, and rough token counts (K-158). Plugins that are effective but not
    /// running yet are listed with `running = false` and contribute nothing until a turn starts
    /// them. Instructions, skills, and memory are refreshed before the snapshot is taken.
    pub async fn context(&self, session_id: &SessionId) -> Result<SessionContext, SessionError> {
        let live = self.get_or_load(session_id).await?;
        let Ok(mut state) = tokio::time::timeout(std::time::Duration::from_millis(500), live.state.lock()).await else {
            return Err(SessionError::Busy("session is running a turn; retry when it is idle"));
        };
        let effective = live.plugins.effective_ids(state.project_id.as_ref()).await;
        let turn = live.turn_agent(&mut state, false).await;
        state.refresh_instructions();
        if state.depth == 0 {
            state.refresh_extensions();
        }
        turn.agent.refresh_memory_block(&mut state).await;
        let agent = &turn.agent;

        let prompt_segments: Vec<ContextSegment> = agent
            .system_prompt_sections(&state)
            .into_iter()
            .map(|(name, text)| ContextSegment {
                name: name.to_owned(),
                text: text.to_owned(),
                approx_tokens: approx_tokens(text),
            })
            .collect();
        let mut plugin_tools: HashMap<String, String> = HashMap::new();
        for slice in &turn.plugin_snapshot.plugins {
            for tool in &slice.tools {
                plugin_tools.insert(tool.spec().name, slice.manifest.id.to_string());
            }
        }
        let tools: Vec<ContextTool> = agent
            .request_tools(&state)
            .into_iter()
            .map(|spec| {
                let json = serde_json::to_string(&spec).unwrap_or_default();
                let source = plugin_tools.get(&spec.name).cloned().unwrap_or_else(|| "builtin".to_owned());
                ContextTool { name: spec.name, source, approx_tokens: approx_tokens(&json) }
            })
            .collect();
        let skills = {
            let guard = state.extensions.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.skills().map(|s| s.name.clone()).collect()
        };
        let loaded = loaded_plugins(&state.messages);
        let plugins = effective
            .iter()
            .map(|id| {
                let slice = turn.plugin_snapshot.plugins.iter().find(|s| &s.manifest.id == id);
                let on_demand = slice.is_some_and(|s| s.manifest.load == PluginLoad::OnDemand && !s.tools.is_empty());
                ContextPlugin {
                    id: id.clone(),
                    running: slice.is_some(),
                    on_demand,
                    loaded: slice.is_some() && (!on_demand || loaded.contains(id.as_str())),
                }
            })
            .collect();
        let (summarized, tool_calls, conversation) = split_message_tokens(&state.messages);
        let tool_definitions =
            tools.iter().filter(|tool| tool.source == "builtin").map(|tool| tool.approx_tokens).sum();
        let mcp_tools = tools.iter().filter(|tool| tool.source != "builtin").map(|tool| tool.approx_tokens).sum();
        let approx_tokens = ContextTokens::from_parts(ContextTokenParts {
            prompt: segment_tokens(&prompt_segments, &["base", "plugin_prompts", "environment"]),
            rules: segment_tokens(&prompt_segments, &["instructions"]),
            skills: segment_tokens(&prompt_segments, &["skills"]),
            memory: segment_tokens(&prompt_segments, &["memory"]),
            plugins: segment_tokens(&prompt_segments, &["plugins"]),
            tool_definitions,
            mcp_tools,
            tool_calls,
            summarized,
            conversation,
        });
        let live_used = state.last_input_tokens.is_some().then(|| state.estimated_context_tokens());
        let context_window = agent
            .config
            .context_window
            .filter(|window| *window > 0)
            .unwrap_or(kith_core::compaction::UNKNOWN_CONTEXT_WINDOW as u32);
        let message_count = state.messages.len();
        drop(turn);
        drop(state);
        let sid = session_id.clone();
        let (last_turn_usage, session_usage, last_request_input) = self
            .inner
            .store
            .call(move |store| {
                let events = store.list_events_after(&sid, 0)?;
                let last_turn_usage =
                    kith_protocol::event::last_completed_turn_usage(events.iter().map(|envelope| &envelope.event));
                let last_request_input =
                    kith_protocol::event::last_request_input_tokens(events.iter().map(|envelope| &envelope.event));
                let session_usage =
                    kith_store::usage_repo::UsageRepository::new(&store.conn).session_summary(&sid, 0)?;
                Ok((last_turn_usage, session_usage, last_request_input))
            })
            .await?;
        let used_tokens = live_used.or(last_request_input).unwrap_or(approx_tokens.total);
        Ok(SessionContext {
            session_id: session_id.clone(),
            prompt_segments,
            tools,
            skills,
            plugins,
            message_count,
            approx_tokens,
            used_tokens,
            context_window,
            last_turn_usage,
            session_usage,
        })
    }

    /// Child sessions take the stricter of the parent's current mode and the requested mode.
    async fn effective_mode(
        &self,
        session_id: &SessionId,
        requested: PermissionMode,
    ) -> Result<PermissionMode, SessionError> {
        let sid = session_id.clone();
        let parent_id = self
            .inner
            .store
            .call(move |s| {
                SessionRepository::new(&s.conn)
                    .get(&sid)?
                    .map(|m| m.parent_session_id)
                    .ok_or(StoreError::NotFound("session"))
            })
            .await?;
        let Some(parent_id) = parent_id else {
            return Ok(requested);
        };
        let parent_mode = {
            let map = self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            map.get(&parent_id).map(|live| current_mode(live))
        };
        let parent_mode = match parent_mode {
            Some(mode) => mode,
            None => {
                self.inner
                    .store
                    .call(move |s| {
                        SessionRepository::new(&s.conn)
                            .get(&parent_id)?
                            .map(|m| m.permission_mode)
                            .ok_or(StoreError::NotFound("session"))
                    })
                    .await?
            }
        };
        Ok(tighten(parent_mode, Some(requested)))
    }

    /// Subscribe to changes that affect the session list: status, approvals, turn ends, titles.
    pub fn subscribe_summary(&self) -> broadcast::Receiver<SummaryChange> {
        self.inner.summary.subscribe()
    }

    fn notify_summary(&self, change: SummaryChange) {
        let _ = self.inner.summary.send(change);
    }

    /// Subscribe to a session's event stream. When `after_seq` is `Some(n)`, durable events with
    /// `seq > n` are replayed from SQLite before switching to live broadcast events.
    pub async fn subscribe(
        &self,
        session_id: &SessionId,
        after_seq: Option<u64>,
    ) -> Result<EventSubscription, SessionError> {
        let live = self.get_or_load(session_id).await?;
        match after_seq {
            Some(seq) => Ok(live.hub.subscribe_after(seq).await?),
            None => Ok(live.hub.subscribe_live()),
        }
    }

    /// Wait until any active background runner for `session_id` finishes. Returns immediately if
    /// the session is idle or not loaded.
    pub async fn wait_idle(&self, session_id: &SessionId) {
        let live = {
            let map = self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            map.get(session_id).cloned()
        };
        let Some(live) = live else {
            return;
        };
        loop {
            let notified = live.idle_notify.notified();
            let running = live.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).running;
            if !running {
                return;
            }
            notified.await;
        }
    }

    /// A session created before any provider existed is stored as `unconfigured/...`. Once this
    /// process has a real provider, rewrite that sentinel to the current default.
    async fn rewrite_unconfigured_model(&self, id: &SessionId, model: &mut Option<String>) -> Result<(), SessionError> {
        let Some(stored) = model.as_deref() else {
            return Ok(());
        };
        let provider = stored.split_once('/').map(|(name, _)| name).unwrap_or(stored);
        if provider != "unconfigured" {
            return Ok(());
        }
        let spec = self.providers().default_spec();
        let current = spec.split_once('/').map(|(name, _)| name).unwrap_or(spec.as_str());
        if current == "unconfigured" || spec == stored {
            return Ok(());
        }
        let sid = id.clone();
        let saved = spec.clone();
        let now = now_ms();
        self.inner.store.call(move |s| s.set_session_model(&sid, &saved, now)).await?;
        *model = Some(spec);
        Ok(())
    }

    /// Resident-session lookup for read-only queries. Returns the in-memory session when
    /// present and `None` otherwise — a cold session must not be loaded (and pinned) just
    /// because a client polls `GET …/jobs` or `GET …/subagents` after a daemon restart.
    fn resident(&self, session_id: &SessionId) -> Option<Arc<LiveSession>> {
        let map = self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        map.get(session_id).cloned()
    }

    /// Verify ownership via SQLite and return the in-memory [`LiveSession`], loading it from
    /// SQLite if it is not yet resident (e.g. after a daemon restart).
    async fn get_or_load(&self, session_id: &SessionId) -> Result<Arc<LiveSession>, SessionError> {
        let sid = session_id.clone();
        let mut meta = self
            .inner
            .store
            .call(move |s| SessionRepository::new(&s.conn).get(&sid)?.ok_or(StoreError::NotFound("session")))
            .await?;
        self.rewrite_unconfigured_model(session_id, &mut meta.model).await?;

        {
            let map = self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(existing) = map.get(session_id) {
                return Ok(Arc::clone(existing));
            }
        }

        let sid_branch = session_id.clone();
        let leaf = meta.leaf_entry_id.clone();
        let (messages, max_checkpoint_turn, known_artifacts) = self
            .inner
            .store
            .call(move |s| {
                let msgs = match &leaf {
                    Some(entry_id) => s.load_branch(&sid_branch, entry_id)?,
                    None => Vec::new(),
                };
                let max_turn = kith_store::checkpoint_repo::CheckpointRepository::new(&s.conn)
                    .max_turn(&sid_branch)?
                    .max(kith_store::turn_files_repo::TurnFilesRepository::new(&s.conn).max_turn(&sid_branch)?);
                let known_artifacts = kith_store::artifact_repo::ArtifactRepository::new(&s.conn)
                    .list(Some(&sid_branch), None, None, 1000)?
                    .into_iter()
                    .filter_map(|a| a.absolute_path.map(PathBuf::from))
                    .collect::<Vec<_>>();
                Ok((msgs, max_turn, known_artifacts))
            })
            .await?;
        let config = meta.config.clone();

        let (provider, bare_model, _) =
            self.providers().resolve(meta.model.as_deref()).map_err(|e| SessionError::Invalid(e.to_string()))?;
        let resumed = meta.leaf_entry_id.is_some();
        let rules = self.load_rules(meta.project_id.as_ref(), &meta.id).await?;
        let project_id = meta.project_id.clone();
        let memory_layers =
            kith_protocol::memory::MemoryLayers { project: meta.memory_project, global: meta.memory_global };
        let (project_root, sandbox_override) = if let Some(project_id) = project_id {
            self.inner
                .store
                .call(move |store| {
                    let project =
                        ProjectRepository::new(&store.conn).get(&project_id)?.ok_or(StoreError::NotFound("project"))?;
                    Ok((PathBuf::from(project.root_path), project.sandbox))
                })
                .await?
        } else {
            (PathBuf::from(meta.cwd.as_deref().ok_or(SessionError::NotFound("working directory"))?), None)
        };
        let candidate = self.build_live_session(
            &config,
            &meta,
            provider,
            bare_model,
            LiveSessionInputs {
                messages,
                project_root,
                resumed,
                rules,
                max_checkpoint_turn,
                sandbox_override,
                memory_layers,
                known_artifacts,
            },
        );
        let mut map = self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(Arc::clone(map.entry(session_id.clone()).or_insert(candidate)))
    }

    fn resolve_compaction_model(
        &self,
        config: &Config,
        fallback_provider: Arc<dyn Provider>,
        fallback_model: &str,
    ) -> (Arc<dyn Provider>, String) {
        let Some(spec) = config.model.compaction_model.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            return (fallback_provider, fallback_model.to_owned());
        };
        match self.providers().resolve(Some(spec)) {
            Ok((provider, model, canonical)) => {
                let bound: Arc<dyn Provider> = Arc::new(RegistryProvider {
                    registry: Arc::clone(&self.inner.providers),
                    spec: canonical,
                    fallback: provider,
                });
                (bound, model)
            }
            Err(err) => {
                tracing::warn!(
                    compaction_model = spec,
                    error = %err,
                    "failed to resolve owner compaction_model; falling back to active session model"
                );
                (fallback_provider, fallback_model.to_owned())
            }
        }
    }

    /// Search API key for the `web_search` tool: `TAVILY_API_KEY` from the environment first, then
    /// `api-keys.toml`. Missing or empty means the tool stays unregistered; the key never reaches
    /// logs or the model context.
    fn tavily_api_key(&self) -> Option<String> {
        fn non_empty(raw: String) -> Option<String> {
            let trimmed = raw.trim().to_owned();
            (!trimmed.is_empty()).then_some(trimmed)
        }
        if let Some(key) = std::env::var("TAVILY_API_KEY").ok().and_then(non_empty) {
            return Some(key);
        }
        let home = self.home()?;
        let keys = crate::provider_config::load_api_keys(&home).ok()?;
        keys.get("TAVILY_API_KEY").cloned().and_then(non_empty)
    }

    pub fn web_search_settings(&self) -> Result<kith_protocol::config::WebSearchSettings, SessionError> {
        let key_from_env = std::env::var("TAVILY_API_KEY").ok().is_some_and(|v| !v.trim().is_empty());
        let has_stored_key = match self.home() {
            Some(home) => crate::provider_config::load_api_keys(&home)
                .map_err(|err| SessionError::Invalid(err.to_string()))?
                .get("TAVILY_API_KEY")
                .is_some_and(|v| !v.trim().is_empty()),
            None => false,
        };
        Ok(kith_protocol::config::WebSearchSettings { has_stored_key, key_from_env })
    }

    pub fn save_web_search_settings(
        &self,
        req: &kith_protocol::config::SaveWebSearchRequest,
    ) -> Result<kith_protocol::config::WebSearchSettings, SessionError> {
        let home = self.home().ok_or_else(|| SessionError::Invalid("data directory is not configured".into()))?;
        if req.clear_api_key {
            crate::with_config_lock(&home, || crate::provider_config::set_api_key(&home, "TAVILY_API_KEY", None))
                .map_err(|err| SessionError::Invalid(err.to_string()))?;
        } else if let Some(raw) = &req.api_key {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(SessionError::Invalid("API key must not be empty".into()));
            }
            crate::with_config_lock(&home, || {
                crate::provider_config::set_api_key(&home, "TAVILY_API_KEY", Some(trimmed))
            })
            .map_err(|err| SessionError::Invalid(err.to_string()))?;
        } else {
            return Err(SessionError::Invalid("nothing to update".into()));
        }
        self.web_search_settings()
    }

    fn build_live_session(
        &self,
        config: &Config,
        meta: &SessionRecord,
        provider: Arc<dyn Provider>,
        bare_model: String,
        inputs: LiveSessionInputs,
    ) -> Arc<LiveSession> {
        let LiveSessionInputs {
            messages,
            project_root,
            resumed,
            rules,
            max_checkpoint_turn,
            sandbox_override,
            memory_layers,
            known_artifacts,
        } = inputs;
        let mut hub = EventHub::new(
            meta.id.clone(),
            meta.last_event_seq,
            self.inner.store.clone(),
            self.inner.config.event_channel_capacity,
        )
        .with_artifacts(
            crate::artifacts::ArtifactContext::new(
                meta.cwd.as_deref().map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")),
                Some(project_root.clone()),
                self.home(),
                meta.project_id.clone(),
            )
            .with_known_paths(known_artifacts),
        );
        hub.preview_root = meta.cwd.clone().map(|cwd| (cwd, self.home()));
        let hub = hub.with_summary(self.inner.summary.clone());
        let hub = Arc::new(hub);
        hub.set_self_ref(Arc::downgrade(&hub));
        let control = Arc::new(Mutex::new(RunControl {
            running: false,
            finishing: false,
            status: meta.status,
            active_cancel: None,
        }));
        let approvals = Arc::new(SessionApprover::new(meta.id.clone(), self.inner.store.clone(), Arc::clone(&control)));
        let questions = Arc::new(SessionQuestionBroker::new());
        let memory_proposals = Arc::new(SessionMemoryBroker::new(Arc::clone(&hub)));
        let memory_home = self.home();
        let memory_mode = Arc::new(move || {
            memory_home
                .as_ref()
                .and_then(|home| crate::load_config(home).ok())
                .map(|config| config.memory.write_mode)
                .unwrap_or(MemoryWriteMode::Ask)
        });
        let memory_control = MemoryWriteControl::new(
            meta.id.clone(),
            memory_mode,
            Arc::clone(&memory_proposals) as Arc<dyn MemoryProposalBroker>,
        );

        let session_spec = meta.model.clone().unwrap_or_else(|| format!("{}/{bare_model}", provider.id()));
        let provider: Arc<dyn Provider> = Arc::new(RegistryProvider {
            registry: Arc::clone(&self.inner.providers),
            spec: session_spec,
            fallback: provider,
        });

        let mut agent_cfg = self.inner.config.default_agent_config.clone();
        agent_cfg.model = bare_model;
        agent_cfg.pricing = kith_core::TokenPricing::for_model(&agent_cfg.model);
        let i18n = kith_i18n::I18n::global();
        let default_prompt = AgentConfig::default().system_prompt;
        if agent_cfg.system_prompt.is_empty() || agent_cfg.system_prompt == default_prompt {
            agent_cfg.system_prompt = i18n.system_prompt(&config.persona.system_prompt);
        } else {
            let directive = i18n.prompt_language_directive();
            agent_cfg.system_prompt = format!("{}\n\n{directive}", agent_cfg.system_prompt);
            if !config.persona.system_prompt.is_empty() {
                agent_cfg.system_prompt = format!("{}\n\n{}", agent_cfg.system_prompt, config.persona.system_prompt);
            }
        }
        apply_run_limits(&mut agent_cfg, &config.limits);

        let mut compaction = self.inner.config.compaction_policy.clone();
        if let Some(cap) = config.limits.compact_cap_tokens {
            compaction.compact_cap_tokens = Some(cap);
        }

        let (compaction_provider, compaction_model) =
            self.resolve_compaction_model(config, Arc::clone(&provider), &agent_cfg.model);

        let store_arc = Arc::new(self.inner.store.clone());
        let mem_ctx =
            memory_layers.any().then(|| MemoryContext { project: meta.project_id.clone(), layers: memory_layers });
        let mut tools = self.inner.config.tools.clone();
        let web_policy = if config.web_fetch.allowlist_enabled {
            kith_tools::builtin::WebFetchPolicy::with_allowlist(config.web_fetch.allowed_domains.clone())
        } else {
            kith_tools::builtin::WebFetchPolicy::default()
        };
        if tools.get("web_fetch").is_some() {
            let proxy_source = web_proxy_source(self.home());
            let fetch = kith_tools::builtin::WebFetchTool::with_policy(web_policy.clone())
                .with_proxy_source(Arc::clone(&proxy_source));
            tools.register(Arc::new(fetch));
            if let Some(key) = self.tavily_api_key() {
                match kith_tools::builtin::TavilyBackend::new(key) {
                    Ok(backend) => {
                        let backend = backend.with_proxy_source(proxy_source);
                        tools.register(Arc::new(kith_tools::builtin::WebSearchTool::with_backend(
                            web_policy,
                            Arc::new(backend),
                        )));
                    }
                    Err(err) => tracing::warn!(error = %err, "web_search tool unavailable"),
                }
            }
        }
        if let Some(ctx) = &mem_ctx {
            for tool in self.inner.memory_plugin.tools_for_session(ctx.clone(), memory_control.clone()) {
                tools.register(tool);
            }
        }
        let kith_home = self.home();
        let sandbox_slot = Arc::new(std::sync::Mutex::new(kith_sandbox::SandboxRuntime::from_prefs(
            config.sandbox,
            sandbox_override,
            kith_sandbox::discover_helper(),
            kith_home.clone(),
        )));
        let mut agent = Agent::new(provider, tools, approvals.clone(), hub.clone());
        agent.sandbox = Arc::clone(&sandbox_slot);
        agent.question_broker = Some(questions.clone());
        agent.store = Some(store_arc.clone());
        agent.queue = Some(store_arc.clone());
        agent.checkpoints = Some(store_arc);
        agent.hooks = self.inner.config.hooks.clone();
        agent.summarizer =
            Some(Arc::new(ProviderSummarizer::new(Arc::clone(&compaction_provider), compaction_model.clone())));
        let mut memory_pre_compact_hook = None;
        let mut memory_extractor = None;
        let mut memory_provider = None;
        let memory_ctx = mem_ctx.clone();
        if let Some(ctx) = mem_ctx {
            let provider = self.inner.memory_plugin.provider();
            agent.memory = Some(Arc::clone(&provider) as Arc<_>);
            memory_provider = Some(provider);
            agent.memory_layers = memory_layers;
            agent.memory_recall_limit = (config.memory.recall_limit as usize).max(1);
            let extractor = Arc::new(ProviderMemoryExtractor::new(compaction_provider, compaction_model));
            memory_pre_compact_hook = Some(self.inner.memory_plugin.pre_compact_hook_with(
                ctx,
                Arc::clone(&extractor) as Arc<_>,
                memory_control,
            ));
            memory_extractor = Some(extractor);
        }
        agent.audit = Some(Arc::new(StoreToolAudit::new(self.inner.store.clone())));
        agent.compaction = compaction;
        agent.config = agent_cfg;

        let cwd = meta.cwd.as_deref().map(PathBuf::from).unwrap_or_else(|| self.inner.config.default_cwd.clone());
        let engine = PermissionEngine::new(meta.permission_mode, rules);
        let mode_slot = engine.mode_slot();
        let mut state = SessionState::new(meta.id.as_str(), cwd, engine);
        // Background shell job events go to this session's event hub (K-179).
        state.shell_jobs.set_notifier(Arc::new(HubJobNotifier { hub: Arc::clone(&hub) }));
        state.shell_output_file = self
            .inner
            .config
            .data_layout
            .as_ref()
            .and_then(|layout| layout.session_shell_log(meta.project_id.as_ref(), &meta.id).ok());
        if let Some(path) = &state.shell_output_file {
            state.shell_jobs.set_output_file(path.clone());
        }
        let jobs = state.shell_jobs.clone();
        let agent_subagents = agent.subagent_cancels.clone();
        state.project_id = meta.project_id.clone();
        state.project_root = meta.project_id.as_ref().map(|_| project_root.clone());
        state.kith_home = self.home();
        state.user_home = self.user_home();
        state.config = config.clone();
        state.messages = messages;
        let restored_todos = kith_core::session::restore_todo_list(&state.messages);
        if !restored_todos.is_empty() {
            state.todo_list.replace(restored_todos);
        }
        state.leaf = meta.leaf_entry_id.clone();
        if resumed {
            // Seed past prior entry/item/permission counters so resumed writes never collide with
            // existing SQLite primary keys.
            let floor = u64::try_from(now_ms().max(1)).unwrap_or(1).max(meta.last_event_seq.saturating_add(1));
            state.advance_id_counter(floor);
            let user_turns = u32::try_from(
                state
                    .messages
                    .iter()
                    .filter(|m| m.role == kith_protocol::message::Role::User && !m.text().is_empty())
                    .count(),
            )
            .unwrap_or(0);
            state.turn = user_turns.max(max_checkpoint_turn);
        }

        Arc::new(LiveSession {
            id: meta.id.clone(),
            project_id: meta.project_id.clone(),
            project_root,
            kith_home,
            store: self.inner.store.clone(),
            hub,
            approvals,
            questions,
            memory_proposals,
            memory_extractor,
            memory_provider,
            memory_ctx,
            base_agent: agent,
            providers: Arc::clone(&self.inner.providers),
            selection: tokio::sync::Mutex::new(None),
            memory_pre_compact_hook,
            plugins: Arc::clone(&self.inner.plugins),
            title_started: AtomicBool::new(meta.title.as_ref().is_some_and(|title| !title.trim().is_empty())),
            title_revision: AtomicU64::new(0),
            title_generating_revision: AtomicU64::new(0),
            title_turn_finished: Notify::new(),
            control,
            jobs,
            subagents: agent_subagents,
            state: tokio::sync::Mutex::new(state),
            mode_slot,
            sandbox_slot,
            pending_modes: Mutex::new(Vec::new()),
            mode_seq: AtomicU64::new(0),
            idle_notify: Notify::new(),
        })
    }
}

fn summarize_entry(entry: &Entry, created_at: i64) -> EntrySummary {
    let (kind, raw) = match &entry.kind {
        EntryKind::Message(msg) => {
            let role = match msg.role {
                kith_protocol::message::Role::User => "user",
                kith_protocol::message::Role::Assistant => "assistant",
            };
            let text = msg.text();
            let preview = if text.is_empty() {
                msg.content
                    .first()
                    .map(|block| match block {
                        kith_protocol::message::ContentBlock::ToolUse { name, .. } => format!("[tool: {name}]"),
                        kith_protocol::message::ContentBlock::ToolResult { .. } => "[tool result]".into(),
                        kith_protocol::message::ContentBlock::Thinking { .. } => "[thinking]".into(),
                        kith_protocol::message::ContentBlock::Image { .. } => "[image]".into(),
                        kith_protocol::message::ContentBlock::Text { text } => text.clone(),
                    })
                    .unwrap_or_default()
            } else {
                text
            };
            (role.to_owned(), preview)
        }
        EntryKind::Compaction { summary, .. } => ("compaction".to_owned(), summary.clone()),
        EntryKind::ModeChange(mode) => ("mode".to_owned(), format!("{mode:?}")),
    };
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let preview: String = collapsed.chars().take(80).collect();
    let text = match &entry.kind {
        EntryKind::Message(msg) => msg.text(),
        _ => String::new(),
    };
    EntrySummary { id: entry.id.clone(), kind, preview, text, created_at }
}

fn apply_run_limits(cfg: &mut AgentConfig, limits: &kith_protocol::config::RunLimits) {
    if let Some(v) = limits.max_steps {
        cfg.max_steps = v;
    }
    if let Some(v) = limits.subagent_max_steps {
        cfg.subagent_max_steps = Some(v);
    }
    if let Some(v) = limits.max_turn_tokens {
        cfg.max_turn_tokens = Some(v);
    }
    if let Some(v) = limits.max_session_tokens {
        cfg.max_session_tokens = Some(v);
    }
    if let Some(v) = limits.max_turn_cost_usd {
        cfg.max_turn_cost_usd = Some(v);
    }
    if let Some(v) = limits.max_session_cost_usd {
        cfg.max_session_cost_usd = Some(v);
    }
    if let Some(v) = limits.input_cost_per_million_usd {
        cfg.pricing.input_per_million_usd = v;
    }
    if let Some(v) = limits.output_cost_per_million_usd {
        cfg.pricing.output_per_million_usd = v;
    }
    if let Some(v) = limits.cache_read_cost_per_million_usd {
        cfg.pricing.cache_read_per_million_usd = Some(v);
    }
}

#[derive(Debug, Clone)]
struct UserPrompt {
    text: String,
    images: Vec<ImageAttachment>,
}

impl UserPrompt {
    fn into_message(self) -> Message {
        Message::user_input(self.text, self.images)
    }
}

/// Execute an initial prompt (if present) and then drain any queued steer / follow-up turns,
/// capturing a fresh [`ActivePluginSnapshot`] at the start of each turn so running turns stay
/// isolated from mid-turn reloads while subsequent turns pick up updated plugins (K-084).
async fn run_turns_withplugin_snapshots(
    manager: &SessionManager,
    live: &Arc<LiveSession>,
    state: &mut SessionState,
    initial_prompt: Option<UserPrompt>,
    mut next_cancel: impl FnMut() -> CancellationToken,
) -> Result<Vec<StopReason>, AgentError> {
    let mut reasons = Vec::new();
    if let Some(prompt) = initial_prompt {
        let turn = live.turn_agent(state, true).await;
        let first =
            run_turn_with_file_capture(manager, live, state, &turn.agent, prompt.into_message(), next_cancel()).await?;
        drop(turn);
        reasons.push(first);
        if !matches!(first, StopReason::EndTurn | StopReason::Interrupted) {
            return Ok(reasons);
        }
    }

    loop {
        let steers = live.store.drain_steer(&state.id).await.map_err(AgentError::Store)?;
        let next_prompt = if !steers.is_empty() {
            QueuedMessage::merge(steers)
        } else {
            live.store.pop_follow_up(&state.id).await.map_err(AgentError::Store)?.map(QueuedMessage::into_message)
        };
        let Some(next_prompt) = next_prompt else { break };
        let turn = live.turn_agent(state, true).await;
        let reason = run_turn_with_file_capture(manager, live, state, &turn.agent, next_prompt, next_cancel()).await?;
        drop(turn);
        reasons.push(reason);
        if !matches!(reason, StopReason::EndTurn | StopReason::Interrupted) {
            break;
        }
    }
    Ok(reasons)
}

async fn run_turn_with_file_capture(
    manager: &SessionManager,
    live: &Arc<LiveSession>,
    state: &mut SessionState,
    agent: &Agent,
    prompt: Message,
    cancel: CancellationToken,
) -> Result<StopReason, AgentError> {
    const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;
    const MAX_TOTAL_BYTES: u64 = 100 * 1024 * 1024;
    async fn capture(root: PathBuf) -> Option<kith_core::turn_files::Snapshot> {
        tokio::task::spawn_blocking(move || kith_core::turn_files::capture(&root, MAX_FILE_BYTES, MAX_TOTAL_BYTES))
            .await
            .ok()
            .and_then(Result::ok)
    }

    live.idle_notify.notify_waiters();
    if !live.title_started.load(Ordering::Acquire)
        && let Some(text) = title::title_source(&prompt)
    {
        manager.maybe_generate_title(live, &text).await;
    }
    let before = capture(state.cwd.clone()).await;
    let started = std::time::Instant::now();
    let mut agent = agent.clone();
    agent.sink = Arc::new(FinalizingSink { inner: Arc::clone(&agent.sink), control: Arc::clone(&live.control) });
    let outcome = agent.run_turn_message(state, prompt, cancel).await;
    live.title_turn_finished.notify_one();
    let duration_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
    let after = capture(state.cwd.clone()).await;
    let changes = before
        .as_ref()
        .zip(after.as_ref())
        .and_then(|(before, after)| kith_core::turn_files::compare(before, after))
        .filter(|changes| changes.iter().all(|change| change.path.to_str().is_some()));
    let result = kith_store::turn_files_repo::TurnFiles {
        turn: state.turn,
        complete: changes.is_some(),
        duration_ms,
        model_ms: state.turn_model_ms,
        output_tokens: (state.turn_model_calls > 0).then_some(state.turn_output_tokens).flatten(),
        prompt_entry: state.turn_prompt_entry.clone(),
        changes: changes.unwrap_or_default(),
    };
    let session = state.id.clone();
    let turn = result.turn;
    match live
        .store
        .call(move |store| kith_store::turn_files_repo::TurnFilesRepository::new(&store.conn).save(&session, &result))
        .await
    {
        Ok(()) => live.hub.emit(AgentEvent::TurnFilesReady { turn }),
        Err(err) => tracing::warn!(session_id = %live.id, %err, "failed to save turn file comparison"),
    }
    outcome
}

async fn settle_turn_memory(live: &LiveSession, messages: &[Message]) {
    let (Some(extractor), Some(ctx)) = (&live.memory_extractor, &live.memory_ctx) else {
        return;
    };
    let Some(provider) = &live.memory_provider else {
        return;
    };
    let home = live.kith_home.clone();
    let mode = Arc::new(move || {
        home.as_ref()
            .and_then(|home| crate::load_config(home).ok())
            .map(|config| config.memory.write_mode)
            .unwrap_or(MemoryWriteMode::Ask)
    });
    if (mode)() == MemoryWriteMode::Off {
        return;
    }
    let existing = match provider.list(ctx, None, 100).await {
        Ok(items) => items,
        Err(err) => {
            tracing::warn!(session_id = %live.id, %err, "turn memory list failed");
            return;
        }
    };
    let changes = match extractor.extract(messages, &existing).await {
        Ok(items) => kith_store::prepare_memory_changes(items, &existing),
        Err(err) => {
            tracing::warn!(session_id = %live.id, %err, "turn memory extraction failed");
            return;
        }
    };
    let control = MemoryWriteControl::new(
        live.id.clone(),
        mode,
        Arc::clone(&live.memory_proposals) as Arc<dyn MemoryProposalBroker>,
    );
    let cancel = CancellationToken::new();
    if let Err(err) = kith_store::settle_memory_changes(
        provider.as_ref(),
        ctx,
        &control,
        kith_protocol::memory::MemoryProposalReason::Turn,
        changes,
        Some("turn"),
        &cancel,
    )
    .await
    {
        tracing::warn!(session_id = %live.id, %err, "turn memory changes failed");
    }
}

fn spawn_turn_runner(manager: SessionManager, live: Arc<LiveSession>, mut initial_prompt: Option<UserPrompt>) {
    tokio::spawn(async move {
        let mut state = live.state.lock().await;
        loop {
            if has_pending_modes(&live)
                && let Err(err) = flush_pending_modes(&live, &mut state).await
            {
                tracing::warn!(session_id = %live.id, %err, "failed to record permission mode change");
            }
            let control_for_cancel = Arc::clone(&live.control);
            let next_cancel = move || {
                let token = CancellationToken::new();
                let mut ctrl = control_for_cancel.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                ctrl.active_cancel = Some(token.clone());
                ctrl.finishing = false;
                token
            };

            let outcome =
                run_turns_withplugin_snapshots(&manager, &live, &mut state, initial_prompt.take(), next_cancel).await;
            if matches!(outcome, Ok(ref reasons) if reasons.last() == Some(&StopReason::EndTurn)) {
                let live_for_memory = Arc::clone(&live);
                let messages = state.messages.clone();
                tokio::spawn(async move {
                    settle_turn_memory(&live_for_memory, &messages).await;
                });
            }

            let (final_status, allow_redrain) = match outcome {
                Ok(reasons) => {
                    let last = reasons.last().copied();
                    match last {
                        Some(StopReason::Interrupted) => (SessionStatus::Interrupted, true),
                        Some(StopReason::EndTurn) | None => (SessionStatus::Idle, true),
                        Some(
                            StopReason::Denied
                            | StopReason::MaxSteps
                            | StopReason::MaxTokens
                            | StopReason::BudgetExceeded
                            | StopReason::Error,
                        ) => (SessionStatus::Idle, false),
                    }
                }
                Err(err) => {
                    tracing::warn!(session_id = %live.id, %err, "turn execution failed");
                    live.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).finishing = true;
                    live.hub.emit(AgentEvent::Error { message: err.to_string() });
                    live.hub.emit(AgentEvent::TurnFinished { reason: StopReason::Error });
                    (SessionStatus::Error, false)
                }
            };

            {
                let mut ctrl = live.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                ctrl.active_cancel = None;
                ctrl.running = false;
                ctrl.finishing = false;
                ctrl.set_status(&live.store, &live.id, final_status);
            }

            // Record a mode change only after the status is visible. An empty flush still
            // awaits and would let clients observe `TurnFinished` while the session is `running`.
            if has_pending_modes(&live)
                && let Err(err) = flush_pending_modes(&live, &mut state).await
            {
                tracing::warn!(session_id = %live.id, %err, "failed to record permission mode change");
            }

            if allow_redrain {
                let sid = live.id.clone();
                let has_more = live.store.call(move |s| s.list_queued(&sid)).await.is_ok_and(|q| !q.is_empty());
                if has_more {
                    let mut ctrl = live.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if !ctrl.running {
                        ctrl.running = true;
                        ctrl.set_status(&live.store, &live.id, SessionStatus::Running);
                        continue;
                    }
                }
            }

            live.idle_notify.notify_waiters();
            break;
        }
        drop(state);
        if has_pending_modes(&live) {
            let mut state = live.state.lock().await;
            if let Err(err) = flush_pending_modes(&live, &mut state).await {
                tracing::warn!(session_id = %live.id, %err, "failed to record permission mode change");
            }
        }
    });
}

/// Expand a leading `~` to the home directory so typed paths work from the web client.
pub(crate) fn expand_home(raw: &str) -> PathBuf {
    let home = || std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    if raw == "~" {
        return home().unwrap_or_else(|| PathBuf::from(raw));
    }
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\"))
        && let Some(home) = home()
    {
        return home.join(rest);
    }
    PathBuf::from(raw)
}

fn web_proxy_source(home: Option<PathBuf>) -> Arc<dyn Fn() -> Result<Option<String>, ToolError> + Send + Sync> {
    Arc::new(move || match &home {
        Some(home) => crate::load_config(home)
            .map(|config| config.proxy_url)
            .map_err(|_| ToolError::InvalidInput("could not load owner proxy settings".into())),
        None => Ok(None),
    })
}

fn effective_max_tokens(default_max_tokens: u32, model_max_output: u32, user_max_output: Option<u32>) -> u32 {
    if let Some(limit) = user_max_output.filter(|&n| n > 0) {
        return limit;
    }
    if model_max_output == 0 {
        return default_max_tokens;
    }
    default_max_tokens.max(kith_core::agent::DEFAULT_MAX_OUTPUT_CAP).min(model_max_output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_core::agent::{DEFAULT_MAX_OUTPUT_CAP, DEFAULT_MAX_TOKENS};

    #[test]
    fn history_page_keeps_a_long_turn_and_its_tool_results_together() {
        use kith_protocol::message::{ContentBlock, Role, ToolResultStatus};

        let question = ToolCallId::new("question");
        let mut messages = vec![
            Message::user_text("first prompt"),
            Message::assistant(vec![ContentBlock::ToolUse {
                id: question.clone(),
                name: "ask_user".into(),
                input: serde_json::json!({}),
            }]),
            Message {
                role: Role::User,
                content: vec![ContentBlock::tool_result(question, "answer", ToolResultStatus::Ok)],
            },
            Message::user_text("long turn"),
        ];
        for index in 0..30 {
            let call = ToolCallId::new(format!("call-{index}"));
            messages.push(Message::assistant(vec![ContentBlock::ToolUse {
                id: call.clone(),
                name: "read".into(),
                input: serde_json::json!({}),
            }]));
            messages.push(Message {
                role: Role::User,
                content: vec![ContentBlock::tool_result(call, "output", ToolResultStatus::Ok)],
            });
        }
        let leaf = EntryId::new("leaf");
        let timestamps: Vec<i64> = (0..messages.len() as i64).map(|i| 1_000 + i * 100).collect();
        let (page, outline) = tail_history_page(messages.clone(), timestamps.clone(), leaf.clone(), messages.len());
        assert_eq!(page.messages, messages[3..]);
        assert_eq!(page.message_timestamps, timestamps[3..]);
        assert_eq!(outline.len(), 1);
        assert_eq!(outline[0].message_index, 0);
        assert_eq!(outline[0].question, "first prompt");
        assert_eq!(outline[0].created_at, timestamps[0]);
        let cursor = page.history_cursor.unwrap();
        assert_eq!(cursor.before, 3);
        assert_eq!(cursor.skipped_questions, 1);
        let older = history_page(messages.clone(), timestamps.clone(), leaf.clone(), cursor.before, None);
        assert_eq!(older.messages, messages[..3]);
        assert_eq!(older.message_timestamps, timestamps[..3]);
        assert!(!older.truncated);
        let jumped = history_page(messages.clone(), timestamps.clone(), leaf, cursor.before, Some(0));
        assert_eq!(jumped.messages, messages[..3]);
        assert_eq!(jumped.message_timestamps, timestamps[..3]);
        assert!(!jumped.truncated);
    }

    #[test]
    fn proxy_validation_rejects_credentials_and_invalid_urls_without_echoing_them() {
        for value in [None, Some(""), Some("  "), Some("http://127.0.0.1:8080"), Some("socks5h://localhost:1080")] {
            assert!(crate::validate_proxy_url(value).is_ok());
        }
        for value in [
            "http://user:secret@localhost:8080",
            "http://@localhost:8080",
            "http://user%40name:secret@localhost",
            "ftp://secret@host",
            "http://user:secret@",
            "not-a-url-secret",
        ] {
            let error = crate::validate_proxy_url(Some(value)).unwrap_err().to_string();
            assert!(!error.contains(value));
            assert!(!error.contains("secret"));
        }
    }

    #[test]
    fn web_proxy_source_reads_current_settings_not_session_snapshot() {
        let home = tempfile::tempdir().unwrap();
        let old = Config { proxy_url: Some("http://127.0.0.1:8081".into()), ..Config::default() };
        crate::write_config(home.path(), &old).unwrap();
        let source = web_proxy_source(Some(home.path().to_path_buf()));
        assert_eq!(source().unwrap(), old.proxy_url);
        let current = Config { proxy_url: Some("http://127.0.0.1:8082".into()), ..Config::default() };
        crate::write_config(home.path(), &current).unwrap();
        assert_eq!(source().unwrap(), current.proxy_url);
        crate::write_config(home.path(), &Config::default()).unwrap();
        assert_eq!(source().unwrap(), None);
        std::fs::write(home.path().join("config.toml"), "invalid = [").unwrap();
        assert!(source().is_err());
    }

    #[tokio::test]
    async fn config_rejects_proxy_credentials_on_save_and_read() {
        let home = tempfile::tempdir().unwrap();
        let store = crate::open_and_reconcile_store(home.path()).unwrap();
        let mut options =
            SessionManagerConfig::new(Arc::new(kith_core::provider::FakeProvider::new(vec![]))).without_model_titles();
        options.data_layout = Some(DataLayout::new(home.path()));
        let manager = SessionManager::new(store, options);
        let config = Config { proxy_url: Some("http://user:secret@localhost:8080".into()), ..Config::default() };
        let request = SaveConfigRequest { previous: Config::default(), config };
        let error = manager.save_config(request).await.unwrap_err().to_string();
        assert!(!error.contains("secret"));
        assert!(!home.path().join("config.toml").exists());
        std::fs::write(home.path().join("config.toml"), "proxy_url = 'http://user:secret@localhost:8080'\n").unwrap();
        let error = manager.config().await.unwrap_err().to_string();
        assert!(!error.contains("secret"));
    }

    #[tokio::test]
    async fn unrelated_config_save_preserves_live_provider_registry() {
        let home = tempfile::tempdir().unwrap();
        let store = crate::open_and_reconcile_store(home.path()).unwrap();
        let provider: Arc<dyn Provider> = Arc::new(kith_core::provider::FakeProvider::new(vec![]));
        let mut options = SessionManagerConfig::new(Arc::clone(&provider)).without_model_titles();
        options.data_layout = Some(DataLayout::new(home.path()));
        let manager = SessionManager::new(store, options);
        // A broken provider file must not prevent unrelated settings from being saved.
        std::fs::write(home.path().join("providers.toml"), "not valid toml = [").unwrap();
        let mut config = Config::default();
        config.persona.name = Some("Test".into());
        let request = SaveConfigRequest { previous: Config::default(), config };
        manager.save_config(request).await.unwrap();
        let (current, _, _) = manager.providers().resolve(None).unwrap();
        assert!(Arc::ptr_eq(&provider, &current));
    }

    #[tokio::test]
    async fn failed_proxy_reload_does_not_save_settings_and_can_be_retried() {
        let home = tempfile::tempdir().unwrap();
        let store = crate::open_and_reconcile_store(home.path()).unwrap();
        let mut options =
            SessionManagerConfig::new(Arc::new(kith_core::provider::FakeProvider::new(vec![]))).without_model_titles();
        options.data_layout = Some(DataLayout::new(home.path()));
        let manager = SessionManager::new(store, options);
        let providers_file = home.path().join("providers.toml");
        std::fs::write(&providers_file, "not valid toml = [").unwrap();
        let old = Config { proxy_url: Some("http://127.0.0.1:8081".into()), ..Config::default() };
        crate::write_config(home.path(), &old).unwrap();
        let old_file = std::fs::read(home.path().join("config.toml")).unwrap();
        let config = Config { proxy_url: Some("http://127.0.0.1:8080".into()), ..Config::default() };
        let request = SaveConfigRequest { previous: old.clone(), config: config.clone() };
        assert!(manager.save_config(request).await.is_err());
        assert_eq!(manager.config().await.unwrap().proxy_url, old.proxy_url);
        assert_eq!(std::fs::read(home.path().join("config.toml")).unwrap(), old_file);
        std::fs::write(&providers_file, "[providers]\n").unwrap();
        let request = SaveConfigRequest { previous: old, config };
        manager.save_config(request).await.unwrap();
        assert_eq!(manager.default_model_spec(), "unconfigured/unconfigured");
    }

    #[tokio::test]
    async fn stale_config_snapshot_is_rejected_with_conflict_and_keeps_newer_settings() {
        let home = tempfile::tempdir().unwrap();
        let store = crate::open_and_reconcile_store(home.path()).unwrap();
        let mut options =
            SessionManagerConfig::new(Arc::new(kith_core::provider::FakeProvider::new(vec![]))).without_model_titles();
        options.data_layout = Some(DataLayout::new(home.path()));
        let manager = SessionManager::new(store, options);
        let fresh = Config { proxy_url: Some("http://127.0.0.1:8081".into()), ..Config::default() };
        let mut newer = fresh.clone();
        newer.persona.name = Some("Newer".into());
        manager.save_config(SaveConfigRequest { previous: Config::default(), config: fresh.clone() }).await.unwrap();
        // A second client still holds the original (empty) snapshot and edits another field.
        let mut stale = Config::default();
        stale.permissions.mode = kith_protocol::permission::PermissionMode::Beast;
        let error =
            manager.save_config(SaveConfigRequest { previous: Config::default(), config: stale }).await.unwrap_err();
        assert!(matches!(error, SessionError::Conflict(_)), "got {error:?}");
        let on_disk = crate::load_config(home.path()).unwrap();
        assert_eq!(on_disk, fresh);
        assert_eq!(on_disk.persona.name, None);
        // After reloading, the save succeeds.
        manager.save_config(SaveConfigRequest { previous: on_disk.clone(), config: newer.clone() }).await.unwrap();
        assert_eq!(manager.config().await.unwrap(), newer);
    }

    /// A second settings writer waits for the first instead of reading and writing around it.
    /// The hook pauses the first writer after it acquires the lock; the second writer cannot
    /// enter until the hook releases it, so neither update is lost.
    #[tokio::test]
    async fn concurrent_config_writes_serialize_on_one_lock() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Condvar, Mutex};

        let home = tempfile::tempdir().unwrap();
        let entered = Arc::new((Mutex::new(false), Condvar::new()));
        let release = Arc::new((Mutex::new(false), Condvar::new()));
        let paused = Arc::new(AtomicBool::new(true));
        let (e, r, p) = (Arc::clone(&entered), Arc::clone(&release), Arc::clone(&paused));
        let target = home.path().to_path_buf();
        crate::test_hooks::set_after_lock(Some(Arc::new(move |path| {
            if path != target.as_path() || !p.swap(false, Ordering::SeqCst) {
                return;
            }
            *e.0.lock().unwrap() = true;
            e.1.notify_all();
            let mut released = r.0.lock().unwrap();
            while !*released {
                released = r.1.wait(released).unwrap();
            }
        })));
        let home_path = home.path().to_path_buf();
        let first = {
            let home_path = home_path.clone();
            tokio::task::spawn_blocking(move || crate::with_config_lock(&home_path, || "first"))
        };
        wait_flag(&entered);
        let second_started = Arc::new(AtomicBool::new(false));
        let second = {
            let home_path = home_path.clone();
            let flag = Arc::clone(&second_started);
            tokio::task::spawn_blocking(move || {
                crate::with_config_lock(&home_path, || {
                    flag.store(true, Ordering::SeqCst);
                    "second"
                })
            })
        };
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(!second_started.load(Ordering::SeqCst), "second writer entered while the first held the lock");
        assert!(!second.is_finished());
        set_flag(&release);
        assert_eq!(first.await.unwrap(), "first");
        assert_eq!(second.await.unwrap(), "second");
        assert!(second_started.load(Ordering::SeqCst));
        crate::test_hooks::set_after_lock(None);
    }

    /// Block the calling thread until the condvar flag is set.
    fn wait_flag(flag: &(Mutex<bool>, std::sync::Condvar)) {
        let (lock, cv) = flag;
        let mut ready = lock.lock().unwrap();
        while !*ready {
            ready = cv.wait(ready).unwrap();
        }
    }

    /// Set the condvar flag and wake waiters.
    fn set_flag(flag: &(Mutex<bool>, std::sync::Condvar)) {
        let (lock, cv) = flag;
        *lock.lock().unwrap() = true;
        cv.notify_all();
    }

    #[test]
    fn effective_max_tokens_raises_known_models_to_default_cap_and_honors_overrides() {
        assert_eq!(effective_max_tokens(DEFAULT_MAX_TOKENS, 384_000, None), DEFAULT_MAX_OUTPUT_CAP);
        assert_eq!(effective_max_tokens(DEFAULT_MAX_TOKENS, 131_072, None), DEFAULT_MAX_OUTPUT_CAP);
        assert_eq!(effective_max_tokens(DEFAULT_MAX_TOKENS, 16_384, None), 16_384);
        assert_eq!(effective_max_tokens(DEFAULT_MAX_TOKENS, 4_096, None), 4_096);
        assert_eq!(effective_max_tokens(DEFAULT_MAX_TOKENS, 0, None), DEFAULT_MAX_TOKENS);
        assert_eq!(effective_max_tokens(DEFAULT_MAX_TOKENS, 384_000, Some(65_536)), 65_536);
        assert_eq!(effective_max_tokens(DEFAULT_MAX_TOKENS, 384_000, Some(4_096)), 4_096);
    }
}
