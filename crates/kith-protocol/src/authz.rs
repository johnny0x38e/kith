//! Coarse role-based authorization (pure functions, shared by kithd and clients to grey out UI).
//! Fine-grained tool permissions are the permission engine's job (kith-core); this decides who may
//! touch which *data and configuration*.
//!
//! Policy in one paragraph: admins manage the workspace (settings, users, plugins, workspace
//! rules, scheduled tasks) and may edit anyone's profile config, but **user data (sessions, private
//! memory) is only ever readable by its owner** - admins included. Members manage their own profiles
//! unless an admin locked them.

use crate::ids::UserId;
use crate::model::{Principal, Role, SharedMemoryConfirmation};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action<'a> {
    /// Workspace settings, installed plugins, workspace-scope permission rules.
    ManageWorkspace,
    /// Create users, change roles, disable users. Hidden in personal mode (see
    /// [`crate::model::WorkspaceKind::capabilities`]); the repository also rejects it.
    ManageUsers,
    /// In-place kind change (currently only personal → household). Admin only; no downgrade.
    UpgradeWorkspaceKind,
    /// Create/edit/delete scheduled tasks (they belong to a profile of `owner`).
    WriteScheduledTask {
        owner: &'a UserId,
    },
    ReadScheduledTask {
        owner: &'a UserId,
    },
    CreateProfile {
        owner: &'a UserId,
    },
    EditProfile {
        owner: &'a UserId,
        locked: bool,
    },
    /// Change a user's own preferences (display name, locale).
    EditUserPrefs {
        owner: &'a UserId,
    },
    /// Lock/unlock a profile.
    LockProfile,
    /// Sessions, user-scope and profile-scope memory, usage details of `owner`.
    ReadUserData {
        owner: &'a UserId,
    },
    /// Propose a write to the shared workspace memory (needs confirmation before it is active).
    ProposeWorkspaceMemory,
    /// Confirm a pending workspace-memory proposal made by `proposer`.
    ConfirmWorkspaceMemory {
        proposer: &'a UserId,
        policy: SharedMemoryConfirmation,
    },
    /// Read tool-call / audit rows about `subject` (`None` = the whole workspace).
    ReadAudit {
        subject: Option<&'a UserId>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Denied(pub &'static str);

impl std::fmt::Display for Denied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "forbidden: {}", self.0)
    }
}

impl std::error::Error for Denied {}

/// Decide whether `p` may perform `action`. Pure; callers still scope every query by `workspace_id`.
pub fn authorize(p: &Principal, action: &Action<'_>) -> Result<(), Denied> {
    let admin = p.role == Role::Admin;
    let me = |owner: &UserId| *owner == p.user_id;
    let ok = match action {
        Action::ManageWorkspace | Action::ManageUsers | Action::LockProfile | Action::UpgradeWorkspaceKind => admin,
        Action::WriteScheduledTask { .. } => admin,
        Action::ReadScheduledTask { owner } => admin || me(owner),
        Action::CreateProfile { owner } => admin || me(owner),
        Action::EditProfile { owner, locked } => admin || (me(owner) && !locked),
        Action::EditUserPrefs { owner } => admin || me(owner),
        Action::ReadUserData { owner } => me(owner),
        Action::ProposeWorkspaceMemory => true,
        Action::ConfirmWorkspaceMemory { proposer, policy } => match policy {
            SharedMemoryConfirmation::Author => me(proposer) || admin,
            SharedMemoryConfirmation::Admin => admin,
        },
        Action::ReadAudit { subject } => admin || subject.is_some_and(me),
    };
    if ok { Ok(()) } else { Err(Denied(reason(action))) }
}

fn reason(a: &Action<'_>) -> &'static str {
    match a {
        Action::ManageWorkspace => "workspace settings, plugins and workspace rules need an admin",
        Action::ManageUsers => "managing users needs an admin",
        Action::UpgradeWorkspaceKind => "upgrading a workspace needs an admin",
        Action::LockProfile => "locking profiles needs an admin",
        Action::WriteScheduledTask { .. } => "scheduled tasks can only be changed by an admin",
        Action::ReadScheduledTask { .. } => "not your scheduled task",
        Action::CreateProfile { .. } => "cannot create a profile for another user",
        Action::EditProfile { locked: true, .. } => "this profile is locked by an admin",
        Action::EditProfile { .. } => "not your profile",
        Action::EditUserPrefs { .. } => "not your preferences",
        Action::ReadUserData { .. } => "user data is private to its owner",
        Action::ProposeWorkspaceMemory => "not allowed",
        Action::ConfirmWorkspaceMemory { .. } => "you may not confirm this shared-memory entry",
        Action::ReadAudit { .. } => "audit data of others needs an admin",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{ProfileId, WorkspaceId};

    fn p(user: &str, role: Role) -> Principal {
        Principal {
            workspace_id: WorkspaceId::new("w"),
            user_id: UserId::new(user),
            profile_id: ProfileId::new("p"),
            role,
        }
    }

    #[test]
    fn only_admins_change_household_config_and_schedules() {
        let (admin, member) = (p("a", Role::Admin), p("m", Role::Member));
        let owner = UserId::new("m");
        for act in [
            Action::ManageWorkspace,
            Action::ManageUsers,
            Action::LockProfile,
            Action::WriteScheduledTask { owner: &owner },
        ] {
            assert!(authorize(&admin, &act).is_ok(), "{act:?}");
            assert!(authorize(&member, &act).is_err(), "{act:?}");
        }
        // even the owner of the profile the task belongs to cannot change it
        assert!(authorize(&member, &Action::WriteScheduledTask { owner: &owner }).is_err());
        assert!(authorize(&member, &Action::ReadScheduledTask { owner: &owner }).is_ok());
    }

    #[test]
    fn profile_editing_respects_ownership_and_lock() {
        let (admin, kid, other) = (p("a", Role::Admin), p("kid", Role::Member), p("dad", Role::Member));
        let kid_id = UserId::new("kid");
        assert!(authorize(&kid, &Action::EditProfile { owner: &kid_id, locked: false }).is_ok());
        assert!(authorize(&kid, &Action::EditProfile { owner: &kid_id, locked: true }).is_err());
        assert!(authorize(&other, &Action::EditProfile { owner: &kid_id, locked: false }).is_err());
        assert!(authorize(&admin, &Action::EditProfile { owner: &kid_id, locked: true }).is_ok());
    }

    #[test]
    fn user_data_is_private_even_from_admins() {
        let (admin, member) = (p("a", Role::Admin), p("m", Role::Member));
        let (m, a) = (UserId::new("m"), UserId::new("a"));
        assert!(authorize(&member, &Action::ReadUserData { owner: &m }).is_ok());
        assert!(authorize(&admin, &Action::ReadUserData { owner: &m }).is_err());
        assert!(authorize(&member, &Action::ReadUserData { owner: &a }).is_err());
    }

    #[test]
    fn shared_memory_confirmation_policy() {
        let (admin, mom, dad) = (p("a", Role::Admin), p("mom", Role::Member), p("dad", Role::Member));
        let proposer = UserId::new("mom");
        let author = |pr: &Principal| {
            authorize(
                pr,
                &Action::ConfirmWorkspaceMemory { proposer: &proposer, policy: SharedMemoryConfirmation::Author },
            )
        };
        let admin_only = |pr: &Principal| {
            authorize(
                pr,
                &Action::ConfirmWorkspaceMemory { proposer: &proposer, policy: SharedMemoryConfirmation::Admin },
            )
        };
        assert!(author(&mom).is_ok() && author(&admin).is_ok() && author(&dad).is_err());
        assert!(admin_only(&admin).is_ok() && admin_only(&mom).is_err());
    }

    #[test]
    fn audit_visibility() {
        let (admin, member) = (p("a", Role::Admin), p("m", Role::Member));
        let m = UserId::new("m");
        assert!(authorize(&member, &Action::ReadAudit { subject: Some(&m) }).is_ok());
        assert!(authorize(&member, &Action::ReadAudit { subject: None }).is_err());
        assert!(authorize(&admin, &Action::ReadAudit { subject: None }).is_ok());
    }

    #[test]
    fn only_an_admin_can_upgrade_workspace_kind() {
        let (admin, member) = (p("a", Role::Admin), p("m", Role::Member));
        assert!(authorize(&admin, &Action::UpgradeWorkspaceKind).is_ok());
        assert!(authorize(&member, &Action::UpgradeWorkspaceKind).is_err());
    }
}
