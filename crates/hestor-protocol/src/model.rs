//! Workspace -> User -> Profile: the three-layer tenancy model.

use crate::ids::{ProfileId, UserId, WorkspaceId};
use serde::{Deserialize, Serialize};

/// What a workspace is *for*. Drives defaults (roles, permission floor, memory write policy).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceKind {
    /// Family / personal. Few users, high trust, shared memory is the family notebook.
    Household,
    /// Small business. RBAC, audit log, admin-controlled plugins/policies.
    Team,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub kind: WorkspaceKind,
    pub name: String,
}

/// Role inside one workspace. Authorization is role-based; permission *rules* are layered on top.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Full control incl. deleting the workspace and managing admins.
    Owner,
    /// Manage users, plugins, workspace policy.
    Admin,
    /// Normal adult / employee.
    Member,
    /// Restricted: e.g. child in a household, contractor in a team. Policy floor applies.
    Restricted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub id: UserId,
    pub workspace_id: WorkspaceId,
    pub display_name: String,
    pub role: Role,
}

/// A user may have several profiles; each has its own model prefs, system prompt, enabled plugins,
/// permission baseline and private memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub id: ProfileId,
    pub user_id: UserId,
    pub name: String,
    /// Default model, e.g. "anthropic/claude-sonnet-4-5". Free-form `provider/model`.
    pub default_model: Option<String>,
    pub system_prompt: Option<String>,
}

/// The identity every request is resolved to after authentication.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Principal {
    pub workspace_id: WorkspaceId,
    pub user_id: UserId,
    pub profile_id: ProfileId,
    pub role: Role,
}
