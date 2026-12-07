//! SQLite persistence for sessions and their append-only entry trees (`entries` table).

use crate::{Store, StoreError};
use kith_core::session::{Entry, EntryKind, rebuild_branch};
use kith_protocol::authz::{Action, authorize};
use kith_protocol::ids::{EntryId, ProfileId, SessionId, UserId, WorkspaceId};
use kith_protocol::message::Message;
use kith_protocol::model::Principal;
use kith_protocol::permission::PermissionMode;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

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
    pub status: SessionStatus,
    pub created_at: i64,
    pub updated_at: i64,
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
    #[allow(clippy::too_many_arguments)]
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
                "SELECT id, workspace_id, user_id, profile_id, parent_session_id, subagent, title, cwd, model, permission_mode, leaf_entry_id, status, created_at, updated_at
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
                        r.get::<_, String>(11)?,
                        r.get::<_, i64>(12)?,
                        r.get::<_, i64>(13)?,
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
            status: from_json_enum(&row.11)?,
            created_at: row.12,
            updated_at: row.13,
        })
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
}
