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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitChange {
    pub path: String,
    /// Index and worktree columns from Git's porcelain v2 format.
    pub status: String,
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
