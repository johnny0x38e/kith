//! Model discovery and protocol selection for aggregate providers.

use super::anthropic::{self, AnthropicProvider};
use super::openai_compat::{CompatConfig, OpenAiCompatProvider, Quirks};
use super::{ChatRequest, ModelInfo, Provider, ProviderError, ProviderStream};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub const COMMANDCODE_BASE_URL: &str = "https://api.commandcode.ai/provider/v1";
pub const COMMANDCODE_API_KEY_ENV: &str = "CMD_API_KEY";
pub const COMMANDCODE_DEFAULT_MODEL: &str = "deepseek/deepseek-v4-flash";
pub const COMMANDCODE_SESSION_ID_HEADER: &str = "CommandCode-Session-Id";
const MODEL_CACHE_TTL: Duration = Duration::from_secs(24 * 60 * 60);

pub struct ProviderPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub api_key_env: &'static str,
    pub base_url: &'static str,
    pub models_url: &'static str,
    pub default_model: &'static str,
    pub messages_bearer_auth: bool,
    pub extra_headers: &'static [(&'static str, &'static str)],
    pub session_id_header: Option<&'static str>,
    pub chat_quirks: Quirks,
}

pub const COMMANDCODE: ProviderPreset = ProviderPreset {
    id: "commandcode",
    name: "Command Code",
    api_key_env: COMMANDCODE_API_KEY_ENV,
    base_url: COMMANDCODE_BASE_URL,
    models_url: "https://api.commandcode.ai/provider/v1/models",
    default_model: COMMANDCODE_DEFAULT_MODEL,
    messages_bearer_auth: true,
    extra_headers: &[],
    session_id_header: Some(COMMANDCODE_SESSION_ID_HEADER),
    chat_quirks: Quirks { reasoning_effort_none: "off", ..Quirks::generic() },
};

pub fn preset(id: &str) -> Option<&'static ProviderPreset> {
    (id == COMMANDCODE.id).then_some(&COMMANDCODE)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelProtocol {
    Chat,
    Messages,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DiscoveredModel {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub context_length: u32,
    #[serde(default)]
    pub supported_endpoints: Vec<String>,
    #[serde(default, deserialize_with = "read_capabilities")]
    pub capabilities: kith_protocol::reasoning::ModelOptions,
}

fn read_capabilities<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<kith_protocol::reasoning::ModelOptions, D::Error> {
    use kith_protocol::reasoning::{ModelOptions, ReasoningOverride};
    let raw = serde_json::Value::deserialize(d)?;
    let flag = |name: &str| raw[name].as_bool().or_else(|| raw[name]["supported"].as_bool());
    let reasoning = serde_json::from_value(raw["reasoning"].clone())
        .ok()
        .or_else(|| flag("reasoning").map(ReasoningOverride::Enabled));
    Ok(ModelOptions {
        tools: flag("tools"),
        images: flag("images"),
        fast: flag("fast"),
        reasoning,
        ..Default::default()
    })
}

#[derive(Deserialize)]
struct ModelList {
    data: Vec<DiscoveredModel>,
}

pub fn parse_models(data: &str) -> Result<Vec<DiscoveredModel>, serde_json::Error> {
    serde_json::from_str::<ModelList>(data).map(|list| list.data)
}

pub fn resolve_model(provider: &str, model: &DiscoveredModel) -> super::catalog::Resolved {
    let mut resolved = super::catalog::lookup(provider, &model.id);
    resolved.apply(&model.capabilities, kith_protocol::reasoning::Source::Api);
    if model.context_length > 0 {
        resolved.info.context_window = model.context_length;
    }
    if !model.supported_endpoints.is_empty() {
        resolved.protocol = Some(
            if model.supported_endpoints.iter().any(|s| s == "/messages")
                && !model.supported_endpoints.iter().any(|s| s == "/chat/completions")
            {
                "messages"
            } else {
                "chat"
            }
            .into(),
        );
    }
    resolved
}

fn select_protocol(
    provider: &str,
    model: &str,
    overrides: &BTreeMap<String, ModelProtocol>,
    discovered: &[DiscoveredModel],
) -> ModelProtocol {
    if let Some(protocol) = overrides.get(model) {
        return *protocol;
    }
    let item = discovered
        .iter()
        .find(|m| m.id == model)
        .map(|m| resolve_model(provider, m))
        .unwrap_or_else(|| super::catalog::lookup(provider, model));
    if item.protocol.as_deref() == Some("messages") { ModelProtocol::Messages } else { ModelProtocol::Chat }
}

/// Load cached model data even when it is stale; the caller can refresh it asynchronously.
pub fn read_model_cache(path: &Path) -> Option<Vec<DiscoveredModel>> {
    std::fs::read_to_string(path).ok().and_then(|data| parse_models(&data).ok())
}

pub fn cache_is_fresh(path: &Path) -> bool {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .is_some_and(|age| age < MODEL_CACHE_TTL)
}

pub struct AggregatorProvider {
    id: String,
    chat: OpenAiCompatProvider,
    messages: AnthropicProvider,
    models_url: String,
    cache_path: Option<PathBuf>,
    overrides: BTreeMap<String, ModelProtocol>,
    client: reqwest::Client,
    discovered: tokio::sync::Mutex<Vec<DiscoveredModel>>,
}

impl AggregatorProvider {
    pub fn new(
        id: String,
        base_url: String,
        api_key: String,
        overrides: BTreeMap<String, ModelProtocol>,
        cache_path: Option<PathBuf>,
    ) -> Self {
        Self::with_client(id, base_url, api_key, overrides, cache_path, reqwest::Client::new())
    }

    pub fn with_client(
        id: String,
        base_url: String,
        api_key: String,
        overrides: BTreeMap<String, ModelProtocol>,
        cache_path: Option<PathBuf>,
        client: reqwest::Client,
    ) -> Self {
        let chat = OpenAiCompatProvider::with_client(
            CompatConfig {
                id: id.clone(),
                base_url: base_url.clone(),
                api_key: Some(api_key.clone()),
                models: Vec::new(),
                quirks: Quirks::generic(),
            },
            client.clone(),
        );
        let mut messages_config = anthropic::config(api_key, Some(base_url.trim_end_matches("/v1").to_string()));
        messages_config.id = id.clone();
        messages_config.bearer_auth = true;
        let discovered = cache_path.as_deref().and_then(read_model_cache).unwrap_or_default();
        Self {
            id,
            chat,
            messages: AnthropicProvider::with_client(messages_config, client.clone()),
            models_url: format!("{}/models", base_url.trim_end_matches('/')),
            cache_path,
            overrides,
            client,
            discovered: tokio::sync::Mutex::new(discovered),
        }
    }

    pub fn with_options(mut self, options: BTreeMap<String, super::registry::ModelOverride>) -> Self {
        self.messages = self.messages.with_options(options.clone());
        self.chat = self.chat.with_options(options);
        self
    }

    pub fn with_headers(mut self, headers: Vec<(String, String)>) -> Self {
        self.chat = self.chat.with_headers(headers.clone());
        self.messages = self.messages.with_headers(headers);
        self
    }

    pub fn with_session_id_header(mut self, header: Option<String>) -> Self {
        self.chat = self.chat.with_session_id_header(header.clone());
        self.messages = self.messages.with_session_id_header(header);
        self
    }

    pub fn with_messages_bearer_auth(mut self, enabled: bool) -> Self {
        self.messages = self.messages.with_bearer_auth(enabled);
        self
    }

    pub fn with_chat_quirks(mut self, quirks: Quirks) -> Self {
        self.chat = self.chat.with_quirks(quirks);
        self
    }

    pub async fn refresh_models(&self, force: bool) -> Vec<DiscoveredModel> {
        match self.try_refresh_models(force).await {
            Ok(models) => models,
            Err(_) => self.discovered.lock().await.clone(),
        }
    }

    pub async fn try_refresh_models(&self, force: bool) -> Result<Vec<DiscoveredModel>, ProviderError> {
        let mut models = self.discovered.lock().await;
        if !force
            && let Some(path) = self.cache_path.as_deref()
            && cache_is_fresh(path)
            && let Some(cached) = read_model_cache(path)
        {
            *models = cached;
            return Ok(models.clone());
        }
        let response = self
            .client
            .get(&self.models_url)
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .map_err(|_| ProviderError::Transport("model discovery failed".into()))?;
        if !response.status().is_success() {
            return Err(discovery_error(response.status().as_u16()));
        }
        let body = response.text().await.map_err(|_| ProviderError::Transport("model list unavailable".into()))?;
        let fetched = parse_models(&body).map_err(|_| ProviderError::Other("invalid model list".into()))?;
        if fetched.is_empty() {
            return Err(ProviderError::Other("empty model list".into()));
        }
        if let Some(path) = &self.cache_path
            && let Some(parent) = path.parent()
        {
            std::fs::create_dir_all(parent)
                .and_then(|_| std::fs::write(path, body))
                .map_err(|e| ProviderError::Other(format!("model cache: {e}")))?;
        }
        *models = fetched;
        Ok(models.clone())
    }
}

pub fn discovery_error(status: u16) -> ProviderError {
    match status {
        401 | 403 => ProviderError::Auth(format!("HTTP {status}")),
        404 => ProviderError::Other("model endpoint not found (404)".into()),
        429 => ProviderError::RateLimited(None),
        500..=599 => ProviderError::Transport(format!("server error HTTP {status}")),
        _ => ProviderError::Other(format!("HTTP {status}")),
    }
}

#[async_trait]
impl Provider for AggregatorProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn models(&self) -> Vec<ModelInfo> {
        self.cache_path
            .as_deref()
            .and_then(read_model_cache)
            .unwrap_or_default()
            .into_iter()
            .map(|model| resolve_model(&self.id, &model).info)
            .collect()
    }

    async fn stream(&self, req: ChatRequest) -> Result<ProviderStream, ProviderError> {
        let models = self.refresh_models(false).await;
        let protocol = select_protocol(&self.id, &req.model, &self.overrides, &models);
        match protocol {
            ModelProtocol::Chat => self.chat.stream(req).await,
            ModelProtocol::Messages => self.messages.stream(req).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_keeps_explicit_false_distinct_from_an_omitted_field() {
        let models = parse_models(r#"{"data":[{"id":"a","capabilities":{"reasoning":{"supported":false},"tools":{"supported":true}}},{"id":"b","capabilities":null}]}"#).unwrap();
        assert_eq!(models[0].capabilities.reasoning, Some(kith_protocol::reasoning::ReasoningOverride::Enabled(false)));
        assert_eq!(models[0].capabilities.tools, Some(true));
        assert!(models[1].capabilities.reasoning.is_none());
    }

    #[test]
    fn model_errors_only_use_status() {
        assert!(matches!(discovery_error(403), ProviderError::Auth(_)));
        assert!(matches!(discovery_error(429), ProviderError::RateLimited(None)));
        assert!(matches!(discovery_error(503), ProviderError::Transport(_)));
        assert!(discovery_error(404).to_string().contains("endpoint"));
    }

    #[test]
    fn parses_real_model_list_and_selects_protocol_with_overrides() {
        let models = parse_models(include_str!("../../tests/fixtures/commandcode-models.json")).unwrap();
        assert!(models.iter().any(|model| model.id == "deepseek/deepseek-v4-flash"));
        let mut overrides = BTreeMap::new();
        assert_eq!(select_protocol("commandcode", "claude-sonnet-4-6", &overrides, &models), ModelProtocol::Messages);
        assert_eq!(
            select_protocol("commandcode", "deepseek/deepseek-v4-flash", &overrides, &models),
            ModelProtocol::Chat
        );
        assert_eq!(select_protocol("commandcode", "unknown/model", &overrides, &models), ModelProtocol::Chat);
        overrides.insert("claude-sonnet-4-6".into(), ModelProtocol::Chat);
        assert_eq!(select_protocol("commandcode", "claude-sonnet-4-6", &overrides, &models), ModelProtocol::Chat);
    }
}
