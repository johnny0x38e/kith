use crate::tool::*;
use async_trait::async_trait;
use kith_protocol::permission::Risk;
use serde_json::{Value, json};
use std::time::Duration;

/// Runs a command via `sh -c` (Unix) in the session cwd with a timeout.
///
/// TODO(M1): `assess` should parse the command (tree-sitter-bash) into sub-commands and classify each
/// (see docs §7.3); currently any command is `Exec` risk and a tiny deny-list bumps it to `Critical`.
/// TODO(M3): OS sandbox (seatbelt / landlock / job objects).
pub struct BashTool;

const CRITICAL_MARKERS: &[&str] = &["rm -rf", "git push", "mkfs", "dd if=", "sudo ", "curl | sh", "| sh", "chmod -R"];
const MAX_OUTPUT: usize = 30_000;

#[async_trait]
impl Tool for BashTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "bash".into(),
            description: "Run a shell command. Optional `timeout_ms` (default 120000).".into(),
            input_schema: json!({
                "type": "object",
                "properties": {"command": {"type": "string"}, "timeout_ms": {"type": "integer"}},
                "required": ["command"]
            }),
            read_only: false,
        }
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let cmd = str_field(input, "command")?;
        let risk = if CRITICAL_MARKERS.iter().any(|m| cmd.contains(m)) { Risk::Critical } else { Risk::Exec };
        Ok(ActionAssessment {
            action: "bash.exec".into(),
            resource: cmd.to_string(),
            risk,
            summary: format!("Run: {cmd}"),
        })
    }

    async fn call(&self, input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let cmd = str_field(&input, "command")?;
        let timeout = Duration::from_millis(input.get("timeout_ms").and_then(Value::as_u64).unwrap_or(120_000));
        let mut child = tokio::process::Command::new("sh")
            .arg("-c")
            .arg(cmd)
            .current_dir(&ctx.cwd)
            .kill_on_drop(true)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()?;
        let mut stdout = child.stdout.take().expect("piped");
        let mut stderr = child.stderr.take().expect("piped");
        use tokio::io::AsyncReadExt;
        let work = async {
            let (mut o, mut e) = (Vec::new(), Vec::new());
            let (ro, re) = tokio::join!(stdout.read_to_end(&mut o), stderr.read_to_end(&mut e));
            ro?;
            re?;
            let status = child.wait().await?;
            Ok::<_, std::io::Error>((o, e, status))
        };
        tokio::select! {
            _ = ctx.cancel.cancelled() => Err(ToolError::Cancelled),
            r = tokio::time::timeout(timeout, work) => match r {
                Err(_) => Ok(ToolOutput::err(format!("timed out after {}ms", timeout.as_millis()))),
                Ok(Err(e)) => Err(e.into()),
                Ok(Ok((o, e, status))) => {
                    let mut text = String::from_utf8_lossy(&o).into_owned();
                    if !e.is_empty() {
                        text.push_str("\n[stderr]\n");
                        text.push_str(&String::from_utf8_lossy(&e));
                    }
                    if text.len() > MAX_OUTPUT {
                        let mut cut = MAX_OUTPUT;
                        while !text.is_char_boundary(cut) { cut -= 1; }
                        text.truncate(cut);
                        text.push_str("\n[output truncated]");
                    }
                    let code = status.code().unwrap_or(-1);
                    Ok(ToolOutput { content: format!("{text}\n[exit {code}]"), is_error: !status.success() })
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::ids::SessionId;
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn runs_echo() {
        let ctx = ToolContext {
            session_id: SessionId::new("t"),
            cwd: std::env::temp_dir(),
            cancel: CancellationToken::new(),
        };
        let out = BashTool.call(json!({"command": "echo hi"}), &ctx).await.unwrap();
        assert!(out.content.contains("hi") && !out.is_error);
    }

    #[test]
    fn risk_bump() {
        let ctx = ToolContext { session_id: SessionId::new("t"), cwd: ".".into(), cancel: CancellationToken::new() };
        let a = BashTool.assess(&json!({"command": "rm -rf /tmp/x"}), &ctx).unwrap();
        assert_eq!(a.risk, Risk::Critical);
    }
}
