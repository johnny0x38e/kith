//! Ids of the first-party (builtin) plugins and which tools they provide. Coding tools and the shell
//! are ordinary plugins so a profile can switch them off like any other.

pub const CODING: &str = "builtin.coding";
pub const SHELL: &str = "builtin.shell";
pub const MEMORY: &str = "builtin.memory";
pub const SCHEDULER: &str = "builtin.scheduler";

/// Builtin plugin that provides `tool`, if it is a first-party tool.
pub fn plugin_for_builtin_tool(tool: &str) -> Option<&'static str> {
    match tool {
        "read" | "write" | "edit" | "glob" | "grep" => Some(CODING),
        "bash" => Some(SHELL),
        t if t.starts_with("memory.") => Some(MEMORY),
        t if t.starts_with("schedule.") => Some(SCHEDULER),
        _ => None,
    }
}

/// Effective enablement of a plugin for one profile: it must be available in the workspace
/// (installed + granted by an admin), not disabled for the user by an admin, and switched on in the
/// profile config. Missing entries at the profile level mean *off* (explicit allow-list).
pub fn plugin_effective(workspace_enabled: bool, user_override: Option<bool>, profile_enabled: bool) -> bool {
    workspace_enabled && user_override.unwrap_or(true) && profile_enabled
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_tool_mapping() {
        assert_eq!(plugin_for_builtin_tool("bash"), Some(SHELL));
        assert_eq!(plugin_for_builtin_tool("edit"), Some(CODING));
        assert_eq!(plugin_for_builtin_tool("memory.remember"), Some(MEMORY));
        assert_eq!(plugin_for_builtin_tool("weather.get"), None);
    }

    #[test]
    fn effective_needs_all_layers() {
        assert!(plugin_effective(true, None, true));
        assert!(!plugin_effective(false, None, true));
        assert!(!plugin_effective(true, Some(false), true));
        assert!(!plugin_effective(true, None, false));
        assert!(plugin_effective(true, Some(true), true));
    }
}
