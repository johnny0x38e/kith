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

/// Why a tool result ended the way it did, so clients can tell a failure from a denial, a
/// user interrupt, or a cancellation (K-261). `is_error` stays the provider-facing bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolResultStatus {
    #[default]
    Ok,
    Error,
    Denied,
    Interrupted,
    Cancelled,
}

impl ToolResultStatus {
    /// Whether the result counts as an error for providers and error counters.
    pub fn is_error(self) -> bool {
        !matches!(self, ToolResultStatus::Ok)
    }

    pub fn is_ok(&self) -> bool {
        matches!(self, ToolResultStatus::Ok)
    }

    pub fn from_is_error(is_error: bool) -> Self {
        if is_error { ToolResultStatus::Error } else { ToolResultStatus::Ok }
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
        #[serde(default, skip_serializing_if = "ToolResultStatus::is_ok")]
        status: ToolResultStatus,
    },
    /// Image input attached to a user message. `data` is base64 (no data URL prefix).
    Image {
        media_type: String,
        data: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
}

/// Per-image and per-message image limits shared by the clients and `kithd`.
pub const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_IMAGES_PER_MESSAGE: usize = 4;

/// One image selected in a client before it becomes a [`ContentBlock::Image`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageAttachment {
    pub media_type: String,
    /// Base64 bytes without the `data:` prefix.
    pub data: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl ImageAttachment {
    pub fn content_block(self) -> ContentBlock {
        ContentBlock::Image { media_type: self.media_type, data: self.data, name: self.name }
    }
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

    /// A user message with optional text and images. An empty text block is omitted.
    pub fn user_input(text: impl Into<String>, images: Vec<ImageAttachment>) -> Self {
        let text = text.into();
        let mut content = Vec::with_capacity(images.len() + 1);
        if !text.is_empty() {
            content.push(ContentBlock::Text { text });
        }
        content.extend(images.into_iter().map(ImageAttachment::content_block));
        Self { role: Role::User, content }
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

    pub fn has_images(&self) -> bool {
        self.content.iter().any(|block| matches!(block, ContentBlock::Image { .. }))
    }

    pub fn tool_uses(&self) -> impl Iterator<Item = (&ToolCallId, &str, &serde_json::Value)> {
        self.content.iter().filter_map(|b| match b {
            ContentBlock::ToolUse { id, name, input } => Some((id, name.as_str(), input)),
            _ => None,
        })
    }
}

impl ContentBlock {
    /// Build a `ToolResult` whose status picks `is_error`.
    pub fn tool_result(tool_use_id: ToolCallId, content: impl Into<String>, status: ToolResultStatus) -> Self {
        Self::ToolResult { tool_use_id, content: content.into(), is_error: status.is_error(), status }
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

    #[test]
    fn tool_result_status_serde_skips_ok_and_defaults_legacy_payloads() {
        let ok = ContentBlock::tool_result(ToolCallId::new("c1"), "done", ToolResultStatus::Ok);
        let wire = serde_json::to_value(&ok).unwrap();
        assert_eq!(wire["is_error"], false);
        assert!(wire.get("status").is_none(), "ok status is omitted on the wire");
        let legacy: ContentBlock =
            serde_json::from_str(r#"{"type":"tool_result","tool_use_id":"c1","content":"done","is_error":false}"#)
                .unwrap();
        assert_eq!(legacy, ok);

        let stopped = ContentBlock::tool_result(ToolCallId::new("c2"), "interrupted", ToolResultStatus::Interrupted);
        assert!(matches!(
            &stopped,
            ContentBlock::ToolResult { is_error: true, status: ToolResultStatus::Interrupted, .. }
        ));
        let wire = serde_json::to_value(&stopped).unwrap();
        assert_eq!(wire["status"], "interrupted");
        assert_eq!(wire["is_error"], true);
        assert_eq!(serde_json::from_value::<ContentBlock>(wire).unwrap(), stopped);

        assert!(!ToolResultStatus::Ok.is_error());
        assert!(ToolResultStatus::Denied.is_error());
        assert_eq!(ToolResultStatus::from_is_error(false), ToolResultStatus::Ok);
        assert_eq!(ToolResultStatus::from_is_error(true), ToolResultStatus::Error);
    }

    #[test]
    fn image_attachment_roundtrip_and_message_has_images() {
        let image =
            ImageAttachment { media_type: "image/png".into(), data: "AAAA".into(), name: Some("shot.png".into()) };
        let message = Message::user_input("look", vec![image]);
        assert!(message.has_images());
        assert_eq!(message.text(), "look");
        let encoded = serde_json::to_string(&message).unwrap();
        assert_eq!(serde_json::from_str::<Message>(&encoded).unwrap(), message);
        let wire = serde_json::to_value(&message.content[1]).unwrap();
        assert_eq!(wire["type"], "image");
        assert_eq!(wire["media_type"], "image/png");
        assert_eq!(wire["name"], "shot.png");
    }
}
