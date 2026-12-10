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

/// Session-level approval posture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    /// Read-only exploration; no mutating tools.
    Plan,
    /// Ask for everything above R0 unless a rule allows it.
    #[default]
    Manual,
    /// R0 + R1 auto-allowed inside project roots; ask for the rest.
    AcceptEdits,
    /// Rules + static analysis + LLM classifier replace the human for R0–R2; R3 still asks.
    Auto,
    /// Never prompt: anything not explicitly allowed is denied (headless / scheduled runs).
    DontAsk,
}

/// What a tool wants to do, normalised so rules can match it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionRequest {
    pub id: PermissionRequestId,
    pub session_id: SessionId,
    pub tool_call_id: ToolCallId,
    pub tool: String,
    /// Dotted action, e.g. `fs.write`, `bash.exec`, `net.fetch`, `plugin.browser.click`.
    pub action: String,
    /// Resource the action targets: path, command line, URL, ...
    pub resource: String,
    pub risk: Risk,
    /// Human-readable one-liner for the prompt.
    pub summary: String,
    /// Set when raised by a subagent (so the UI can attribute it).
    pub subagent: Option<String>,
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
