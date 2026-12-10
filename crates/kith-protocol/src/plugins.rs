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
}
