use crate::ids::{SessionId, ToolCallId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Browse {
    Folders { path: String },
    Tree { session: SessionId, path: String },
    Preview { session: SessionId, path: String },
    Before { session: SessionId, tool: ToolCallId },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Contents {
    Directory { path: String, parent: Option<String>, entries: Vec<FileEntry>, truncated: bool },
    Text { text: Option<String> },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub rel_path: String,
    pub name: String,
    pub is_dir: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitStatus {
    pub branch: String,
    pub changes: Vec<GitChange>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitChange {
    pub path: String,
    /// Index and worktree columns from Git's porcelain v2 format.
    pub status: String,
    /// Staged line counts, when Git can report them.
    #[serde(default)]
    pub staged_additions: Option<u64>,
    #[serde(default)]
    pub staged_deletions: Option<u64>,
    /// Unstaged or untracked line counts, when Git can report them.
    #[serde(default)]
    pub additions: Option<u64>,
    #[serde(default)]
    pub deletions: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitDiff {
    pub path: String,
    pub staged: bool,
    /// Unified diff patch consumable by a diff viewer (empty when binary or unchanged).
    pub patch: String,
    pub additions: usize,
    pub deletions: usize,
    #[serde(default)]
    pub binary: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnFileSummary {
    pub path: String,
    pub before_exists: bool,
    pub after_exists: bool,
    pub additions: Option<u64>,
    pub deletions: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnFileResult {
    pub turn: u32,
    pub complete: bool,
    pub duration_ms: u64,
    pub model_ms: u64,
    pub output_tokens: Option<u64>,
    pub prompt_entry: Option<crate::ids::EntryId>,
    pub files: Vec<TurnFileSummary>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnFileContent {
    pub before: Option<String>,
    pub after: Option<String>,
    pub binary: bool,
}
