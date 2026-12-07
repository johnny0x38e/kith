//! Conversation content model (provider-neutral, Anthropic-shaped blocks).

use crate::ids::ToolCallId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
}

/// Identifies which provider and model produced a [`ContentBlock::Thinking`] block so adapters can
/// replay it only to the same model and drop it when switching models (L11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThinkingOrigin {
    pub provider: String,
    pub model: String,
}

impl ThinkingOrigin {
    pub fn new(provider: impl Into<String>, model: impl Into<String>) -> Self {
        Self { provider: provider.into(), model: model.into() }
    }

    pub fn matches(&self, provider: &str, model: &str) -> bool {
        self.provider == provider && self.model == model
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    Text {
        text: String,
    },
    /// Reasoning text; replayed only to the same `(provider, model)` that produced it (L11).
    Thinking {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        origin: Option<ThinkingOrigin>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        signature: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        encrypted: Option<String>,
    },
    ToolUse {
        id: ToolCallId,
        name: String,
        input: serde_json::Value,
    },
    ToolResult {
        tool_use_id: ToolCallId,
        content: String,
        is_error: bool,
    },
}

impl ContentBlock {
    pub fn thinking(text: impl Into<String>, origin: ThinkingOrigin) -> Self {
        Self::Thinking { text: text.into(), origin: Some(origin), signature: None, encrypted: None }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: Vec<ContentBlock>,
}

impl Message {
    pub fn user_text(text: impl Into<String>) -> Self {
        Self { role: Role::User, content: vec![ContentBlock::Text { text: text.into() }] }
    }

    pub fn assistant(content: Vec<ContentBlock>) -> Self {
        Self { role: Role::Assistant, content }
    }

    /// Concatenated plain text of this message.
    pub fn text(&self) -> String {
        self.content
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("")
    }

    pub fn tool_uses(&self) -> impl Iterator<Item = (&ToolCallId, &str, &serde_json::Value)> {
        self.content.iter().filter_map(|b| match b {
            ContentBlock::ToolUse { id, name, input } => Some((id, name.as_str(), input)),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thinking_block_serde_roundtrip_and_legacy_compat() {
        let legacy: ContentBlock = serde_json::from_str(r#"{"type":"thinking","text":"hi"}"#).unwrap();
        assert_eq!(
            legacy,
            ContentBlock::Thinking { text: "hi".into(), origin: None, signature: None, encrypted: None }
        );

        let full = ContentBlock::Thinking {
            text: "chain".into(),
            origin: Some(ThinkingOrigin::new("anthropic", "claude-sonnet-4")),
            signature: Some("sig_123".into()),
            encrypted: Some("enc_456".into()),
        };
        let json = serde_json::to_string(&full).unwrap();
        let back: ContentBlock = serde_json::from_str(&json).unwrap();
        assert_eq!(back, full);
    }
}
