//! Session lifecycle manager for `kithd`.
//!
//! Owns active sessions in memory, runs turns in detached Tokio tasks so work continues after
//! clients disconnect, persists durable events to SQLite while broadcasting all events to live
//! subscribers, and bridges interactive permission prompts.

use crate::plugins::PluginManager;
use async_trait::async_trait;
use kith_core::agent::{Agent, AgentConfig, EventSink};
use kith_core::audit::now_ms;
use kith_core::compaction::{CompactionPolicy, ProviderMemoryExtractor, ProviderSummarizer};
use kith_core::permission::{Approver, PermissionEngine};
use kith_core::provider::{Provider, ProviderRegistry};
use kith_core::session::{Entry, EntryKind, SessionState, SessionStore};
use kith_core::subagent::tighten;
use kith_plugin_api::memory::MemoryContext;
use kith_plugin_api::{Hook, Plugin};
use kith_protocol::authz::{Action, Denied, authorize};
use kith_protocol::command::QueuedKind;
use kith_protocol::event::{AgentEvent, EventEnvelope, StopReason, UserQuestion};
use kith_protocol::ids::{EntryId, PermissionRequestId, ProfileId, QuestionId, SessionId};
use kith_protocol::message::Message;
use kith_protocol::model::{Principal, Profile};
use kith_protocol::permission::{PermissionMode, PermissionReply, PermissionRequest, RuleScope};
use kith_protocol::plugins;
use kith_store::layout::DataLayout;
use kith_store::{
    BuiltinMemoryPlugin, EventSequencer, SessionMeta, SessionStatus, StoreError, StoreHandle, StoreToolAudit,
};
use kith_tools::{ToolError, ToolRegistry, UserQuestionBroker};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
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
    #[error(transparent)]
    Forbidden(#[from] Denied),
    #[error("invalid: {0}")]
    Invalid(String),
}

/// Parameters for creating a new top-level session.
#[derive(Debug, Clone, Default)]
pub struct CreateSessionParams {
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

/// Point-in-time view of a session returned to clients (`GET /v1/sessions/{id}`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSnapshot {
    pub id: SessionId,
    pub profile_id: ProfileId,
    pub title: Option<String>,
    pub cwd: Option<String>,
    pub model: Option<String>,
    pub permission_mode: PermissionMode,
    pub status: SessionStatus,
    pub leaf_entry_id: Option<EntryId>,
    pub last_event_seq: u64,
    pub messages: Vec<Message>,
    pub pending_permissions: Vec<PermissionRequest>,
    #[serde(default)]
    pub pending_questions: Vec<UserQuestion>,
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
    session_id: SessionId,
    store: StoreHandle,
    inner: Mutex<EventHubInner>,
}

impl EventHub {
    pub fn new(session_id: SessionId, last_seq: u64, store: StoreHandle, capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(capacity.max(1));
        Self {
            session_id: session_id.clone(),
            store,
            inner: Mutex::new(EventHubInner { sequencer: EventSequencer::new(session_id, last_seq), tx }),
        }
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
}

impl EventSink for EventHub {
    fn emit(&self, event: AgentEvent) {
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
        let _ = guard.tx.send(envelope);
    }
}

struct PendingApproval {
    request: PermissionRequest,
    tx: oneshot::Sender<PermissionReply>,
}

struct RunControl {
    running: bool,
    status: SessionStatus,
    active_cancel: Option<CancellationToken>,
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
            Err(_) => PermissionReply::Deny { reason: Some("approval cancelled".into()) },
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

struct LiveSession {
    id: SessionId,
    store: StoreHandle,
    hub: Arc<EventHub>,
    approvals: Arc<SessionApprover>,
    questions: Arc<SessionQuestionBroker>,
    agent: Agent,
    control: Arc<Mutex<RunControl>>,
    state: tokio::sync::Mutex<SessionState>,
    /// Shared with `state.permissions` so a mode switch applies on the next evaluation even while
    /// a turn holds `state`.
    mode_slot: Arc<Mutex<PermissionMode>>,
    /// Mode changes still waiting for a `mode_change` entry because a turn held `state`.
    pending_modes: Mutex<Vec<PermissionMode>>,
    mode_seq: AtomicU64,
    idle_notify: Notify,
}

fn current_mode(live: &LiveSession) -> PermissionMode {
    *live.mode_slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn set_mode_slot(live: &LiveSession, mode: PermissionMode) {
    *live.mode_slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = mode;
}

fn push_pending_mode(live: &LiveSession, mode: PermissionMode) {
    live.pending_modes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(mode);
}

fn take_pending_modes(live: &LiveSession) -> Vec<PermissionMode> {
    std::mem::take(&mut *live.pending_modes.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
}

fn has_pending_modes(live: &LiveSession) -> bool {
    !live.pending_modes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
}

async fn append_mode_entry(
    live: &LiveSession,
    state: &mut SessionState,
    mode: PermissionMode,
) -> Result<(), SessionError> {
    let n = live.mode_seq.fetch_add(1, Ordering::Relaxed) + 1;
    let id = EntryId::new(format!("mode-{}-{n}", live.id));
    let parent = state.leaf.clone();
    let sid = live.id.clone();
    live.store
        .append(&sid, Entry { id: id.clone(), parent, kind: EntryKind::ModeChange(mode) })
        .await
        .map_err(SessionError::Invalid)?;
    state.leaf = Some(id);
    Ok(())
}

async fn flush_pending_modes(live: &LiveSession, state: &mut SessionState) -> Result<(), SessionError> {
    let modes = take_pending_modes(live);
    for (i, mode) in modes.iter().copied().enumerate() {
        if let Err(err) = append_mode_entry(live, state, mode).await {
            let mut pending = live.pending_modes.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut restored = modes[i..].to_vec();
            restored.append(&mut pending);
            *pending = restored;
            return Err(err);
        }
    }
    Ok(())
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
    pub data_layout: Option<DataLayout>,
    pub event_channel_capacity: usize,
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
            data_layout: None,
            event_channel_capacity: DEFAULT_EVENT_CHANNEL_CAPACITY,
        }
    }
}

struct ManagerInner {
    store: StoreHandle,
    config: SessionManagerConfig,
    memory_plugin: Arc<BuiltinMemoryPlugin>,
    plugins: Arc<PluginManager>,
    sessions: Mutex<HashMap<SessionId, Arc<LiveSession>>>,
    id_counter: AtomicU64,
}

/// Manages session creation, background turn execution, event persistence/fan-out, and interactive
/// control commands (`send_message`, `steer`, `send_now`, `interrupt`, `resolve_permission`,
/// `set_permission_mode`).
#[derive(Clone)]
pub struct SessionManager {
    inner: Arc<ManagerInner>,
}

impl SessionManager {
    pub fn new(store: StoreHandle, config: SessionManagerConfig) -> Self {
        let memory_plugin = Arc::new(BuiltinMemoryPlugin::new(store.clone(), config.data_layout.clone()));
        let plugins_dir = config.data_layout.as_ref().map(DataLayout::plugins_dir);
        let plugins = Arc::new(PluginManager::new(plugins_dir));
        plugins
            .register_builtin_active(memory_plugin.manifest().clone(), Arc::clone(&memory_plugin) as Arc<dyn Plugin>);
        plugins.discover_sync();
        Self {
            inner: Arc::new(ManagerInner {
                store,
                config,
                memory_plugin,
                plugins,
                sessions: Mutex::new(HashMap::new()),
                id_counter: AtomicU64::new(0),
            }),
        }
    }

    pub fn store(&self) -> &StoreHandle {
        &self.inner.store
    }

    pub fn plugins(&self) -> &Arc<PluginManager> {
        &self.inner.plugins
    }

    fn next_session_id(&self) -> SessionId {
        let n = self.inner.id_counter.fetch_add(1, Ordering::Relaxed) + 1;
        SessionId::new(format!("s-{}-{n:x}", now_ms()))
    }

    /// Create a new session owned by `principal`, persist it to SQLite, and register its live
    /// runtime state.
    pub async fn create_session(
        &self,
        principal: &Principal,
        params: CreateSessionParams,
    ) -> Result<SessionMeta, SessionError> {
        let p = principal.clone();
        let profile = self.inner.store.call(move |s| s.get_profile(&p, &p.profile_id)).await?;

        let session_id = self.next_session_id();
        let permission_mode = params.permission_mode.unwrap_or(profile.config.permissions.mode);
        let requested_model = params.model.or_else(|| profile.config.model.default.clone());
        let (provider, bare_model, canonical_model) = self
            .inner
            .config
            .providers
            .resolve(requested_model.as_deref())
            .map_err(|e| SessionError::Invalid(e.to_string()))?;
        let cwd = params.cwd.unwrap_or_else(|| self.inner.config.default_cwd.clone());
        let cwd_str = cwd.to_string_lossy().into_owned();

        let p_create = principal.clone();
        let sid_create = session_id.clone();
        let model_create = canonical_model;
        let cwd_create = cwd_str.clone();
        let now = now_ms();
        let meta = self
            .inner
            .store
            .call(move |s| {
                s.create_session(
                    &p_create,
                    &sid_create,
                    Some(&cwd_create),
                    Some(&model_create),
                    permission_mode,
                    None,
                    None,
                    now,
                )
            })
            .await?;

        let live = self.build_live_session(principal, &profile, &meta, provider, bare_model, Vec::new(), false);
        let mut map = self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        map.insert(session_id, live);
        Ok(meta)
    }

    /// List top-level sessions owned by `principal`, optionally filtered by `profile_id`,
    /// overlaying live status for in-memory sessions.
    pub async fn list_sessions(
        &self,
        principal: &Principal,
        profile_id: Option<ProfileId>,
        limit: usize,
    ) -> Result<Vec<SessionMeta>, SessionError> {
        let p = principal.clone();
        let mut metas = self.inner.store.call(move |s| s.list_sessions(&p, profile_id.as_ref(), limit)).await?;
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
    pub async fn snapshot(
        &self,
        principal: &Principal,
        session_id: &SessionId,
    ) -> Result<SessionSnapshot, SessionError> {
        let p = principal.clone();
        let sid = session_id.clone();
        let (meta, messages) = self
            .inner
            .store
            .call(move |s| {
                let meta = s.get_session(&p, &sid)?;
                let messages = match &meta.leaf_entry_id {
                    Some(leaf) => s.load_branch(&sid, leaf)?,
                    None => Vec::new(),
                };
                Ok((meta, messages))
            })
            .await?;

        let mut meta = meta;
        let sid = meta.id.clone();
        self.rewrite_unconfigured_model(&sid, &mut meta.model).await?;

        let (status, pending_permissions, pending_questions, live_mode) = {
            let map = self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(live) = map.get(session_id) {
                let st = live.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).status;
                (st, live.approvals.list_pending(), live.questions.list_pending(), Some(current_mode(live)))
            } else {
                (meta.status, Vec::new(), Vec::new(), None)
            }
        };

        Ok(SessionSnapshot {
            id: meta.id,
            profile_id: meta.profile_id,
            title: meta.title,
            cwd: meta.cwd,
            model: meta.model,
            permission_mode: live_mode.unwrap_or(meta.permission_mode),
            status,
            leaf_entry_id: meta.leaf_entry_id,
            last_event_seq: meta.last_event_seq,
            messages,
            pending_permissions,
            pending_questions,
        })
    }

    /// Submit a user message. Starts a background turn immediately when the session is idle, or
    /// persists it in the follow-up queue when a turn is already running (L4).
    pub async fn send_message(
        &self,
        principal: &Principal,
        session_id: &SessionId,
        text: String,
    ) -> Result<SendDisposition, SessionError> {
        let live = self.get_or_load(principal, session_id).await?;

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
            spawn_turn_runner(live, Some(text));
            return Ok(SendDisposition::Started);
        }

        let sid = session_id.clone();
        let text_q = text;
        let now = now_ms();
        self.inner.store.call(move |s| s.enqueue_message(&sid, QueuedKind::FollowUp, &text_q, now).map(|_| ())).await?;

        // Re-check in case the previous runner finished while we were enqueueing.
        let started_after_enqueue = {
            let mut ctrl = live.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !ctrl.running {
                ctrl.running = true;
                ctrl.set_status(&live.store, &live.id, SessionStatus::Running);
                true
            } else {
                false
            }
        };
        if started_after_enqueue {
            spawn_turn_runner(live, None);
            return Ok(SendDisposition::Started);
        }
        Ok(SendDisposition::Queued)
    }

    /// Enqueue a `steer` message to be delivered at the next step boundary of a running turn (L4).
    /// If the session is idle when this arrives, starts a background turn so the message is not
    /// stranded.
    pub async fn steer(
        &self,
        principal: &Principal,
        session_id: &SessionId,
        text: String,
    ) -> Result<SendDisposition, SessionError> {
        let live = self.get_or_load(principal, session_id).await?;
        let sid = session_id.clone();
        let now = now_ms();
        self.inner.store.call(move |s| s.enqueue_message(&sid, QueuedKind::Steer, &text, now).map(|_| ())).await?;

        let started = {
            let mut ctrl = live.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !ctrl.running {
                ctrl.running = true;
                ctrl.set_status(&live.store, &live.id, SessionStatus::Running);
                true
            } else {
                false
            }
        };
        if started {
            spawn_turn_runner(live, None);
            return Ok(SendDisposition::Started);
        }
        Ok(SendDisposition::Queued)
    }

    /// Interrupt the running turn and deliver `text` ahead of any queued follow-ups ("send now",
    /// L4). If idle, starts a turn immediately.
    pub async fn send_now(
        &self,
        principal: &Principal,
        session_id: &SessionId,
        text: String,
    ) -> Result<SendDisposition, SessionError> {
        let live = self.get_or_load(principal, session_id).await?;
        let sid = session_id.clone();
        let now = now_ms();
        self.inner.store.call(move |s| s.enqueue_message(&sid, QueuedKind::Steer, &text, now).map(|_| ())).await?;

        let started = {
            let mut ctrl = live.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if ctrl.running {
                if let Some(cancel) = &ctrl.active_cancel {
                    cancel.cancel();
                }
                false
            } else {
                ctrl.running = true;
                ctrl.set_status(&live.store, &live.id, SessionStatus::Running);
                true
            }
        };
        if started {
            spawn_turn_runner(live, None);
            return Ok(SendDisposition::Started);
        }
        Ok(SendDisposition::Queued)
    }

    /// Cancel the active turn for `session_id`, including any in-flight permission prompt. Returns
    /// `true` if a running turn was signalled.
    pub async fn interrupt(&self, principal: &Principal, session_id: &SessionId) -> Result<bool, SessionError> {
        let live = self.get_or_load(principal, session_id).await?;
        let ctrl = live.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(cancel) = &ctrl.active_cancel {
            cancel.cancel();
            return Ok(true);
        }
        Ok(false)
    }

    /// Answer a pending permission prompt for `session_id`, enforcing role authorization for
    /// persistent rule scopes before forwarding the reply to the loop.
    pub async fn resolve_permission(
        &self,
        principal: &Principal,
        session_id: &SessionId,
        request_id: &PermissionRequestId,
        reply: PermissionReply,
    ) -> Result<(), SessionError> {
        let live = self.get_or_load(principal, session_id).await?;

        if let PermissionReply::AllowAlways { rule_scope, .. } = &reply {
            match rule_scope {
                RuleScope::Workspace => authorize(principal, &Action::ManageWorkspace)?,
                RuleScope::Profile => {
                    let p = principal.clone();
                    let profile = self.inner.store.call(move |s| s.get_profile(&p, &p.profile_id)).await?;
                    authorize(principal, &Action::EditProfile { owner: &profile.user_id, locked: profile.locked })?;
                }
                RuleScope::User | RuleScope::Session => {}
            }
        }

        live.approvals.resolve(request_id, reply)
    }

    /// Answer an active `ask_user` question waiting on `session_id`.
    pub async fn answer_question(
        &self,
        principal: &Principal,
        session_id: &SessionId,
        question_id: &QuestionId,
        answer: String,
    ) -> Result<(), SessionError> {
        let p = principal.clone();
        let sid = session_id.clone();
        self.inner.store.call(move |s| s.get_session(&p, &sid)).await?;

        let live = {
            let map = self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            map.get(session_id).cloned()
        };
        let Some(live) = live else {
            return Err(SessionError::NotFound("question"));
        };
        live.questions.answer(question_id, answer)
    }

    /// Switch the session's permission mode. A child session cannot become looser than its parent.
    /// The new mode applies to the next permission check, including a turn that is already running.
    pub async fn set_permission_mode(
        &self,
        principal: &Principal,
        session_id: &SessionId,
        requested: PermissionMode,
    ) -> Result<PermissionMode, SessionError> {
        let live = self.get_or_load(principal, session_id).await?;
        let effective = self.effective_mode(principal, session_id, requested).await?;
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

        let Ok(mut state) = live.state.try_lock() else {
            push_pending_mode(&live, effective);
            return Ok(effective);
        };
        if let Err(err) = flush_pending_modes(&live, &mut state).await {
            push_pending_mode(&live, effective);
            return Err(err);
        }
        if let Err(err) = append_mode_entry(&live, &mut state, effective).await {
            push_pending_mode(&live, effective);
            return Err(err);
        }
        Ok(effective)
    }

    /// Child sessions take the stricter of the parent's current mode and the requested mode.
    async fn effective_mode(
        &self,
        principal: &Principal,
        session_id: &SessionId,
        requested: PermissionMode,
    ) -> Result<PermissionMode, SessionError> {
        let p = principal.clone();
        let sid = session_id.clone();
        let parent_id = self.inner.store.call(move |s| s.get_session(&p, &sid).map(|m| m.parent_session_id)).await?;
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
                let p = principal.clone();
                self.inner.store.call(move |s| s.get_session(&p, &parent_id).map(|m| m.permission_mode)).await?
            }
        };
        Ok(tighten(parent_mode, Some(requested)))
    }

    /// Subscribe to a session's event stream. When `after_seq` is `Some(n)`, durable events with
    /// `seq > n` are replayed from SQLite before switching to live broadcast events.
    pub async fn subscribe(
        &self,
        principal: &Principal,
        session_id: &SessionId,
        after_seq: Option<u64>,
    ) -> Result<EventSubscription, SessionError> {
        let live = self.get_or_load(principal, session_id).await?;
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
        let spec = self.inner.config.providers.default_spec();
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

    /// Verify ownership via SQLite and return the in-memory [`LiveSession`], loading it from
    /// SQLite if it is not yet resident (e.g. after a daemon restart).
    async fn get_or_load(
        &self,
        principal: &Principal,
        session_id: &SessionId,
    ) -> Result<Arc<LiveSession>, SessionError> {
        let p = principal.clone();
        let sid = session_id.clone();
        let mut meta = self.inner.store.call(move |s| s.get_session(&p, &sid)).await?;
        self.rewrite_unconfigured_model(session_id, &mut meta.model).await?;

        {
            let map = self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(existing) = map.get(session_id) {
                return Ok(Arc::clone(existing));
            }
        }

        let p_prof = principal.clone();
        let prof_id = meta.profile_id.clone();
        let sid_branch = session_id.clone();
        let leaf = meta.leaf_entry_id.clone();
        let (profile, messages) = self
            .inner
            .store
            .call(move |s| {
                let profile = s.get_profile(&p_prof, &prof_id)?;
                let messages = match &leaf {
                    Some(entry_id) => s.load_branch(&sid_branch, entry_id)?,
                    None => Vec::new(),
                };
                Ok((profile, messages))
            })
            .await?;

        let (provider, bare_model, _) = self
            .inner
            .config
            .providers
            .resolve(meta.model.as_deref())
            .map_err(|e| SessionError::Invalid(e.to_string()))?;
        let resumed = meta.leaf_entry_id.is_some();
        let candidate = self.build_live_session(principal, &profile, &meta, provider, bare_model, messages, resumed);
        let mut map = self.inner.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(Arc::clone(map.entry(session_id.clone()).or_insert(candidate)))
    }

    fn resolve_compaction_model(
        &self,
        profile: &Profile,
        fallback_provider: Arc<dyn Provider>,
        fallback_model: &str,
    ) -> (Arc<dyn Provider>, String) {
        let Some(spec) = profile.config.model.compaction_model.as_deref().map(str::trim).filter(|s| !s.is_empty())
        else {
            return (fallback_provider, fallback_model.to_owned());
        };
        match self.inner.config.providers.resolve(Some(spec)) {
            Ok((provider, model, _)) => (provider, model),
            Err(err) => {
                tracing::warn!(
                    compaction_model = spec,
                    error = %err,
                    "failed to resolve profile compaction_model; falling back to active session model"
                );
                (fallback_provider, fallback_model.to_owned())
            }
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn build_live_session(
        &self,
        principal: &Principal,
        profile: &Profile,
        meta: &SessionMeta,
        provider: Arc<dyn Provider>,
        bare_model: String,
        messages: Vec<Message>,
        resumed: bool,
    ) -> Arc<LiveSession> {
        let hub = Arc::new(EventHub::new(
            meta.id.clone(),
            meta.last_event_seq,
            self.inner.store.clone(),
            self.inner.config.event_channel_capacity,
        ));
        let control = Arc::new(Mutex::new(RunControl { running: false, status: meta.status, active_cancel: None }));
        let approvals = Arc::new(SessionApprover::new(meta.id.clone(), self.inner.store.clone(), Arc::clone(&control)));
        let questions = Arc::new(SessionQuestionBroker::new());

        let mut agent_cfg = self.inner.config.default_agent_config.clone();
        agent_cfg.model = bare_model;
        if !profile.config.persona.system_prompt.is_empty() {
            if agent_cfg.system_prompt.is_empty() {
                agent_cfg.system_prompt = profile.config.persona.system_prompt.clone();
            } else {
                agent_cfg.system_prompt =
                    format!("{}\n\n{}", agent_cfg.system_prompt, profile.config.persona.system_prompt);
            }
        }
        apply_run_limits(&mut agent_cfg, &profile.config.limits);

        let mut compaction = self.inner.config.compaction_policy.clone();
        if let Some(cap) = profile.config.limits.compact_cap_tokens {
            compaction.compact_cap_tokens = Some(cap);
        }

        let (compaction_provider, compaction_model) =
            self.resolve_compaction_model(profile, Arc::clone(&provider), &agent_cfg.model);

        let store_arc = Arc::new(self.inner.store.clone());
        let memory_enabled = profile.config.plugins.get(plugins::MEMORY).is_some_and(|s| s.enabled);
        let mem_ctx = memory_enabled.then(|| MemoryContext {
            workspace: principal.workspace_id.clone(),
            user: principal.user_id.clone(),
            profile: principal.profile_id.clone(),
        });
        let plugin_snap = self.inner.plugins.active_snapshot();
        let mut tools = self.inner.config.tools.clone();
        for tool in plugin_snap.tools {
            tools.register(tool);
        }
        if let Some(ctx) = &mem_ctx {
            for tool in self.inner.memory_plugin.tools_for(ctx.clone()) {
                tools.register(tool);
            }
        }
        let mut agent = Agent::new(provider, tools, approvals.clone(), hub.clone());
        agent.question_broker = Some(questions.clone());
        agent.store = Some(store_arc.clone());
        agent.queue = Some(store_arc);
        agent.hooks = self.inner.config.hooks.clone();
        agent.hooks.extend(plugin_snap.hooks);
        agent.summarizer =
            Some(Arc::new(ProviderSummarizer::new(Arc::clone(&compaction_provider), compaction_model.clone())));
        if let Some(ctx) = mem_ctx {
            agent.memory = Some(self.inner.memory_plugin.provider());
            agent.memory_recall_limit = (profile.config.memory.recall_limit as usize).max(1);
            let extractor = Arc::new(ProviderMemoryExtractor::new(compaction_provider, compaction_model));
            agent.hooks.push(self.inner.memory_plugin.pre_compact_hook(ctx, extractor));
        }
        agent.audit = Some(Arc::new(StoreToolAudit::new(self.inner.store.clone(), principal.clone())));
        agent.compaction = compaction;
        agent.config = agent_cfg;

        let cwd = meta.cwd.as_deref().map(PathBuf::from).unwrap_or_else(|| self.inner.config.default_cwd.clone());
        let engine = PermissionEngine::new(meta.permission_mode, vec![]);
        let mode_slot = engine.mode_slot();
        let mut state = SessionState::new(meta.id.as_str(), cwd, engine);
        state.identity = Some(principal.clone());
        state.messages = messages;
        state.leaf = meta.leaf_entry_id.clone();
        if resumed {
            // Seed past prior entry/item/permission counters so resumed writes never collide with
            // existing SQLite primary keys.
            let floor = u64::try_from(now_ms().max(1)).unwrap_or(1).max(meta.last_event_seq.saturating_add(1));
            state.advance_id_counter(floor);
        }

        Arc::new(LiveSession {
            id: meta.id.clone(),
            store: self.inner.store.clone(),
            hub,
            approvals,
            questions,
            agent,
            control,
            state: tokio::sync::Mutex::new(state),
            mode_slot,
            pending_modes: Mutex::new(Vec::new()),
            mode_seq: AtomicU64::new(0),
            idle_notify: Notify::new(),
        })
    }
}

fn apply_run_limits(cfg: &mut AgentConfig, limits: &kith_protocol::profile::RunLimits) {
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

fn spawn_turn_runner(live: Arc<LiveSession>, mut initial_prompt: Option<String>) {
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
                token
            };

            let outcome = match initial_prompt.take() {
                Some(prompt) => live.agent.run_turn_with_queue(&mut state, prompt, next_cancel).await,
                None => live.agent.drain_queued_turns(&mut state, next_cancel).await,
            };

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
                    live.hub.emit(AgentEvent::Error { message: err.to_string() });
                    live.hub.emit(AgentEvent::TurnFinished { reason: StopReason::Error });
                    (SessionStatus::Error, false)
                }
            };

            {
                let mut ctrl = live.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                ctrl.active_cancel = None;
                ctrl.running = false;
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
