use crate::tool::*;
use async_trait::async_trait;
use kith_protocol::event::{TodoItem, TodoStatus};
use kith_protocol::permission::Risk;
use serde_json::{Value, json};
use std::collections::HashSet;

/// Maximum number of items kept in one session's todo list.
pub const MAX_TODO_ITEMS: usize = 200;

/// Maintain an in-session structured task checklist visible to clients.
pub struct TodoTool;

#[async_trait]
impl Tool for TodoTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "todo".into(),
            description: concat!(
                "Read or update the current session's task checklist (`action`: \"read\" or \"write\"). ",
                "For multi-step tasks (3+ steps; skip for simple questions or 1-2 step changes), ",
                "write the checklist up front, mark the active item `in_progress`, and call `todo` ",
                "with `action: \"write\"` and the full updated `items` list whenever a step finishes or changes."
            )
            .into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["read", "write"] },
                    "items": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "id": { "type": "string" },
                                "content": { "type": "string" },
                                "status": { "type": "string", "enum": ["pending", "in_progress", "completed"] }
                            },
                            "required": ["id", "content", "status"]
                        }
                    }
                },
                "required": ["action"]
            }),
            // Keep serialized execution across a batch so writes apply in model order; risk stays R0.
            read_only: false,
        }
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let action = str_field(input, "action")?;
        if !matches!(action, "read" | "write") {
            return Err(ToolError::InvalidInput(format!("invalid todo action `{action}`; expected read or write")));
        }
        Ok(ActionAssessment {
            action: "session.todo".into(),
            resource: action.to_owned(),
            risk: Risk::ReadOnly,
            summary: format!("Todo {action}"),
        })
    }

    async fn call(&self, input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let action = str_field(&input, "action")?;
        match action {
            "read" => Ok(ToolOutput::ok(format_todo_list(&ctx.todo_list.snapshot()))),
            "write" => {
                let Some(raw_items) = input.get("items") else {
                    return Ok(ToolOutput::err("missing `items` array for todo write"));
                };
                let items: Vec<TodoItem> = match serde_json::from_value(raw_items.clone()) {
                    Ok(v) => v,
                    Err(e) => return Ok(ToolOutput::err(format!("invalid `items`: {e}"))),
                };
                if items.len() > MAX_TODO_ITEMS {
                    return Ok(ToolOutput::err(format!("todo list exceeds limit of {MAX_TODO_ITEMS} items")));
                }
                let mut seen = HashSet::with_capacity(items.len());
                let mut cleaned = Vec::with_capacity(items.len());
                for item in items {
                    let id = item.id.trim().to_owned();
                    let content = item.content.trim().to_owned();
                    if id.is_empty() || content.is_empty() {
                        return Ok(ToolOutput::err("todo item `id` and `content` must not be empty"));
                    }
                    if !seen.insert(id.clone()) {
                        return Ok(ToolOutput::err(format!("duplicate todo item id `{id}`")));
                    }
                    cleaned.push(TodoItem { id, content, status: item.status });
                }
                ctx.todo_list.replace(cleaned.clone());
                Ok(ToolOutput::ok(format_todo_list(&cleaned)))
            }
            other => Err(ToolError::InvalidInput(format!("invalid todo action `{other}`; expected read or write"))),
        }
    }
}

fn format_todo_list(items: &[TodoItem]) -> String {
    if items.is_empty() {
        return "(todo list is empty)".into();
    }
    items
        .iter()
        .map(|item| {
            let marker = match item.status {
                TodoStatus::Pending => "[ ]",
                TodoStatus::InProgress => "[~]",
                TodoStatus::Completed => "[x]",
            };
            format!("{marker} ({}) {}", item.id, item.content)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::ids::SessionId;
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn writes_reads_and_validates_todo_items() {
        let store = TodoStore::new();
        let ctx =
            ToolContext::new(SessionId::new("s1"), ".".into(), CancellationToken::new()).with_todo_list(store.clone());

        assert_eq!(TodoTool.assess(&json!({"action": "write"}), &ctx).unwrap().risk, Risk::ReadOnly);

        let empty = TodoTool.call(json!({"action": "read"}), &ctx).await.unwrap();
        assert!(empty.content.contains("empty"));

        let out = TodoTool
            .call(
                json!({
                    "action": "write",
                    "items": [
                        {"id": "t1", "content": "Inspect code", "status": "completed"},
                        {"id": "t2", "content": "Write tests", "status": "in_progress"}
                    ]
                }),
                &ctx,
            )
            .await
            .unwrap();
        assert!(!out.is_error);
        assert!(out.content.contains("[x] (t1) Inspect code"));
        assert!(out.content.contains("[~] (t2) Write tests"));
        assert_eq!(store.snapshot().len(), 2);

        let dup = TodoTool
            .call(
                json!({
                    "action": "write",
                    "items": [
                        {"id": "t1", "content": "A", "status": "pending"},
                        {"id": "t1", "content": "B", "status": "pending"}
                    ]
                }),
                &ctx,
            )
            .await
            .unwrap();
        assert!(dup.is_error && dup.content.contains("duplicate"));
    }
}
