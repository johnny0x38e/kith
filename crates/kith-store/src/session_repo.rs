//! Session metadata.

use crate::{StoreError, layout::safe_segment, session::SessionStatus};
use kith_protocol::config::Config;
use kith_protocol::ids::{EntryId, ProjectId, SessionId};
use kith_protocol::permission::PermissionMode;
use rusqlite::{Connection, OptionalExtension, Row, params};

#[derive(Debug, Clone, PartialEq)]
pub struct SessionRecord {
    pub id: SessionId,
    pub project_id: Option<ProjectId>,
    pub parent_session_id: Option<SessionId>,
    pub subagent: Option<String>,
    pub title: Option<String>,
    pub archived_at: Option<i64>,
    pub pinned_at: Option<i64>,
    pub cwd: Option<String>,
    pub model: Option<String>,
    pub permission_mode: PermissionMode,
    pub config: Config,
    /// Project memory layer as it was when the session started.
    pub memory_project: bool,
    /// Global memory layer as it was when the session started.
    pub memory_global: bool,
    pub leaf_entry_id: Option<EntryId>,
    pub last_event_seq: u64,
    pub status: SessionStatus,
    pub created_at: i64,
    pub updated_at: i64,
}

pub struct NewSessionRecord<'a> {
    pub id: &'a SessionId,
    pub project_id: Option<&'a ProjectId>,
    pub parent_session_id: Option<&'a SessionId>,
    pub subagent: Option<&'a str>,
    pub cwd: Option<&'a str>,
    pub model: Option<&'a str>,
    pub permission_mode: PermissionMode,
    pub config: Config,
    pub created_at: i64,
}

pub struct SessionRepository<'a> {
    conn: &'a Connection,
}

impl<'a> SessionRepository<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn create(&self, session: NewSessionRecord<'_>) -> Result<(), StoreError> {
        safe_segment(session.id.as_str())?;
        if let Some(project) = session.project_id {
            safe_segment(project.as_str())?;
        }
        if let Some(parent) = session.parent_session_id {
            let belongs_to_project: bool = self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM sessions WHERE id = ?1 AND project_id IS ?2)",
                params![parent.as_str(), session.project_id.map(ProjectId::as_str)],
                |row| row.get(0),
            )?;
            if !belongs_to_project {
                return Err(StoreError::NotFound("parent session"));
            }
        }
        let mode = serde_json::to_value(session.permission_mode).map_err(|err| StoreError::Invalid(err.to_string()))?;
        let mode = mode.as_str().ok_or_else(|| StoreError::Invalid("invalid permission mode".into()))?;
        let config = serde_json::to_string(&session.config).map_err(|err| StoreError::Invalid(err.to_string()))?;
        let (memory_project, memory_global) =
            self.starting_layers(session.parent_session_id, session.project_id, &session.config)?;
        let (provider, model) =
            session.model.and_then(|s| s.split_once('/')).map_or((None, session.model), |(p, m)| (Some(p), Some(m)));
        self.conn.execute(
            "INSERT INTO sessions (id, project_id, parent_session_id, subagent, cwd, model, permission_mode, config, created_at, updated_at, memory_project, memory_global, provider) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?9,?10,?11,?12)",
            params![session.id.as_str(), session.project_id.map(ProjectId::as_str), session.parent_session_id.map(SessionId::as_str), session.subagent, session.cwd, model, mode, config, session.created_at, i64::from(memory_project), i64::from(memory_global), provider],
        )?;
        Ok(())
    }

    pub fn get(&self, id: &SessionId) -> Result<Option<SessionRecord>, StoreError> {
        self.conn
            .query_row(
                "SELECT id, project_id, parent_session_id, subagent, title, cwd, CASE WHEN provider IS NULL THEN model ELSE provider || '/' || model END, permission_mode, leaf_entry_id, last_event_seq, status, created_at, updated_at, config, archived_at, memory_project, memory_global, pinned_at FROM sessions WHERE id = ?1",
                [id.as_str()],
                session_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list(&self, project_id: Option<&ProjectId>, limit: usize) -> Result<Vec<SessionRecord>, StoreError> {
        self.list_with_archived(project_id, false, limit)
    }

    pub fn list_with_archived(
        &self,
        project_id: Option<&ProjectId>,
        include_archived: bool,
        limit: usize,
    ) -> Result<Vec<SessionRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, project_id, parent_session_id, subagent, title, cwd, CASE WHEN provider IS NULL THEN model ELSE provider || '/' || model END, permission_mode, leaf_entry_id, last_event_seq, status, created_at, updated_at, config, archived_at, memory_project, memory_global, pinned_at FROM sessions WHERE (?1 IS NULL OR project_id = ?1) AND parent_session_id IS NULL AND (?3 OR archived_at IS NULL) ORDER BY (pinned_at IS NULL), pinned_at DESC, updated_at DESC, id LIMIT ?2",
        )?;
        let sessions = stmt
            .query_map(
                params![project_id.map(ProjectId::as_str), limit.clamp(1, 500) as i64, include_archived],
                session_row,
            )?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(sessions)
    }

    pub fn rename(&self, id: &SessionId, title: &str, now: i64) -> Result<bool, StoreError> {
        Ok(self.conn.execute(
            "UPDATE sessions SET title = ?1, updated_at = ?2 WHERE id = ?3",
            params![title, now, id.as_str()],
        )? > 0)
    }

    /// Set the title only when it is still empty (automatic title generation).
    pub fn rename_if_untitled(&self, id: &SessionId, title: &str, now: i64) -> Result<bool, StoreError> {
        Ok(self.conn.execute(
            "UPDATE sessions SET title = ?1, updated_at = ?2 WHERE id = ?3 AND (title IS NULL OR trim(title) = '')",
            params![title, now, id.as_str()],
        )? > 0)
    }

    pub fn rename_if_title(
        &self,
        id: &SessionId,
        expected: Option<&str>,
        title: &str,
        now: i64,
    ) -> Result<bool, StoreError> {
        Ok(self.conn.execute(
            "UPDATE sessions SET title = ?1, updated_at = ?2 WHERE id = ?3 AND title IS ?4",
            params![title, now, id.as_str(), expected],
        )? > 0)
    }

    pub fn set_archived(&self, id: &SessionId, archived_at: Option<i64>, now: i64) -> Result<bool, StoreError> {
        Ok(self.conn.execute(
            "UPDATE sessions SET archived_at = ?1, pinned_at = CASE WHEN ?1 IS NOT NULL THEN NULL ELSE pinned_at END, updated_at = ?2 WHERE id = ?3",
            params![archived_at, now, id.as_str()],
        )? > 0)
    }

    /// Pin or unpin a top-level session without changing `updated_at`.
    pub fn set_pinned(&self, id: &SessionId, pinned_at: Option<i64>) -> Result<bool, StoreError> {
        let row: Option<(Option<String>, Option<i64>)> = self
            .conn
            .query_row("SELECT parent_session_id, archived_at FROM sessions WHERE id = ?1", [id.as_str()], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?;
        let Some((parent_session_id, archived_at)) = row else {
            return Ok(false);
        };
        if parent_session_id.is_some() {
            return Err(StoreError::Invalid("cannot pin a subagent session".into()));
        }
        if pinned_at.is_some() && archived_at.is_some() {
            return Err(StoreError::Conflict("cannot pin an archived session".into()));
        }
        self.conn.execute("UPDATE sessions SET pinned_at = ?1 WHERE id = ?2", params![pinned_at, id.as_str()])?;
        Ok(true)
    }

    fn starting_layers(
        &self,
        parent: Option<&SessionId>,
        project_id: Option<&ProjectId>,
        config: &Config,
    ) -> Result<(bool, bool), StoreError> {
        if let Some(parent) = parent {
            let layers = self.conn.query_row(
                "SELECT memory_project, memory_global FROM sessions WHERE id = ?1",
                [parent.as_str()],
                |row| Ok((row.get::<_, i64>(0)? != 0, row.get::<_, i64>(1)? != 0)),
            )?;
            return Ok(layers);
        }
        let Some(project_id) = project_id else {
            return Ok((false, config.memory.global));
        };
        let (enabled, use_global) = self.conn.query_row(
            "SELECT memory_enabled, use_global_memory FROM projects WHERE id = ?1",
            [project_id.as_str()],
            |row| {
                let text: Option<String> = row.get(1)?;
                Ok((row.get::<_, i64>(0)? != 0, text))
            },
        )?;
        let use_global = match use_global.as_deref() {
            Some("on") => Some(true),
            Some("off") => Some(false),
            _ => None,
        };
        let layers = config.memory.layers(enabled, use_global);
        Ok((layers.project, layers.global))
    }

    pub fn delete(&self, id: &SessionId) -> Result<bool, StoreError> {
        Ok(self.conn.execute("DELETE FROM sessions WHERE id = ?1", [id.as_str()])? > 0)
    }
}

fn session_row(row: &Row<'_>) -> rusqlite::Result<SessionRecord> {
    let mode: String = row.get(7)?;
    let mode = serde_json::from_value(serde_json::Value::String(mode))
        .map_err(|err| rusqlite::Error::FromSqlConversionFailure(7, rusqlite::types::Type::Text, Box::new(err)))?;
    let status: String = row.get(10)?;
    let status = serde_json::from_value(serde_json::Value::String(status))
        .map_err(|err| rusqlite::Error::FromSqlConversionFailure(10, rusqlite::types::Type::Text, Box::new(err)))?;
    Ok(SessionRecord {
        id: SessionId::new(row.get::<_, String>(0)?),
        project_id: row.get::<_, Option<String>>(1)?.map(ProjectId::new),
        parent_session_id: row.get::<_, Option<String>>(2)?.map(SessionId::new),
        subagent: row.get(3)?,
        title: row.get(4)?,
        cwd: row.get(5)?,
        model: row.get(6)?,
        permission_mode: mode,
        config: {
            let text: String = row.get(13)?;
            serde_json::from_str(&text).map_err(|err| {
                rusqlite::Error::FromSqlConversionFailure(13, rusqlite::types::Type::Text, Box::new(err))
            })?
        },
        memory_project: row.get::<_, i64>(15)? != 0,
        memory_global: row.get::<_, i64>(16)? != 0,
        leaf_entry_id: row.get::<_, Option<String>>(8)?.map(EntryId::new),
        last_event_seq: row.get(9)?,
        status,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
        archived_at: row.get(14)?,
        pinned_at: row.get(17)?,
    })
}
