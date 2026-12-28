//! SQLite persistence for sessions and their append-only entry trees (`entries` table).

use crate::{Store, StoreError};
use kith_core::session::{Entry, EntryKind, QueuedMessage};
use kith_protocol::command::QueuedKind;
use kith_protocol::event::{AgentEvent, EventEnvelope};
use kith_protocol::ids::{CheckpointId, EntryId, SessionId};
use kith_protocol::message::{ContentBlock, ImageAttachment, Message, Role};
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
    /// Replace the stored `provider/model` spec. Used when a session still says `unconfigured`
    /// after a real provider has been configured.
    pub fn set_session_model(&self, id: &SessionId, model: &str, now: i64) -> Result<()> {
        let (provider, model) = model.split_once('/').map_or((None, model), |(p, m)| (Some(p), m));
        let n = self.conn.execute(
            "UPDATE sessions SET model = ?2, updated_at = ?3, provider = ?4 WHERE id = ?1",
            params![id.as_str(), model, now, provider],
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
    /// root-to-leaf order with each entry's `created_at` Unix millisecond timestamp.
    pub fn load_branch_entries_timed(&self, session: &SessionId, leaf: &EntryId) -> Result<Vec<(Entry, i64)>> {
        let mut st = self.conn.prepare(
            "WITH RECURSIVE branch(id, parent_id, kind, payload, created_at, depth) AS (
                 SELECT id, parent_id, kind, payload, created_at, 0
                 FROM entries
                 WHERE session_id = ?1 AND id = ?2
                 UNION ALL
                 SELECT e.id, e.parent_id, e.kind, e.payload, e.created_at, b.depth + 1
                 FROM entries e
                 JOIN branch b ON e.id = b.parent_id
                 WHERE e.session_id = ?1
             )
             SELECT id, parent_id, kind, payload, created_at FROM branch ORDER BY depth DESC",
        )?;
        let rows = st.query_map(params![session.as_str(), leaf.as_str()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })?;
        let mut entries = Vec::new();
        let mut count = 0usize;
        for row in rows {
            let (id, parent_id, kind, payload, created_at) = row?;
            count += 1;
            if let Some(decoded) = decode_entry_kind(&kind, &payload)? {
                entries.push((
                    Entry { id: EntryId::new(id), parent: parent_id.map(EntryId::new), kind: decoded },
                    created_at,
                ));
            }
        }
        if count == 0 {
            return Err(StoreError::NotFound("entry"));
        }
        Ok(entries)
    }

    /// Walk the `entries` tree from `leaf` back to root within `session` and return the path in
    /// root-to-leaf order.
    pub fn load_branch_entries(&self, session: &SessionId, leaf: &EntryId) -> Result<Vec<Entry>> {
        Ok(self.load_branch_entries_timed(session, leaf)?.into_iter().map(|(entry, _)| entry).collect())
    }

    /// Rebuild the active-branch model messages and aligned Unix millisecond timestamps from `leaf`
    /// to root, honouring compactions.
    pub fn load_branch_timed(&self, session: &SessionId, leaf: &EntryId) -> Result<(Vec<Message>, Vec<i64>)> {
        let entries = self.load_branch_entries_timed(session, leaf)?;
        kith_core::session::rebuild_branch_timed(&entries).map_err(StoreError::Invalid)
    }

    /// Rebuild the active-branch model messages from `leaf` to root, honouring compactions.
    pub fn load_branch(&self, session: &SessionId, leaf: &EntryId) -> Result<Vec<Message>> {
        self.load_branch_timed(session, leaf).map(|(messages, _)| messages)
    }

    /// Rewind `session`'s active branch leaf (`sessions.leaf_entry_id`) to the parent of
    /// `entry_id` without deleting the old branch entries, returning `(new_leaf, rebuilt_messages,
    /// original_images)` where `original_images` are any image attachments on `entry_id`.
    ///
    /// When `require_images_if_empty` is true, rejects rewinding if `entry_id` carries no images so
    /// an empty edit cannot leave the session modified.
    fn prepare_rewind_before(
        &self,
        session: &SessionId,
        entry_id: &EntryId,
        require_images_if_empty: bool,
    ) -> Result<(Option<EntryId>, Vec<Message>, Vec<ImageAttachment>)> {
        let source = crate::session_repo::SessionRepository::new(&self.conn)
            .get(session)?
            .ok_or(StoreError::NotFound("session"))?;
        let Some(leaf) = source.leaf_entry_id.as_ref() else {
            return Err(StoreError::NotFound("entry"));
        };
        let branch = self.load_branch_entries(session, leaf)?;
        let Some(target) = branch.iter().find(|entry| &entry.id == entry_id) else {
            return Err(StoreError::NotFound("entry"));
        };
        let EntryKind::Message(message) = &target.kind else {
            return Err(StoreError::Invalid("only user prompt entries can be edited".into()));
        };
        if message.role != Role::User || !kith_protocol::history::is_user_prompt(message) {
            return Err(StoreError::Invalid("only user prompt entries can be edited".into()));
        }
        let original_images: Vec<ImageAttachment> = message
            .content
            .iter()
            .filter_map(|block| match block {
                ContentBlock::Image { media_type, data, name } => {
                    Some(ImageAttachment { media_type: media_type.clone(), data: data.clone(), name: name.clone() })
                }
                _ => None,
            })
            .collect();
        if require_images_if_empty && original_images.is_empty() {
            return Err(StoreError::Invalid("message cannot be empty".into()));
        }
        let new_leaf = target.parent.clone();
        let messages = match &new_leaf {
            Some(parent) => self.load_branch(session, parent)?,
            None => Vec::new(),
        };
        Ok((new_leaf, messages, original_images))
    }

    /// Validate that `entry_id` on `session`'s active branch can be rewound and rebuilt without
    /// modifying SQLite. Used when an edit is combined with a checkpoint restore so both sides are
    /// checked before touching disk.
    pub fn validate_rewind_before(
        &self,
        session: &SessionId,
        entry_id: &EntryId,
        require_images_if_empty: bool,
    ) -> Result<(Option<EntryId>, Vec<ImageAttachment>)> {
        let (new_leaf, _, original_images) = self.prepare_rewind_before(session, entry_id, require_images_if_empty)?;
        Ok((new_leaf, original_images))
    }

    pub fn rewind_session_before(
        &self,
        session: &SessionId,
        entry_id: &EntryId,
        require_images_if_empty: bool,
        now: i64,
    ) -> Result<(Option<EntryId>, Vec<Message>, Vec<ImageAttachment>)> {
        self.rewind_session_before_with_restore(session, entry_id, require_images_if_empty, None, now)
    }

    /// Rewind `session`'s active branch to before `entry_id` and, when `restore_checkpoint` is
    /// `Some`, mark that checkpoint and newer active checkpoints as restored in the same SQLite
    /// transaction.
    pub fn rewind_session_before_with_restore(
        &self,
        session: &SessionId,
        entry_id: &EntryId,
        require_images_if_empty: bool,
        restore_checkpoint: Option<&CheckpointId>,
        now: i64,
    ) -> Result<(Option<EntryId>, Vec<Message>, Vec<ImageAttachment>)> {
        let tx = self.conn.unchecked_transaction()?;
        let (new_leaf, messages, original_images) =
            self.prepare_rewind_before(session, entry_id, require_images_if_empty)?;
        if let Some(cid) = restore_checkpoint {
            crate::checkpoint_repo::CheckpointRepository::new(&tx).mark_restored_from(session, cid, now)?;
        }
        tx.execute(
            "UPDATE sessions SET leaf_entry_id = ?2, status = 'idle', updated_at = ?3 WHERE id = ?1",
            params![session.as_str(), new_leaf.as_ref().map(EntryId::as_str), now],
        )?;
        tx.commit()?;
        Ok((new_leaf, messages, original_images))
    }

    /// Fork `source_session` at `from_entry` (or its current leaf when `None`), creating a new
    /// independent session with a cloned root-to-target entry branch (K-139).
    ///
    /// When `before` is true, `from_entry` is required and the clone stops before that entry, so a
    /// user prompt can be rewritten in the new session.
    pub fn fork_session(
        &self,
        source_session: &SessionId,
        from_entry: Option<&EntryId>,
        before: bool,
        new_session_id: &SessionId,
        now: i64,
    ) -> Result<crate::session_repo::SessionRecord> {
        use std::collections::HashMap;

        let source = crate::session_repo::SessionRepository::new(&self.conn)
            .get(source_session)?
            .ok_or(StoreError::NotFound("session"))?;
        if before && from_entry.is_none() {
            return Err(StoreError::Invalid("before requires from_entry".into()));
        }
        let target_leaf = from_entry.cloned().or_else(|| source.leaf_entry_id.clone());
        let mut branch = match &target_leaf {
            Some(leaf) => self.load_branch_entries(source_session, leaf)?,
            None => Vec::new(),
        };
        if before {
            if branch.last().map(|entry| &entry.id) != from_entry {
                return Err(StoreError::NotFound("entry"));
            }
            branch.pop();
        }

        let tx = self.conn.unchecked_transaction()?;
        let forked_title = source.title.as_ref().map(|t| format!("{t} (fork)"));
        let config =
            serde_json::to_string(&source.config).map_err(|e| StoreError::Invalid(format!("encode config: {e}")))?;
        tx.execute(
            "INSERT INTO sessions(id, project_id, parent_session_id, subagent, title, archived_at, cwd, model, permission_mode, config, leaf_entry_id, last_event_seq, status, created_at, updated_at, memory_project, memory_global)
             VALUES (?1, ?2, NULL, NULL, ?3, NULL, ?4, ?5, ?6, ?7, NULL, 0, 'idle', ?8, ?8, ?9, ?10)",
            params![
                new_session_id.as_str(),
                source.project_id.as_ref().map(|id| id.as_str()),
                forked_title.as_deref(),
                source.cwd.as_deref(),
                source.model.as_deref(),
                json_enum(&source.permission_mode),
                config,
                now,
                i64::from(source.memory_project),
                i64::from(source.memory_global),
            ],
        )?;

        let mut id_map: HashMap<String, EntryId> = HashMap::with_capacity(branch.len());
        let mut new_leaf: Option<EntryId> = None;
        for (idx, entry) in branch.iter().enumerate() {
            let new_id = EntryId::new(format!("fork-{}-{}", new_session_id.as_str(), idx + 1));
            id_map.insert(entry.id.as_str().to_owned(), new_id.clone());
        }
        for (idx, entry) in branch.iter().enumerate() {
            let new_id = id_map
                .get(entry.id.as_str())
                .cloned()
                .ok_or_else(|| StoreError::Invalid("missing mapped entry id".into()))?;
            let new_parent = entry.parent.as_ref().and_then(|p| id_map.get(p.as_str()).cloned());
            let mapped_kind = match &entry.kind {
                EntryKind::Compaction { summary, first_kept } => EntryKind::Compaction {
                    summary: summary.clone(),
                    first_kept: id_map.get(first_kept.as_str()).cloned().unwrap_or_else(|| new_id.clone()),
                },
                other => other.clone(),
            };
            let (kind_str, payload) = encode_entry_kind(&mapped_kind)?;
            let seq = (idx + 1) as i64;
            tx.execute(
                "INSERT INTO entries(id, session_id, parent_id, seq, kind, payload, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    new_id.as_str(),
                    new_session_id.as_str(),
                    new_parent.as_ref().map(|p| p.as_str()),
                    seq,
                    kind_str,
                    payload,
                    now,
                ],
            )?;
            new_leaf = Some(new_id);
        }
        if let Some(leaf) = &new_leaf {
            tx.execute(
                "UPDATE sessions SET leaf_entry_id = ?2, updated_at = ?3 WHERE id = ?1",
                params![new_session_id.as_str(), leaf.as_str(), now],
            )?;
        }
        tx.commit()?;
        crate::session_repo::SessionRepository::new(&self.conn)
            .get(new_session_id)?
            .ok_or(StoreError::NotFound("session"))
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
    pub fn enqueue_message(
        &self,
        session: &SessionId,
        kind: QueuedKind,
        text: &str,
        images: &[ImageAttachment],
        now: i64,
    ) -> Result<i64> {
        let exists: bool =
            self.conn
                .query_row("SELECT EXISTS(SELECT 1 FROM sessions WHERE id = ?1)", [session.as_str()], |r| r.get(0))?;
        if !exists {
            return Err(StoreError::NotFound("session"));
        }
        let images = serde_json::to_string(images).map_err(|err| StoreError::Invalid(err.to_string()))?;
        self.conn.execute(
            "INSERT INTO session_queue(session_id, kind, text, images, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![session.as_str(), json_enum(&kind), text, images, now],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Atomically pop all queued `steer` messages for `session` in FIFO order (L4: `all`).
    pub fn drain_steer(&self, session: &SessionId) -> Result<Vec<QueuedMessage>> {
        let tx = self.conn.unchecked_transaction()?;
        let mut messages = Vec::new();
        {
            let mut st = tx.prepare(
                "SELECT id, kind, text, images FROM session_queue WHERE session_id = ?1 AND kind = 'steer' ORDER BY id ASC",
            )?;
            let rows = st.query_map([session.as_str()], queued_row)?;
            for row in rows {
                messages.push(row?);
            }
        }
        if !messages.is_empty() {
            tx.execute("DELETE FROM session_queue WHERE session_id = ?1 AND kind = 'steer'", [session.as_str()])?;
        }
        tx.commit()?;
        Ok(messages)
    }

    /// Atomically pop the oldest queued `follow_up` message for `session` (L4: `one-at-a-time`).
    pub fn pop_follow_up(&self, session: &SessionId) -> Result<Option<QueuedMessage>> {
        let tx = self.conn.unchecked_transaction()?;
        let row = tx
            .query_row(
                "SELECT id, kind, text, images FROM session_queue WHERE session_id = ?1 AND kind = 'follow_up' ORDER BY id ASC LIMIT 1",
                [session.as_str()],
                queued_row,
            )
            .optional()?;
        if let Some(message) = &row {
            tx.execute("DELETE FROM session_queue WHERE id = ?1", [message.id])?;
        }
        tx.commit()?;
        Ok(row)
    }

    pub fn update_queued(
        &self,
        session: &SessionId,
        id: i64,
        action: kith_protocol::command::QueueAction,
    ) -> Result<()> {
        use kith_protocol::command::QueueAction;
        let sid = session.as_str();
        let changed = match action {
            QueueAction::Withdraw => {
                self.conn.execute("DELETE FROM session_queue WHERE session_id = ?1 AND id = ?2", params![sid, id])?
            }
            QueueAction::Edit { text } => self.conn.execute(
                "UPDATE session_queue SET text = ?3 WHERE session_id = ?1 AND id = ?2",
                params![sid, id, text],
            )?,
            QueueAction::SetKind { kind } => self.conn.execute(
                "UPDATE session_queue SET kind = ?3 WHERE session_id = ?1 AND id = ?2",
                params![sid, id, json_enum(&kind)],
            )?,
            QueueAction::SendNow => self.conn.execute(
                "UPDATE session_queue SET kind = 'steer' WHERE session_id = ?1 AND id = ?2",
                params![sid, id],
            )?,
        };
        if changed == 0 {
            return Err(StoreError::NotFound("queued message"));
        }
        Ok(())
    }

    /// List all pending queued messages for `session` without consuming them.
    pub fn list_queued(&self, session: &SessionId) -> Result<Vec<QueuedMessage>> {
        let mut st = self
            .conn
            .prepare("SELECT id, kind, text, images FROM session_queue WHERE session_id = ?1 ORDER BY id ASC")?;
        let rows = st.query_map([session.as_str()], queued_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }
}

fn queued_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<QueuedMessage> {
    let kind = row.get::<_, String>(1)?;
    let images: String = row.get(3)?;
    Ok(QueuedMessage {
        id: row.get(0)?,
        kind: serde_json::from_value(serde_json::Value::String(kind))
            .map_err(|err| rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, Box::new(err)))?,
        text: row.get(2)?,
        images: serde_json::from_str(&images)
            .map_err(|err| rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, Box::new(err)))?,
    })
}
