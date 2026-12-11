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
}

#[derive(Deserialize)]
struct ModelList {
    data: Vec<DiscoveredModel>,
}

pub fn parse_models(data: &str) -> Result<Vec<DiscoveredModel>, serde_json::Error> {
    serde_json::from_str::<ModelList>(data).map(|list| list.data)
}

pub fn select_protocol(
    model: &str,
    overrides: &BTreeMap<String, ModelProtocol>,
    discovered: &[DiscoveredModel],
) -> ModelProtocol {
    if let Some(protocol) = overrides.get(model) {
        return *protocol;
    }
    if let Some(info) = discovered.iter().find(|item| item.id == model)
        && !info.supported_endpoints.iter().any(|endpoint| endpoint == "/chat/completions")
        && info.supported_endpoints.iter().any(|endpoint| endpoint == "/messages")
    {
        return ModelProtocol::Messages;
    }
    ModelProtocol::Chat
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
        let chat = OpenAiCompatProvider::new(CompatConfig {
            id: id.clone(),
            base_url: base_url.clone(),
            api_key: Some(api_key.clone()),
            models: Vec::new(),
            quirks: Quirks::generic(),
        });
        let mut messages_config = anthropic::config(api_key, Some(base_url.trim_end_matches("/v1").to_string()));
        messages_config.id = id.clone();
        messages_config.bearer_auth = true;
        let discovered = cache_path.as_deref().and_then(read_model_cache).unwrap_or_default();
        Self {
            id,
            chat,
            messages: AnthropicProvider::new(messages_config),
            models_url: format!("{}/models", base_url.trim_end_matches('/')),
            cache_path,
            overrides,
            client: reqwest::Client::new(),
            discovered: tokio::sync::Mutex::new(discovered),
        }
    }

    pub fn with_headers(mut self, headers: Vec<(String, String)>) -> Self {
        self.chat = self.chat.with_headers(headers.clone());
        self.messages = self.messages.with_headers(headers);
        self
    }

    pub fn with_messages_bearer_auth(mut self, enabled: bool) -> Self {
        self.messages = self.messages.with_bearer_auth(enabled);
        self
    }

    pub async fn refresh_models(&self, force: bool) -> Vec<DiscoveredModel> {
        let mut models = self.discovered.lock().await;
        if !force
            && let Some(path) = self.cache_path.as_deref()
            && cache_is_fresh(path)
            && let Some(cached) = read_model_cache(path)
        {
            *models = cached;
            return models.clone();
        }
        let fetch = async {
            let response = self.client.get(&self.models_url).send().await.ok()?;
            if !response.status().is_success() {
                return None;
            }
            response.text().await.ok()
        };
        if let Ok(Some(body)) = tokio::time::timeout(Duration::from_secs(10), fetch).await
            && let Ok(fetched) = parse_models(&body)
            && !fetched.is_empty()
        {
            if let Some(path) = &self.cache_path
                && let Some(parent) = path.parent()
                && std::fs::create_dir_all(parent).is_ok()
            {
                let _ = std::fs::write(path, body);
            }
            *models = fetched;
        }
        models.clone()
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
            .filter(|model| model.context_length > 0)
            .map(|model| ModelInfo {
                id: model.id,
                context_window: model.context_length,
                max_output: 0,
                supports_tools: true,
                supports_images: false,
                supports_thinking: false,
            })
            .collect()
    }

    async fn stream(&self, req: ChatRequest) -> Result<ProviderStream, ProviderError> {
        let models = self.refresh_models(false).await;
        match select_protocol(&req.model, &self.overrides, &models) {
            ModelProtocol::Chat => self.chat.stream(req).await,
            ModelProtocol::Messages => self.messages.stream(req).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_model_list_and_selects_protocol_with_overrides() {
        let models = parse_models(include_str!("../../tests/fixtures/commandcode-models.json")).unwrap();
        assert!(models.iter().any(|model| model.id == "deepseek/deepseek-v4-flash"));
        let mut overrides = BTreeMap::new();
        assert_eq!(select_protocol("claude-sonnet-4-6", &overrides, &models), ModelProtocol::Messages);
        assert_eq!(select_protocol("deepseek/deepseek-v4-flash", &overrides, &models), ModelProtocol::Chat);
        assert_eq!(select_protocol("unknown/model", &overrides, &models), ModelProtocol::Chat);
        overrides.insert("claude-sonnet-4-6".into(), ModelProtocol::Chat);
        assert_eq!(select_protocol("claude-sonnet-4-6", &overrides, &models), ModelProtocol::Chat);
    }
}
