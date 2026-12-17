//! Tool-call records against the staged single-owner schema.

use crate::StoreError;
use kith_protocol::audit::{ToolCallRecord, ToolCallStatus};
use kith_protocol::ids::{ProjectId, SessionId, ToolCallId};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Serialize, de::DeserializeOwned};

pub struct OwnerAuditRepository<'a> {
    conn: &'a Connection,
}

impl<'a> OwnerAuditRepository<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn begin(&self, record: &ToolCallRecord) -> Result<(), StoreError> {
        if record.status != ToolCallStatus::Started || record.finished_at.is_some() || record.output_summary.is_some() {
            return Err(StoreError::Invalid("new tool-call record must be started and unfinished".into()));
        }
        let project: Option<Option<String>> = self
            .conn
            .query_row("SELECT project_id FROM sessions WHERE id = ?1", [record.session_id.as_str()], |row| row.get(0))
            .optional()?;
        if project.is_some_and(|id| id.as_deref() != record.project_id.as_ref().map(ProjectId::as_str)) {
            return Err(StoreError::Invalid("tool-call project does not match its session".into()));
        }
        self.conn.execute(
            "INSERT INTO tool_calls(id, project_id, session_id, subagent, tool_call_id, tool, action, resource, risk, summary, decision, decided_by, started_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
            params![record.id, record.project_id.as_ref().map(ProjectId::as_str), record.session_id.as_str(), record.subagent, record.tool_call_id.as_str(), record.tool, record.action, record.resource, enum_text(&record.risk)?, record.summary, enum_text(&record.decision)?, enum_text(&record.decided_by)?, record.started_at],
        )?;
        Ok(())
    }

    pub fn finish(&self, id: &str, status: ToolCallStatus, output_summary: &str, now: i64) -> Result<(), StoreError> {
        if !status.is_final() {
            return Err(StoreError::Invalid("status must be final".into()));
        }
        let output: String = output_summary.chars().take(500).collect();
        let count = self.conn.execute(
            "UPDATE tool_calls SET status = ?2, finished_at = ?3, output_summary = ?4 WHERE id = ?1",
            params![id, enum_text(&status)?, now, output],
        )?;
        if count == 0 {
            return Err(StoreError::NotFound("tool call"));
        }
        Ok(())
    }

    pub fn reconcile_abandoned(&self, now: i64) -> Result<usize, StoreError> {
        Ok(self
            .conn
            .execute("UPDATE tool_calls SET status = 'abandoned', finished_at = ?1 WHERE status = 'started'", [now])?)
    }

    pub fn list_session(&self, session: &SessionId, limit: usize) -> Result<Vec<ToolCallRecord>, StoreError> {
        let mut stmt = self.conn.prepare("SELECT id, project_id, session_id, subagent, tool_call_id, tool, action, resource, risk, summary, decision, decided_by, started_at, status, finished_at, output_summary FROM tool_calls WHERE session_id = ?1 ORDER BY seq DESC LIMIT ?2")?;
        let rows = stmt.query_map(params![session.as_str(), limit.clamp(1, 500) as i64], record_row)?;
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

fn record_row(row: &Row<'_>) -> rusqlite::Result<ToolCallRecord> {
    Ok(ToolCallRecord {
        id: row.get(0)?,
        project_id: row.get::<_, Option<String>>(1)?.map(ProjectId::new),
        session_id: SessionId::new(row.get::<_, String>(2)?),
        subagent: row.get(3)?,
        tool_call_id: ToolCallId::new(row.get::<_, String>(4)?),
        tool: row.get(5)?,
        action: row.get(6)?,
        resource: row.get(7)?,
        risk: enum_column(row, 8)?,
        summary: row.get(9)?,
        decision: enum_column(row, 10)?,
        decided_by: enum_column(row, 11)?,
        started_at: row.get(12)?,
        status: enum_column(row, 13)?,
        finished_at: row.get(14)?,
        output_summary: row.get(15)?,
    })
}
