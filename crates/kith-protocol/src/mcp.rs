use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpTransportKind {
    #[default]
    Stdio,
    Http,
    Sse,
}

/// Safe view of an MCP env var or HTTP header returned to clients.
/// Secret values are never sent back in plaintext.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McpEntryView {
    Plain { value: String },
    Secret { configured: bool },
}

/// Client input for an MCP env var or HTTP header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McpEntryInput {
    Plain {
        value: String,
    },
    /// Keep an already-stored secret reference without resending its plaintext.
    KeepSecret {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from_server: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from_key: Option<String>,
    },
    /// Store a new secret value in `credentials/api-keys.toml` under a generated key.
    SetSecret {
        value: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerView {
    pub transport: McpTransportKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default)]
    pub env: BTreeMap<String, McpEntryView>,
    #[serde(default)]
    pub headers: BTreeMap<String, McpEntryView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub prompt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerInput {
    pub transport: McpTransportKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default)]
    pub env: BTreeMap<String, McpEntryInput>,
    #[serde(default)]
    pub headers: BTreeMap<String, McpEntryInput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub prompt: String,
}

impl McpServerView {
    /// Convert a view into an input that preserves every existing plain value and secret reference.
    #[must_use]
    pub fn to_input(&self) -> McpServerInput {
        McpServerInput {
            transport: self.transport,
            command: self.command.clone(),
            args: self.args.clone(),
            url: self.url.clone(),
            env: self.env.iter().map(|(k, v)| (k.clone(), v.to_input())).collect(),
            headers: self.headers.iter().map(|(k, v)| (k.clone(), v.to_input())).collect(),
            load: self.load.clone(),
            description: self.description.clone(),
            prompt: self.prompt.clone(),
        }
    }
}

impl McpEntryView {
    #[must_use]
    pub fn to_input(&self) -> McpEntryInput {
        match self {
            Self::Plain { value } => McpEntryInput::Plain { value: value.clone() },
            Self::Secret { .. } => McpEntryInput::KeepSecret { from_server: None, from_key: None },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpConfig {
    pub revision: String,
    pub servers: BTreeMap<String, McpServerView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveMcpConfig {
    pub previous_revision: String,
    pub servers: BTreeMap<String, McpServerInput>,
}
