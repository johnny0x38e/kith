//! Permission vocabulary shared by core (decides) and clients (render prompts / answer).

use crate::ids::{PermissionRequestId, RuleId, SessionId, ToolCallId};
use serde::{Deserialize, Serialize};

/// Blast-radius tiers. See docs/architecture.md §7.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    /// R0: read-only, inside allowed roots.
    ReadOnly,
    /// R1: reversible local change inside the project (edit/write files, safe commands).
    LocalWrite,
    /// R2: arbitrary exec, network egress, writes outside project roots, installs.
    Exec,
    /// R3: destructive or externally visible/irreversible (rm -rf, git push --force, send message, purchase).
    Critical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Allow,
    Ask,
    Deny,
}

/// Session-level approval posture. The sandbox is a separate boundary (docs §7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    /// Ask for approval before any action above R0 unless a rule allows it.
    Ask,
    /// Allow R0 and project-local R1; shell R2 runs without asking when the OS sandbox
    /// actually enforces writes; other R2 actions go to the classifier; R3 always asks.
    #[default]
    Auto,
    /// No prompts or command isolation. Deny rules and protected writes still take precedence.
    Beast,
}

/// What a tool wants to do, normalised so rules can match it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionRequest {
    pub id: PermissionRequestId,
    pub session_id: SessionId,
    pub tool_call_id: ToolCallId,
    pub tool: String,
    /// Dotted action, e.g. `fs.write`, `shell.exec`, `net.fetch`, `net.search`, `plugin.browser.click`.
    pub action: String,
    /// Resource the action targets: path, command line, URL, ...
    pub resource: String,
    pub risk: Risk,
    /// Write targets a protected path (`.git`, `~/.ssh`, `KITH_HOME`, shell rc files). Beast still denies these.
    #[serde(default)]
    pub protected: bool,
    /// Human-readable one-liner for the prompt.
    pub summary: String,
    /// Set when raised by a subagent (so the UI can attribute it).
    pub subagent: Option<String>,
}

impl PermissionRequest {
    /// Default rule pattern used when the user approves this request with "Always allow".
    ///
    /// Free-form search queries (`net.search`) match `*` so approving one search allows later
    /// queries instead of locking the rule to one literal phrase.
    pub fn default_allow_pattern(&self) -> String {
        if self.action == "net.search" { "*".into() } else { self.resource.clone() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum PermissionReply {
    AllowOnce,
    /// Allow and persist a rule (scope chosen by client: session/project/global).
    AllowAlways {
        rule_scope: RuleScope,
        pattern: String,
    },
    Deny {
        reason: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleScope {
    Session,
    Project,
    Global,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleInput {
    pub scope: RuleScope,
    pub owner_id: Option<String>,
    pub effect: Effect,
    pub action: String,
    pub resource: String,
}

/// A permission rule stored in the database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionRule {
    pub id: RuleId,
    pub scope: RuleScope,
    /// Project or session id; `None` for global rules.
    #[serde(default)]
    pub owner_id: Option<String>,
    pub effect: Effect,
    pub action: String,
    pub resource: String,
    pub origin: String,
    pub created_at: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_allow_pattern_uses_wildcard_for_web_search_only() {
        let make = |action: &str, resource: &str| PermissionRequest {
            id: PermissionRequestId::new("p1"),
            session_id: SessionId::new("s1"),
            tool_call_id: ToolCallId::new("t1"),
            tool: "web_search".into(),
            action: action.into(),
            resource: resource.into(),
            risk: Risk::Exec,
            protected: false,
            summary: String::new(),
            subagent: None,
        };
        assert_eq!(make("net.search", "rust ownership").default_allow_pattern(), "*");
        assert_eq!(make("net.fetch", "https://docs.rs/").default_allow_pattern(), "https://docs.rs/");
        assert_eq!(make("shell.exec", "cargo test").default_allow_pattern(), "cargo test");
    }
}
