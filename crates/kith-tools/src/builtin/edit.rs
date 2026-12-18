use crate::tool::*;
use async_trait::async_trait;
use serde_json::{Value, json};

/// Exact string replacement. Fails if `old_string` is absent or ambiguous (unless `replace_all`).
pub struct EditTool;

/// Pure core of the edit, unit-tested without IO.
pub fn apply_edit(text: &str, old: &str, new: &str, replace_all: bool) -> Result<String, String> {
    if old.is_empty() {
        return Err("old_string must not be empty".into());
    }
    let n = text.matches(old).count();
    match (n, replace_all) {
        (0, _) => Err("old_string not found".into()),
        (1, _) | (_, true) => Ok(text.replace(old, new)),
        (n, false) => Err(format!("old_string matches {n} places; add context or set replace_all")),
    }
}

#[async_trait]
impl Tool for EditTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "edit".into(),
            description: concat!(
                "Replace `old_string` with `new_string` in a file. ",
                "Read the file first; `old_string` must match exact text including indentation ",
                "and match once unless `replace_all` is true."
            )
            .into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "old_string": {"type": "string"},
                    "new_string": {"type": "string"},
                    "replace_all": {"type": "boolean"}
                },
                "required": ["path", "old_string", "new_string"]
            }),
            read_only: false,
        }
    }

    fn assess(&self, input: &Value, ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let p = resolve_canonical(ctx, str_field(input, "path")?);
        Ok(ActionAssessment {
            action: "fs.write".into(),
            resource: p.display().to_string(),
            risk: fs_risk(ctx, &p, true),
            summary: format!("Edit {}", p.display()),
        })
    }

    async fn call(&self, input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let p = resolve_canonical(ctx, str_field(&input, "path")?);
        let old = str_field(&input, "old_string")?;
        let new = str_field(&input, "new_string")?;
        let all = input.get("replace_all").and_then(Value::as_bool).unwrap_or(false);
        if tokio::fs::try_exists(&p).await? && !ctx.read_tracker.has_read(&p) {
            return Ok(ToolOutput::err(format!(
                "cannot edit {} before reading it in this session; call `read` first",
                p.display()
            )));
        }
        let text = match tokio::fs::read_to_string(&p).await {
            Ok(t) => t,
            Err(e) => return Ok(ToolOutput::err(format!("cannot read {}: {e}", p.display()))),
        };
        match apply_edit(&text, old, new, all) {
            Ok(updated) => {
                tokio::fs::write(&p, updated).await?;
                Ok(ToolOutput::ok(format!("edited {}", p.display())))
            }
            Err(msg) => Ok(ToolOutput::err(msg)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::apply_edit;

    #[test]
    fn unique_match_replaces() {
        assert_eq!(apply_edit("a b c", "b", "X", false).unwrap(), "a X c");
    }

    #[test]
    fn ambiguous_match_errors_unless_replace_all() {
        assert!(apply_edit("b b", "b", "X", false).is_err());
        assert_eq!(apply_edit("b b", "b", "X", true).unwrap(), "X X");
    }

    #[test]
    fn missing_errors() {
        assert!(apply_edit("abc", "z", "X", false).is_err());
    }

    #[tokio::test]
    async fn edit_requires_read_before_write() {
        use super::*;
        use crate::builtin::ReadTool;
        use kith_protocol::ids::SessionId;
        use tokio_util::sync::CancellationToken;

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f.txt");
        std::fs::write(&file, "hello world").unwrap();

        let ctx = ToolContext::new(SessionId::new("s1"), dir.path().to_path_buf(), CancellationToken::new());
        let blocked =
            EditTool.call(json!({"path": "f.txt", "old_string": "world", "new_string": "kith"}), &ctx).await.unwrap();
        assert!(blocked.is_error);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "hello world");

        ReadTool.call(json!({"path": "f.txt"}), &ctx).await.unwrap();
        let ok =
            EditTool.call(json!({"path": "f.txt", "old_string": "world", "new_string": "kith"}), &ctx).await.unwrap();
        assert!(!ok.is_error);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "hello kith");
    }
}
