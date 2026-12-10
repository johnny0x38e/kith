//! Project persistence against the staged single-owner schema.

use crate::{StoreError, layout::safe_segment};
use kith_protocol::{ids::ProjectId, model::Project};
use rusqlite::{Connection, OptionalExtension, Row, params};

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
            .query_row(
                "SELECT id, root_path, name, default_work_mode, created_at, last_used_at FROM projects WHERE id = ?1",
                [id.as_str()],
                project_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn get_by_root(&self, root_path: &str) -> Result<Option<Project>, StoreError> {
        self.conn
            .query_row(
                "SELECT id, root_path, name, default_work_mode, created_at, last_used_at FROM projects WHERE root_path = ?1",
                [root_path],
                project_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list(&self) -> Result<Vec<Project>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, root_path, name, default_work_mode, created_at, last_used_at FROM projects ORDER BY last_used_at DESC, id",
        )?;
        let projects = stmt.query_map([], project_row)?.collect::<Result<Vec<_>, _>>()?;
        Ok(projects)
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
        default_work_mode: row.get(3)?,
        created_at: row.get(4)?,
        last_used_at: row.get(5)?,
    })
}
