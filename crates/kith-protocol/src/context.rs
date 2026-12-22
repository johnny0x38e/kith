//! What the next turn of a session would send to the model (K-158, `GET /v1/sessions/{id}/context`).
//!
//! Token counts are rough (characters / 4) and meant for comparing sources, not for billing.

use crate::event::Usage;
use crate::ids::{PluginId, SessionId};
use crate::message::{ContentBlock, Message};
use crate::usage::UsageSummary;
use serde::{Deserialize, Serialize};

/// Prefix of the synthetic user message that holds a compaction summary.
pub const SUMMARY_PREFIX: &str = "[Summary of earlier conversation]\n";

/// Rough token estimate used by the context view: one token per four characters, rounded up.
pub fn approx_tokens(text: &str) -> u64 {
    u64::try_from(text.chars().count().div_ceil(4)).unwrap_or(u64::MAX)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionContext {
    pub session_id: SessionId,
    /// System prompt sections in request order.
    pub prompt_segments: Vec<ContextSegment>,
    /// Tool schemas the next request would carry.
    pub tools: Vec<ContextTool>,
    /// Skills listed in the system prompt (bodies load on demand).
    pub skills: Vec<String>,
    /// Plugins effective for this session; `running = false` ones start at the next turn.
    pub plugins: Vec<ContextPlugin>,
    pub message_count: usize,
    pub approx_tokens: ContextTokens,
    /// Occupancy of the current context window: last provider `input_tokens` plus later messages,
    /// or the rough total when no provider usage is anchored yet.
    #[serde(default)]
    pub used_tokens: u64,
    /// Model context window in tokens. `0` when unknown.
    #[serde(default)]
    pub context_window: u32,
    /// Usage of the last completed turn.
    #[serde(default)]
    pub last_turn_usage: Usage,
    /// Cumulative usage of this session.
    #[serde(default)]
    pub session_usage: UsageSummary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextSegment {
    /// `base`, `instructions`, `skills`, `memory`, or a plugin section.
    pub name: String,
    pub text: String,
    pub approx_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextTool {
    pub name: String,
    /// `builtin` or the contributing plugin id.
    pub source: String,
    pub approx_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextPlugin {
    pub id: PluginId,
    pub running: bool,
    /// Listed in the catalog and loaded with `plugin_load` instead of sent in full.
    #[serde(default)]
    pub on_demand: bool,
    /// Its tool schemas are in the next request.
    #[serde(default)]
    pub loaded: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextTokens {
    pub system: u64,
    pub tools: u64,
    pub messages: u64,
    pub total: u64,
    /// Base prompt, plugin prompts, and the environment block.
    #[serde(default)]
    pub prompt: u64,
    /// Project instructions such as `AGENTS.md`.
    #[serde(default)]
    pub rules: u64,
    #[serde(default)]
    pub skills: u64,
    #[serde(default)]
    pub memory: u64,
    /// Plugin catalog listed in the system prompt.
    #[serde(default)]
    pub plugins: u64,
    /// Built-in tool schemas.
    #[serde(default)]
    pub tool_definitions: u64,
    /// Plugin and MCP tool schemas.
    #[serde(default)]
    pub mcp_tools: u64,
    /// Tool calls and tool results in the conversation.
    #[serde(default)]
    pub tool_calls: u64,
    /// Compaction summary of earlier conversation.
    #[serde(default)]
    pub summarized: u64,
    /// Remaining user and assistant conversation.
    #[serde(default)]
    pub conversation: u64,
}

impl ContextTokens {
    /// Fill the coarse totals from the fine-grained buckets.
    pub fn from_parts(parts: ContextTokenParts) -> Self {
        let system = parts.prompt + parts.rules + parts.skills + parts.memory + parts.plugins;
        let tools = parts.tool_definitions + parts.mcp_tools;
        let messages = parts.tool_calls + parts.summarized + parts.conversation;
        Self {
            system,
            tools,
            messages,
            total: system + tools + messages,
            prompt: parts.prompt,
            rules: parts.rules,
            skills: parts.skills,
            memory: parts.memory,
            plugins: parts.plugins,
            tool_definitions: parts.tool_definitions,
            mcp_tools: parts.mcp_tools,
            tool_calls: parts.tool_calls,
            summarized: parts.summarized,
            conversation: parts.conversation,
        }
    }
}

/// Fine-grained token buckets before the coarse totals are filled in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ContextTokenParts {
    pub prompt: u64,
    pub rules: u64,
    pub skills: u64,
    pub memory: u64,
    pub plugins: u64,
    pub tool_definitions: u64,
    pub mcp_tools: u64,
    pub tool_calls: u64,
    pub summarized: u64,
    pub conversation: u64,
}

/// Split conversation tokens into compaction summary, tool traffic, and remaining messages.
pub fn split_message_tokens(messages: &[Message]) -> (u64, u64, u64) {
    let mut summarized = 0_u64;
    let mut tool_calls = 0_u64;
    let mut conversation = 0_u64;
    for (index, message) in messages.iter().enumerate() {
        if index == 0 && message.text().starts_with(SUMMARY_PREFIX) {
            summarized = summarized.saturating_add(message.content.iter().map(block_tokens).sum::<u64>());
            continue;
        }
        for block in &message.content {
            let tokens = block_tokens(block);
            match block {
                ContentBlock::ToolUse { .. } | ContentBlock::ToolResult { .. } => {
                    tool_calls = tool_calls.saturating_add(tokens);
                }
                ContentBlock::Text { .. } | ContentBlock::Thinking { .. } | ContentBlock::Image { .. } => {
                    conversation = conversation.saturating_add(tokens);
                }
            }
        }
    }
    (summarized, tool_calls, conversation)
}

fn block_tokens(block: &ContentBlock) -> u64 {
    match block {
        ContentBlock::Text { text } | ContentBlock::Thinking { text, .. } => approx_tokens(text),
        ContentBlock::ToolUse { name, input, .. } => {
            approx_tokens(name).saturating_add(approx_tokens(&input.to_string()))
        }
        ContentBlock::ToolResult { content, .. } => approx_tokens(content),
        // Image cost depends on dimensions, not the base64 payload.
        ContentBlock::Image { .. } => 4_000,
    }
}

/// Sum prompt-segment tokens whose `name` is in `names`.
pub fn segment_tokens(segments: &[ContextSegment], names: &[&str]) -> u64 {
    segments.iter().filter(|segment| names.contains(&segment.name.as_str())).map(|segment| segment.approx_tokens).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::ToolCallId;
    use crate::message::Role;

    #[test]
    fn approx_tokens_rounds_up_by_chars() {
        assert_eq!(approx_tokens(""), 0);
        assert_eq!(approx_tokens("abcd"), 1);
        assert_eq!(approx_tokens("abcde"), 2);
        assert_eq!(approx_tokens("中文"), 1);
    }

    #[test]
    fn split_message_tokens_separates_summary_tools_and_conversation() {
        let messages = vec![
            Message::user_text(format!("{SUMMARY_PREFIX}earlier work")),
            Message::user_text("please read"),
            Message::assistant(vec![ContentBlock::ToolUse {
                id: ToolCallId::new("c1"),
                name: "read".into(),
                input: serde_json::json!({"path": "a.rs"}),
            }]),
            Message {
                role: Role::User,
                content: vec![ContentBlock::ToolResult {
                    tool_use_id: ToolCallId::new("c1"),
                    content: "fn main() {}".into(),
                    is_error: false,
                }],
            },
        ];
        let (summarized, tool_calls, conversation) = split_message_tokens(&messages);
        assert!(summarized > 0);
        assert!(tool_calls > 0);
        assert!(conversation > 0);
    }

    #[test]
    fn from_parts_keeps_coarse_totals() {
        let tokens = ContextTokens::from_parts(ContextTokenParts {
            prompt: 10,
            rules: 2,
            skills: 3,
            memory: 4,
            plugins: 1,
            tool_definitions: 20,
            mcp_tools: 5,
            tool_calls: 7,
            summarized: 8,
            conversation: 9,
        });
        assert_eq!(tokens.system, 20);
        assert_eq!(tokens.tools, 25);
        assert_eq!(tokens.messages, 24);
        assert_eq!(tokens.total, 69);
    }
}
