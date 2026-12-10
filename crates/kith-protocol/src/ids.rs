//! Opaque string ids. Generated server-side (UUIDv7 recommended) so clients never mint them.

use serde::{Deserialize, Serialize};

macro_rules! id_type {
    ($($(#[$m:meta])* $name:ident),+ $(,)?) => {$(
        $(#[$m])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl $name {
            pub fn new(s: impl Into<String>) -> Self { Self(s.into()) }
            pub fn as_str(&self) -> &str { &self.0 }
        }
        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.0) }
        }
    )+};
}

id_type!(
    /// Top of the tenancy tree (personal / household / team).
    WorkspaceId,
    /// A person inside a workspace.
    UserId,
    /// A persona/config bundle owned by a user ("work", "coding", "kids-homework").
    ProfileId,
    /// A registered project.
    ProjectId,
    SessionId,
    /// One node in a session's append-only entry tree.
    EntryId,
    /// Server-assigned id for one streamed/durable item (message, tool call, compaction, subagent).
    ItemId,
    /// Model-issued tool call id (`tool_use.id`).
    ToolCallId,
    PermissionRequestId,
    QuestionId,
    PluginId,
);
