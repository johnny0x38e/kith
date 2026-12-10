//! Project persistence against the staged single-owner schema.

use crate::{StoreError, layout::safe_segment};
use rusqlite::{Connection, OptionalExtension, Row, params};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRecord {
    pub id: String,
    pub root_path: String,
    pub name: String,
    pub default_work_mode: String,
    pub created_at: i64,
    pub last_used_at: i64,
}

pub struct ProjectRepository<'a> {
    conn: &'a Connection,
}

impl<'a> ProjectRepository<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn create(&self, id: &str, root_path: &str, name: &str, now: i64) -> Result<(), StoreError> {
        safe_segment(id)?;
        self.conn.execute(
            "INSERT INTO projects (id, root_path, name, created_at, last_used_at) VALUES (?1, ?2, ?3, ?4, ?4)",
            params![id, root_path, name, now],
        )?;
        Ok(())
    }

    pub fn get(&self, id: &str) -> Result<Option<ProjectRecord>, StoreError> {
        self.conn
            .query_row(
                "SELECT id, root_path, name, default_work_mode, created_at, last_used_at FROM projects WHERE id = ?1",
                [id],
                project_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn get_by_root(&self, root_path: &str) -> Result<Option<ProjectRecord>, StoreError> {
        self.conn
            .query_row(
                "SELECT id, root_path, name, default_work_mode, created_at, last_used_at FROM projects WHERE root_path = ?1",
                [root_path],
                project_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list(&self) -> Result<Vec<ProjectRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, root_path, name, default_work_mode, created_at, last_used_at FROM projects ORDER BY last_used_at DESC, id",
        )?;
        let projects = stmt.query_map([], project_row)?.collect::<Result<Vec<_>, _>>()?;
        Ok(projects)
    }

    pub fn touch(&self, id: &str, now: i64) -> Result<bool, StoreError> {
        let count = self.conn.execute("UPDATE projects SET last_used_at = ?1 WHERE id = ?2", params![now, id])?;
        Ok(count != 0)
    }
}

fn project_row(row: &Row<'_>) -> rusqlite::Result<ProjectRecord> {
    Ok(ProjectRecord {
        id: row.get(0)?,
        root_path: row.get(1)?,
        name: row.get(2)?,
        default_work_mode: row.get(3)?,
        created_at: row.get(4)?,
        last_used_at: row.get(5)?,
    })
}
