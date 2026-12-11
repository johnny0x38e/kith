//! SQLite repository for per-turn file modification checkpoints (K-140).

use crate::StoreError;
use kith_core::checkpoint::{CheckpointRecord, FileSnapshotRecord};
use kith_protocol::checkpoint::CheckpointSummary;
use kith_protocol::ids::{CheckpointId, EntryId, SessionId};
use rusqlite::{Connection, OptionalExtension, params};

pub struct CheckpointRepository<'a> {
    conn: &'a Connection,
}

impl<'a> CheckpointRepository<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    /// Insert or update a checkpoint and its touched files atomically.
    pub fn upsert(&self, record: &CheckpointRecord) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO checkpoints(id, session_id, turn, entry_id, prompt_preview, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET prompt_preview = excluded.prompt_preview",
            params![
                record.id.as_str(),
                record.session_id.as_str(),
                i64::from(record.turn),
                record.entry_id.as_ref().map(EntryId::as_str),
                record.prompt_preview,
                record.created_at,
            ],
        )?;
        for file in &record.files {
            tx.execute(
                "INSERT INTO checkpoint_files(checkpoint_id, path, existed, too_large, before_content, after_hash)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(checkpoint_id, path) DO UPDATE SET after_hash = excluded.after_hash",
                params![
                    record.id.as_str(),
                    file.path,
                    i64::from(file.existed),
                    i64::from(file.too_large),
                    file.before_content.as_deref(),
                    file.after_hash.as_deref(),
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// List active (unrestored) checkpoints for `session_id`, newest first.
    pub fn list_active(&self, session_id: &SessionId) -> Result<Vec<CheckpointSummary>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, turn, entry_id, prompt_preview, created_at
             FROM checkpoints
             WHERE session_id = ?1 AND restored_at IS NULL
             ORDER BY seq DESC",
        )?;
        let rows = stmt
            .query_map([session_id.as_str()], |row| {
                let id: String = row.get(0)?;
                let turn: i64 = row.get(1)?;
                let entry_id: Option<String> = row.get(2)?;
                let prompt_preview: String = row.get(3)?;
                let created_at: i64 = row.get(4)?;
                Ok((id, turn, entry_id, prompt_preview, created_at))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut file_stmt =
            self.conn.prepare("SELECT path FROM checkpoint_files WHERE checkpoint_id = ?1 ORDER BY path ASC")?;
        let mut out = Vec::with_capacity(rows.len());
        for (id, turn, entry_id, prompt_preview, created_at) in rows {
            let files =
                file_stmt.query_map([id.as_str()], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
            out.push(CheckpointSummary {
                id: CheckpointId::new(id),
                session_id: session_id.clone(),
                turn: u32::try_from(turn.max(0)).unwrap_or(u32::MAX),
                entry_id: entry_id.map(EntryId::new),
                prompt_preview,
                files,
                created_at,
            });
        }
        Ok(out)
    }

    /// Highest turn number recorded in any checkpoint for `session_id` (including restored ones).
    pub fn max_turn(&self, session_id: &SessionId) -> Result<u32, StoreError> {
        let max_val: Option<i64> = self.conn.query_row(
            "SELECT MAX(turn) FROM checkpoints WHERE session_id = ?1",
            [session_id.as_str()],
            |r| r.get(0),
        )?;
        Ok(max_val.and_then(|v| u32::try_from(v.max(0)).ok()).unwrap_or(0))
    }

    /// Load active checkpoints in chronological order starting at `target_id` through the newest
    /// active checkpoint for `session_id`. Returns `Ok(None)` if `target_id` does not exist or has
    /// already been restored.
    pub fn load_active_from(
        &self,
        session_id: &SessionId,
        target_id: &CheckpointId,
    ) -> Result<Option<Vec<CheckpointRecord>>, StoreError> {
        let target_seq: Option<i64> = self
            .conn
            .query_row(
                "SELECT seq FROM checkpoints WHERE session_id = ?1 AND id = ?2 AND restored_at IS NULL",
                params![session_id.as_str(), target_id.as_str()],
                |r| r.get(0),
            )
            .optional()?;
        let Some(target_seq) = target_seq else {
            return Ok(None);
        };

        let mut stmt = self.conn.prepare(
            "SELECT id, turn, entry_id, prompt_preview, created_at
             FROM checkpoints
             WHERE session_id = ?1 AND restored_at IS NULL AND seq >= ?2
             ORDER BY seq ASC",
        )?;
        let rows = stmt
            .query_map(params![session_id.as_str(), target_seq], |row| {
                let id: String = row.get(0)?;
                let turn: i64 = row.get(1)?;
                let entry_id: Option<String> = row.get(2)?;
                let prompt_preview: String = row.get(3)?;
                let created_at: i64 = row.get(4)?;
                Ok((id, turn, entry_id, prompt_preview, created_at))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut file_stmt = self.conn.prepare(
            "SELECT path, existed, too_large, before_content, after_hash
             FROM checkpoint_files
             WHERE checkpoint_id = ?1
             ORDER BY path ASC",
        )?;

        let mut out = Vec::with_capacity(rows.len());
        for (id, turn, entry_id, prompt_preview, created_at) in rows {
            let files = file_stmt
                .query_map([id.as_str()], |row| {
                    let path: String = row.get(0)?;
                    let existed: i64 = row.get(1)?;
                    let too_large: i64 = row.get(2)?;
                    let before_content: Option<Vec<u8>> = row.get(3)?;
                    let after_hash: Option<String> = row.get(4)?;
                    Ok(FileSnapshotRecord {
                        path,
                        existed: existed != 0,
                        too_large: too_large != 0,
                        before_content,
                        after_hash,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            out.push(CheckpointRecord {
                id: CheckpointId::new(id),
                session_id: session_id.clone(),
                turn: u32::try_from(turn.max(0)).unwrap_or(u32::MAX),
                entry_id: entry_id.map(EntryId::new),
                prompt_preview,
                created_at,
                files,
            });
        }
        Ok(Some(out))
    }

    /// Mark `target_id` and all newer active checkpoints for `session_id` as restored.
    pub fn mark_restored_from(
        &self,
        session_id: &SessionId,
        target_id: &CheckpointId,
        restored_at: i64,
    ) -> Result<usize, StoreError> {
        let target_seq: Option<i64> = self
            .conn
            .query_row(
                "SELECT seq FROM checkpoints WHERE session_id = ?1 AND id = ?2 AND restored_at IS NULL",
                params![session_id.as_str(), target_id.as_str()],
                |r| r.get(0),
            )
            .optional()?;
        let Some(target_seq) = target_seq else {
            return Ok(0);
        };
        let count = self.conn.execute(
            "UPDATE checkpoints
             SET restored_at = ?1
             WHERE session_id = ?2 AND restored_at IS NULL AND seq >= ?3",
            params![restored_at, session_id.as_str(), target_seq],
        )?;
        Ok(count)
    }
}
