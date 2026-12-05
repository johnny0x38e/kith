//! Authentication / authorization placeholders (docs §13).
//!
//! Request pipeline (planned): extract credential (Bearer / cookie) -> resolve [`Principal`]
//! (workspace, user, profile, role) -> inject into handler state -> every repository call takes the
//! principal and filters by `workspace_id` (+ `user_id` for private resources).
//! Role checks live in `hestor_protocol::authz` so clients can reuse them (docs/data-model.md §6).

use hestor_protocol::authz::{Action, Denied, authorize};
use hestor_protocol::model::Principal;

/// Workspace-wide rules/settings are admin-only.
#[allow(dead_code)] // wired up in M2 (admin routes)
pub fn can_manage_workspace_rules(p: &Principal) -> Result<(), Denied> {
    authorize(p, &Action::ManageWorkspace)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hestor_protocol::ids::{ProfileId, UserId, WorkspaceId};
    use hestor_protocol::model::Role;

    #[test]
    fn only_admins_manage_workspace_rules() {
        let p = |role| Principal { workspace_id: WorkspaceId::new("w"), user_id: UserId::new("u"), profile_id: ProfileId::new("p"), role };
        assert!(can_manage_workspace_rules(&p(Role::Admin)).is_ok());
        assert!(can_manage_workspace_rules(&p(Role::Member)).is_err());
    }
}
