//! Usage persistence against the staged single-owner schema.

use crate::StoreError;
use kith_protocol::event::Usage;
use kith_protocol::ids::{ProjectId, SessionId};
use kith_protocol::usage::UsageSummary;
use rusqlite::{Connection, params};

pub struct UsageRepository<'a> {
    conn: &'a Connection,
}

impl<'a> UsageRepository<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn record(
        &self,
        project: Option<&ProjectId>,
        session: &SessionId,
        model: &str,
        usage: &Usage,
        cost_usd: f64,
        now: i64,
    ) -> Result<(), StoreError> {
        let as_integer = |tokens: u64| {
            i64::try_from(tokens).map_err(|_| StoreError::Invalid("token count exceeds SQLite integer range".into()))
        };
        self.conn.execute(
            "INSERT INTO usage_records(project_id, session_id, model, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, reasoning_tokens, cost, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![project.map(ProjectId::as_str), session.as_str(), model, as_integer(usage.input_tokens)?, as_integer(usage.output_tokens)?, as_integer(usage.cache_read_tokens)?, as_integer(usage.cache_write_tokens)?, as_integer(usage.reasoning_tokens)?, cost_usd, now],
        )?;
        Ok(())
    }

    pub fn project_summary(&self, project: &ProjectId, since: i64) -> Result<UsageSummary, StoreError> {
        self.summary(
            "SELECT COALESCE(SUM(input_tokens), 0), COALESCE(SUM(output_tokens), 0), COALESCE(SUM(cache_read_tokens), 0), COALESCE(SUM(cache_write_tokens), 0), COALESCE(SUM(reasoning_tokens), 0), COALESCE(SUM(cost), 0) FROM usage_records WHERE project_id = ?1 AND created_at >= ?2",
            params![project.as_str(), since],
        )
    }

    pub fn session_summary(&self, session: &SessionId, since: i64) -> Result<UsageSummary, StoreError> {
        self.summary(
            "SELECT COALESCE(SUM(input_tokens), 0), COALESCE(SUM(output_tokens), 0), COALESCE(SUM(cache_read_tokens), 0), COALESCE(SUM(cache_write_tokens), 0), COALESCE(SUM(reasoning_tokens), 0), COALESCE(SUM(cost), 0) FROM usage_records WHERE session_id = ?1 AND created_at >= ?2",
            params![session.as_str(), since],
        )
    }

    pub fn overall_summary(&self, since: i64) -> Result<UsageSummary, StoreError> {
        self.summary(
            "SELECT COALESCE(SUM(input_tokens), 0), COALESCE(SUM(output_tokens), 0), COALESCE(SUM(cache_read_tokens), 0), COALESCE(SUM(cache_write_tokens), 0), COALESCE(SUM(reasoning_tokens), 0), COALESCE(SUM(cost), 0) FROM usage_records WHERE created_at >= ?1",
            params![since],
        )
    }

    fn summary(&self, sql: &str, params: impl rusqlite::Params) -> Result<UsageSummary, StoreError> {
        let totals: (i64, i64, i64, i64, i64, f64) = self.conn.query_row(sql, params, |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?))
        })?;
        let as_tokens =
            |count: i64| u64::try_from(count).map_err(|_| StoreError::Invalid("stored token count is negative".into()));
        Ok(UsageSummary {
            usage: Usage {
                input_tokens: as_tokens(totals.0)?,
                output_tokens: as_tokens(totals.1)?,
                cache_read_tokens: as_tokens(totals.2)?,
                cache_write_tokens: as_tokens(totals.3)?,
                reasoning_tokens: as_tokens(totals.4)?,
            },
            cost_usd: totals.5,
        })
    }

    pub fn project_totals(&self, project: &ProjectId, since: i64) -> Result<Usage, StoreError> {
        let totals: (i64, i64, i64, i64, i64) = self.conn.query_row(
            "SELECT COALESCE(SUM(input_tokens), 0), COALESCE(SUM(output_tokens), 0), COALESCE(SUM(cache_read_tokens), 0), COALESCE(SUM(cache_write_tokens), 0), COALESCE(SUM(reasoning_tokens), 0) FROM usage_records WHERE project_id = ?1 AND created_at >= ?2",
            params![project.as_str(), since],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        )?;
        let as_tokens =
            |count: i64| u64::try_from(count).map_err(|_| StoreError::Invalid("stored token count is negative".into()));
        Ok(Usage {
            input_tokens: as_tokens(totals.0)?,
            output_tokens: as_tokens(totals.1)?,
            cache_read_tokens: as_tokens(totals.2)?,
            cache_write_tokens: as_tokens(totals.3)?,
            reasoning_tokens: as_tokens(totals.4)?,
        })
    }
}
