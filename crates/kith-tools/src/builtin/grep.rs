use crate::tool::*;
use async_trait::async_trait;
use kith_protocol::permission::Risk;
use serde_json::{Value, json};

/// TODO(M0): implement on top of the `grep-searcher`/`grep-regex` crates (ripgrep's engine) in-process.
pub struct GrepTool;

#[async_trait]
impl Tool for GrepTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "grep".into(),
            description: "Regex search file contents. Optional `path`, `glob` filter, `-i`.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "pattern": {"type": "string"},
                    "path": {"type": "string"},
                    "glob": {"type": "string"},
                    "case_insensitive": {"type": "boolean"}
                },
                "required": ["pattern"]
            }),
            read_only: true,
        }
    }

    fn assess(&self, input: &Value, ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let root =
            input.get("path").and_then(Value::as_str).map(|p| resolve(ctx, p)).unwrap_or_else(|| ctx.cwd.clone());
        Ok(ActionAssessment {
            action: "fs.read".into(),
            resource: root.display().to_string(),
            risk: Risk::ReadOnly,
            summary: format!("Grep {}", str_field(input, "pattern")?),
        })
    }

    async fn call(&self, _input: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        Err(ToolError::NotImplemented("grep"))
    }
}
