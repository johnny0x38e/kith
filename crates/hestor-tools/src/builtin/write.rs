use crate::tool::*;
use async_trait::async_trait;
use hestor_protocol::permission::Risk;
use serde_json::{Value, json};

pub struct WriteTool;

#[async_trait]
impl Tool for WriteTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "write".into(),
            description: "Create or overwrite a file with `content`. Creates parent directories.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {"path": {"type": "string"}, "content": {"type": "string"}},
                "required": ["path", "content"]
            }),
            read_only: false,
        }
    }

    fn assess(&self, input: &Value, ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let p = resolve(ctx, str_field(input, "path")?);
        Ok(ActionAssessment {
            action: "fs.write".into(),
            resource: p.display().to_string(),
            risk: Risk::LocalWrite,
            summary: format!("Write {}", p.display()),
        })
    }

    async fn call(&self, input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let p = resolve(ctx, str_field(&input, "path")?);
        let content = str_field(&input, "content")?;
        if let Some(parent) = p.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(&p, content).await?;
        Ok(ToolOutput::ok(format!("wrote {} bytes to {}", content.len(), p.display())))
    }
}
