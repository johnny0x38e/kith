//! Provider configuration and runtime registry (K-042).
//!
//! Configuration files (`providers.toml`) store only non-secret settings and the *names* of
//! environment variables holding API keys (`api_key_env`). Raw keys are read from the process
//! environment at startup and are never written to SQLite or formatted in `Debug` output.

use super::aggregator::{self, AggregatorProvider, ModelProtocol};
use super::anthropic::{self, AnthropicProvider};
use super::deepseek;
use super::openai_compat::{CompatConfig, OpenAiCompatProvider, Quirks};
use super::{ChatRequest, ModelInfo, Provider, ProviderError, ProviderStream};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

pub const OPENAI_PROVIDER_ID: &str = "openai";
pub const OPENAI_BASE_URL: &str = "https://api.openai.com/v1";
pub const OPENAI_API_KEY_ENV: &str = "OPENAI_API_KEY";
pub const OPENAI_BASE_URL_ENV: &str = "OPENAI_BASE_URL";
pub const OPENAI_DEFAULT_MODEL: &str = "gpt-4o";
pub const KITH_MODEL_ENV: &str = "KITH_MODEL";

/// Adapter implementation kind for a configured provider entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Anthropic,
    Deepseek,
    OpenaiCompat,
    Aggregator,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelOverride {
    pub protocol: ModelProtocol,
}

fn default_require_api_key() -> bool {
    true
}

/// Non-secret configuration for one named provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderEntryConfig {
    pub kind: ProviderKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub models: BTreeMap<String, ModelOverride>,
    /// Optional base URL override (required for custom OpenAI-compatible servers such as Ollama/vLLM).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// Environment variable name holding the API key (e.g. `DEEPSEEK_API_KEY`). Raw keys are never
    /// stored in config or SQLite.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_env: Option<String>,
    /// Default model id used when this provider is selected without an explicit model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    /// Whether `api_key_env` must resolve to a non-empty key (set `false` for local Ollama/vLLM).
    #[serde(default = "default_require_api_key")]
    pub require_api_key: bool,
}

/// Top-level provider configuration (`$KITH_HOME/providers.toml` or env auto-discovery).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvidersConfig {
    /// Default `provider/model` spec (e.g. `deepseek/deepseek-flash`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(default)]
    pub providers: BTreeMap<String, ProviderEntryConfig>,
}

impl ProvidersConfig {
    pub fn from_toml(text: &str) -> Result<Self, ProviderError> {
        toml::from_str(text).map_err(|e| ProviderError::Other(format!("invalid providers config: {e}")))
    }

    /// Auto-discover configured providers from process environment variables (`DEEPSEEK_API_KEY`,
    /// `OPENAI_API_KEY`, optional `KITH_MODEL` override).
    pub fn from_env() -> Self {
        Self::from_env_with(|k| std::env::var(k).ok())
    }

    /// Testable variant of [`Self::from_env`] accepting an explicit env lookup closure.
    pub fn from_env_with<F>(env: F) -> Self
    where
        F: Fn(&str) -> Option<String>,
    {
        let non_empty = |k: &str| env(k).filter(|v| !v.trim().is_empty());
        let mut providers = BTreeMap::new();
        let mut default = non_empty(KITH_MODEL_ENV);

        if non_empty(anthropic::API_KEY_ENV).is_some() {
            providers.insert(
                anthropic::PROVIDER_ID.into(),
                ProviderEntryConfig {
                    kind: ProviderKind::Anthropic,
                    preset: None,
                    models: BTreeMap::new(),
                    base_url: non_empty(anthropic::BASE_URL_ENV),
                    api_key_env: Some(anthropic::API_KEY_ENV.into()),
                    default_model: Some(anthropic::MODEL_SONNET.into()),
                    require_api_key: true,
                },
            );
            if default.is_none() {
                default = Some(format!("{}/{}", anthropic::PROVIDER_ID, anthropic::MODEL_SONNET));
            }
        }

        if non_empty(deepseek::API_KEY_ENV).is_some() {
            providers.insert(
                deepseek::PROVIDER_ID.into(),
                ProviderEntryConfig {
                    kind: ProviderKind::Deepseek,
                    preset: None,
                    models: BTreeMap::new(),
                    base_url: non_empty(deepseek::BASE_URL_ENV),
                    api_key_env: Some(deepseek::API_KEY_ENV.into()),
                    default_model: Some(deepseek::MODEL_FLASH.into()),
                    require_api_key: true,
                },
            );
            if default.is_none() {
                default = Some(format!("{}/{}", deepseek::PROVIDER_ID, deepseek::MODEL_FLASH));
            }
        }

        if non_empty(OPENAI_API_KEY_ENV).is_some() {
            providers.insert(
                OPENAI_PROVIDER_ID.into(),
                ProviderEntryConfig {
                    kind: ProviderKind::OpenaiCompat,
                    preset: None,
                    models: BTreeMap::new(),
                    base_url: Some(non_empty(OPENAI_BASE_URL_ENV).unwrap_or_else(|| OPENAI_BASE_URL.into())),
                    api_key_env: Some(OPENAI_API_KEY_ENV.into()),
                    default_model: Some(OPENAI_DEFAULT_MODEL.into()),
                    require_api_key: true,
                },
            );
            if default.is_none() {
                default = Some(format!("{OPENAI_PROVIDER_ID}/{OPENAI_DEFAULT_MODEL}"));
            }
        }

        Self { default, providers }
    }
}

/// Split an optional `provider/model` string into `(provider_id, model_id)`.
pub fn parse_model_spec(spec: &str) -> (Option<&str>, &str) {
    let trimmed = spec.trim();
    match trimmed.split_once('/') {
        Some((p, m)) if !p.is_empty() && !m.is_empty() => (Some(p), m),
        _ => (None, trimmed),
    }
}

/// Fallback provider used when `kithd` boots without any configured API keys. Lets health/session
/// endpoints start while returning an actionable auth error if a turn is invoked.
#[derive(Debug, Default)]
pub struct UnconfiguredProvider;

#[async_trait]
impl Provider for UnconfiguredProvider {
    fn id(&self) -> &str {
        "unconfigured"
    }

    fn models(&self) -> Vec<ModelInfo> {
        Vec::new()
    }

    async fn stream(&self, _req: ChatRequest) -> Result<ProviderStream, ProviderError> {
        Err(ProviderError::Auth(
            "no LLM provider configured; add an API key in settings or set DEEPSEEK_API_KEY / OPENAI_API_KEY".into(),
        ))
    }
}

/// Runtime registry mapping provider ids to instantiated [`Provider`] adapters plus the default
/// `(provider, model)` pair.
#[derive(Clone)]
pub struct ProviderRegistry {
    default_provider: String,
    default_model: String,
    providers: BTreeMap<String, Arc<dyn Provider>>,
}

impl ProviderRegistry {
    /// Registry backed by a single provider (used by tests and `FakeProvider` setups).
    pub fn single(provider: Arc<dyn Provider>, default_model: impl Into<String>) -> Self {
        let id = provider.id().to_string();
        let mut providers = BTreeMap::new();
        providers.insert(id.clone(), provider);
        Self { default_provider: id, default_model: default_model.into(), providers }
    }

    /// Register or replace a named provider in this registry.
    pub fn with_provider(mut self, id: impl Into<String>, provider: Arc<dyn Provider>) -> Self {
        self.providers.insert(id.into(), provider);
        self
    }

    /// Registry containing only [`UnconfiguredProvider`].
    pub fn unconfigured() -> Self {
        Self::single(Arc::new(UnconfiguredProvider), "unconfigured")
    }

    /// Build a registry from [`ProvidersConfig`], reading API keys from the process environment.
    pub fn from_config(cfg: &ProvidersConfig) -> Result<Self, ProviderError> {
        Self::from_config_with_env(cfg, |k| std::env::var(k).ok())
    }

    /// Build a registry from [`ProvidersConfig`] using an explicit env lookup closure.
    pub fn from_config_with_env<F>(cfg: &ProvidersConfig, env: F) -> Result<Self, ProviderError>
    where
        F: Fn(&str) -> Option<String>,
    {
        Self::from_config_with_env_and_cache(cfg, env, None)
    }

    pub fn from_config_with_env_and_cache<F>(
        cfg: &ProvidersConfig,
        env: F,
        cache: Option<&Path>,
    ) -> Result<Self, ProviderError>
    where
        F: Fn(&str) -> Option<String>,
    {
        if cfg.providers.is_empty() {
            return Ok(Self::unconfigured());
        }

        let mut providers: BTreeMap<String, Arc<dyn Provider>> = BTreeMap::new();
        for (name, entry) in &cfg.providers {
            let provider = build_provider(name, entry, &env, cache)?;
            providers.insert(name.clone(), provider);
        }

        let (default_provider, default_model) = match cfg.default.as_deref() {
            Some(spec) => match parse_model_spec(spec) {
                (Some(p), m) => {
                    if !providers.contains_key(p) {
                        return Err(ProviderError::Other(format!("default provider `{p}` is not configured")));
                    }
                    (p.to_string(), m.to_string())
                }
                (None, m) => {
                    let Some((first_name, _)) = cfg.providers.iter().next() else {
                        return Ok(Self::unconfigured());
                    };
                    (first_name.clone(), m.to_string())
                }
            },
            None => {
                let Some((first_name, first_entry)) = cfg.providers.iter().next() else {
                    return Ok(Self::unconfigured());
                };
                let model = first_entry
                    .default_model
                    .clone()
                    .unwrap_or_else(|| default_model_for_kind(first_entry.kind).to_string());
                (first_name.clone(), model)
            }
        };

        Ok(Self { default_provider, default_model, providers })
    }

    pub fn default_provider_id(&self) -> &str {
        &self.default_provider
    }

    pub fn default_model(&self) -> &str {
        &self.default_model
    }

    /// Canonical `provider/model` string for the registry default.
    pub fn default_spec(&self) -> String {
        format!("{}/{}", self.default_provider, self.default_model)
    }

    pub fn provider_ids(&self) -> Vec<&str> {
        self.providers.keys().map(String::as_str).collect()
    }

    /// Resolve an optional model spec (`"provider/model"`, `"model"`, or `None`) into the concrete
    /// provider adapter, bare model id, and canonical `"provider/model"` spec string.
    pub fn resolve(&self, spec: Option<&str>) -> Result<(Arc<dyn Provider>, String, String), ProviderError> {
        let (provider_id, model_id) = match spec.map(str::trim).filter(|s| !s.is_empty()) {
            None => (self.default_provider.as_str(), self.default_model.as_str()),
            Some(raw) => match parse_model_spec(raw) {
                (Some(p), m) => (p, m),
                (None, m) => (self.default_provider.as_str(), m),
            },
        };
        // Sessions created before any API key existed are stored as `unconfigured/unconfigured`.
        // Once a real provider is configured, that sentinel is no longer registered; use the default.
        if provider_id == "unconfigured" && !self.providers.contains_key(provider_id) {
            return self.resolve(None);
        }
        let provider = self
            .providers
            .get(provider_id)
            .ok_or_else(|| ProviderError::Other(format!("unknown provider `{provider_id}`")))?;
        Ok((Arc::clone(provider), model_id.to_string(), format!("{provider_id}/{model_id}")))
    }
}

fn default_model_for_kind(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::Anthropic => anthropic::MODEL_SONNET,
        ProviderKind::Deepseek => deepseek::MODEL_FLASH,
        ProviderKind::OpenaiCompat => OPENAI_DEFAULT_MODEL,
        ProviderKind::Aggregator => aggregator::COMMANDCODE_DEFAULT_MODEL,
    }
}

fn build_provider<F>(
    name: &str,
    entry: &ProviderEntryConfig,
    env: &F,
    cache: Option<&Path>,
) -> Result<Arc<dyn Provider>, ProviderError>
where
    F: Fn(&str) -> Option<String>,
{
    let key_env = entry.api_key_env.as_deref().unwrap_or(match entry.kind {
        ProviderKind::Anthropic => anthropic::API_KEY_ENV,
        ProviderKind::Deepseek => deepseek::API_KEY_ENV,
        ProviderKind::OpenaiCompat => OPENAI_API_KEY_ENV,
        ProviderKind::Aggregator => aggregator::COMMANDCODE_API_KEY_ENV,
    });
    let api_key = env(key_env).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    if entry.require_api_key && api_key.is_none() {
        return Err(ProviderError::Auth(format!("provider `{name}` requires environment variable {key_env}")));
    }

    match entry.kind {
        ProviderKind::Anthropic => {
            let key = api_key.unwrap_or_default();
            let mut cfg = anthropic::config(key, entry.base_url.clone());
            cfg.id = name.to_string();
            Ok(Arc::new(AnthropicProvider::new(cfg)))
        }
        ProviderKind::Deepseek => {
            let mut cfg = deepseek::config(api_key, entry.base_url.clone());
            cfg.id = name.to_string();
            Ok(Arc::new(OpenAiCompatProvider::new(cfg)))
        }
        ProviderKind::OpenaiCompat => {
            let base_url = entry.base_url.clone().unwrap_or_else(|| OPENAI_BASE_URL.into());
            let cfg =
                CompatConfig { id: name.to_string(), base_url, api_key, models: Vec::new(), quirks: Quirks::generic() };
            Ok(Arc::new(OpenAiCompatProvider::new(cfg)))
        }
        ProviderKind::Aggregator => {
            let preset = entry
                .preset
                .as_deref()
                .and_then(aggregator::preset)
                .ok_or_else(|| ProviderError::Other(format!("unknown aggregator preset for provider `{name}`")))?;
            if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                return Err(ProviderError::Other(format!("invalid provider id `{name}`")));
            }
            let base = entry.base_url.clone().unwrap_or_else(|| preset.base_url.into());
            let overrides = entry.models.iter().map(|(id, entry)| (id.clone(), entry.protocol)).collect();
            let cache_path = cache.map(|path| path.join(format!("models-{name}.json")));
            let headers = preset.extra_headers.iter().map(|(name, value)| ((*name).into(), (*value).into())).collect();
            Ok(Arc::new(
                AggregatorProvider::new(name.into(), base, api_key.unwrap_or_default(), overrides, cache_path)
                    .with_headers(headers)
                    .with_messages_bearer_auth(preset.messages_bearer_auth),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn model_spec_splits_at_the_first_slash() {
        assert_eq!(
            parse_model_spec("commandcode/deepseek/deepseek-v4-flash"),
            (Some("commandcode"), "deepseek/deepseek-v4-flash")
        );
        assert_eq!(parse_model_spec("deepseek-v4-flash"), (None, "deepseek-v4-flash"));
    }

    #[test]
    fn aggregator_config_reads_preset_and_model_overrides() {
        let cfg = ProvidersConfig::from_toml(
            r#"
            default = "commandcode/claude-model"
            [providers.commandcode]
            kind = "aggregator"
            preset = "commandcode"
            [providers.commandcode.models."claude-model"]
            protocol = "messages"
        "#,
        )
        .unwrap();
        let provider = &cfg.providers["commandcode"];
        assert_eq!(provider.preset.as_deref(), Some("commandcode"));
        assert_eq!(provider.models["claude-model"].protocol, ModelProtocol::Messages);
        assert!(ProviderRegistry::from_config_with_env(&cfg, |_| Some("test-key".into())).is_ok());
    }
    #[test]
    fn env_discovery_picks_deepseek_and_openai_without_leaking_keys() {
        let vars: HashMap<&str, &str> = [
            ("DEEPSEEK_API_KEY", "sk-ds-secret"),
            ("OPENAI_API_KEY", "sk-oa-secret"),
            ("KITH_MODEL", "openai/gpt-4.1"),
        ]
        .into_iter()
        .collect();
        let lookup = |k: &str| vars.get(k).map(|v| (*v).to_string());

        let cfg = ProvidersConfig::from_env_with(lookup);
        let serialized = toml::to_string(&cfg).unwrap();
        assert!(!serialized.contains("sk-ds-secret"));
        assert!(!serialized.contains("sk-oa-secret"));
        assert!(serialized.contains("DEEPSEEK_API_KEY"));

        let reg = ProviderRegistry::from_config_with_env(&cfg, lookup).unwrap();
        assert_eq!(reg.default_provider_id(), "openai");
        assert_eq!(reg.default_model(), "gpt-4.1");

        let (ds, model, canonical) = reg.resolve(Some("deepseek/deepseek-v4-pro")).unwrap();
        assert_eq!(ds.id(), "deepseek");
        assert_eq!(model, "deepseek-v4-pro");
        assert_eq!(canonical, "deepseek/deepseek-v4-pro");

        let (oa, model, canonical) = reg.resolve(Some("gpt-4o-mini")).unwrap();
        assert_eq!(oa.id(), "openai");
        assert_eq!(model, "gpt-4o-mini");
        assert_eq!(canonical, "openai/gpt-4o-mini");

        assert!(reg.resolve(Some("anthropic/claude-sonnet-4")).is_err());

        // A session pinned to the pre-config sentinel follows the current default.
        let (p, model, canonical) = reg.resolve(Some("unconfigured/unconfigured")).unwrap();
        assert_eq!(p.id(), "openai");
        assert_eq!(model, "gpt-4.1");
        assert_eq!(canonical, "openai/gpt-4.1");
    }

    #[test]
    fn toml_config_supports_keyless_local_openai_compat_and_rejects_missing_required_key() {
        let toml_text = r#"
default = "ollama/qwen2.5-coder"

[providers.ollama]
kind = "openai_compat"
base_url = "http://127.0.0.1:11434/v1"
require_api_key = false
default_model = "qwen2.5-coder"

[providers.deepseek]
kind = "deepseek"
api_key_env = "DEEPSEEK_API_KEY"
"#;
        let cfg = ProvidersConfig::from_toml(toml_text).unwrap();

        // Missing required DEEPSEEK_API_KEY fails with Auth error naming the env var.
        let err = ProviderRegistry::from_config_with_env(&cfg, |_| None).err().unwrap();
        assert!(matches!(err, ProviderError::Auth(msg) if msg.contains("DEEPSEEK_API_KEY")));

        // Providing DEEPSEEK_API_KEY succeeds and resolves both providers.
        let reg = ProviderRegistry::from_config_with_env(&cfg, |k| (k == "DEEPSEEK_API_KEY").then(|| "sk-test".into()))
            .unwrap();
        let (p, model, _) = reg.resolve(None).unwrap();
        assert_eq!(p.id(), "ollama");
        assert_eq!(model, "qwen2.5-coder");
    }

    #[tokio::test]
    async fn unconfigured_registry_returns_auth_error_on_stream() {
        let reg = ProviderRegistry::from_config_with_env(&ProvidersConfig::from_env_with(|_| None), |_| None).unwrap();
        let (p, model, _) = reg.resolve(None).unwrap();
        assert_eq!(p.id(), "unconfigured");
        let err = p
            .stream(ChatRequest {
                model,
                system: String::new(),
                messages: vec![],
                tools: vec![],
                max_tokens: 16,
                temperature: None,
                thinking: Default::default(),
                end_user: None,
            })
            .await
            .err()
            .unwrap();
        assert!(matches!(err, ProviderError::Auth(_)));
    }
}
