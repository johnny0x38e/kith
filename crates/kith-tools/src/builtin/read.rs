use crate::tool::*;
use async_trait::async_trait;
use serde_json::{Value, json};

/// Default maximum lines returned by [`ReadTool`] before truncating and spilling to a temp file.
pub const DEFAULT_READ_LINES: usize = 2000;
/// Maximum inline characters returned by [`ReadTool`] before spilling to a temp file.
pub const MAX_READ_OUTPUT_CHARS: usize = 100_000;

pub struct ReadTool;

#[async_trait]
impl Tool for ReadTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "read".into(),
            description: "Read a text file. Optional 1-based `offset` and `limit` (default 2000 lines).".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "offset": {"type": "integer", "minimum": 1},
                    "limit": {"type": "integer", "minimum": 1}
                },
                "required": ["path"]
            }),
            read_only: true,
        }
    }

    fn assess(&self, input: &Value, ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let p = resolve_canonical(ctx, str_field(input, "path")?);
        let sensitive = is_sensitive_secret_file(ctx, &p);
        let summary = if sensitive {
            format!("Read sensitive file {} (may contain secrets)", p.display())
        } else {
            format!("Read {}", p.display())
        };
        Ok(ActionAssessment {
            action: "fs.read".into(),
            resource: p.display().to_string(),
            risk: fs_risk(ctx, &p, false),
            summary,
        })
    }

    async fn call(&self, input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let p = resolve_canonical(ctx, str_field(&input, "path")?);
        let text = match tokio::fs::read_to_string(&p).await {
            Ok(t) => t,
            Err(e) => return Ok(ToolOutput::err(format!("cannot read {}: {e}", p.display()))),
        };
        ctx.read_tracker.mark_read(&p);

        let offset = input.get("offset").and_then(Value::as_u64).unwrap_or(1).max(1) as usize;
        let limit = input.get("limit").and_then(Value::as_u64).unwrap_or(DEFAULT_READ_LINES as u64).max(1) as usize;
        let all_lines: Vec<&str> = text.lines().collect();
        let total_lines = all_lines.len();
        let start_idx = (offset - 1).min(total_lines);
        let end_idx = start_idx.saturating_add(limit).min(total_lines);
        let out_lines: Vec<String> = all_lines[start_idx..end_idx]
            .iter()
            .enumerate()
            .map(|(i, l)| format!("{:>6}\t{l}", start_idx + i + 1))
            .collect();
        let joined = out_lines.join("\n");

        let lines_truncated = end_idx < total_lines;
        let (prefix, total_chars) = truncate_chars(&joined, MAX_READ_OUTPUT_CHARS);
        let chars_truncated = total_chars > MAX_READ_OUTPUT_CHARS;

        if lines_truncated || chars_truncated {
            let full_numbered: String =
                all_lines.iter().enumerate().map(|(i, l)| format!("{:>6}\t{l}", i + 1)).collect::<Vec<_>>().join("\n");
            let spill_note = match spill_to_temp("read", &full_numbered) {
                Ok(path) => format!("; full output saved to {}", path.display()),
                Err(_) => String::new(),
            };
            let mut body = prefix.to_string();
            if lines_truncated {
                body.push_str(&format!(
                    "\n[output truncated: showing lines {}..={} of {total_lines}{spill_note}]",
                    start_idx + 1,
                    end_idx
                ));
            } else {
                body.push_str(&format!(
                    "\n[output truncated to {MAX_READ_OUTPUT_CHARS} chars (total {total_chars}){spill_note}]"
                ));
            }
            return Ok(ToolOutput::ok(body));
        }

        Ok(ToolOutput::ok(joined))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::ids::SessionId;
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn read_truncates_beyond_2000_lines_and_spills_full_output_to_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.txt");
        let content: String = (1..=2050).map(|i| format!("line-{i}\n")).collect();
        std::fs::write(&path, &content).unwrap();

        let ctx = ToolContext::new(SessionId::new("s1"), dir.path().to_path_buf(), CancellationToken::new());
        let out = ReadTool.call(json!({"path": "big.txt"}), &ctx).await.unwrap();
        assert!(!out.is_error);
        assert!(ctx.read_tracker.has_read(&path));
        assert!(out.content.contains("line-2000"));
        assert!(!out.content.contains("line-2001"));
        assert!(out.content.contains("showing lines 1..=2000 of 2050"));

        let marker = "full output saved to ";
        let start = out.content.find(marker).expect("missing spill path") + marker.len();
        let spill_path = out.content[start..].trim_end_matches(']');
        let spilled = std::fs::read_to_string(spill_path).unwrap();
        assert!(spilled.contains("line-2050"));
        let _ = std::fs::remove_file(spill_path);
    }
}
