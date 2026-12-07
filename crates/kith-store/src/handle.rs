//! Dedicated worker-thread handle around [`Store`].
//!
//! `rusqlite::Connection` is `Send` but not `Sync`. [`StoreHandle`] moves a [`Store`] onto one OS
//! thread and dispatches closures over an unbounded channel so async callers (such as
//! [`SessionStore`] and `kithd` handlers) never block Tokio worker threads and SQLite writes stay
//! serialized.

use crate::{Store, StoreError};
use async_trait::async_trait;
use kith_core::audit::now_ms;
use kith_core::session::{Entry, SessionStore};
use kith_protocol::ids::{EntryId, SessionId};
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
    pub fn spawn(store: Store) -> Self {
        let (tx, mut rx) = mpsc::unbounded_channel::<DbJob>();
        std::thread::Builder::new()
            .name("kith-store".into())
            .spawn(move || {
                while let Some(job) = rx.blocking_recv() {
                    job(&store);
                }
            })
            .expect("failed to spawn kith-store worker thread");
        Self { tx }
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        Ok(Self::spawn(Store::open(path)?))
    }

    pub fn open_in_memory() -> Result<Self, StoreError> {
        Ok(Self::spawn(Store::open_in_memory()?))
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
}
