//! On-demand plugin loading (K-158 D5).
//!
//! Plugins marked `load = "on_demand"` appear in the system prompt as a short catalog (id, one-line
//! description, tool names). Their tool schemas join the request only after the model calls the
//! built-in R0 tool `plugin_load`. Which plugins are loaded is derived from the session history
//! (successful `plugin_load` calls), so nothing extra is stored and a compaction that drops the
//! call simply means the plugin has to be loaded again.

use async_trait::async_trait;
use kith_protocol::message::{ContentBlock, Message};
use kith_protocol::permission::Risk;
use kith_tools::{ActionAssessment, Tool, ToolContext, ToolError, ToolOutput, ToolSpec};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

/// Built-in tool name the model calls to load an on-demand plugin.
pub const PLUGIN_LOAD_TOOL: &str = "plugin_load";

/// One on-demand plugin as listed in the catalog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginCatalogEntry {
    pub id: String,
    pub description: String,
    /// Full (namespaced) tool names the plugin contributes.
    pub tools: Vec<String>,
    /// Prompt section returned by `plugin_load` (empty when the plugin has none).
    pub prompt: String,
}

/// Render the `# Available Plugins` system prompt section; empty when there is nothing to list.
pub fn render_catalog(entries: &[PluginCatalogEntry]) -> String {
    if entries.is_empty() {
        return String::new();
    }
    let mut out = format!(
        "# Available Plugins\nThese plugins are enabled but their tools are not loaded yet. Call `{PLUGIN_LOAD_TOOL}` with a plugin name before using its tools; they become available from the next step.\n"
    );
    for entry in entries {
        out.push_str("\n- **");
        out.push_str(&entry.id);
        out.push_str("**: ");
        out.push_str(if entry.description.is_empty() { "(no description)" } else { entry.description.as_str() });
        if !entry.tools.is_empty() {
            out.push_str(" (tools: ");
            out.push_str(&entry.tools.join(", "));
            out.push(')');
        }
    }
    out
}

/// Plugin names loaded by successful `plugin_load` calls in `messages`.
pub fn loaded_plugins(messages: &[Message]) -> BTreeSet<String> {
    let mut calls: HashMap<&str, &str> = HashMap::new();
    for message in messages {
        for block in &message.content {
            if let ContentBlock::ToolUse { id, name, input } = block
                && name == PLUGIN_LOAD_TOOL
                && let Some(plugin) = input.get("name").and_then(Value::as_str)
            {
                calls.insert(id.as_str(), plugin.trim());
            }
        }
    }
    let mut loaded = BTreeSet::new();
    for message in messages {
        for block in &message.content {
            if let ContentBlock::ToolResult { tool_use_id, is_error: false, .. } = block
                && let Some(plugin) = calls.get(tool_use_id.as_str())
            {
                loaded.insert((*plugin).to_owned());
            }
        }
    }
    loaded
}

/// Tool names to hide from the next request: tools of catalog plugins not loaded yet.
pub fn hidden_tools(entries: &[PluginCatalogEntry], messages: &[Message]) -> BTreeSet<String> {
    if entries.is_empty() {
        return BTreeSet::new();
    }
    let loaded = loaded_plugins(messages);
    entries.iter().filter(|e| !loaded.contains(&e.id)).flat_map(|e| e.tools.iter().cloned()).collect()
}

/// Built-in R0 tool that loads an on-demand plugin's tools and prompt section.
pub struct PluginLoadTool {
    catalog: Arc<Vec<PluginCatalogEntry>>,
}

impl PluginLoadTool {
    pub fn new(catalog: Arc<Vec<PluginCatalogEntry>>) -> Self {
        Self { catalog }
    }

    pub fn tool_spec() -> ToolSpec {
        ToolSpec {
            name: PLUGIN_LOAD_TOOL.into(),
            description: "Load an enabled plugin listed under Available Plugins so its tools can be called.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Plugin name from Available Plugins" }
                },
                "required": ["name"]
            }),
            read_only: true,
        }
    }
}

fn plugin_name(input: &Value) -> Result<&str, ToolError> {
    input
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ToolError::InvalidInput("missing string field `name`".into()))
}

#[async_trait]
impl Tool for PluginLoadTool {
    fn spec(&self) -> ToolSpec {
        Self::tool_spec()
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let name = plugin_name(input)?;
        Ok(ActionAssessment {
            action: "plugin.load".into(),
            resource: name.to_owned(),
            risk: Risk::ReadOnly,
            summary: format!("Load plugin `{name}`"),
        })
    }

    async fn call(&self, input: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let name = plugin_name(&input)?;
        let Some(entry) = self.catalog.iter().find(|e| e.id == name) else {
            let names: Vec<&str> = self.catalog.iter().map(|e| e.id.as_str()).collect();
            return Ok(ToolOutput::err(format!(
                "unknown plugin `{name}`; available plugins: {}",
                if names.is_empty() { "(none)".to_owned() } else { names.join(", ") }
            )));
        };
        let mut content = format!(
            "Loaded plugin `{}`. Tools available from the next step: {}.",
            entry.id,
            if entry.tools.is_empty() { "(none)".to_owned() } else { entry.tools.join(", ") }
        );
        if !entry.prompt.is_empty() {
            content.push_str("\n\n");
            content.push_str(&entry.prompt);
        }
        Ok(ToolOutput::ok(content))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::ids::ToolCallId;

    fn entry(id: &str, tools: &[&str]) -> PluginCatalogEntry {
        PluginCatalogEntry {
            id: id.into(),
            description: format!("{id} things"),
            tools: tools.iter().map(|t| (*t).to_owned()).collect(),
            prompt: String::new(),
        }
    }

    fn load_call(id: &str, plugin: &str, is_error: bool) -> Vec<Message> {
        vec![
            Message::assistant(vec![ContentBlock::ToolUse {
                id: ToolCallId::new(id),
                name: PLUGIN_LOAD_TOOL.into(),
                input: json!({ "name": plugin }),
            }]),
            Message {
                role: kith_protocol::message::Role::User,
                content: vec![ContentBlock::tool_result(
                    ToolCallId::new(id),
                    String::new(),
                    kith_protocol::message::ToolResultStatus::from_is_error(is_error),
                )],
            },
        ]
    }

    #[test]
    fn only_successful_loads_count_and_hide_the_rest() {
        let catalog = vec![entry("docs", &["docs.read"]), entry("web", &["web.open", "web.click"])];
        let mut history = load_call("c1", "docs", false);
        history.extend(load_call("c2", "web", true));
        assert_eq!(loaded_plugins(&history), BTreeSet::from(["docs".to_owned()]));
        let hidden = hidden_tools(&catalog, &history);
        assert_eq!(hidden, BTreeSet::from(["web.click".to_owned(), "web.open".to_owned()]));
        assert!(hidden_tools(&[], &history).is_empty());
    }

    #[test]
    fn catalog_lists_ids_descriptions_and_tool_names() {
        let text = render_catalog(&[entry("docs", &["docs.read"])]);
        assert!(text.starts_with("# Available Plugins"));
        assert!(text.contains("- **docs**: docs things (tools: docs.read)"));
        assert!(render_catalog(&[]).is_empty());
    }

    #[tokio::test]
    async fn plugin_load_returns_tools_and_prompt_or_lists_choices() {
        let mut docs = entry("docs", &["docs.read"]);
        docs.prompt = "Use docs.read for documents.".into();
        let tool = PluginLoadTool::new(Arc::new(vec![docs]));
        let ctx = ToolContext::new(
            kith_protocol::ids::SessionId::new("s"),
            std::env::temp_dir(),
            tokio_util::sync::CancellationToken::new(),
        );
        let ok = tool.call(json!({"name": "docs"}), &ctx).await.unwrap();
        assert!(!ok.is_error);
        assert!(ok.content.contains("docs.read") && ok.content.ends_with("Use docs.read for documents."));
        let bad = tool.call(json!({"name": "nope"}), &ctx).await.unwrap();
        assert!(bad.is_error && bad.content.contains("available plugins: docs"));
        assert_eq!(tool.assess(&json!({"name": "docs"}), &ctx).unwrap().risk, Risk::ReadOnly);
    }
}
