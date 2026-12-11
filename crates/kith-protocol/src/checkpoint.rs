//! File-modification checkpoint and rewind wire types (K-140).

use crate::ids::{CheckpointId, EntryId, SessionId};
use serde::{Deserialize, Serialize};

/// Summary of one per-turn file checkpoint returned by `GET /v1/sessions/{id}/checkpoints`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointSummary {
    pub id: CheckpointId,
    pub session_id: SessionId,
    pub turn: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_id: Option<EntryId>,
    #[serde(default)]
    pub prompt_preview: String,
    #[serde(default)]
    pub files: Vec<String>,
    pub created_at: i64,
}

/// Action required to revert a single file to its pre-turn state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckpointFileAction {
    /// Overwrite the file with the snapshot captured before the turn.
    Restore,
    /// Remove a file that did not exist before the turn.
    Delete,
}

/// One file operation planned or executed during a checkpoint restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointFilePlan {
    pub path: String,
    pub action: CheckpointFileAction,
}

/// Reason a file cannot be safely reverted without risking loss of user edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckpointConflictReason {
    ModifiedExternally,
    DeletedExternally,
    CreatedExternally,
    TooLarge,
    Unreadable,
}

/// Conflict detected before restoring a checkpoint; any conflict aborts the entire restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointConflict {
    pub path: String,
    pub reason: CheckpointConflictReason,
    pub detail: String,
}

/// Request body for `POST /v1/sessions/{id}/checkpoints/{cid}/restore`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreCheckpointRequest {
    #[serde(default)]
    pub dry_run: bool,
}

/// Response body for `POST /v1/sessions/{id}/checkpoints/{cid}/restore`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreCheckpointResult {
    pub checkpoint_id: CheckpointId,
    pub turn: u32,
    pub dry_run: bool,
    pub applied: bool,
    #[serde(default)]
    pub planned: Vec<CheckpointFilePlan>,
    #[serde(default)]
    pub conflicts: Vec<CheckpointConflict>,
    #[serde(default)]
    pub uncommitted_warnings: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkpoint_types_round_trip() {
        let res = RestoreCheckpointResult {
            checkpoint_id: CheckpointId::new("cp-1"),
            turn: 2,
            dry_run: true,
            applied: false,
            planned: vec![CheckpointFilePlan { path: "/repo/a.rs".into(), action: CheckpointFileAction::Restore }],
            conflicts: vec![CheckpointConflict {
                path: "/repo/b.rs".into(),
                reason: CheckpointConflictReason::ModifiedExternally,
                detail: "modified after agent edit".into(),
            }],
            uncommitted_warnings: vec!["/repo/a.rs".into()],
        };
        let json = serde_json::to_string(&res).unwrap();
        let parsed: RestoreCheckpointResult = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, res);
    }
}
