//! Dedicated worker-thread handle around [`Store`].
//!
//! `rusqlite::Connection` is `Send` but not `Sync`. [`StoreHandle`] moves a [`Store`] onto one OS
//! thread and dispatches closures over an unbounded channel so async callers (such as
//! [`SessionStore`] and `kithd` handlers) never block Tokio worker threads and SQLite writes stay
//! serialized.

use crate::checkpoint_repo::CheckpointRepository;
use crate::usage_repo::UsageRepository;
use crate::{Store, StoreError};
use async_trait::async_trait;
use kith_core::audit::now_ms;
use kith_core::checkpoint::{CheckpointRecord, CheckpointStore};
use kith_core::session::{Entry, MessageQueue, QueuedMessage, SessionStore};
use kith_protocol::checkpoint::CheckpointSummary;
use kith_protocol::command::QueuedKind;
use kith_protocol::event::Usage;
use kith_protocol::ids::{CheckpointId, EntryId, ProjectId, SessionId};
use kith_protocol::message::Message;
use std::path::Path;
use tokio::sync::{mpsc, oneshot};

type DbJob = Box<dyn FnOnce(&Store) + Send + 'static>;

/// Cloneable, `Send + Sync` handle to a [`Store`] owned by a dedicated background thread.
///
/// The worker thread exits cleanly once all `StoreHandle` clones are dropped.
#[derive(Clone)]
pub struct StoreHandle {
    tx: mpsc::UnboundedSender<DbJob>,
}

impl StoreHandle {
    /// Move `store` onto a dedicated worker thread and return a handle to it.
    pub fn spawn(store: Store) -> Result<Self, StoreError> {
        let (tx, mut rx) = mpsc::unbounded_channel::<DbJob>();
        std::thread::Builder::new().name("kith-store".into()).spawn(move || {
            while let Some(job) = rx.blocking_recv() {
                job(&store);
            }
        })?;
        Ok(Self { tx })
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        Self::spawn(Store::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self, StoreError> {
        Self::spawn(Store::open_in_memory()?)
    }

    /// Run `f` on the store thread and await its result.
    pub async fn call<F, T>(&self, f: F) -> Result<T, StoreError>
    where
        F: FnOnce(&Store) -> Result<T, StoreError> + Send + 'static,
        T: Send + 'static,
    {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(Box::new(move |store| {
                let _ = reply_tx.send(f(store));
            }))
            .map_err(|_| StoreError::Closed)?;
        reply_rx.await.map_err(|_| StoreError::Closed)?
    }

    /// Enqueue a fire-and-forget closure on the store thread without blocking the caller.
    pub fn send<F>(&self, f: F) -> bool
    where
        F: FnOnce(&Store) + Send + 'static,
    {
        self.tx.send(Box::new(f)).is_ok()
    }
}

#[async_trait]
impl SessionStore for StoreHandle {
    async fn permission_rules(
        &self,
        project: Option<&ProjectId>,
        parent: &SessionId,
        session: &SessionId,
    ) -> Result<Option<Vec<kith_core::permission::Rule>>, String> {
        let (project, parent, session) = (project.cloned(), parent.clone(), session.clone());
        self.call(move |store| {
            let repo = crate::permission_repo::PermissionRuleRepository::new(&store.conn);
            let mut rules = repo.list_for_session(project.as_ref(), &parent)?;
            if session != parent {
                rules.extend(
                    repo.list_for_session(project.as_ref(), &session)?
                        .into_iter()
                        .filter(|rule| rule.scope == kith_protocol::permission::RuleScope::Session),
                );
            }
            Ok(Some(
                rules
                    .into_iter()
                    .map(|r| kith_core::permission::Rule::new(r.effect, r.scope, &r.action, &r.resource))
                    .collect(),
            ))
        })
        .await
        .map_err(|e| e.to_string())
    }

    async fn append(&self, session: &SessionId, entry: Entry) -> Result<(), String> {
        let session = session.clone();
        let now = now_ms();
        self.call(move |store| store.append_entry(&session, &entry, now).map(|_| ())).await.map_err(|e| e.to_string())
    }

    async fn load_branch(&self, session: &SessionId, leaf: &EntryId) -> Result<Vec<Message>, String> {
        let session = session.clone();
        let leaf = leaf.clone();
        self.call(move |store| store.load_branch(&session, &leaf)).await.map_err(|e| e.to_string())
    }

    async fn record_usage(
        &self,
        project: Option<&ProjectId>,
        session: &SessionId,
        model: &str,
        usage: &Usage,
        cost_usd: f64,
        now: i64,
    ) -> Result<(), String> {
        let project = project.cloned();
        let session = session.clone();
        let model = model.to_string();
        let usage = usage.clone();
        self.call(move |store| {
            UsageRepository::new(&store.conn).record(project.as_ref(), &session, &model, &usage, cost_usd, now)
        })
        .await
        .map_err(|err| err.to_string())
    }

    async fn ensure_child_session(&self, meta: kith_core::session::ChildSessionMeta<'_>) -> Result<(), String> {
        let child_id = meta.child_id.clone();
        let parent_id = meta.parent_id.clone();
        let project_id = meta.project_id.cloned();
        let subagent = meta.subagent.to_owned();
        let cwd = meta.cwd.to_string_lossy().into_owned();
        let model = meta.model.to_owned();
        let mode = meta.mode;
        let work_mode = meta.work_mode;
        let now = now_ms();
        self.call(move |store| {
            let repo = crate::owner_session_repo::OwnerSessionRepository::new(&store.conn);
            if repo.get(&child_id)?.is_some() {
                return Ok(());
            }
            repo.create(crate::owner_session_repo::NewOwnerSession {
                id: &child_id,
                project_id: project_id.as_ref(),
                parent_session_id: Some(&parent_id),
                subagent: Some(&subagent),
                cwd: Some(&cwd),
                model: Some(&model),
                permission_mode: mode,
                work_mode,
                owner_config: Default::default(),
                created_at: now,
            })
        })
        .await
        .map_err(|err| err.to_string())
    }
}

#[async_trait]
impl MessageQueue for StoreHandle {
    async fn enqueue_with_images(
        &self,
        session: &SessionId,
        kind: QueuedKind,
        text: String,
        images: Vec<kith_protocol::message::ImageAttachment>,
    ) -> Result<i64, String> {
        let session = session.clone();
        let now = now_ms();
        self.call(move |store| store.enqueue_message(&session, kind, &text, &images, now))
            .await
            .map_err(|e| e.to_string())
    }

    async fn drain_steer(&self, session: &SessionId) -> Result<Vec<QueuedMessage>, String> {
        let session = session.clone();
        self.call(move |store| store.drain_steer(&session)).await.map_err(|e| e.to_string())
    }

    async fn pop_follow_up(&self, session: &SessionId) -> Result<Option<QueuedMessage>, String> {
        let session = session.clone();
        self.call(move |store| store.pop_follow_up(&session)).await.map_err(|e| e.to_string())
    }

    async fn list_queued(&self, session: &SessionId) -> Result<Vec<QueuedMessage>, String> {
        let session = session.clone();
        self.call(move |store| store.list_queued(&session)).await.map_err(|e| e.to_string())
    }
}

#[async_trait]
impl CheckpointStore for StoreHandle {
    async fn save_checkpoint(&self, record: CheckpointRecord) -> Result<(), String> {
        self.call(move |store| CheckpointRepository::new(&store.conn).upsert(&record)).await.map_err(|e| e.to_string())
    }

    async fn list_checkpoints(&self, session_id: &SessionId) -> Result<Vec<CheckpointSummary>, String> {
        let sid = session_id.clone();
        self.call(move |store| CheckpointRepository::new(&store.conn).list_active(&sid))
            .await
            .map_err(|e| e.to_string())
    }

    async fn load_active_from(
        &self,
        session_id: &SessionId,
        target_id: &CheckpointId,
    ) -> Result<Option<Vec<CheckpointRecord>>, String> {
        let sid = session_id.clone();
        let tid = target_id.clone();
        self.call(move |store| CheckpointRepository::new(&store.conn).load_active_from(&sid, &tid))
            .await
            .map_err(|e| e.to_string())
    }

    async fn mark_restored_from(
        &self,
        session_id: &SessionId,
        target_id: &CheckpointId,
        restored_at: i64,
    ) -> Result<(), String> {
        let sid = session_id.clone();
        let tid = target_id.clone();
        self.call(move |store| CheckpointRepository::new(&store.conn).mark_restored_from(&sid, &tid, restored_at))
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}
