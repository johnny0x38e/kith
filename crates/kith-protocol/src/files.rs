use crate::ids::{ProjectId, SessionId, ToolCallId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Browse {
    Folders {
        path: String,
    },
    Tree {
        session: SessionId,
        path: String,
    },
    Preview {
        session: SessionId,
        path: String,
    },
    /// Fetch raw file bytes (bounded) so a remote file can be opened locally.
    Download {
        session: SessionId,
        path: String,
    },
    Before {
        session: SessionId,
        tool: ToolCallId,
    },
    /// Case-insensitive substring search over the session workspace file
    /// names. The server walks the whole tree (bounded) and applies the
    /// caller's visibility toggles; `query` is matched against both the
    /// entry name and its relative path.
    Search {
        session: SessionId,
        query: String,
        show_hidden: bool,
        include_ignored: bool,
    },
    /// Case-insensitive search over a registered project root (or the default
    /// workspace when `project` is `None`), used before a session is created.
    ProjectSearch {
        #[serde(default)]
        project: Option<ProjectId>,
        query: String,
        show_hidden: bool,
        include_ignored: bool,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Contents {
    Directory {
        path: String,
        parent: Option<String>,
        entries: Vec<FileEntry>,
        truncated: bool,
    },
    Text {
        text: Option<String>,
    },
    /// Raw file bytes (bounded by the server) for opening a remote file locally.
    Binary {
        file_name: String,
        bytes: Vec<u8>,
    },
    /// Recursive name search results, best matches first. The server caps
    /// the count; the client renders them flat without a truncation notice.
    SearchResults {
        entries: Vec<FileEntry>,
    },
}

/// Upload a local file into a session workspace so a remote or web client can
/// hand a document to the agent. The server stores the bytes under
/// `<cwd>/.kith/uploads/` (adding a numeric suffix instead of overwriting) and
/// returns the path relative to the session working directory.
pub const MAX_UPLOAD_BYTES: u64 = 50 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadFileResult {
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub rel_path: String,
    pub name: String,
    pub is_dir: bool,
    /// Name starts with `.` (dotfile). `.git` itself is never listed.
    #[serde(default)]
    pub is_hidden: bool,
    /// Matched by gitignore (or a parent ignore rule). The file panel always
    /// requests these from the server and filters client-side.
    #[serde(default)]
    pub ignored: bool,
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
