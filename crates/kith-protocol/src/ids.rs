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
    /// A stored permission rule.
    RuleId,
    QuestionId,
    PluginId,
    /// One per-turn file modification checkpoint (K-140).
    CheckpointId,
    /// A generated artifact recorded by a session (K-212).
    ArtifactId,
);
