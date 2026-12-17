//! Tool-call audit vocabulary.

use crate::event::ResolvedBy;
use crate::ids::{ProjectId, SessionId, ToolCallId};
use crate::permission::Risk;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditDecision {
    Allow,
    Deny,
}

/// Lifecycle of a tool-call row. `started -> {ok, error, denied, interrupted}`; `abandoned` is set by
/// startup reconciliation for rows left `started` by a crash. Final states are immutable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolCallStatus {
    Started,
    Ok,
    Error,
    Denied,
    Interrupted,
    Abandoned,
}

impl ToolCallStatus {
    pub fn is_final(self) -> bool {
        self != ToolCallStatus::Started
    }
}

/// A tool-call record associated with one project and session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCallRecord {
    pub id: String,
    pub project_id: Option<ProjectId>,
    pub session_id: SessionId,
    pub subagent: Option<String>,
    pub tool_call_id: ToolCallId,
    pub tool: String,
    pub action: String,
    pub resource: String,
    pub risk: Risk,
    pub summary: String,
    pub decision: AuditDecision,
    pub decided_by: ResolvedBy,
    pub started_at: i64,
    pub status: ToolCallStatus,
    pub finished_at: Option<i64>,
    pub output_summary: Option<String>,
}
