//! Three-layer memory scopes. Storage/retrieval is a plugin; only the vocabulary lives here.

use serde::{Deserialize, Serialize};

/// Narrowest scope wins on conflict: Profile > User > Workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryScope {
    /// Shared with everyone in the workspace (family notebook / team conventions).
    Workspace,
    /// Private to one user, shared across that user's profiles.
    User,
    /// Private to one profile (persona-specific preferences, project notes).
    Profile,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryItem {
    pub id: String,
    pub scope: MemoryScope,
    pub content: String,
    pub tags: Vec<String>,
}
