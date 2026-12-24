//! Memory vocabulary.
//! Storage and retrieval belong to the memory plugin.

use crate::ids::{EntryId, ProjectId, SessionId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryStatus {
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

/// How automatic extraction and `memory.*` writes take effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryWriteMode {
    /// Show the proposed changes and wait for the owner.
    #[default]
    Ask,
    /// Apply the changes immediately.
    Auto,
    /// Do not extract or write memories from the agent.
    Off,
}

/// One proposed memory edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryChangeOp {
    Add,
    Update,
    Delete,
}

/// A proposed add, update, or delete.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryChange {
    pub op: MemoryChangeOp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub scope: MemoryScope,
    #[serde(default)]
    pub content: String,
    /// Previous text for an update or delete, filled in when the proposal is shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// Why a memory proposal was raised.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryProposalReason {
    Turn,
    Compact,
    Tool,
}

/// Changes waiting for the owner when write mode is `ask`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryProposal {
    pub id: String,
    pub session_id: SessionId,
    pub reason: MemoryProposalReason,
    /// Last visible conversation entry when the proposal was raised.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_entry: Option<EntryId>,
    pub changes: Vec<MemoryChange>,
}

/// Memory layers.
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

/// A memory and its source information.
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
