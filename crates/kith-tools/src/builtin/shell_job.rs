//! `shell_job`: read new output from a background shell, check its status, or stop it (K-179).

use crate::tool::*;
use async_trait::async_trait;
use kith_protocol::permission::Risk;
use serde_json::{Value, json};

/// Read, check, or stop one background shell job of the current session.
pub struct ShellJobTool;

impl ShellJobTool {
    fn job_id(input: &Value) -> Result<&str, ToolError> {
        let id = str_field(input, "job_id")?.trim();
        if id.is_empty() {
            return Err(ToolError::InvalidInput("`job_id` must not be empty".into()));
        }
        Ok(id)
    }

    fn action(input: &Value) -> Result<&str, ToolError> {
        let action = input.get("action").and_then(Value::as_str).unwrap_or("read").trim();
        if !matches!(action, "read" | "status" | "stop") {
            return Err(ToolError::InvalidInput(format!(
                "invalid shell_job action `{action}`; expected read, status, or stop"
            )));
        }
        Ok(action)
    }
}

#[async_trait]
impl Tool for ShellJobTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "shell_job".into(),
            description: concat!(
                "Read new output from, check, or stop a background shell job started by `shell` (with ",
                "`background: true` or by a timeout/stop that moved it to the background). `job_id` is ",
                "the handle `shell` returned. `action`: \"read\" returns output produced since the last ",
                "\"read\" plus the job's status and exit code, \"status\" returns only the status, and ",
                "\"stop\" asks the process to exit and kills it if it does not. Finished jobs keep their ",
                "status, exit code, and recent output until the session ends."
            )
            .into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "job_id": {"type": "string"},
                    "action": {"type": "string", "enum": ["read", "status", "stop"]}
                },
                "required": ["job_id"]
            }),
            // Reads and status checks are harmless, but `stop` mutates; keep the call serial
            // so a batch cannot stop a job another call in the same batch is reading.
            read_only: false,
        }
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let id = Self::job_id(input)?;
        let action = Self::action(input)?;
        let (risk, summary) = match action {
            "read" => (Risk::ReadOnly, format!("Read output of background job {id}")),
            "status" => (Risk::ReadOnly, format!("Check background job {id}")),
            _ => (Risk::Exec, format!("Stop background job {id}")),
        };
        Ok(ActionAssessment { action: "shell.job".into(), resource: id.to_owned(), risk, summary })
    }

    async fn call(&self, input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let id = Self::job_id(&input)?.to_owned();
        let action = Self::action(&input)?;
        let Some(slot) = ctx.jobs.slot_of(&id) else {
            return Ok(ToolOutput::err(format!("unknown background job `{id}`")));
        };
        Ok(match action {
            "read" => ctx.jobs.read_new(&slot),
            "status" => {
                let view = slot.view();
                ToolOutput::ok(format!("{}\n(command: {})", crate::jobs::job_header(&view.job), view.job.command))
            }
            _ => {
                let job = ctx.jobs.stop(&id).await.unwrap_or(slot.meta());
                let mut text = format!("{}\n(command: {})", crate::jobs::job_header(&job), job.command);
                if job.status == kith_protocol::event::ShellJobStatus::Stopped {
                    text.push_str(
                        "\nThe job was stopped by the user; its output so far is still available with action \"read\".",
                    );
                }
                ToolOutput::ok(text)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::ids::SessionId;
    use tokio_util::sync::CancellationToken;

    #[test]
    fn spec_and_assess_expose_the_three_actions() {
        let ctx = ToolContext::new(SessionId::new("t"), ".".into(), CancellationToken::new());
        let spec = ShellJobTool.spec();
        assert_eq!(spec.name, "shell_job");
        assert!(!spec.read_only);
        let read = ShellJobTool.assess(&json!({"job_id": "job-1"}), &ctx).unwrap();
        assert_eq!(read.risk, Risk::ReadOnly);
        assert_eq!(
            ShellJobTool.assess(&json!({"job_id": "job-1", "action": "status"}), &ctx).unwrap().risk,
            Risk::ReadOnly
        );
        assert_eq!(ShellJobTool.assess(&json!({"job_id": "job-1", "action": "stop"}), &ctx).unwrap().risk, Risk::Exec);
        assert!(ShellJobTool.assess(&json!({"job_id": ""}), &ctx).is_err());
        assert!(ShellJobTool.assess(&json!({"job_id": "job-1", "action": "kill"}), &ctx).is_err());
    }

    #[tokio::test]
    async fn unknown_job_is_a_tool_error() {
        let ctx = ToolContext::new(SessionId::new("t"), ".".into(), CancellationToken::new());
        let out = ShellJobTool.call(json!({"job_id": "job-9"}), &ctx).await.unwrap();
        assert!(out.is_error);
    }
}
