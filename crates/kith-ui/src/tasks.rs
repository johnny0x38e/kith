//! Task panel model shared by the composer tray, the right 「任务」 drawer and task tabs (K-213).
//!
//! Three kinds of task items are shown:
//! - background shell jobs (`shell` with `background: true` or a promoted foreground shell),
//! - subagent tasks (`task` tool calls with their child session),
//! - todo list entries (model-maintained checklist).
//!
//! This module stays outside the `gpui` feature so `just test` covers the pure state logic.
#![cfg_attr(not(any(feature = "gpui", feature = "web")), allow(dead_code))]

use kith_protocol::event::{ShellJob, ShellJobStatus, ShellJobView, StopReason, SubagentTask};
use kith_protocol::ids::SessionId;

/// Identifies one task item across the tray, the drawer and tabs.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum TaskRef {
    /// A background shell job handle (`job-N`).
    Shell(String),
    /// A subagent child session.
    Subagent(SessionId),
    /// A todo list entry id.
    Todo(String),
}

/// Status bucket shown in the task panel and tray.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TaskStatus {
    Running,
    Completed,
    Failed,
    Stopped,
}

impl TaskStatus {
    /// Fluent key for the localized status label.
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Running => "task-status-running",
            Self::Completed => "task-status-completed",
            Self::Failed => "task-status-failed",
            Self::Stopped => "task-status-stopped",
        }
    }

    pub(super) fn is_running(self) -> bool {
        self == Self::Running
    }
}

/// One shell job as the UI holds it: server metadata plus output accumulated in memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ShellJobItem {
    pub job: ShellJob,
    pub output: String,
}

impl ShellJobItem {
    pub(super) fn from_view(view: ShellJobView) -> Self {
        Self { job: view.job, output: view.output }
    }

    pub(super) fn status(&self) -> TaskStatus {
        match self.job.status {
            ShellJobStatus::Running => TaskStatus::Running,
            ShellJobStatus::Completed => TaskStatus::Completed,
            ShellJobStatus::Failed => TaskStatus::Failed,
            ShellJobStatus::Stopped => TaskStatus::Stopped,
        }
    }

    /// Append a streamed output chunk, keeping only the latest [`MAX_LOCAL_OUTPUT_CHARS`] chars
    /// like the server's in-memory window.
    pub(super) fn push_chunk(&mut self, chunk: &str) {
        self.output.push_str(chunk);
        let count = self.output.chars().count();
        if count > MAX_LOCAL_OUTPUT_CHARS {
            let keep_from = count - MAX_LOCAL_OUTPUT_CHARS;
            let byte = self.output.char_indices().nth(keep_from).map_or(0, |(i, _)| i);
            self.output.drain(..byte);
        }
    }

    /// Replace the metadata after a `ShellJobFinished` event, keeping the accumulated output.
    pub(super) fn finish(&mut self, job: &ShellJob) {
        self.job = job.clone();
    }
}

/// Mirrors the server's per-job in-memory output window.
pub(super) const MAX_LOCAL_OUTPUT_CHARS: usize = 30_000;

/// One subagent task (`task` call) tracked by the client: its child session, prompt, state and
/// final summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SubagentRun {
    pub child: SessionId,
    pub tool_call_id: Option<kith_protocol::ids::ToolCallId>,
    pub name: String,
    pub task: String,
    /// Unix milliseconds.
    pub started_at: i64,
    pub status: TaskStatus,
    pub summary: Option<String>,
}

impl SubagentRun {
    pub(super) fn running(task: &SubagentTask, now_ms: i64) -> Self {
        Self {
            child: task.child.clone(),
            tool_call_id: task.tool_call_id.clone(),
            name: task.name.clone(),
            task: task.task.clone(),
            started_at: if task.started_at > 0 { task.started_at } else { now_ms },
            status: TaskStatus::Running,
            summary: None,
        }
    }

    /// A finished subagent's status from its turn stop reason and whether it errored.
    pub(super) fn finished_status(stop_reason: Option<StopReason>, is_error: bool) -> TaskStatus {
        match stop_reason {
            Some(StopReason::Interrupted) => TaskStatus::Stopped,
            _ if is_error => TaskStatus::Failed,
            _ => TaskStatus::Completed,
        }
    }
}

/// Parsed subset of a `task` tool result payload (`SubagentResult` JSON).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SubagentResultPayload {
    pub child: SessionId,
    pub summary: String,
    pub stop_reason: StopReason,
}

/// Parse a `task` tool result body into its structured payload, when it is JSON.
pub(super) fn parse_subagent_result(output: &str) -> Option<SubagentResultPayload> {
    let value: serde_json::Value = serde_json::from_str(output.trim()).ok()?;
    let child_session_id = value.get("child_session_id")?.as_str()?;
    let summary = value.get("summary")?.as_str()?.to_owned();
    let stop_reason = value.get("stop_reason")?.as_str()?;
    let stop_reason = match stop_reason {
        "end_turn" => StopReason::EndTurn,
        "max_steps" => StopReason::MaxSteps,
        "max_tokens" => StopReason::MaxTokens,
        "budget_exceeded" => StopReason::BudgetExceeded,
        "denied" => StopReason::Denied,
        "interrupted" => StopReason::Interrupted,
        "error" => StopReason::Error,
        _ => return None,
    };
    Some(SubagentResultPayload { child: SessionId::new(child_session_id), summary, stop_reason })
}

/// Elapsed seconds for a running item, from its start timestamp to `now_ms`.
pub(super) fn elapsed_secs(started_at: i64, now_ms: i64) -> u64 {
    if started_at <= 0 {
        return 0;
    }
    let delta = now_ms.saturating_sub(started_at);
    u64::try_from(delta.max(0) / 1000).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(status: ShellJobStatus) -> ShellJob {
        ShellJob {
            id: "job-1".into(),
            command: "cargo watch".into(),
            status,
            exit_code: None,
            started_at: 1_000,
            finished_at: None,
            backgrounded: false,
        }
    }

    #[test]
    fn shell_job_status_maps_to_task_status() {
        let mut item = ShellJobItem { job: job(ShellJobStatus::Running), output: String::new() };
        assert_eq!(item.status(), TaskStatus::Running);
        item.finish(&ShellJob {
            status: ShellJobStatus::Completed,
            exit_code: Some(0),
            ..job(ShellJobStatus::Completed)
        });
        assert_eq!(item.status(), TaskStatus::Completed);
        item.finish(&ShellJob { status: ShellJobStatus::Failed, exit_code: Some(2), ..job(ShellJobStatus::Failed) });
        assert_eq!(item.status(), TaskStatus::Failed);
        item.finish(&ShellJob { status: ShellJobStatus::Stopped, ..job(ShellJobStatus::Stopped) });
        assert_eq!(item.status(), TaskStatus::Stopped);
    }

    #[test]
    fn output_keeps_only_the_latest_window() {
        let mut item = ShellJobItem { job: job(ShellJobStatus::Running), output: String::new() };
        item.push_chunk(&"a".repeat(MAX_LOCAL_OUTPUT_CHARS + 10));
        item.push_chunk("tail");
        assert_eq!(item.output.chars().count(), MAX_LOCAL_OUTPUT_CHARS);
        assert!(item.output.ends_with("tail"));
    }

    #[test]
    fn subagent_result_parses_and_classifies() {
        let payload = parse_subagent_result(
            r#"{"child_session_id":"sub-1","summary":"found it","steps":2,"tokens":{"input_tokens":1,"output_tokens":1},"stop_reason":"end_turn"}"#,
        )
        .unwrap();
        assert_eq!(payload.child, SessionId::new("sub-1"));
        assert_eq!(payload.summary, "found it");
        assert_eq!(payload.stop_reason, StopReason::EndTurn);
        assert!(parse_subagent_result("plain text").is_none());
        assert_eq!(SubagentRun::finished_status(Some(StopReason::Interrupted), false), TaskStatus::Stopped);
        assert_eq!(SubagentRun::finished_status(Some(StopReason::EndTurn), true), TaskStatus::Failed);
        assert_eq!(SubagentRun::finished_status(Some(StopReason::EndTurn), false), TaskStatus::Completed);
    }

    #[test]
    fn elapsed_is_seconds_from_start() {
        assert_eq!(elapsed_secs(1_000, 4_500), 3);
        assert_eq!(elapsed_secs(0, 4_500), 0);
        assert_eq!(elapsed_secs(5_000, 4_000), 0);
    }
}
