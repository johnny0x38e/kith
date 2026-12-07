//! Subagent model (docs §5): a subagent is a *child session* with its own context window, a narrowed
//! tool set and permissions that can only be equal-or-stricter than the parent's. Only its final
//! message returns to the parent. MVP: depth limit 1 (subagents cannot spawn subagents).

use kith_protocol::permission::PermissionMode;
use kith_tools::ToolSpec;
use serde_json::json;

/// Name of the loop-intercepted tool that spawns a subagent.
pub const TASK_TOOL: &str = "task";
pub const MAX_SUBAGENT_DEPTH: u8 = 1;

#[derive(Debug, Clone)]
pub struct SubagentSpec {
    pub name: String,
    pub system_prompt: String,
    /// Allow-list of tool names; `None` = inherit parent's tools (minus `task`).
    pub tools: Option<Vec<String>>,
    /// Requested mode; the effective mode is never looser than the parent's (see [`tighten`]).
    pub mode: Option<PermissionMode>,
    pub max_steps: u32,
    /// Optional model override (e.g. a cheaper model for exploration).
    pub model: Option<String>,
}

impl SubagentSpec {
    /// Built-in read-only explorer.
    pub fn explore() -> Self {
        Self {
            name: "explore".into(),
            system_prompt:
                "You are a read-only codebase explorer. Search and read, then report concise findings with file paths."
                    .into(),
            tools: Some(vec!["read".into(), "glob".into(), "grep".into()]),
            mode: Some(PermissionMode::Plan),
            max_steps: 30,
            model: None,
        }
    }

    pub fn general() -> Self {
        Self {
            name: "general".into(),
            system_prompt: "You are a focused sub-agent. Complete the task and reply with a short summary of what you did and found."
                .into(),
            tools: None,
            mode: None,
            max_steps: 40,
            model: None,
        }
    }
}

/// Strictness order: Plan < DontAsk < Manual < AcceptEdits < Auto. A child may move *down* this list only.
fn strictness(m: PermissionMode) -> u8 {
    match m {
        PermissionMode::Plan => 0,
        PermissionMode::DontAsk => 1,
        PermissionMode::Manual => 2,
        PermissionMode::AcceptEdits => 3,
        PermissionMode::Auto => 4,
    }
}

/// Effective child mode = the stricter of parent and requested.
pub fn tighten(parent: PermissionMode, requested: Option<PermissionMode>) -> PermissionMode {
    match requested {
        Some(r) if strictness(r) < strictness(parent) => r,
        _ => parent,
    }
}

pub fn task_tool_spec() -> ToolSpec {
    ToolSpec {
        name: TASK_TOOL.into(),
        description: "Delegate a self-contained task to a sub-agent with its own context; returns its final summary."
            .into(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "agent": {"type": "string", "description": "explore | general | <custom>"},
                "prompt": {"type": "string"}
            },
            "required": ["prompt"]
        }),
        read_only: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn child_never_looser() {
        assert_eq!(tighten(PermissionMode::Manual, Some(PermissionMode::Auto)), PermissionMode::Manual);
        assert_eq!(tighten(PermissionMode::Auto, Some(PermissionMode::Plan)), PermissionMode::Plan);
        assert_eq!(tighten(PermissionMode::Auto, None), PermissionMode::Auto);
    }
}
