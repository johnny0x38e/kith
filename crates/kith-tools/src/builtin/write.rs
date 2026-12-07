use crate::tool::*;
use async_trait::async_trait;
use kith_protocol::permission::Risk;
use serde_json::{Value, json};

pub struct WriteTool;

#[async_trait]
impl Tool for WriteTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "write".into(),
            description: "Create or overwrite a file with `content`. Existing files must be read first.".into(),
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
        if tokio::fs::try_exists(&p).await? && !ctx.read_tracker.has_read(&p) {
            return Ok(ToolOutput::err(format!(
                "cannot overwrite existing file {} before reading it in this session; call `read` first",
                p.display()
            )));
        }
        if let Some(parent) = p.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(&p, content).await?;
        ctx.read_tracker.mark_read(&p);
        Ok(ToolOutput::ok(format!("wrote {} bytes to {}", content.len(), p.display())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::ReadTool;
    use kith_protocol::ids::SessionId;
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn refuses_to_overwrite_unread_existing_file_but_allows_new_and_read_files() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("existing.txt");
        std::fs::write(&existing, "original").unwrap();

        let ctx = ToolContext::new(SessionId::new("s1"), dir.path().to_path_buf(), CancellationToken::new());

        // Overwriting an existing unread file is rejected without mutating disk
        let blocked = WriteTool.call(json!({"path": "existing.txt", "content": "new"}), &ctx).await.unwrap();
        assert!(blocked.is_error);
        assert!(blocked.content.contains("read"));
        assert_eq!(std::fs::read_to_string(&existing).unwrap(), "original");

        // After reading, overwrite succeeds
        let r = ReadTool.call(json!({"path": "existing.txt"}), &ctx).await.unwrap();
        assert!(!r.is_error);
        let ok = WriteTool.call(json!({"path": "existing.txt", "content": "updated"}), &ctx).await.unwrap();
        assert!(!ok.is_error);
        assert_eq!(std::fs::read_to_string(&existing).unwrap(), "updated");

        // Brand-new file creation is allowed without prior read, and can be overwritten later in the session
        let created = WriteTool.call(json!({"path": "fresh.txt", "content": "v1"}), &ctx).await.unwrap();
        assert!(!created.is_error);
        let updated = WriteTool.call(json!({"path": "fresh.txt", "content": "v2"}), &ctx).await.unwrap();
        assert!(!updated.is_error);
        assert_eq!(std::fs::read_to_string(dir.path().join("fresh.txt")).unwrap(), "v2");
    }
}
