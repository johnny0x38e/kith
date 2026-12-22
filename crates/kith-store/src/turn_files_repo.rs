//! Persist per-turn file comparisons independently of rewind checkpoints.

use crate::StoreError;
use kith_core::turn_files::{FileChange, FileContents};
use kith_protocol::files::{TurnFileContent, TurnFileResult, TurnFileSummary};
use kith_protocol::ids::{EntryId, SessionId};
use rusqlite::{Connection, OptionalExtension as _, params};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnFiles {
    pub turn: u32,
    pub complete: bool,
    pub duration_ms: u64,
    pub model_ms: u64,
    pub output_tokens: Option<u64>,
    pub prompt_entry: Option<EntryId>,
    pub changes: Vec<FileChange>,
}

pub struct TurnFilesRepository<'a> {
    conn: &'a Connection,
}

fn contents(value: &Option<FileContents>) -> Result<Option<&[u8]>, StoreError> {
    match value {
        Some(FileContents::Bytes(bytes)) => Ok(Some(bytes)),
        Some(FileContents::Unavailable) => Err(StoreError::Invalid("unavailable file contents".into())),
        None => Ok(None),
    }
}

fn line_counts(before: Option<&[u8]>, after: Option<&[u8]>) -> Option<(u64, u64)> {
    let before = std::str::from_utf8(before.unwrap_or_default()).ok()?;
    let after = std::str::from_utf8(after.unwrap_or_default()).ok()?;
    if before.contains('\0') || after.contains('\0') {
        return None;
    }
    let a: Vec<_> = before.split_inclusive('\n').take(100_001).collect();
    let b: Vec<_> = after.split_inclusive('\n').take(100_001).collect();
    if a.len() > 100_000 || b.len() > 100_000 {
        return None;
    }
    let mut prefix = 0;
    while prefix < a.len() && prefix < b.len() && a[prefix] == b[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < a.len() - prefix && suffix < b.len() - prefix && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix] {
        suffix += 1;
    }
    let old = &a[prefix..a.len() - suffix];
    let new = &b[prefix..b.len() - suffix];
    if old.len().saturating_mul(new.len()) > 250_000 {
        return None;
    }
    let mut lengths = vec![0usize; new.len() + 1];
    for left in old {
        let mut previous = 0;
        for (index, right) in new.iter().enumerate() {
            let current = lengths[index + 1];
            lengths[index + 1] = if left == right { previous + 1 } else { lengths[index + 1].max(lengths[index]) };
            previous = current;
        }
    }
    let common = lengths[new.len()];
    Some(((new.len() - common) as u64, (old.len() - common) as u64))
}

impl<'a> TurnFilesRepository<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn max_turn(&self, session: &SessionId) -> Result<u32, StoreError> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(MAX(turn), 0) FROM turn_file_results WHERE session_id = ?1",
            [session.as_str()],
            |row| row.get(0),
        )?)
    }

    pub fn list(&self, session: &SessionId) -> Result<Vec<TurnFileResult>, StoreError> {
        let mut stmt =
            self.conn.prepare("SELECT turn, complete, duration_ms, model_ms, output_tokens, prompt_entry FROM turn_file_results WHERE session_id = ?1 ORDER BY turn")?;
        let turns = stmt
            .query_map([session.as_str()], |row| {
                Ok(TurnFileResult {
                    turn: row.get(0)?,
                    complete: row.get(1)?,
                    duration_ms: row.get(2)?,
                    model_ms: row.get(3)?,
                    output_tokens: row.get(4)?,
                    prompt_entry: row.get::<_, Option<String>>(5)?.map(EntryId::new),
                    files: Vec::new(),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut files = self.conn.prepare(
            "SELECT path, before_content IS NOT NULL, after_content IS NOT NULL, additions, deletions FROM turn_file_changes WHERE session_id = ?1 AND turn = ?2 ORDER BY path",
        )?;
        turns
            .into_iter()
            .map(|mut result| {
                result.files = files
                    .query_map(params![session.as_str(), result.turn], |row| {
                        Ok(TurnFileSummary {
                            path: row.get(0)?,
                            before_exists: row.get(1)?,
                            after_exists: row.get(2)?,
                            additions: row.get(3)?,
                            deletions: row.get(4)?,
                        })
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(result)
            })
            .collect()
    }

    pub fn file(&self, session: &SessionId, turn: u32, path: &str) -> Result<Option<TurnFileContent>, StoreError> {
        let contents = self.conn.query_row(
            "SELECT before_content, after_content FROM turn_file_changes WHERE session_id = ?1 AND turn = ?2 AND path = ?3",
            params![session.as_str(), turn, path],
            |row| Ok((row.get::<_, Option<Vec<u8>>>(0)?, row.get::<_, Option<Vec<u8>>>(1)?)),
        ).optional()?;
        let Some((before, after)) = contents else { return Ok(None) };
        let binary =
            before.iter().chain(after.iter()).any(|bytes| bytes.contains(&0) || std::str::from_utf8(bytes).is_err());
        if binary {
            return Ok(Some(TurnFileContent { before: None, after: None, binary: true }));
        }
        Ok(Some(TurnFileContent {
            before: before.and_then(|bytes| String::from_utf8(bytes).ok()),
            after: after.and_then(|bytes| String::from_utf8(bytes).ok()),
            binary: false,
        }))
    }

    pub fn save(&self, session: &SessionId, result: &TurnFiles) -> Result<(), StoreError> {
        if !result.complete && !result.changes.is_empty() {
            return Err(StoreError::Invalid("incomplete turn comparison cannot contain changes".into()));
        }
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO turn_file_results(session_id, turn, complete, duration_ms, model_ms, output_tokens, prompt_entry) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![session.as_str(), result.turn, result.complete, result.duration_ms, result.model_ms, result.output_tokens, result.prompt_entry.as_ref().map(EntryId::as_str)],
        )?;
        for change in &result.changes {
            let path = change.path.to_str().ok_or_else(|| StoreError::Invalid("non-UTF-8 file path".into()))?;
            let before = contents(&change.before)?;
            let after = contents(&change.after)?;
            let counts = line_counts(before, after);
            tx.execute(
                "INSERT INTO turn_file_changes(session_id, turn, path, before_content, after_content, additions, deletions) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![session.as_str(), result.turn, path, before, after, counts.map(|x| x.0), counts.map(|x| x.1)],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn latest(&self, session: &SessionId) -> Result<Option<TurnFiles>, StoreError> {
        let result = self
            .conn
            .query_row(
                "SELECT turn, complete, duration_ms, model_ms, output_tokens, prompt_entry FROM turn_file_results WHERE session_id = ?1 ORDER BY turn DESC LIMIT 1",
                [session.as_str()],
                |row| Ok((row.get::<_, u32>(0)?, row.get::<_, bool>(1)?, row.get::<_, u64>(2)?, row.get::<_, u64>(3)?, row.get::<_, Option<u64>>(4)?, row.get::<_, Option<String>>(5)?.map(EntryId::new))),
            )
            .optional()?;
        let Some((turn, complete, duration_ms, model_ms, output_tokens, prompt_entry)) = result else {
            return Ok(None);
        };
        let mut stmt = self.conn.prepare(
            "SELECT path, before_content, after_content FROM turn_file_changes WHERE session_id = ?1 AND turn = ?2 ORDER BY path",
        )?;
        let changes = stmt
            .query_map(params![session.as_str(), turn], |row| {
                Ok(FileChange {
                    path: PathBuf::from(row.get::<_, String>(0)?),
                    before: row.get::<_, Option<Vec<u8>>>(1)?.map(FileContents::Bytes),
                    after: row.get::<_, Option<Vec<u8>>>(2)?.map(FileContents::Bytes),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Some(TurnFiles { turn, complete, duration_ms, model_ms, output_tokens, prompt_entry, changes }))
    }
}

#[cfg(test)]
mod tests {
    use super::line_counts;

    #[test]
    fn counts_net_line_changes_and_declines_binary_or_large_diffs() {
        assert_eq!(line_counts(Some(b"a\nb\n"), Some(b"a\nc\nd\n")), Some((2, 1)));
        assert_eq!(line_counts(Some(b"same\n"), Some(b"same\n")), Some((0, 0)));
        assert_eq!(line_counts(Some(b"x\0"), Some(b"y")), None);
        let old = "a\n".repeat(600);
        let new = "b\n".repeat(600);
        assert_eq!(line_counts(Some(old.as_bytes()), Some(new.as_bytes())), None);
    }
}
