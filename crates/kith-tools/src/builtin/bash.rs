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
pub const MAX_BASH_OUTPUT_CHARS: usize = 30_000;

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
        let mut stdout = child.stdout.take().ok_or_else(|| ToolError::Io(std::io::Error::other("stdout not piped")))?;
        let mut stderr = child.stderr.take().ok_or_else(|| ToolError::Io(std::io::Error::other("stderr not piped")))?;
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
                    let (prefix, total_chars) = truncate_chars(&text, MAX_BASH_OUTPUT_CHARS);
                    let display = if total_chars > MAX_BASH_OUTPUT_CHARS {
                        let spill_note = match spill_to_temp("bash", &text) {
                            Ok(path) => format!("; full output saved to {}", path.display()),
                            Err(_) => String::new(),
                        };
                        format!(
                            "{prefix}\n[output truncated to {MAX_BASH_OUTPUT_CHARS} chars (total {total_chars}){spill_note}]"
                        )
                    } else {
                        text
                    };
                    let code = status.code().unwrap_or(-1);
                    Ok(ToolOutput { content: format!("{display}\n[exit {code}]"), is_error: !status.success() })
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
        let ctx = ToolContext::new(SessionId::new("t"), std::env::temp_dir(), CancellationToken::new());
        let out = BashTool.call(json!({"command": "echo hi"}), &ctx).await.unwrap();
        assert!(out.content.contains("hi") && !out.is_error);
    }

    #[tokio::test]
    async fn truncates_over_30k_chars_and_spills_full_output_to_temp_file() {
        let ctx = ToolContext::new(SessionId::new("t"), std::env::temp_dir(), CancellationToken::new());
        let out = BashTool.call(json!({"command": "yes 1234567890 | head -n 4000"}), &ctx).await.unwrap();
        assert!(!out.is_error);
        assert!(out.content.contains("output truncated to 30000 chars"));
        let marker = "full output saved to ";
        let start = out.content.find(marker).expect("missing spill path") + marker.len();
        let end = out.content[start..].find(']').expect("missing closing bracket") + start;
        let spill_path = &out.content[start..end];
        let full = std::fs::read_to_string(spill_path).unwrap();
        assert!(full.chars().count() > MAX_BASH_OUTPUT_CHARS);
        let _ = std::fs::remove_file(spill_path);
    }

    #[test]
    fn risk_bump() {
        let ctx = ToolContext::new(SessionId::new("t"), ".".into(), CancellationToken::new());
        let a = BashTool.assess(&json!({"command": "rm -rf /tmp/x"}), &ctx).unwrap();
        assert_eq!(a.risk, Risk::Critical);
    }
}
