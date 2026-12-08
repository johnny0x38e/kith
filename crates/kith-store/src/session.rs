//! SQLite persistence for sessions and their append-only entry trees (`entries` table).

use crate::{Store, StoreError};
use kith_core::session::{Entry, EntryKind, QueuedMessage, rebuild_branch};
use kith_protocol::authz::{Action, authorize};
use kith_protocol::command::QueuedKind;
use kith_protocol::event::{AgentEvent, EventEnvelope};
use kith_protocol::ids::{EntryId, ProfileId, SessionId, UserId, WorkspaceId};
use kith_protocol::message::Message;
use kith_protocol::model::Principal;
use kith_protocol::permission::PermissionMode;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};

type Result<T> = std::result::Result<T, StoreError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Idle,
    Running,
    WaitingPermission,
    Interrupted,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionMeta {
    pub id: SessionId,
    pub workspace_id: WorkspaceId,
    pub user_id: UserId,
    pub profile_id: ProfileId,
    pub parent_session_id: Option<SessionId>,
    pub subagent: Option<String>,
    pub title: Option<String>,
    pub cwd: Option<String>,
    pub model: Option<String>,
    pub permission_mode: PermissionMode,
    pub leaf_entry_id: Option<EntryId>,
    pub last_event_seq: u64,
    pub status: SessionStatus,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Per-session monotonic event sequence generator (SSE `Last-Event-ID`, separate from `entries.seq`).
///
/// Both durable and ephemeral (`ItemDelta`) events consume a sequence number so live clients see a
/// single ordered stream; only durable events are written to `session_events`.
pub struct EventSequencer {
    session_id: SessionId,
    next_seq: AtomicU64,
}

impl EventSequencer {
    /// Start allocating strictly after `last_seq` (loaded from [`Store::last_event_seq`]).
    pub fn new(session_id: SessionId, last_seq: u64) -> Self {
        Self { session_id, next_seq: AtomicU64::new(last_seq.saturating_add(1)) }
    }

    /// Wrap `event` in an [`EventEnvelope`] with the next per-session sequence number.
    pub fn wrap(&self, event: AgentEvent, ts: i64) -> EventEnvelope {
        let seq = self.next_seq.fetch_add(1, Ordering::SeqCst);
        EventEnvelope { session_id: self.session_id.clone(), seq, ts, event }
    }
}

#[derive(Serialize, Deserialize)]
struct CompactionPayload {
    summary: String,
    first_kept: EntryId,
}

#[derive(Serialize, Deserialize)]
struct ModeChangePayload {
    mode: PermissionMode,
}

fn json_enum<T: Serialize>(v: &T) -> String {
    serde_json::to_value(v).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

fn from_json_enum<T: serde::de::DeserializeOwned>(s: &str) -> Result<T> {
    serde_json::from_value(serde_json::Value::String(s.to_string()))
        .map_err(|e| StoreError::Invalid(format!("bad stored enum {s:?}: {e}")))
}

fn encode_entry_kind(kind: &EntryKind) -> Result<(&'static str, String)> {
    match kind {
        EntryKind::Message(msg) => {
            Ok(("message", serde_json::to_string(msg).map_err(|e| StoreError::Invalid(e.to_string()))?))
        }
        EntryKind::Compaction { summary, first_kept } => Ok((
            "compaction",
            serde_json::to_string(&CompactionPayload { summary: summary.clone(), first_kept: first_kept.clone() })
                .map_err(|e| StoreError::Invalid(e.to_string()))?,
        )),
        EntryKind::ModeChange(mode) => Ok((
            "mode_change",
            serde_json::to_string(&ModeChangePayload { mode: *mode })
                .map_err(|e| StoreError::Invalid(e.to_string()))?,
        )),
    }
}

fn decode_entry_kind(kind: &str, payload: &str) -> Result<Option<EntryKind>> {
    match kind {
        "message" => {
            let msg: Message =
                serde_json::from_str(payload).map_err(|e| StoreError::Invalid(format!("bad message entry: {e}")))?;
            Ok(Some(EntryKind::Message(msg)))
        }
        "compaction" => {
            let c: CompactionPayload =
                serde_json::from_str(payload).map_err(|e| StoreError::Invalid(format!("bad compaction entry: {e}")))?;
            Ok(Some(EntryKind::Compaction { summary: c.summary, first_kept: c.first_kept }))
        }
        "mode_change" => {
            let m: ModeChangePayload = serde_json::from_str(payload)
                .map_err(|e| StoreError::Invalid(format!("bad mode_change entry: {e}")))?;
            Ok(Some(EntryKind::ModeChange(m.mode)))
        }
        // Reserved entry kinds (`model_change`, `note`) do not produce conversation messages.
        "model_change" | "note" => Ok(None),
        other => Err(StoreError::Invalid(format!("unknown entry kind {other:?}"))),
    }
}

impl Store {
    /// Create a session owned by `p`. When `parent_session_id` is set (subagent child), it must
    /// belong to the same `(workspace, user, profile)`.
    #[expect(clippy::too_many_arguments)]
    pub fn create_session(
        &self,
        p: &Principal,
        id: &SessionId,
        cwd: Option<&str>,
        model: Option<&str>,
        permission_mode: PermissionMode,
        parent_session_id: Option<&SessionId>,
        subagent: Option<&str>,
        now: i64,
    ) -> Result<SessionMeta> {
        if let Some(parent) = parent_session_id {
            let exists: bool = self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM sessions WHERE workspace_id = ?1 AND user_id = ?2 AND profile_id = ?3 AND id = ?4)",
                params![p.workspace_id.as_str(), p.user_id.as_str(), p.profile_id.as_str(), parent.as_str()],
                |r| r.get(0),
            )?;
            if !exists {
                return Err(StoreError::NotFound("parent session"));
            }
        }
        self.conn.execute(
            "INSERT INTO sessions(id, workspace_id, user_id, profile_id, parent_session_id, subagent, cwd, model, permission_mode, created_at, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?10)",
            params![
                id.as_str(),
                p.workspace_id.as_str(),
                p.user_id.as_str(),
                p.profile_id.as_str(),
                parent_session_id.map(|s| s.as_str()),
                subagent,
                cwd,
                model,
                json_enum(&permission_mode),
                now
            ],
        )?;
        self.get_session(p, id)
    }

    /// Fetch session metadata. Sessions are private to their owner (even admins get `NotFound`).
    pub fn get_session(&self, p: &Principal, id: &SessionId) -> Result<SessionMeta> {
        let row = self
            .conn
            .query_row(
                "SELECT id, workspace_id, user_id, profile_id, parent_session_id, subagent, title, cwd, model, permission_mode, leaf_entry_id, last_event_seq, status, created_at, updated_at
                 FROM sessions WHERE workspace_id = ?1 AND id = ?2",
                params![p.workspace_id.as_str(), id.as_str()],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, Option<String>>(5)?,
                        r.get::<_, Option<String>>(6)?,
                        r.get::<_, Option<String>>(7)?,
                        r.get::<_, Option<String>>(8)?,
                        r.get::<_, String>(9)?,
                        r.get::<_, Option<String>>(10)?,
                        r.get::<_, i64>(11)?,
                        r.get::<_, String>(12)?,
                        r.get::<_, i64>(13)?,
                        r.get::<_, i64>(14)?,
                    ))
                },
            )
            .optional()?
            .ok_or(StoreError::NotFound("session"))?;

        let owner = UserId::new(row.2);
        if authorize(p, &Action::ReadUserData { owner: &owner }).is_err() {
            return Err(StoreError::NotFound("session"));
        }

        Ok(SessionMeta {
            id: SessionId::new(row.0),
            workspace_id: WorkspaceId::new(row.1),
            user_id: owner,
            profile_id: ProfileId::new(row.3),
            parent_session_id: row.4.map(SessionId::new),
            subagent: row.5,
            title: row.6,
            cwd: row.7,
            model: row.8,
            permission_mode: from_json_enum(&row.9)?,
            leaf_entry_id: row.10.map(EntryId::new),
            last_event_seq: row.11 as u64,
            status: from_json_enum(&row.12)?,
            created_at: row.13,
            updated_at: row.14,
        })
    }

    /// List top-level sessions owned by `p.user_id` in `p.workspace_id`, optionally filtered by
    /// `profile_id`, ordered most recently updated first. Sessions are always private to their
    /// owner (even admins only see their own sessions).
    pub fn list_sessions(
        &self,
        p: &Principal,
        profile_filter: Option<&ProfileId>,
        limit: usize,
    ) -> Result<Vec<SessionMeta>> {
        let cap = limit.clamp(1, 500) as i64;
        let sql = if profile_filter.is_some() {
            "SELECT id, workspace_id, user_id, profile_id, parent_session_id, subagent, title, cwd, model, permission_mode, leaf_entry_id, last_event_seq, status, created_at, updated_at
             FROM sessions
             WHERE workspace_id = ?1 AND user_id = ?2 AND parent_session_id IS NULL AND profile_id = ?3
             ORDER BY updated_at DESC, created_at DESC, id DESC
             LIMIT ?4"
        } else {
            "SELECT id, workspace_id, user_id, profile_id, parent_session_id, subagent, title, cwd, model, permission_mode, leaf_entry_id, last_event_seq, status, created_at, updated_at
             FROM sessions
             WHERE workspace_id = ?1 AND user_id = ?2 AND parent_session_id IS NULL
             ORDER BY updated_at DESC, created_at DESC, id DESC
             LIMIT ?3"
        };
        let mut st = self.conn.prepare(sql)?;
        let map_row = |r: &rusqlite::Row<'_>| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, String>(9)?,
                r.get::<_, Option<String>>(10)?,
                r.get::<_, i64>(11)?,
                r.get::<_, String>(12)?,
                r.get::<_, i64>(13)?,
                r.get::<_, i64>(14)?,
            ))
        };
        let rows = if let Some(pid) = profile_filter {
            st.query_map(params![p.workspace_id.as_str(), p.user_id.as_str(), pid.as_str(), cap], map_row)?
                .collect::<std::result::Result<Vec<_>, _>>()?
        } else {
            st.query_map(params![p.workspace_id.as_str(), p.user_id.as_str(), cap], map_row)?
                .collect::<std::result::Result<Vec<_>, _>>()?
        };

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(SessionMeta {
                id: SessionId::new(row.0),
                workspace_id: WorkspaceId::new(row.1),
                user_id: UserId::new(row.2),
                profile_id: ProfileId::new(row.3),
                parent_session_id: row.4.map(SessionId::new),
                subagent: row.5,
                title: row.6,
                cwd: row.7,
                model: row.8,
                permission_mode: from_json_enum(&row.9)?,
                leaf_entry_id: row.10.map(EntryId::new),
                last_event_seq: row.11 as u64,
                status: from_json_enum(&row.12)?,
                created_at: row.13,
                updated_at: row.14,
            });
        }
        Ok(out)
    }

    /// Replace the stored `provider/model` spec. Used when a session still says `unconfigured`
    /// after a real provider has been configured.
    pub fn set_session_model(&self, id: &SessionId, model: &str, now: i64) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE sessions SET model = ?2, updated_at = ?3 WHERE id = ?1",
            params![id.as_str(), model, now],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound("session"));
        }
        Ok(())
    }

    /// Persist the session's current permission mode. The entry tree records the change separately
    /// as a `mode_change` entry; this column is what snapshots and reloads read.
    pub fn set_session_permission_mode(&self, id: &SessionId, mode: PermissionMode, now: i64) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE sessions SET permission_mode = ?2, updated_at = ?3 WHERE id = ?1",
            params![id.as_str(), json_enum(&mode), now],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound("session"));
        }
        Ok(())
    }

    /// Update a session's lifecycle status (`idle`, `running`, `waiting_permission`, `interrupted`,
    /// `error`).
    pub fn set_session_status(&self, id: &SessionId, status: SessionStatus, now: i64) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE sessions SET status = ?2, updated_at = ?3 WHERE id = ?1",
            params![id.as_str(), json_enum(&status), now],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound("session"));
        }
        Ok(())
    }

    /// Startup reconciliation (L9): mark sessions left in an active turn (`running` or
    /// `waiting_permission`) by a prior crash as `interrupted`. Returns the number of rows updated.
    pub fn reconcile_interrupted_sessions(&self, now: i64) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE sessions SET status = 'interrupted', updated_at = ?1 WHERE status IN ('running', 'waiting_permission')",
            [now],
        )?)
    }

    /// Append one entry to a session tree, assigning the next per-session `seq` and advancing
    /// `sessions.leaf_entry_id`. Returns the assigned `seq`.
    pub fn append_entry(&self, session: &SessionId, entry: &Entry, now: i64) -> Result<i64> {
        let (kind, payload) = encode_entry_kind(&entry.kind)?;
        let tx = self.conn.unchecked_transaction()?;
        let session_exists: bool =
            tx.query_row("SELECT EXISTS(SELECT 1 FROM sessions WHERE id = ?1)", [session.as_str()], |r| r.get(0))?;
        if !session_exists {
            return Err(StoreError::NotFound("session"));
        }
        if let Some(parent) = &entry.parent {
            let parent_in_session: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM entries WHERE session_id = ?1 AND id = ?2)",
                params![session.as_str(), parent.as_str()],
                |r| r.get(0),
            )?;
            if !parent_in_session {
                return Err(StoreError::NotFound("parent entry"));
            }
        }
        let seq: i64 = tx.query_row(
            "SELECT COALESCE(MAX(seq), 0) + 1 FROM entries WHERE session_id = ?1",
            [session.as_str()],
            |r| r.get(0),
        )?;
        tx.execute(
            "INSERT INTO entries(id, session_id, parent_id, seq, kind, payload, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                entry.id.as_str(),
                session.as_str(),
                entry.parent.as_ref().map(|p| p.as_str()),
                seq,
                kind,
                payload,
                now
            ],
        )?;
        tx.execute(
            "UPDATE sessions SET leaf_entry_id = ?2, updated_at = ?3 WHERE id = ?1",
            params![session.as_str(), entry.id.as_str(), now],
        )?;
        tx.commit()?;
        Ok(seq)
    }

    /// Walk the `entries` tree from `leaf` back to root within `session` and return the path in
    /// root-to-leaf order.
    pub fn load_branch_entries(&self, session: &SessionId, leaf: &EntryId) -> Result<Vec<Entry>> {
        let mut st = self.conn.prepare(
            "WITH RECURSIVE branch(id, parent_id, kind, payload, depth) AS (
                 SELECT id, parent_id, kind, payload, 0
                 FROM entries
                 WHERE session_id = ?1 AND id = ?2
                 UNION ALL
                 SELECT e.id, e.parent_id, e.kind, e.payload, b.depth + 1
                 FROM entries e
                 JOIN branch b ON e.id = b.parent_id
                 WHERE e.session_id = ?1
             )
             SELECT id, parent_id, kind, payload FROM branch ORDER BY depth DESC",
        )?;
        let rows = st.query_map(params![session.as_str(), leaf.as_str()], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?))
        })?;
        let mut entries = Vec::new();
        let mut count = 0usize;
        for row in rows {
            let (id, parent_id, kind, payload) = row?;
            count += 1;
            if let Some(decoded) = decode_entry_kind(&kind, &payload)? {
                entries.push(Entry { id: EntryId::new(id), parent: parent_id.map(EntryId::new), kind: decoded });
            }
        }
        if count == 0 {
            return Err(StoreError::NotFound("entry"));
        }
        Ok(entries)
    }

    /// Rebuild the active-branch model messages from `leaf` to root, honouring compactions.
    pub fn load_branch(&self, session: &SessionId, leaf: &EntryId) -> Result<Vec<Message>> {
        let entries = self.load_branch_entries(session, leaf)?;
        rebuild_branch(&entries).map_err(StoreError::Invalid)
    }

    /// Return the highest event `seq` recorded for `session` (0 if none yet).
    pub fn last_event_seq(&self, session: &SessionId) -> Result<u64> {
        let seq: Option<i64> = self
            .conn
            .query_row("SELECT last_event_seq FROM sessions WHERE id = ?1", [session.as_str()], |r| r.get(0))
            .optional()?;
        Ok(seq.ok_or(StoreError::NotFound("session"))? as u64)
    }

    /// Persist a durable [`EventEnvelope`] to `session_events` and advance `sessions.last_event_seq`.
    ///
    /// Ephemeral events (`!envelope.event.is_durable()`, i.e. `ItemDelta`) are intentionally NOT
    /// persisted and return `Ok(false)`. Durable events return `Ok(true)`.
    pub fn record_event(&self, envelope: &EventEnvelope) -> Result<bool> {
        if envelope.seq == 0 {
            return Err(StoreError::Invalid("event seq must be >= 1".into()));
        }
        if !envelope.event.is_durable() {
            return Ok(false);
        }
        let payload = serde_json::to_string(&envelope.event).map_err(|e| StoreError::Invalid(e.to_string()))?;
        let tx = self.conn.unchecked_transaction()?;
        let updated = tx.execute(
            "UPDATE sessions SET last_event_seq = MAX(last_event_seq, ?2) WHERE id = ?1",
            params![envelope.session_id.as_str(), envelope.seq as i64],
        )?;
        if updated == 0 {
            return Err(StoreError::NotFound("session"));
        }
        tx.execute(
            "INSERT INTO session_events(session_id, seq, ts, payload) VALUES (?1, ?2, ?3, ?4)",
            params![envelope.session_id.as_str(), envelope.seq as i64, envelope.ts, payload],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Replay durable events for `session` strictly after `after_seq` (`Last-Event-ID`), ordered by
    /// ascending `seq`.
    pub fn list_events_after(&self, session: &SessionId, after_seq: u64) -> Result<Vec<EventEnvelope>> {
        let mut st = self.conn.prepare(
            "SELECT seq, ts, payload FROM session_events WHERE session_id = ?1 AND seq > ?2 ORDER BY seq ASC",
        )?;
        let rows = st.query_map(params![session.as_str(), after_seq as i64], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (seq, ts, payload) = row?;
            let event: AgentEvent =
                serde_json::from_str(&payload).map_err(|e| StoreError::Invalid(format!("bad session event: {e}")))?;
            out.push(EventEnvelope { session_id: session.clone(), seq: seq as u64, ts, event });
        }
        Ok(out)
    }

    // ---- persistent steer / follow-up queues (L4) -----------------------------------------------

    /// Enqueue a `steer` or `follow_up` message for `session`. Survives daemon restarts.
    pub fn enqueue_message(&self, session: &SessionId, kind: QueuedKind, text: &str, now: i64) -> Result<i64> {
        let exists: bool =
            self.conn
                .query_row("SELECT EXISTS(SELECT 1 FROM sessions WHERE id = ?1)", [session.as_str()], |r| r.get(0))?;
        if !exists {
            return Err(StoreError::NotFound("session"));
        }
        self.conn.execute(
            "INSERT INTO session_queue(session_id, kind, text, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![session.as_str(), json_enum(&kind), text, now],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Atomically pop all queued `steer` messages for `session` in FIFO order (L4: `all`).
    pub fn drain_steer(&self, session: &SessionId) -> Result<Vec<String>> {
        let tx = self.conn.unchecked_transaction()?;
        let mut texts = Vec::new();
        {
            let mut st =
                tx.prepare("SELECT text FROM session_queue WHERE session_id = ?1 AND kind = 'steer' ORDER BY id ASC")?;
            let rows = st.query_map([session.as_str()], |r| r.get::<_, String>(0))?;
            for row in rows {
                texts.push(row?);
            }
        }
        if !texts.is_empty() {
            tx.execute("DELETE FROM session_queue WHERE session_id = ?1 AND kind = 'steer'", [session.as_str()])?;
        }
        tx.commit()?;
        Ok(texts)
    }

    /// Atomically pop the oldest queued `follow_up` message for `session` (L4: `one-at-a-time`).
    pub fn pop_follow_up(&self, session: &SessionId) -> Result<Option<String>> {
        let tx = self.conn.unchecked_transaction()?;
        let row: Option<(i64, String)> = tx
            .query_row(
                "SELECT id, text FROM session_queue WHERE session_id = ?1 AND kind = 'follow_up' ORDER BY id ASC LIMIT 1",
                [session.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let out = if let Some((id, text)) = row {
            tx.execute("DELETE FROM session_queue WHERE id = ?1", [id])?;
            Some(text)
        } else {
            None
        };
        tx.commit()?;
        Ok(out)
    }

    /// List all pending queued messages for `session` without consuming them.
    pub fn list_queued(&self, session: &SessionId) -> Result<Vec<QueuedMessage>> {
        let mut st =
            self.conn.prepare("SELECT id, kind, text FROM session_queue WHERE session_id = ?1 ORDER BY id ASC")?;
        let rows = st.query_map([session.as_str()], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, kind, text) = row?;
            out.push(QueuedMessage { id, kind: from_json_enum(&kind)?, text });
        }
        Ok(out)
    }
}
