//! Workspace -> User -> Profile: the three-layer tenancy model (docs/data-model.md).
//!
//! * **Workspace**: the tenant root (`household` or `team`). Owns shared memory, workspace policy,
//!   installed plugins, scheduled tasks.
//! * **User**: one account per family member / employee. The security boundary: private memory,
//!   sessions, usage and tool runs are isolated per user.
//! * **Profile**: belongs to one user; a persona/config bundle created from a [`ProfileTemplate`](crate::profile::ProfileTemplate).

use crate::ids::{ProfileId, UserId, WorkspaceId};
use crate::profile::ProfileConfig;
use serde::{Deserialize, Serialize};

/// What a workspace is *for*. Drives defaults (shared-memory confirmation, permission floor).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceKind {
    /// Family / personal. Few users, high trust, shared memory is the family notebook.
    Household,
    /// Small business. Admin-controlled plugins/policies, audit log matters.
    Team,
}

/// Who must confirm a write to the shared (workspace) memory layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SharedMemoryConfirmation {
    /// The user who caused the write confirms it (household default).
    #[default]
    Author,
    /// An admin must confirm (team default).
    Admin,
}

/// Workspace-level policy. Only admins may change it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSettings {
    #[serde(default)]
    pub shared_memory_confirmation: SharedMemoryConfirmation,
    /// Default locale for the workspace (`en`, `zh-CN`); users and profiles may override it.
    #[serde(default = "default_locale")]
    pub default_locale: String,
}

fn default_locale() -> String {
    crate::locale::DEFAULT_LOCALE.to_string()
}

impl WorkspaceSettings {
    pub fn defaults_for(kind: WorkspaceKind) -> Self {
        Self {
            shared_memory_confirmation: match kind {
                WorkspaceKind::Household => SharedMemoryConfirmation::Author,
                WorkspaceKind::Team => SharedMemoryConfirmation::Admin,
            },
            default_locale: default_locale(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub kind: WorkspaceKind,
    pub name: String,
    pub settings: WorkspaceSettings,
}

/// Role inside one workspace. Deliberately only two (fine-grained RBAC is out of scope for now);
/// permission *rules* and per-profile plugin sets provide the finer control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Manages users, workspace policy/config, plugins, scheduled tasks. A workspace always keeps >= 1.
    Admin,
    /// Normal family member / employee.
    Member,
}

impl Role {
    pub fn is_admin(self) -> bool {
        self == Role::Admin
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub id: UserId,
    pub workspace_id: WorkspaceId,
    pub display_name: String,
    pub role: Role,
    /// Preferred locale (`None` = follow the workspace default).
    pub locale: Option<String>,
    /// Soft-disable (login blocked, data kept, audit intact). `None` = active.
    pub disabled_at: Option<i64>,
}

/// A user may have several profiles; each has its own persona, model prefs, enabled plugins,
/// permission baseline and private memory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: ProfileId,
    pub workspace_id: WorkspaceId,
    pub user_id: UserId,
    pub name: String,
    /// Template it was created from (informational; later template changes never propagate).
    pub template_id: Option<String>,
    /// Set by an admin: the owner can no longer edit this profile's config (e.g. a child's profile).
    pub locked: bool,
    /// Optimistic-concurrency counter, bumped on every config change.
    pub config_version: u32,
    pub config: ProfileConfig,
}

/// The identity every request is resolved to after authentication. Every repository call takes one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Principal {
    pub workspace_id: WorkspaceId,
    pub user_id: UserId,
    pub profile_id: ProfileId,
    pub role: Role,
}
