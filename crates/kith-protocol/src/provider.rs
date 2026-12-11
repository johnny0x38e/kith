//! Provider settings exchanged between kithd and clients. Keys are never included.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Whether a model ID can be used after the provider separator in a model specification.
pub fn is_valid_model_id(model: &str) -> bool {
    !model.is_empty() && !model.starts_with('/') && !model.ends_with('/') && !model.contains(char::is_whitespace)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderModelInfo {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<String>,
    pub context_window: u32,
    pub max_output: u32,
    pub supports_tools: bool,
    pub supports_images: bool,
    pub supports_thinking: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderOption {
    pub id: String,
    /// Adapter kind: `anthropic`, `deepseek` or `openai_compat`.
    pub kind: String,
    pub base_url: String,
    pub api_key_env: String,
    pub models: Vec<ProviderModelInfo>,
    pub has_key: bool,
    pub selected: bool,
    pub current_model: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderSettings {
    pub default: Option<String>,
    pub providers: Vec<ProviderOption>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveProviderRequest {
    pub provider: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
}

impl fmt::Debug for SaveProviderRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SaveProviderRequest")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderTestResult {
    pub ok: bool,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::is_valid_model_id;

    #[test]
    fn model_ids_allow_internal_slashes_but_not_whitespace_or_edge_slashes() {
        for model in ["deepseek-v4-flash", "deepseek/deepseek-v4-flash", "vendor/family/model"] {
            assert!(is_valid_model_id(model), "{model:?}");
        }
        for model in ["", "/model", "model/", " model", "model ", "model\tname", "model\u{3000}name"] {
            assert!(!is_valid_model_id(model), "{model:?}");
        }
    }
}
