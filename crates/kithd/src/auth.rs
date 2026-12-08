//! Authentication and authorization helpers (docs §13).
//!
//! Request pipeline: auth middleware extracts a credential (Bearer token / cookie) and inserts the
//! resolved [`Principal`] into request extensions; handlers extract [`RequestPrincipal`] and pass
//! it to every repository and [`crate::session::SessionManager`] call.
//! Role checks live in `kith_protocol::authz` so clients can reuse them (docs/data-model.md §6).

use crate::routes::{ApiError, AppState};
use axum::extract::{FromRef, FromRequestParts};
use axum::http::request::Parts;
use kith_protocol::authz::{Action, Denied, authorize};
use kith_protocol::model::Principal;

/// Authenticated caller extracted from request extensions (populated by auth middleware) or from
/// [`AppState::default_principal`] in single-user / test setups.
#[derive(Debug, Clone)]
pub struct RequestPrincipal(pub Principal);

impl<S> FromRequestParts<S> for RequestPrincipal
where
    S: Send + Sync,
    AppState: FromRef<S>,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        if let Some(principal) = parts.extensions.get::<Principal>() {
            return Ok(Self(principal.clone()));
        }
        let app_state = AppState::from_ref(state);
        if let Some(principal) = app_state.default_principal {
            return Ok(Self(principal));
        }
        Err(ApiError::Unauthorized)
    }
}

/// Workspace-wide rules/settings are admin-only.
pub fn can_manage_workspace_rules(p: &Principal) -> Result<(), Denied> {
    authorize(p, &Action::ManageWorkspace)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::ids::{ProfileId, UserId, WorkspaceId};
    use kith_protocol::model::Role;

    #[test]
    fn only_admins_manage_workspace_rules() {
        let p = |role| Principal {
            workspace_id: WorkspaceId::new("w"),
            user_id: UserId::new("u"),
            profile_id: ProfileId::new("p"),
            role,
        };
        assert!(can_manage_workspace_rules(&p(Role::Admin)).is_ok());
        assert!(can_manage_workspace_rules(&p(Role::Member)).is_err());
    }
}
