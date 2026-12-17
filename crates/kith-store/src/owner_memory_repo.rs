//! Memory persistence against the staged single-owner schema.

use crate::StoreError;
use kith_protocol::ids::{ProjectId, SessionId};
use kith_protocol::memory::{MemoryRecord, MemoryScope};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Serialize, de::DeserializeOwned};

const COLUMNS: &str = "m.id, m.scope, m.project_id, m.content, m.tags, m.source, m.status, m.source_session_id, m.source_entry_id, m.source_note, m.confirmed_at, m.created_at, m.updated_at";

pub struct OwnerMemoryRepository<'a> {
    conn: &'a Connection,
}

impl<'a> OwnerMemoryRepository<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    /// Persist the caller's chosen status; adoption policy belongs to the memory provider.
    pub fn insert(&self, record: &MemoryRecord) -> Result<(), StoreError> {
        let tags = serde_json::to_string(&record.tags).map_err(|err| StoreError::Invalid(err.to_string()))?;
        self.conn.execute(
            "INSERT INTO memories(id,scope,project_id,content,tags,source,status,source_session_id,source_entry_id,source_note,confirmed_at,created_at,updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
            params![record.id, enum_text(&record.scope)?, record.project_id.as_ref().map(ProjectId::as_str), record.content, tags, enum_text(&record.source)?, enum_text(&record.status)?, record.source_session_id.as_ref().map(SessionId::as_str), record.source_entry_id, record.source_note, record.confirmed_at, record.created_at, record.updated_at],
        )?;
        Ok(())
    }

    pub fn get(&self, id: &str) -> Result<Option<MemoryRecord>, StoreError> {
        self.conn
            .query_row(&format!("SELECT {COLUMNS} FROM memories m WHERE m.id = ?1"), [id], record_row)
            .optional()
            .map_err(StoreError::from)
    }

    pub fn confirm(&self, id: &str, now: i64) -> Result<(), StoreError> {
        let count = self.conn.execute("UPDATE memories SET status = 'active', confirmed_at = ?2, updated_at = ?2 WHERE id = ?1 AND status = 'pending_review'", params![id, now])?;
        if count == 0 {
            return if self.get(id)?.is_some() {
                Err(StoreError::Conflict("memory is not pending review".into()))
            } else {
                Err(StoreError::NotFound("memory"))
            };
        }
        Ok(())
    }

    pub fn archive(&self, id: &str, now: i64) -> Result<(), StoreError> {
        let count = self
            .conn
            .execute("UPDATE memories SET status = 'archived', updated_at = ?2 WHERE id = ?1", params![id, now])?;
        if count == 0 {
            return Err(StoreError::NotFound("memory"));
        }
        Ok(())
    }

    pub fn update(&self, id: &str, content: &str, tags: &[String], now: i64) -> Result<(), StoreError> {
        let tags = serde_json::to_string(tags).map_err(|err| StoreError::Invalid(err.to_string()))?;
        let count = self.conn.execute(
            "UPDATE memories SET content = ?2, tags = ?3, updated_at = ?4 WHERE id = ?1 AND status <> 'archived'",
            params![id, content, tags, now],
        )?;
        if count == 0 {
            return if self.get(id)?.is_some() {
                Err(StoreError::Conflict("cannot edit an archived memory".into()))
            } else {
                Err(StoreError::NotFound("memory"))
            };
        }
        Ok(())
    }

    /// List active and pending memories in one layer for its Markdown mirror.
    pub fn list_scope(&self, scope: MemoryScope, project: Option<&ProjectId>) -> Result<Vec<MemoryRecord>, StoreError> {
        if matches!((scope, project), (MemoryScope::Global, Some(_)) | (MemoryScope::Project, None)) {
            return Err(StoreError::Invalid("memory scope and project do not match".into()));
        }
        let sql = format!(
            "SELECT {COLUMNS} FROM memories m WHERE m.scope = ?1 AND m.project_id IS ?2 AND m.status IN ('active', 'pending_review') ORDER BY m.created_at, m.id"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![enum_text(&scope)?, project.map(ProjectId::as_str)], record_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// List memories visible to a project, with the project layer first.
    pub fn list_visible(
        &self,
        project: Option<&ProjectId>,
        scope: Option<MemoryScope>,
        include_pending: bool,
        limit: usize,
    ) -> Result<Vec<MemoryRecord>, StoreError> {
        let scope = scope.as_ref().map(enum_text).transpose()?;
        let sql = format!(
            "SELECT {COLUMNS} FROM memories m WHERE (m.scope = 'global' OR (m.scope = 'project' AND m.project_id = ?1)) AND (?2 IS NULL OR m.scope = ?2) AND (m.status = 'active' OR (?3 AND m.status = 'pending_review')) ORDER BY CASE m.scope WHEN 'project' THEN 0 ELSE 1 END, m.updated_at DESC, m.id LIMIT ?4"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(
            params![project.map(ProjectId::as_str), scope, include_pending, limit.clamp(1, 500) as i64],
            record_row,
        )?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Pending memories for the global layer and one project (global only when `project` is None).
    pub fn list_pending(&self, project: Option<&ProjectId>, limit: usize) -> Result<Vec<MemoryRecord>, StoreError> {
        let sql = format!(
            "SELECT {COLUMNS} FROM memories m WHERE m.status = 'pending_review' AND (m.scope = 'global' OR (m.scope = 'project' AND m.project_id = ?1)) ORDER BY CASE m.scope WHEN 'project' THEN 0 ELSE 1 END, m.updated_at DESC, m.id LIMIT ?2"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![project.map(ProjectId::as_str), limit.clamp(1, 500) as i64], record_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Search active project and global memories, with project results first.
    pub fn search(
        &self,
        project: Option<&ProjectId>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<MemoryRecord>, StoreError> {
        let (pattern, source, matcher, rank) = if query.chars().count() < 3 {
            let escaped = query.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
            (
                format!("%{escaped}%"),
                "memories m",
                "(m.content LIKE ?1 ESCAPE '\\' OR m.tags LIKE ?1 ESCAPE '\\')",
                "m.updated_at DESC",
            )
        } else {
            (
                format!("\"{}\"", query.replace('"', "\"\"")),
                "memories_fts f JOIN memories m ON m.rowid = f.rowid",
                "memories_fts MATCH ?1",
                "f.rank",
            )
        };
        let sql = format!(
            "SELECT {COLUMNS} FROM {source} WHERE {matcher} AND m.status = 'active' AND (m.scope = 'global' OR (m.scope = 'project' AND m.project_id = ?2)) ORDER BY CASE m.scope WHEN 'project' THEN 0 ELSE 1 END, {rank}, m.id LIMIT ?3"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows =
            stmt.query_map(params![pattern, project.map(ProjectId::as_str), limit.clamp(1, 500) as i64], record_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }
}

fn enum_text<T: Serialize>(value: &T) -> Result<String, StoreError> {
    serde_json::to_value(value)
        .map_err(|err| StoreError::Invalid(err.to_string()))?
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| StoreError::Invalid("expected string enum".into()))
}

fn enum_column<T: DeserializeOwned>(row: &Row<'_>, index: usize) -> rusqlite::Result<T> {
    let value: String = row.get(index)?;
    serde_json::from_value(serde_json::Value::String(value))
        .map_err(|err| rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, Box::new(err)))
}

fn record_row(row: &Row<'_>) -> rusqlite::Result<MemoryRecord> {
    let tags: String = row.get(4)?;
    let tags = serde_json::from_str(&tags)
        .map_err(|err| rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, Box::new(err)))?;
    Ok(MemoryRecord {
        id: row.get(0)?,
        scope: enum_column::<MemoryScope>(row, 1)?,
        project_id: row.get::<_, Option<String>>(2)?.map(ProjectId::new),
        content: row.get(3)?,
        tags,
        source: enum_column(row, 5)?,
        status: enum_column(row, 6)?,
        source_session_id: row.get::<_, Option<String>>(7)?.map(SessionId::new),
        source_entry_id: row.get(8)?,
        source_note: row.get(9)?,
        confirmed_at: row.get(10)?,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
    })
}
