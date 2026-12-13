//! Memory vocabulary for the single-owner model.
//! Storage and retrieval belong to the memory plugin.

use crate::ids::{ProjectId, SessionId};
use serde::{Deserialize, Serialize};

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
pub enum MemoryScope {
    Global,
    Project,
}

/// Which memory layers a session may read and write.
///
/// The project layer follows `projects.memory_enabled`. The global layer follows a project
/// override, or `[memory] global` when the project leaves it unset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryLayers {
    pub project: bool,
    pub global: bool,
}

impl Default for MemoryLayers {
    fn default() -> Self {
        Self { project: true, global: true }
    }
}

impl MemoryLayers {
    pub fn any(self) -> bool {
        self.project || self.global
    }

    pub fn allows(self, scope: MemoryScope) -> bool {
        match scope {
            MemoryScope::Project => self.project,
            MemoryScope::Global => self.global,
        }
    }
}

/// A single-owner memory and its source information.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryRecord {
    pub id: String,
    pub scope: MemoryScope,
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

/// A memory returned to the session by its provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryItem {
    pub id: String,
    pub scope: MemoryScope,
    pub content: String,
    pub tags: Vec<String>,
    pub status: MemoryStatus,
}

impl From<&MemoryRecord> for MemoryItem {
    fn from(record: &MemoryRecord) -> Self {
        Self {
            id: record.id.clone(),
            scope: record.scope,
            content: record.content.clone(),
            tags: record.tags.clone(),
            status: record.status,
        }
    }
}
