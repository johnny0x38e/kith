use crate::tool::*;
use async_trait::async_trait;
use kith_protocol::permission::Risk;
use serde_json::{Value, json};

/// TODO(M0): implement with the `ignore` + `globset` crates (respect .gitignore, sort by mtime).
pub struct GlobTool;

#[async_trait]
impl Tool for GlobTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "glob".into(),
            description: "Find files by glob pattern, e.g. `src/**/*.rs`.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {"pattern": {"type": "string"}, "path": {"type": "string"}},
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
            summary: format!("Glob {}", str_field(input, "pattern")?),
        })
    }

    async fn call(&self, _input: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        Err(ToolError::NotImplemented("glob"))
    }
}
