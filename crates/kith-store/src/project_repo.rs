//! Project persistence.

use crate::{StoreError, layout::safe_segment};
use kith_protocol::{
    ids::{ProjectId, SessionId},
    model::Project,
};
use rusqlite::{Connection, OptionalExtension, Row, params};

const PROJECT_COLUMNS: &str =
    "id, root_path, name, sandbox_override, memory_enabled, use_global_memory, pinned_at, created_at, last_used_at";

pub struct ProjectRepository<'a> {
    conn: &'a Connection,
}

impl<'a> ProjectRepository<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn create(&self, id: &ProjectId, root_path: &str, name: &str, now: i64) -> Result<(), StoreError> {
        safe_segment(id.as_str())?;
        self.conn.execute(
            "INSERT INTO projects (id, root_path, name, created_at, last_used_at) VALUES (?1, ?2, ?3, ?4, ?4)",
            params![id.as_str(), root_path, name, now],
        )?;
        Ok(())
    }

    /// Register a root or update the existing project's last-use time.
    pub fn register(&self, id: &ProjectId, root_path: &str, name: &str, now: i64) -> Result<Project, StoreError> {
        safe_segment(id.as_str())?;
        self.conn.execute(
            "INSERT INTO projects (id, root_path, name, created_at, last_used_at) VALUES (?1, ?2, ?3, ?4, ?4) ON CONFLICT(root_path) DO UPDATE SET last_used_at = excluded.last_used_at",
            params![id.as_str(), root_path, name, now],
        )?;
        self.get_by_root(root_path)?.ok_or(StoreError::NotFound("project"))
    }

    pub fn get(&self, id: &ProjectId) -> Result<Option<Project>, StoreError> {
        self.conn
            .query_row(&format!("SELECT {PROJECT_COLUMNS} FROM projects WHERE id = ?1"), [id.as_str()], project_row)
            .optional()
            .map_err(StoreError::from)
    }

    pub fn get_by_root(&self, root_path: &str) -> Result<Option<Project>, StoreError> {
        self.conn
            .query_row(
                &format!("SELECT {PROJECT_COLUMNS} FROM projects WHERE root_path = ?1"),
                [root_path],
                project_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list(&self) -> Result<Vec<Project>, StoreError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {PROJECT_COLUMNS} FROM projects ORDER BY (pinned_at IS NULL), pinned_at DESC, last_used_at DESC, id"
        ))?;
        let projects = stmt.query_map([], project_row)?.collect::<Result<Vec<_>, _>>()?;
        Ok(projects)
    }

    /// Pin or unpin a project without changing `last_used_at`.
    pub fn set_pinned(&self, id: &ProjectId, pinned_at: Option<i64>) -> Result<bool, StoreError> {
        let count =
            self.conn.execute("UPDATE projects SET pinned_at = ?1 WHERE id = ?2", params![pinned_at, id.as_str()])?;
        Ok(count != 0)
    }

    /// `None` clears the override so the project follows the global sandbox switch.
    pub fn set_sandbox_override(&self, id: &ProjectId, value: Option<bool>) -> Result<bool, StoreError> {
        let text = tri_text(value);
        let count =
            self.conn.execute("UPDATE projects SET sandbox_override = ?1 WHERE id = ?2", params![text, id.as_str()])?;
        Ok(count != 0)
    }

    /// Turn the project memory layer on or off. Returns false if the project is missing.
    pub fn set_memory_enabled(&self, id: &ProjectId, enabled: bool) -> Result<bool, StoreError> {
        let count = self.conn.execute(
            "UPDATE projects SET memory_enabled = ?1 WHERE id = ?2",
            params![i64::from(enabled), id.as_str()],
        )?;
        Ok(count != 0)
    }

    /// `None` follows `[memory] global`.
    pub fn set_use_global_memory(&self, id: &ProjectId, value: Option<bool>) -> Result<bool, StoreError> {
        let text = tri_text(value);
        let count = self
            .conn
            .execute("UPDATE projects SET use_global_memory = ?1 WHERE id = ?2", params![text, id.as_str()])?;
        Ok(count != 0)
    }

    pub fn touch(&self, id: &ProjectId, now: i64) -> Result<bool, StoreError> {
        let count =
            self.conn.execute("UPDATE projects SET last_used_at = ?1 WHERE id = ?2", params![now, id.as_str()])?;
        Ok(count != 0)
    }

    /// All session IDs belonging to `id`, including descendant subagent sessions.
    pub fn session_ids(&self, id: &ProjectId) -> Result<Vec<SessionId>, StoreError> {
        let mut stmt = self.conn.prepare(
            "WITH RECURSIVE target(id) AS (
                 SELECT id FROM sessions WHERE project_id = ?1
                 UNION ALL
                 SELECT s.id FROM sessions s JOIN target t ON s.parent_session_id = t.id
             )
             SELECT DISTINCT id FROM target",
        )?;
        let ids = stmt
            .query_map([id.as_str()], |row| Ok(SessionId::new(row.get::<_, String>(0)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(ids)
    }

    /// Remove a project, its sessions, and its project/session-scoped rules.
    ///
    /// Returns `Ok(None)` when the project does not exist, or `Ok(Some(session_ids))` with every
    /// deleted session ID so the caller can drop live handles.
    pub fn delete(&self, id: &ProjectId) -> Result<Option<Vec<SessionId>>, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let exists: Option<i64> =
            tx.query_row("SELECT 1 FROM projects WHERE id = ?1", [id.as_str()], |row| row.get(0)).optional()?;
        if exists.is_none() {
            return Ok(None);
        }
        let session_ids: Vec<SessionId> = {
            let mut stmt = tx.prepare(
                "WITH RECURSIVE target(id) AS (
                     SELECT id FROM sessions WHERE project_id = ?1
                     UNION ALL
                     SELECT s.id FROM sessions s JOIN target t ON s.parent_session_id = t.id
                 )
                 SELECT DISTINCT id FROM target",
            )?;
            stmt.query_map([id.as_str()], |row| Ok(SessionId::new(row.get::<_, String>(0)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        for session_id in &session_ids {
            tx.execute(
                "DELETE FROM permission_rules WHERE scope = 'session' AND scope_id = ?1",
                [session_id.as_str()],
            )?;
        }
        tx.execute("DELETE FROM permission_rules WHERE scope = 'project' AND scope_id = ?1", [id.as_str()])?;
        tx.execute("DELETE FROM sessions WHERE project_id = ?1", [id.as_str()])?;
        tx.execute("DELETE FROM projects WHERE id = ?1", [id.as_str()])?;
        tx.commit()?;
        Ok(Some(session_ids))
    }
}

fn project_row(row: &Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: ProjectId::new(row.get::<_, String>(0)?),
        root_path: row.get(1)?,
        name: row.get(2)?,
        sandbox: tri_bool(row, 3)?,
        memory_enabled: row.get::<_, i64>(4)? != 0,
        use_global_memory: tri_bool(row, 5)?,
        pinned_at: row.get(6)?,
        created_at: row.get(7)?,
        last_used_at: row.get(8)?,
    })
}

fn tri_text(value: Option<bool>) -> Option<&'static str> {
    match value {
        None => None,
        Some(true) => Some("on"),
        Some(false) => Some("off"),
    }
}

fn tri_bool(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<bool>> {
    match row.get::<_, Option<String>>(index)? {
        None => Ok(None),
        Some(text) if text == "on" => Ok(Some(true)),
        Some(text) if text == "off" => Ok(Some(false)),
        Some(text) => Err(rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Text,
            format!("invalid on/off value {text}").into(),
        )),
    }
}
