//! Authentication / authorization placeholders (docs §13).
//!
//! Request pipeline (planned): extract credential (Bearer / cookie) -> resolve [`Principal`]
//! (workspace, user, profile, role) -> inject into handler state -> every repository call takes the
//! principal and filters by `workspace_id` (+ `user_id` for private resources).

use hestor_protocol::model::{Principal, Role};

/// Coarse authorization checks by role; fine-grained tool permissions live in hestor-core.
#[allow(dead_code)] // wired up in M2 (admin routes)
pub fn can_manage_workspace_rules(p: &Principal) -> bool {
    p.role <= Role::Admin
}

#[cfg(test)]
mod tests {
    use super::*;
    use hestor_protocol::ids::{ProfileId, UserId, WorkspaceId};

    #[test]
    fn only_admins_manage_workspace_rules() {
        let p = |role| Principal { workspace_id: WorkspaceId::new("w"), user_id: UserId::new("u"), profile_id: ProfileId::new("p"), role };
        assert!(can_manage_workspace_rules(&p(Role::Owner)));
        assert!(can_manage_workspace_rules(&p(Role::Admin)));
        assert!(!can_manage_workspace_rules(&p(Role::Member)));
        assert!(!can_manage_workspace_rules(&p(Role::Restricted)));
    }
}
