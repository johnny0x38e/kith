//! Memory vocabulary for the single-owner model and the legacy three-layer model.
//! Storage and retrieval belong to the memory plugin.

use crate::ids::{ProfileId, ProjectId, SessionId, UserId, WorkspaceId};
use serde::{Deserialize, Serialize};

/// Narrowest scope wins on conflict: Profile > User > Workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryScope {
    /// Shared with everyone in the workspace (family schedule, lists, frequently-used info).
    /// Written explicitly, confirmed by a user, always with a recorded source.
    Workspace,
    /// Private to one user, shared across that user's profiles.
    User,
    /// Private to one profile (persona-specific preferences, project notes).
    Profile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryStatus {
    /// Proposed, not yet confirmed. Never returned by retrieval.
    PendingReview,
    Active,
    Archived,
}

/// How the content came to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemorySource {
    /// The user typed it in / said "remember ...".
    User,
    /// The agent proposed it (tool call or pre-compaction extraction).
    Agent,
    Import,
}

/// Memory layers for the single-owner model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnerMemoryScope {
    Global,
    Project,
}

/// A single-owner memory and its source information.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerMemoryRecord {
    pub id: String,
    pub scope: OwnerMemoryScope,
    pub project_id: Option<ProjectId>,
    pub content: String,
    pub tags: Vec<String>,
    pub source: MemorySource,
    pub status: MemoryStatus,
    pub source_session_id: Option<SessionId>,
    pub source_entry_id: Option<String>,
    pub source_note: Option<String>,
    pub confirmed_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Where a memory came from: required for every write, enforced by the schema.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryProvenance {
    pub created_by_user: UserId,
    pub created_by_profile: ProfileId,
    pub session_id: Option<SessionId>,
    /// Entry in that session's tree that triggered the write.
    pub entry_id: Option<String>,
    /// Free text: "told by Mom at dinner", "extracted from compaction", file name for imports.
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryRecord {
    pub id: String,
    pub workspace_id: WorkspaceId,
    pub scope: MemoryScope,
    /// `None` only for workspace scope.
    pub user_id: Option<UserId>,
    /// `Some` only for profile scope.
    pub profile_id: Option<ProfileId>,
    pub content: String,
    pub tags: Vec<String>,
    pub source: MemorySource,
    pub status: MemoryStatus,
    pub provenance: MemoryProvenance,
    pub confirmed_by: Option<UserId>,
    pub confirmed_at: Option<i64>,
    pub created_at: i64,
}

/// What `MemoryProvider::recall` hands to the prompt builder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryItem {
    pub id: String,
    pub scope: MemoryScope,
    pub content: String,
    pub tags: Vec<String>,
    #[serde(default = "default_active_status")]
    pub status: MemoryStatus,
}

fn default_active_status() -> MemoryStatus {
    MemoryStatus::Active
}

impl From<&MemoryRecord> for MemoryItem {
    fn from(r: &MemoryRecord) -> Self {
        Self { id: r.id.clone(), scope: r.scope, content: r.content.clone(), tags: r.tags.clone(), status: r.status }
    }
}
