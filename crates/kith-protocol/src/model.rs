//! Project metadata.

use crate::ids::ProjectId;
use serde::{Deserialize, Serialize};

/// A project registered by its root path. Timestamps are Unix milliseconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,
    pub root_path: String,
    pub name: String,
    /// `None` follows the global sandbox switch. `Some` is a project override.
    #[serde(default)]
    pub sandbox: Option<bool>,
    /// Project memory layer. Default on.
    #[serde(default = "memory_enabled_default")]
    pub memory_enabled: bool,
    /// `None` follows `[memory] global`.
    #[serde(default)]
    pub use_global_memory: Option<bool>,
    /// Unix milliseconds when the project was pinned, if pinned.
    #[serde(default)]
    pub pinned_at: Option<i64>,
    pub created_at: i64,
    pub last_used_at: i64,
}

fn memory_enabled_default() -> bool {
    true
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
            sandbox: None,
            memory_enabled: true,
            use_global_memory: None,
            pinned_at: None,
            created_at: 1,
            last_used_at: 2,
        };
        let value = serde_json::to_value(&project).unwrap();
        assert_eq!(value["id"], "project-1");
        assert_eq!(serde_json::from_value::<Project>(value).unwrap(), project);
    }
}
