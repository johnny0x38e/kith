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
    #[serde(flatten)]
    pub options: kith_protocol::reasoning::ModelOptions,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra_body: BTreeMap<String, serde_json::Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub compatibility: BTreeMap<String, String>,
}

impl ModelOverride {
    pub fn apply_body(&self, body: &mut serde_json::Value) {
        let Some(fields) = body.as_object_mut() else { return };
        if let Some(field) = self.compatibility.get("max_tokens_field")
            && let Some(n) = fields.remove("max_tokens")
        {
            fields.insert(field.clone(), n);
        }
        if let Some(field) = self.compatibility.get("reasoning_field")
            && let Some(messages) = fields.get_mut("messages").and_then(serde_json::Value::as_array_mut)
        {
            for msg in messages.iter_mut().filter_map(serde_json::Value::as_object_mut) {
                if let Some(reasoning) = msg.remove("reasoning_content") {
                    msg.insert(field.clone(), reasoning);
                }
            }
        }
        if let Some(none_value) = self.compatibility.get("reasoning_effort_none")
            && matches!(fields.get("reasoning_effort").and_then(serde_json::Value::as_str), Some("none" | "off"))
        {
            if none_value.is_empty() {
                fields.remove("reasoning_effort");
            } else {
                fields.insert("reasoning_effort".into(), serde_json::json!(none_value));
            }
        }
        for (key, value) in &self.extra_body {
            fields.entry(key.clone()).or_insert_with(|| value.clone());
        }
    }
}

pub fn normalize_base_url(raw: &str) -> Result<String, ProviderError> {
    let invalid = || ProviderError::Other("invalid provider base_url".into());
    let raw = raw.trim();
    if raw.len() > 2048 || raw.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\') {
        return Err(invalid());
    }
    let authority = raw.split_once("://").ok_or_else(invalid)?.1.split('/').next().unwrap_or_default();
    let url = reqwest::Url::parse(raw).map_err(|_| invalid())?;
    if authority.is_empty() || authority.contains('@') || url.query().is_some() || url.fragment().is_some() {
        return Err(invalid());
    }
    let host = url.host_str().ok_or_else(invalid)?;
    let local = host == "localhost"
        || match host.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
            Ok(std::net::IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
            Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
            Err(_) => false,
        };
    if !(url.scheme() == "https" || url.scheme() == "http" && local) {
        return Err(invalid());
    }
    Ok(url.as_str().strip_suffix('/').unwrap_or(url.as_str()).into())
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
    #[serde(with = "kith_protocol::provider::identity")]
    pub default: Option<String>,
    #[serde(default)]
    pub providers: BTreeMap<String, ProviderEntryConfig>,
}

impl ProvidersConfig {
    pub fn from_toml(text: &str) -> Result<Self, ProviderError> {
        let mut cfg: Self =
            toml::from_str(text).map_err(|e| ProviderError::Other(format!("invalid providers config: {e}")))?;
        for entry in cfg.providers.values_mut() {
            entry.base_url = entry.base_url.as_deref().map(normalize_base_url).transpose()?;
        }
        Ok(cfg)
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

/// Build the HTTP client used by ordinary model providers and model discovery.
/// When no proxy is configured, reqwest retains its environment/system proxy discovery.
pub fn provider_http_client(proxy_url: Option<&str>) -> Result<reqwest::Client, ProviderError> {
    let mut builder = reqwest::Client::builder();
    if let Some(raw) = proxy_url.map(str::trim).filter(|value| !value.is_empty()) {
        let url = reqwest::Url::parse(raw).map_err(|_| ProviderError::Other("invalid proxy URL".into()))?;
        if !matches!(url.scheme(), "http" | "https" | "socks5" | "socks5h") || url.host_str().is_none() {
            return Err(ProviderError::Other("invalid proxy URL".into()));
        }
        let proxy = reqwest::Proxy::all(url.as_str())
            .map_err(|_| ProviderError::Other("invalid proxy URL".into()))?
            .no_proxy(reqwest::NoProxy::from_string("localhost,127.0.0.0/8,::1"));
        builder = builder.proxy(proxy);
    }
    builder.build().map_err(|_| ProviderError::Other("failed to build provider HTTP client".into()))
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
        Self::from_config_with_env_cache_and_proxy(cfg, env, cache, None)
    }

    /// Build all ordinary provider adapters with the same explicitly configured proxy.
    pub fn from_config_with_env_cache_and_proxy<F>(
        cfg: &ProvidersConfig,
        env: F,
        cache: Option<&Path>,
        proxy_url: Option<&str>,
    ) -> Result<Self, ProviderError>
    where
        F: Fn(&str) -> Option<String>,
    {
        let client = provider_http_client(proxy_url)?;
        if cfg.providers.is_empty() {
            return Ok(Self::unconfigured());
        }

        let mut providers: BTreeMap<String, Arc<dyn Provider>> = BTreeMap::new();
        for (name, entry) in &cfg.providers {
            if name.is_empty() || name.contains('/') || name.contains(char::is_whitespace) {
                return Err(ProviderError::Other("invalid provider id".into()));
            }
            for (id, config) in &entry.models {
                if !kith_protocol::provider::is_valid_model_id(id)
                    || matches!(
                        (entry.kind, config.protocol),
                        (ProviderKind::Anthropic, ModelProtocol::Chat)
                            | (ProviderKind::OpenaiCompat | ProviderKind::Deepseek, ModelProtocol::Messages)
                    )
                {
                    return Err(ProviderError::Other(format!("invalid model or protocol for {name}/{id}")));
                }
            }
            let provider = build_provider(name, entry, &env, cache, &client)?;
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
    client: &reqwest::Client,
) -> Result<Arc<dyn Provider>, ProviderError>
where
    F: Fn(&str) -> Option<String>,
{
    let base_url = entry.base_url.as_deref().map(normalize_base_url).transpose()?;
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
            let mut cfg = anthropic::config(key, base_url);
            cfg.id = name.to_string();
            Ok(Arc::new(AnthropicProvider::with_client(cfg, client.clone()).with_options(entry.models.clone())))
        }
        ProviderKind::Deepseek => {
            let mut cfg = deepseek::config(api_key, base_url);
            cfg.id = name.to_string();
            Ok(Arc::new(OpenAiCompatProvider::with_client(cfg, client.clone()).with_options(entry.models.clone())))
        }
        ProviderKind::OpenaiCompat => {
            let base_url = base_url.unwrap_or_else(|| OPENAI_BASE_URL.into());
            let cfg =
                CompatConfig { id: name.to_string(), base_url, api_key, models: Vec::new(), quirks: Quirks::generic() };
            let cache_path = cache.map(|path| kith_paths::model_cache(path, name));
            Ok(Arc::new(
                OpenAiCompatProvider::with_client(cfg, client.clone())
                    .with_options(entry.models.clone())
                    .with_cache_path(cache_path),
            ))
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
            let base = base_url.unwrap_or_else(|| preset.base_url.into());
            let overrides = entry.models.iter().map(|(id, entry)| (id.clone(), entry.protocol)).collect();
            let cache_path = cache.map(|path| kith_paths::model_cache(path, name));
            let headers = preset.extra_headers.iter().map(|(name, value)| ((*name).into(), (*value).into())).collect();
            Ok(Arc::new(
                AggregatorProvider::with_client(
                    name.into(),
                    base,
                    api_key.unwrap_or_default(),
                    overrides,
                    cache_path,
                    client.clone(),
                )
                .with_options(entry.models.clone())
                .with_headers(headers)
                .with_session_id_header(preset.session_id_header.map(str::to_owned))
                .with_messages_bearer_auth(preset.messages_bearer_auth)
                .with_chat_quirks(preset.chat_quirks),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn provider_proxy_schemes_and_errors_are_safe() {
        for proxy in [
            None,
            Some(""),
            Some("  "),
            Some("http://127.0.0.1:1234"),
            Some("https://127.0.0.1:1234"),
            Some("socks5://127.0.0.1:1234"),
            Some("socks5h://127.0.0.1:1234"),
            Some("http://user:secret@127.0.0.1:1234"),
        ] {
            assert!(provider_http_client(proxy).is_ok());
        }
        for proxy in ["ftp://user:secret@host", "http://user:secret@", "not-a-url"] {
            let error = provider_http_client(Some(proxy)).err().unwrap().to_string();
            assert!(!error.contains("secret"));
            assert!(!error.contains(proxy));
        }
    }

    #[tokio::test]
    async fn explicit_proxy_receives_provider_http_requests() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = [0; 4096];
            let count = socket.read(&mut buffer).await.unwrap();
            let request = String::from_utf8_lossy(&buffer[..count]).to_string();
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").await.unwrap();
            request
        });
        let client = provider_http_client(Some(&proxy)).unwrap();
        client.get("http://example.invalid/models").send().await.unwrap();
        let request = server.await.unwrap();
        assert!(request.starts_with("GET http://example.invalid/models "));
    }

    #[tokio::test]
    async fn explicit_proxy_bypasses_localhost_and_loopback() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::time::{Duration, timeout};

        for host in ["127.0.0.1", "localhost", "[::1]"] {
            let bind = if host == "[::1]" { "[::1]:0" } else { "127.0.0.1:0" };
            let listener = match tokio::net::TcpListener::bind(bind).await {
                Ok(listener) => listener,
                Err(_) if host == "[::1]" => continue,
                Err(error) => panic!("cannot bind loopback listener: {error}"),
            };
            let port = listener.local_addr().unwrap().port();
            let server = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buffer = [0; 1024];
                let count = socket.read(&mut buffer).await.unwrap();
                assert!(count > 0, "client closed the connection without sending a request");
                socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").await.unwrap();
            });
            // An unreachable proxy makes any failure to bypass it immediately visible.
            let client = provider_http_client(Some("http://127.0.0.1:1")).unwrap();
            let response = timeout(Duration::from_secs(5), client.get(format!("http://{host}:{port}/")).send())
                .await
                .unwrap()
                .unwrap();
            assert!(response.status().is_success());
            server.await.unwrap();
        }
    }

    #[test]
    fn validates_provider_urls() {
        assert_eq!(normalize_base_url(" HTTPS://EXAMPLE.COM/v1// ").unwrap(), "https://example.com/v1/");
        for valid in ["http://[::1]:1234", "http://192.168.1.1", "http://localhost"] {
            assert!(normalize_base_url(valid).is_ok());
        }
        for bad in [
            "http://example.com",
            "https://a:b@host",
            "https://host/?q",
            "https://host/#a",
            "https://h ost",
            "ftp://localhost",
        ] {
            assert!(normalize_base_url(bad).is_err(), "{bad}");
        }
    }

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
            default = { provider = "commandcode", model = "claude-model" }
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
default = { provider = "ollama", model = "qwen2.5-coder" }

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
                session_id: None,
            })
            .await
            .err()
            .unwrap();
        assert!(matches!(err, ProviderError::Auth(_)));
    }

    #[test]
    fn model_override_rewrites_or_omits_reasoning_effort_none() {
        let mut override_off = ModelOverride {
            protocol: ModelProtocol::Chat,
            options: Default::default(),
            extra_body: BTreeMap::new(),
            compatibility: BTreeMap::from([("reasoning_effort_none".into(), "off".into())]),
        };
        let mut body = serde_json::json!({"reasoning_effort": "none"});
        override_off.apply_body(&mut body);
        assert_eq!(body["reasoning_effort"], "off");

        let mut low = serde_json::json!({"reasoning_effort": "low"});
        override_off.apply_body(&mut low);
        assert_eq!(low["reasoning_effort"], "low");

        override_off.compatibility.insert("reasoning_effort_none".into(), String::new());
        override_off.apply_body(&mut body);
        assert!(body.get("reasoning_effort").is_none());
    }

    #[test]
    fn commandcode_preset_declares_session_id_header() {
        assert_eq!(aggregator::COMMANDCODE.session_id_header, Some(aggregator::COMMANDCODE_SESSION_ID_HEADER));
    }
}
