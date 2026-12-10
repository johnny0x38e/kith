//! Project metadata and the legacy workspace -> user -> profile model (docs/data-model.md).
//!
//! * **Workspace**: the tenant root (`personal`, `household` or `team`). Owns shared memory, workspace policy,
//!   installed plugins, scheduled tasks. First-run default is [`WorkspaceKind::Personal`].
//! * **User**: one account per family member / employee. The security boundary: private memory,
//!   sessions, usage and tool runs are isolated per user.
//! * **Profile**: belongs to one user; a persona/config bundle created from a [`ProfileTemplate`](crate::profile::ProfileTemplate).

use crate::ids::{ProfileId, ProjectId, UserId, WorkspaceId};
use crate::profile::ProfileConfig;
use serde::{Deserialize, Serialize};

/// A project registered by its root path. Timestamps are Unix milliseconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,
    pub root_path: String,
    pub name: String,
    pub default_work_mode: String,
    pub created_at: i64,
    pub last_used_at: i64,
}

/// What a workspace is *for*. Drives defaults (shared-memory confirmation) and which management
/// features the UI should offer ([`WorkspaceKind::capabilities`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceKind {
    /// Exactly one user, who is the admin. First-run default. May be upgraded in place to
    /// [`Self::Household`]. Member management is hidden.
    Personal,
    /// Family. A few users, high trust; shared memory is the family notebook.
    Household,
    /// Small business. Admin-controlled plugins/policies, audit log matters.
    Team,
}

/// Flags the UI and API use to hide or show workspace-management features. Does not replace
/// [`crate::authz`]: a hidden action is also rejected by the repository and by schema triggers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkspaceCapabilities {
    /// Invite, list, change roles, or disable users. Off in personal mode.
    pub manage_members: bool,
    /// Offer the in-place "upgrade to household" action.
    pub upgrade_to_household: bool,
}

impl WorkspaceKind {
    /// First-run default: a single-user personal workspace.
    pub const DEFAULT: Self = Self::Personal;

    pub fn allows_multiple_users(self) -> bool {
        !matches!(self, Self::Personal)
    }

    pub fn allows_member_role(self) -> bool {
        self.allows_multiple_users()
    }

    /// In-place upgrades that do not migrate data. Only `personal → household` is allowed: there is
    /// no downgrade and no skip to `team` (see docs/data-model.md).
    pub fn can_upgrade_to(self, to: Self) -> bool {
        matches!((self, to), (Self::Personal, Self::Household))
    }

    pub fn capabilities(self) -> WorkspaceCapabilities {
        WorkspaceCapabilities {
            manage_members: self.allows_multiple_users(),
            upgrade_to_household: self.can_upgrade_to(Self::Household),
        }
    }
}

/// Who must confirm a write to the shared (workspace) memory layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SharedMemoryConfirmation {
    /// The user who caused the write confirms it (personal and household default).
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
                WorkspaceKind::Personal | WorkspaceKind::Household => SharedMemoryConfirmation::Author,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_round_trips_with_a_string_id() {
        let project = Project {
            id: ProjectId::new("project-1"),
            root_path: "/repo".into(),
            name: "repo".into(),
            default_work_mode: "coding".into(),
            created_at: 1,
            last_used_at: 2,
        };
        let value = serde_json::to_value(&project).unwrap();
        assert_eq!(value["id"], "project-1");
        assert_eq!(serde_json::from_value::<Project>(value).unwrap(), project);
    }

    #[test]
    fn personal_is_the_first_run_default_and_hides_member_management() {
        assert_eq!(WorkspaceKind::DEFAULT, WorkspaceKind::Personal);
        let p = WorkspaceKind::Personal.capabilities();
        assert!(!p.manage_members && p.upgrade_to_household);
        let h = WorkspaceKind::Household.capabilities();
        assert!(h.manage_members && !h.upgrade_to_household);
        let t = WorkspaceKind::Team.capabilities();
        assert!(t.manage_members && !t.upgrade_to_household);
        assert!(WorkspaceKind::Personal.can_upgrade_to(WorkspaceKind::Household));
        assert!(!WorkspaceKind::Personal.can_upgrade_to(WorkspaceKind::Team));
        assert!(!WorkspaceKind::Household.can_upgrade_to(WorkspaceKind::Personal));
        assert!(!WorkspaceKind::Household.can_upgrade_to(WorkspaceKind::Team));
        assert!(!WorkspaceKind::Team.can_upgrade_to(WorkspaceKind::Household));
        assert_eq!(
            WorkspaceSettings::defaults_for(WorkspaceKind::Personal).shared_memory_confirmation,
            SharedMemoryConfirmation::Author
        );
    }
}
