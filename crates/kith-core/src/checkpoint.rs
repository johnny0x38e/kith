//! Per-turn file modification checkpoints and safe conflict-checked rewind (K-140).
//!
//! Before a turn executes a file-mutating tool (`write` or `edit`), [`TurnCheckpointRecorder`]
//! captures the pre-turn state of each touched file the first time it is modified in that turn.
//! After each successful write, the post-write SHA-256 hash is recorded and persisted via
//! [`CheckpointStore`]. Restoring checks every affected file against the latest recorded
//! `after_hash` so external edits made by the user are never overwritten.

use async_trait::async_trait;
use kith_protocol::checkpoint::{
    CheckpointConflict, CheckpointConflictReason, CheckpointFileAction, CheckpointFilePlan, CheckpointSummary,
    RestoreCheckpointResult,
};
use kith_protocol::ids::{CheckpointId, EntryId, SessionId};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Maximum file size captured in a checkpoint snapshot (10 MiB). Larger files are marked
/// `too_large` and block restore instead of bloating SQLite.
pub const MAX_SNAPSHOT_BYTES: usize = 10 * 1024 * 1024;

/// Snapshot of one file touched during a turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSnapshotRecord {
    pub path: String,
    pub existed: bool,
    pub too_large: bool,
    pub before_content: Option<Vec<u8>>,
    pub after_hash: Option<String>,
}

/// Persisted checkpoint for a single turn that modified at least one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointRecord {
    pub id: CheckpointId,
    pub session_id: SessionId,
    pub turn: u32,
    pub entry_id: Option<EntryId>,
    pub prompt_preview: String,
    pub created_at: i64,
    pub files: Vec<FileSnapshotRecord>,
}

/// Persistence interface for checkpoints (implemented by `kith-store::StoreHandle`).
#[async_trait]
pub trait CheckpointStore: Send + Sync {
    async fn save_checkpoint(&self, record: CheckpointRecord) -> Result<(), String>;
    async fn list_checkpoints(&self, session_id: &SessionId) -> Result<Vec<CheckpointSummary>, String>;
    /// Load active (unrestored) checkpoints in chronological order starting at `target_id` through
    /// the newest checkpoint for `session_id`. Returns `Ok(None)` if `target_id` does not exist or
    /// was already restored.
    async fn load_active_from(
        &self,
        session_id: &SessionId,
        target_id: &CheckpointId,
    ) -> Result<Option<Vec<CheckpointRecord>>, String>;
    /// Mark `target_id` and all subsequent active checkpoints for `session_id` as restored.
    async fn mark_restored_from(
        &self,
        session_id: &SessionId,
        target_id: &CheckpointId,
        restored_at: i64,
    ) -> Result<(), String>;
}

/// Compute lowercase hex SHA-256 digest of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Pre-write state captured immediately before a file-mutating tool executes.
#[derive(Debug, Clone)]
pub struct PendingFileSnapshot {
    pub path: String,
    pub existed: bool,
    pub too_large: bool,
    pub before_content: Option<Vec<u8>>,
}

/// Read the current disk state of `path` prior to modifying it.
pub fn capture_before_write(path: &Path) -> Result<PendingFileSnapshot, std::io::Error> {
    let path_str = path.to_string_lossy().into_owned();
    match std::fs::metadata(path) {
        Ok(meta) => {
            if meta.len() as usize > MAX_SNAPSHOT_BYTES {
                return Ok(PendingFileSnapshot {
                    path: path_str,
                    existed: true,
                    too_large: true,
                    before_content: None,
                });
            }
            let bytes = std::fs::read(path)?;
            Ok(PendingFileSnapshot { path: path_str, existed: true, too_large: false, before_content: Some(bytes) })
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            Ok(PendingFileSnapshot { path: path_str, existed: false, too_large: false, before_content: None })
        }
        Err(err) => Err(err),
    }
}

/// Build a short single-line preview of the user's turn prompt for checkpoint listings.
pub fn prompt_preview(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(80).collect()
}

/// Tracks pre-turn snapshots and post-write hashes for all files modified within a single turn.
#[derive(Debug, Clone)]
pub struct TurnCheckpointRecorder {
    id: CheckpointId,
    session_id: SessionId,
    turn: u32,
    entry_id: Option<EntryId>,
    prompt_preview: String,
    created_at: i64,
    files: BTreeMap<String, FileSnapshotRecord>,
}

impl TurnCheckpointRecorder {
    pub fn new(
        id: CheckpointId,
        session_id: SessionId,
        turn: u32,
        entry_id: Option<EntryId>,
        prompt_text: &str,
        created_at: i64,
    ) -> Self {
        Self {
            id,
            session_id,
            turn,
            entry_id,
            prompt_preview: prompt_preview(prompt_text),
            created_at,
            files: BTreeMap::new(),
        }
    }

    pub fn has_captured(&self, path: &str) -> bool {
        self.files.contains_key(path)
    }

    /// Record a completed file mutation. Preserves the earliest `before_content` captured in this
    /// turn while updating `after_hash` to match the file's latest post-tool disk content.
    pub fn record_write(&mut self, pending: Option<PendingFileSnapshot>, path: &Path) -> CheckpointRecord {
        let path_str = path.to_string_lossy().into_owned();
        let after_hash = std::fs::read(path).ok().map(|bytes| sha256_hex(&bytes));
        if let Some(existing) = self.files.get_mut(&path_str) {
            existing.after_hash = after_hash;
        } else if let Some(snap) = pending {
            self.files.insert(
                path_str.clone(),
                FileSnapshotRecord {
                    path: path_str,
                    existed: snap.existed,
                    too_large: snap.too_large,
                    before_content: snap.before_content,
                    after_hash,
                },
            );
        }
        self.to_record()
    }

    pub fn to_record(&self) -> CheckpointRecord {
        CheckpointRecord {
            id: self.id.clone(),
            session_id: self.session_id.clone(),
            turn: self.turn,
            entry_id: self.entry_id.clone(),
            prompt_preview: self.prompt_preview.clone(),
            created_at: self.created_at,
            files: self.files.values().cloned().collect(),
        }
    }
}

/// Validated restore plan built from one or more chronological [`CheckpointRecord`]s.
#[derive(Debug, Clone)]
pub struct RestorePlan {
    pub checkpoint_id: CheckpointId,
    pub turn: u32,
    pub actions: Vec<PlannedRestoreFile>,
    pub conflicts: Vec<CheckpointConflict>,
    pub uncommitted_warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct PlannedRestoreFile {
    pub path: PathBuf,
    pub path_display: String,
    pub action: CheckpointFileAction,
    pub before_content: Option<Vec<u8>>,
}

impl RestorePlan {
    pub fn to_result(&self, dry_run: bool, applied: bool) -> RestoreCheckpointResult {
        RestoreCheckpointResult {
            checkpoint_id: self.checkpoint_id.clone(),
            turn: self.turn,
            dry_run,
            applied,
            planned: self
                .actions
                .iter()
                .map(|item| CheckpointFilePlan { path: item.path_display.clone(), action: item.action })
                .collect(),
            conflicts: self.conflicts.clone(),
            uncommitted_warnings: self.uncommitted_warnings.clone(),
        }
    }
}

/// Build a restore plan for rolling back `records` (ordered chronologically from the target
/// checkpoint through the newest active checkpoint).
///
/// Any file whose current on-disk contents differ from the agent's latest recorded `after_hash`,
/// or whose pre-turn snapshot was skipped due to size limits, produces a [`CheckpointConflict`].
pub fn plan_restore(records: &[CheckpointRecord], staged_git_paths: &BTreeSet<PathBuf>) -> Option<RestorePlan> {
    let target = records.first()?;

    struct Aggregated {
        earliest: FileSnapshotRecord,
        latest_after_hash: Option<String>,
    }

    let mut by_path: BTreeMap<String, Aggregated> = BTreeMap::new();
    for cp in records {
        for file in &cp.files {
            if let Some(agg) = by_path.get_mut(&file.path) {
                agg.latest_after_hash = file.after_hash.clone();
            } else {
                by_path.insert(
                    file.path.clone(),
                    Aggregated { earliest: file.clone(), latest_after_hash: file.after_hash.clone() },
                );
            }
        }
    }

    let mut actions = Vec::new();
    let mut conflicts = Vec::new();
    let mut uncommitted_warnings = Vec::new();

    for (path_str, agg) in by_path {
        let path = PathBuf::from(&path_str);
        if agg.earliest.too_large {
            conflicts.push(CheckpointConflict {
                path: path_str.clone(),
                reason: CheckpointConflictReason::TooLarge,
                detail: "file exceeded the checkpoint snapshot size limit".into(),
            });
            continue;
        }

        let action = if agg.earliest.existed { CheckpointFileAction::Restore } else { CheckpointFileAction::Delete };

        match &agg.latest_after_hash {
            Some(expected_hash) => match std::fs::read(&path) {
                Ok(current_bytes) => {
                    let current_hash = sha256_hex(&current_bytes);
                    if current_hash != *expected_hash {
                        conflicts.push(CheckpointConflict {
                            path: path_str.clone(),
                            reason: CheckpointConflictReason::ModifiedExternally,
                            detail: "file was modified outside Kith after the agent wrote it".into(),
                        });
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    conflicts.push(CheckpointConflict {
                        path: path_str.clone(),
                        reason: CheckpointConflictReason::DeletedExternally,
                        detail: "file was deleted outside Kith after the agent wrote it".into(),
                    });
                }
                Err(err) => {
                    conflicts.push(CheckpointConflict {
                        path: path_str.clone(),
                        reason: CheckpointConflictReason::Unreadable,
                        detail: format!("cannot read current file: {err}"),
                    });
                }
            },
            None => {
                if path.exists() {
                    conflicts.push(CheckpointConflict {
                        path: path_str.clone(),
                        reason: CheckpointConflictReason::CreatedExternally,
                        detail: "file exists on disk without a matching agent write hash".into(),
                    });
                }
            }
        }

        let canonical_or_raw = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if staged_git_paths.contains(&path) || staged_git_paths.contains(&canonical_or_raw) {
            uncommitted_warnings.push(path_str.clone());
        }

        actions.push(PlannedRestoreFile {
            path,
            path_display: path_str,
            action,
            before_content: agg.earliest.before_content,
        });
    }

    Some(RestorePlan { checkpoint_id: target.id.clone(), turn: target.turn, actions, conflicts, uncommitted_warnings })
}

enum OriginalFileState {
    Missing,
    File(Vec<u8>),
}

/// Pre-restore file snapshots captured by [`apply_restore_with_undo`] so callers can roll back
/// disk mutations if a subsequent database transaction fails.
pub struct RestoreUndo {
    entries: Vec<(PathBuf, OriginalFileState)>,
}

impl RestoreUndo {
    /// Best-effort rollback of every file modified or deleted by the restore.
    pub fn rollback(self) {
        rollback_entries(&self.entries);
    }
}

fn rollback_entries(entries: &[(PathBuf, OriginalFileState)]) {
    for (path, original) in entries.iter().rev() {
        match original {
            OriginalFileState::File(bytes) => {
                if let Some(parent) = path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::write(path, bytes);
            }
            OriginalFileState::Missing => {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

/// Apply a conflict-free [`RestorePlan`] to disk and return a [`RestoreUndo`] handle.
///
/// Preflights every target path before mutating disk and captures each file's current bytes so
/// that if a later write or delete fails, already-applied files are rolled back and retrying the
/// restore will not hit spurious external-edit conflicts.
pub fn apply_restore_with_undo(plan: &RestorePlan) -> Result<RestoreUndo, std::io::Error> {
    if !plan.conflicts.is_empty() {
        return Err(std::io::Error::other("cannot apply restore plan with conflicts"));
    }
    let mut backups: Vec<(PathBuf, OriginalFileState)> = Vec::with_capacity(plan.actions.len());
    for item in &plan.actions {
        if item.action == CheckpointFileAction::Restore
            && let Some(parent) = item.path.parent()
            && !parent.as_os_str().is_empty()
            && let Ok(meta) = std::fs::metadata(parent)
            && !meta.is_dir()
        {
            return Err(std::io::Error::other(format!(
                "cannot restore {}: parent path is not a directory",
                item.path.display()
            )));
        }
        let original = match std::fs::symlink_metadata(&item.path) {
            Ok(meta) if meta.is_dir() => {
                return Err(std::io::Error::other(format!(
                    "cannot restore {}: target path is a directory",
                    item.path.display()
                )));
            }
            Ok(_) => OriginalFileState::File(std::fs::read(&item.path)?),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => OriginalFileState::Missing,
            Err(err) => return Err(err),
        };
        backups.push((item.path.clone(), original));
    }

    for (idx, item) in plan.actions.iter().enumerate() {
        let step = match item.action {
            CheckpointFileAction::Restore => (|| -> Result<(), std::io::Error> {
                if let Some(parent) = item.path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    std::fs::create_dir_all(parent)?;
                }
                let bytes = item.before_content.as_deref().unwrap_or(&[]);
                std::fs::write(&item.path, bytes)
            })(),
            CheckpointFileAction::Delete => match std::fs::remove_file(&item.path) {
                Ok(()) => Ok(()),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(err) => Err(err),
            },
        };
        if let Err(err) = step {
            rollback_entries(&backups[..=idx]);
            return Err(err);
        }
    }
    Ok(RestoreUndo { entries: backups })
}

/// Apply a conflict-free [`RestorePlan`] to disk.
pub fn apply_restore(plan: &RestorePlan) -> Result<(), std::io::Error> {
    apply_restore_with_undo(plan).map(|_| ())
}

fn git_command(args: &[&str], cwd: &Path) -> std::process::Command {
    let mut command = std::process::Command::new("git");
    command.args(args).current_dir(kith_paths::strip_verbatim_prefix(cwd));
    kith_paths::hide_console(&mut command);
    command
}

/// Collect canonical paths of files that currently have staged (indexed) changes in Git under
/// `repo_dir`, so restore previews can warn the user about staged uncommitted work.
pub fn staged_git_files(repo_dir: &Path) -> BTreeSet<PathBuf> {
    let Ok(output) = git_command(&["diff", "--cached", "--name-only", "-z"], repo_dir).output() else {
        return BTreeSet::new();
    };
    if !output.status.success() {
        return BTreeSet::new();
    }
    let root = git_command(&["rev-parse", "--show-toplevel"], repo_dir)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| PathBuf::from(s.trim()))
        .unwrap_or_else(|| repo_dir.to_path_buf());

    let mut out = BTreeSet::new();
    for raw in output.stdout.split(|&b| b == 0) {
        if raw.is_empty() {
            continue;
        }
        if let Ok(rel) = std::str::from_utf8(raw) {
            let full = root.join(rel);
            out.insert(std::fs::canonicalize(&full).unwrap_or(full));
        }
    }
    out
}

/// Determine whether a tool call modifies a single file path that should be snapshotted.
pub fn mutating_file_path(
    tool_name: &str,
    input: &serde_json::Value,
    ctx: &kith_tools::ToolContext,
) -> Option<PathBuf> {
    if !matches!(tool_name, "write" | "edit") {
        return None;
    }
    let raw = input.get("path").and_then(serde_json::Value::as_str)?;
    Some(kith_tools::tool::resolve_canonical(ctx, raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_turn_restore_and_external_edit_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        let b = dir.path().join("b.txt");
        std::fs::write(&a, "a0").unwrap();

        // Turn 1: edit a.txt a0 -> a1
        let mut r1 =
            TurnCheckpointRecorder::new(CheckpointId::new("cp-1"), SessionId::new("s1"), 1, None, "edit a", 100);
        let p1 = capture_before_write(&a).unwrap();
        std::fs::write(&a, "a1").unwrap();
        let cp1 = r1.record_write(Some(p1), &a);

        // Turn 2: edit a.txt a1 -> a2 and create b.txt
        let mut r2 = TurnCheckpointRecorder::new(
            CheckpointId::new("cp-2"),
            SessionId::new("s1"),
            2,
            None,
            "edit a and create b",
            200,
        );
        let p2a = capture_before_write(&a).unwrap();
        std::fs::write(&a, "a2").unwrap();
        let _ = r2.record_write(Some(p2a), &a);
        let p2b = capture_before_write(&b).unwrap();
        std::fs::write(&b, "b1").unwrap();
        let cp2 = r2.record_write(Some(p2b), &b);

        // External user edit on a.txt must trigger conflict and block restore completely.
        std::fs::write(&a, "a2 + user edit").unwrap();
        let conflict_plan = plan_restore(&[cp1.clone(), cp2.clone()], &BTreeSet::new()).unwrap();
        assert_eq!(conflict_plan.conflicts.len(), 1);
        assert_eq!(conflict_plan.conflicts[0].reason, CheckpointConflictReason::ModifiedExternally);
        assert!(apply_restore(&conflict_plan).is_err());
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "a2 + user edit");
        assert!(b.exists());

        // Once disk matches agent's last write, restoring to before Turn 1 restores a0 and deletes b.txt.
        std::fs::write(&a, "a2").unwrap();
        let clean_plan = plan_restore(&[cp1, cp2], &BTreeSet::new()).unwrap();
        assert!(clean_plan.conflicts.is_empty());
        apply_restore(&clean_plan).unwrap();
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "a0");
        assert!(!b.exists());
    }

    #[test]
    fn apply_restore_preflights_and_rolls_back_on_failure_so_retry_stays_conflict_free() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        let blocker = dir.path().join("blocker");
        let nested = blocker.join("b.txt");
        std::fs::write(&a, "a1").unwrap();
        // Put a regular file where the second item expects a parent directory.
        std::fs::write(&blocker, "not a dir").unwrap();

        let plan = RestorePlan {
            checkpoint_id: CheckpointId::new("cp-1"),
            turn: 1,
            actions: vec![
                PlannedRestoreFile {
                    path: a.clone(),
                    path_display: a.display().to_string(),
                    action: CheckpointFileAction::Restore,
                    before_content: Some(b"a0".to_vec()),
                },
                PlannedRestoreFile {
                    path: nested.clone(),
                    path_display: nested.display().to_string(),
                    action: CheckpointFileAction::Restore,
                    before_content: Some(b"b0".to_vec()),
                },
            ],
            conflicts: Vec::new(),
            uncommitted_warnings: Vec::new(),
        };

        assert!(apply_restore(&plan).is_err());
        // First file must still be untouched ("a1"), not partially overwritten to "a0".
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "a1");

        // Once the blocker is cleared, retrying the same plan succeeds cleanly.
        std::fs::remove_file(&blocker).unwrap();
        apply_restore(&plan).unwrap();
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "a0");
        assert_eq!(std::fs::read_to_string(&nested).unwrap(), "b0");
    }

    #[test]
    fn multiple_edits_in_same_turn_preserve_initial_before_content() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("f.txt");
        std::fs::write(&f, "orig").unwrap();

        let mut rec =
            TurnCheckpointRecorder::new(CheckpointId::new("cp-1"), SessionId::new("s1"), 1, None, "two edits", 100);
        let snap1 = capture_before_write(&f).unwrap();
        std::fs::write(&f, "mid").unwrap();
        let _ = rec.record_write(Some(snap1), &f);

        assert!(rec.has_captured(&f.to_string_lossy()));
        std::fs::write(&f, "final").unwrap();
        let cp = rec.record_write(None, &f);

        let plan = plan_restore(&[cp], &BTreeSet::new()).unwrap();
        assert!(plan.conflicts.is_empty());
        apply_restore(&plan).unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "orig");
    }
}
