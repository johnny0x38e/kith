//! Provider settings exchanged between kithd and clients. Keys are never included.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Whether a model ID can be used after the provider separator in a model specification.
pub fn is_valid_model_id(model: &str) -> bool {
    !model.is_empty() && !model.starts_with('/') && !model.ends_with('/') && !model.contains(char::is_whitespace)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderModelInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<String>,
    pub context_window: u32,
    pub max_output: u32,
    pub capabilities: crate::reasoning::Capabilities,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderOption {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_account: Option<String>,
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
    #[serde(default, with = "identity")]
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
pub struct LoginStart {
    pub id: String,
    pub url: String,
    pub port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderTestResult {
    pub ok: bool,
    pub message: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ModelIdentity {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    pub model: String,
}

impl ModelIdentity {
    pub fn from_spec(spec: &str) -> Self {
        let (provider, model) = spec.split_once('/').map_or((None, spec), |(p, m)| (Some(p.to_owned()), m));
        Self { provider, model: model.to_owned() }
    }
}

/// The CLI accepts shorthand. Wire and file formats keep the two components separate.
pub mod identity {
    use super::{ModelIdentity, is_valid_model_id};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(spec: &Option<String>, s: S) -> Result<S::Ok, S::Error> {
        spec.as_deref().map(ModelIdentity::from_spec).serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
        let Some(id) = Option::<ModelIdentity>::deserialize(d)? else { return Ok(None) };
        if !is_valid_model_id(&id.model)
            || id.provider.as_ref().is_some_and(|p| p.is_empty() || p.contains('/') || p.contains(char::is_whitespace))
        {
            return Err(serde::de::Error::custom("invalid model identity"));
        }
        match id.provider {
            Some(p) => Ok(Some(format!("{p}/{}", id.model))),
            None if id.model.contains('/') => Err(serde::de::Error::custom("provider required for model with slash")),
            None => Ok(Some(id.model)),
        }
    }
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
