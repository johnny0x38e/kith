//! Project persistence for the single-owner schema.

use crate::{StoreError, layout::safe_segment};
use kith_protocol::{ids::ProjectId, model::Project, work_mode::WorkMode};
use rusqlite::{Connection, OptionalExtension, Row, params};

const PROJECT_COLUMNS: &str = "id, root_path, name, default_work_mode, sandbox_override, memory_enabled, use_global_memory, created_at, last_used_at";

pub struct ProjectRepository<'a> {
    conn: &'a Connection,
}

impl<'a> ProjectRepository<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn create(&self, id: &ProjectId, root_path: &str, name: &str, now: i64) -> Result<(), StoreError> {
        self.create_in_mode(id, root_path, name, WorkMode::Coding, now)
    }

    pub fn create_in_mode(
        &self,
        id: &ProjectId,
        root_path: &str,
        name: &str,
        mode: WorkMode,
        now: i64,
    ) -> Result<(), StoreError> {
        safe_segment(id.as_str())?;
        self.conn.execute(
            "INSERT INTO projects (id, root_path, name, default_work_mode, created_at, last_used_at) VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
            params![id.as_str(), root_path, name, mode.as_str(), now],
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
        let mut stmt =
            self.conn.prepare(&format!("SELECT {PROJECT_COLUMNS} FROM projects ORDER BY last_used_at DESC, id"))?;
        let projects = stmt.query_map([], project_row)?.collect::<Result<Vec<_>, _>>()?;
        Ok(projects)
    }

    /// Set the work mode new sessions in this project start in (K-158). Returns false if missing.
    pub fn set_default_work_mode(&self, id: &ProjectId, mode: WorkMode) -> Result<bool, StoreError> {
        let count = self
            .conn
            .execute("UPDATE projects SET default_work_mode = ?1 WHERE id = ?2", params![mode.as_str(), id.as_str()])?;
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
}

fn project_row(row: &Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: ProjectId::new(row.get::<_, String>(0)?),
        root_path: row.get(1)?,
        name: row.get(2)?,
        default_work_mode: {
            let text: String = row.get(3)?;
            text.parse().map_err(|err: kith_protocol::work_mode::ParseWorkModeError| {
                rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, Box::new(err))
            })?
        },
        sandbox: tri_bool(row, 4)?,
        memory_enabled: row.get::<_, i64>(5)? != 0,
        use_global_memory: tri_bool(row, 6)?,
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
