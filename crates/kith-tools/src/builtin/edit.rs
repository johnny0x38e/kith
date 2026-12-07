use crate::tool::*;
use async_trait::async_trait;
use kith_protocol::permission::Risk;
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
            description:
                "Replace `old_string` with `new_string` in a file; must match exactly once unless `replace_all`.".into(),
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
        let p = resolve(ctx, str_field(input, "path")?);
        Ok(ActionAssessment {
            action: "fs.write".into(),
            resource: p.display().to_string(),
            risk: Risk::LocalWrite,
            summary: format!("Edit {}", p.display()),
        })
    }

    async fn call(&self, input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let p = resolve(ctx, str_field(&input, "path")?);
        let old = str_field(&input, "old_string")?;
        let new = str_field(&input, "new_string")?;
        let all = input.get("replace_all").and_then(Value::as_bool).unwrap_or(false);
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
}
