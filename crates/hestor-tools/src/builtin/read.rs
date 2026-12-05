use crate::tool::*;
use async_trait::async_trait;
use hestor_protocol::permission::Risk;
use serde_json::{Value, json};

pub struct ReadTool;

#[async_trait]
impl Tool for ReadTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "read".into(),
            description: "Read a text file. Optional 1-based `offset` and `limit` (lines).".into(),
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
        let p = resolve(ctx, str_field(input, "path")?);
        Ok(ActionAssessment {
            action: "fs.read".into(),
            resource: p.display().to_string(),
            risk: Risk::ReadOnly,
            summary: format!("Read {}", p.display()),
        })
    }

    async fn call(&self, input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let p = resolve(ctx, str_field(&input, "path")?);
        let text = match tokio::fs::read_to_string(&p).await {
            Ok(t) => t,
            Err(e) => return Ok(ToolOutput::err(format!("cannot read {}: {e}", p.display()))),
        };
        let offset = input.get("offset").and_then(Value::as_u64).unwrap_or(1).max(1) as usize;
        let limit = input.get("limit").and_then(Value::as_u64).unwrap_or(2000) as usize;
        let out: Vec<String> = text
            .lines()
            .enumerate()
            .skip(offset - 1)
            .take(limit)
            .map(|(i, l)| format!("{:>6}\t{l}", i + 1))
            .collect();
        Ok(ToolOutput::ok(out.join("\n")))
    }
}
