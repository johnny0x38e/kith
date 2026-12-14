//! Provider catalog, private API key storage and connection tests.

use crate::API_KEYS_FILE;
use crate::PROVIDERS_CONFIG_FILE;
use kith_core::provider::{
    ChatRequest, Provider, ProviderEntryConfig, ProviderError, ProviderKind, ProviderRegistry, ProvidersConfig,
    ThinkingMode, aggregator, anthropic, deepseek, parse_model_spec, registry::OPENAI_DEFAULT_MODEL,
};
use kith_protocol::message::Message;
use kith_protocol::provider::{
    ProviderModelInfo, ProviderOption, ProviderSettings, ProviderTestResult, SaveProviderRequest,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Default, Serialize, Deserialize)]
struct ApiKeysFile {
    #[serde(default)]
    keys: BTreeMap<String, String>,
}

/// Read `<home>/api_keys.toml`; a missing file means no stored keys.
pub fn load_api_keys(home: &Path) -> anyhow::Result<BTreeMap<String, String>> {
    match std::fs::read_to_string(home.join(API_KEYS_FILE)) {
        Ok(text) => Ok(toml::from_str::<ApiKeysFile>(&text)?.keys),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(err) => Err(err.into()),
    }
}

fn write_api_keys(home: &Path, keys: &BTreeMap<String, String>) -> anyhow::Result<()> {
    let file = ApiKeysFile { keys: keys.clone() };
    let text = toml::to_string_pretty(&file)?;
    crate::write_private_file(&home.join(API_KEYS_FILE), &text)
}

struct CatalogEntry {
    id: &'static str,
    kind: ProviderKind,
    base_url: &'static str,
    api_key_env: &'static str,
}

fn catalog() -> [CatalogEntry; 4] {
    [
        CatalogEntry {
            id: deepseek::PROVIDER_ID,
            kind: ProviderKind::Deepseek,
            base_url: deepseek::BASE_URL,
            api_key_env: deepseek::API_KEY_ENV,
        },
        CatalogEntry {
            id: anthropic::PROVIDER_ID,
            kind: ProviderKind::Anthropic,
            base_url: anthropic::BASE_URL,
            api_key_env: anthropic::API_KEY_ENV,
        },
        CatalogEntry {
            id: "openai",
            kind: ProviderKind::OpenaiCompat,
            base_url: "https://api.openai.com/v1",
            api_key_env: "OPENAI_API_KEY",
        },
        CatalogEntry {
            id: "commandcode",
            kind: ProviderKind::Aggregator,
            base_url: aggregator::COMMANDCODE_BASE_URL,
            api_key_env: aggregator::COMMANDCODE_API_KEY_ENV,
        },
    ]
}

fn catalog_entry(id: &str) -> Option<CatalogEntry> {
    catalog().into_iter().find(|entry| entry.id == id)
}

fn kind_name(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::Anthropic => "anthropic",
        ProviderKind::Deepseek => "deepseek",
        ProviderKind::OpenaiCompat => "openai_compat",
        ProviderKind::Aggregator => "aggregator",
    }
}

fn models_for_entry(
    home: &Path,
    id: &str,
    kind: ProviderKind,
    entry: Option<&ProviderEntryConfig>,
    prefs: &kith_protocol::owner::ModelPrefs,
) -> Vec<ProviderModelInfo> {
    use kith_core::provider::catalog;
    use kith_protocol::reasoning::Source;
    let mut models = BTreeMap::new();
    if kind == ProviderKind::Aggregator && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        let discovered =
            aggregator::read_model_cache(&home.join("cache").join(format!("models-{id}.json"))).unwrap_or_default();
        for model in &discovered {
            models.insert(model.id.clone(), aggregator::resolve_model(id, model));
        }
    } else {
        for item in catalog::models(id) {
            models.insert(item.info.id.clone(), item);
        }
    }
    if let Some(config) = entry {
        if let Some(name) = &config.default_model {
            models.entry(name.clone()).or_insert_with(|| catalog::lookup(id, name));
        }
        for (name, item) in &config.models {
            let resolved = models.entry(name.clone()).or_insert_with(|| catalog::lookup(id, name));
            resolved.protocol = Some(
                match item.protocol {
                    aggregator::ModelProtocol::Chat => "chat",
                    aggregator::ModelProtocol::Messages => "messages",
                }
                .into(),
            );
            resolved.apply(&item.options, Source::User);
        }
    }
    if let Some(overrides) = prefs.overrides.get(id) {
        for (name, opts) in overrides {
            models.entry(name.clone()).or_insert_with(|| catalog::lookup(id, name)).apply(opts, Source::User);
        }
    }
    let first = match kind {
        ProviderKind::Anthropic => anthropic::MODEL_SONNET,
        ProviderKind::Deepseek => deepseek::MODEL_FLASH,
        ProviderKind::OpenaiCompat => OPENAI_DEFAULT_MODEL,
        ProviderKind::Aggregator => aggregator::COMMANDCODE_DEFAULT_MODEL,
    };
    let mut result: Vec<_> = models
        .into_values()
        .map(|item| ProviderModelInfo {
            display_name: None,
            id: item.info.id,
            protocol: item.protocol,
            context_window: item.info.context_window,
            max_output: item.info.max_output,
            capabilities: item.info.capabilities,
        })
        .collect();
    result.sort_by_key(|m| m.id != first);
    result
}

fn default_env(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::Anthropic => anthropic::API_KEY_ENV,
        ProviderKind::Deepseek => deepseek::API_KEY_ENV,
        ProviderKind::OpenaiCompat => "OPENAI_API_KEY",
        ProviderKind::Aggregator => aggregator::COMMANDCODE_API_KEY_ENV,
    }
}

pub(crate) fn load_editable_config(home: &Path) -> anyhow::Result<ProvidersConfig> {
    let mut cfg = load_preset_config(home)?;
    let path = home.join("config.toml");
    if path.exists() {
        let custom = ProvidersConfig::from_toml(&std::fs::read_to_string(path)?)?;
        cfg.providers.extend(custom.providers);
    }
    Ok(cfg)
}

fn load_preset_config(home: &Path) -> anyhow::Result<ProvidersConfig> {
    let path = home.join(PROVIDERS_CONFIG_FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(ProvidersConfig::from_toml(&text)?),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(ProvidersConfig::from_env()),
        Err(err) => Err(err.into()),
    }
}

fn has_key(keys: &BTreeMap<String, String>, env_name: &str) -> bool {
    keys.get(env_name).is_some_and(|key| !key.trim().is_empty())
        || std::env::var(env_name).is_ok_and(|value| !value.trim().is_empty())
}

/// Current provider settings for the settings page. Secrets are reduced to `has_key`.
pub fn provider_settings(home: &Path) -> anyhow::Result<ProviderSettings> {
    let cfg = load_editable_config(home)?;
    let keys = load_api_keys(home)?;
    let prefs = crate::load_owner_config(home)?.model;
    let default = cfg.default.clone();
    let default_parts = default.as_deref().map(parse_model_spec);
    let selected_default =
        default_parts.and_then(|(provider, model)| provider.map(|p| (p.to_string(), model.to_string())));
    let mut selected_assigned = false;
    let mut providers = Vec::new();
    for catalog in catalog() {
        let configured = cfg.providers.get(catalog.id);
        let env_name =
            configured.and_then(|entry| entry.api_key_env.clone()).unwrap_or_else(|| catalog.api_key_env.to_string());
        let key_ready = has_key(&keys, &env_name);
        let selected = match &selected_default {
            Some((provider, _)) => provider == catalog.id,
            None => !selected_assigned && key_ready,
        };
        if selected {
            selected_assigned = true;
        }
        let models = models_for_entry(home, catalog.id, catalog.kind, configured, &prefs);
        let current_model = selected_default
            .as_ref()
            .filter(|(provider, _)| provider == catalog.id)
            .map(|(_, model)| model.clone())
            .or_else(|| configured.and_then(|entry| entry.default_model.clone()))
            .or_else(|| models.first().map(|model| model.id.clone()))
            .or_else(|| {
                (catalog.kind == ProviderKind::Aggregator).then(|| aggregator::COMMANDCODE_DEFAULT_MODEL.into())
            })
            .unwrap_or_default();
        providers.push(ProviderOption {
            plan_account: None,
            id: catalog.id.to_string(),
            kind: kind_name(catalog.kind).to_string(),
            base_url: configured
                .and_then(|entry| entry.base_url.clone())
                .unwrap_or_else(|| catalog.base_url.to_string()),
            api_key_env: env_name,
            models,
            has_key: key_ready,
            selected,
            current_model,
        });
    }
    for (id, entry) in &cfg.providers {
        if providers.iter().any(|provider| provider.id == *id) {
            continue;
        }
        let env_name = entry.api_key_env.clone().unwrap_or_else(|| default_env(entry.kind).to_string());
        let key_ready = !entry.require_api_key || has_key(&keys, &env_name);
        let selected = selected_default.as_ref().is_some_and(|(provider, _)| provider == id);
        let models = models_for_entry(home, id, entry.kind, Some(entry), &prefs);
        let current_model = selected_default
            .as_ref()
            .filter(|(provider, _)| provider == id)
            .map(|(_, model)| model.clone())
            .or_else(|| entry.default_model.clone())
            .or_else(|| models.first().map(|model| model.id.clone()))
            .unwrap_or_default();
        providers.push(ProviderOption {
            plan_account: None,
            id: id.clone(),
            kind: kind_name(entry.kind).to_string(),
            base_url: entry.base_url.clone().unwrap_or_else(|| {
                match entry.kind {
                    ProviderKind::Anthropic => anthropic::BASE_URL,
                    ProviderKind::Deepseek => deepseek::BASE_URL,
                    ProviderKind::OpenaiCompat => "",
                    ProviderKind::Aggregator => aggregator::COMMANDCODE_BASE_URL,
                }
                .into()
            }),
            api_key_env: env_name,
            models,
            has_key: key_ready,
            selected,
            current_model,
        });
    }
    let mut settings = ProviderSettings { default, providers };
    crate::oauth::settings(home, &mut settings)?;
    Ok(settings)
}

pub async fn refresh_models(home: &Path, id: &str) -> anyhow::Result<ProviderSettings> {
    if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') || id.is_empty() {
        anyhow::bail!("invalid provider id");
    }
    if id == "openai" && crate::oauth::refresh_models(home).await? {
        return provider_settings(home);
    }
    let cfg = load_editable_config(home)?;
    let entry = cfg.providers.get(id);
    let known = catalog_entry(id);
    let kind = entry.map(|e| e.kind).or_else(|| known.as_ref().map(|c| c.kind));
    if kind != Some(ProviderKind::Aggregator) || entry.is_some_and(|e| e.preset.as_deref() != Some("commandcode")) {
        anyhow::bail!("provider does not support model discovery");
    }
    let base = entry.and_then(|e| e.base_url.clone()).unwrap_or_else(|| aggregator::COMMANDCODE_BASE_URL.into());
    let provider = aggregator::AggregatorProvider::new(
        id.into(),
        base,
        String::new(),
        BTreeMap::new(),
        Some(home.join("cache").join(format!("models-{id}.json"))),
    );
    provider.try_refresh_models(true).await?;
    provider_settings(home)
}

fn validate_model(model: &str) -> Result<(), String> {
    if model.is_empty() {
        return Err("model must not be empty".into());
    }
    if !kith_protocol::provider::is_valid_model_id(model) {
        return Err("model must not contain whitespace or start or end with a slash".into());
    }
    Ok(())
}

/// Save the selected provider/model and an optional API key. Keys go to `api_keys.toml`, never to
/// `providers.toml` or SQLite.
pub fn save_provider(home: &Path, request: SaveProviderRequest) -> anyhow::Result<ProviderSettings> {
    let cfg = load_editable_config(home)?;
    let catalog = catalog_entry(&request.provider);
    let existing = cfg.providers.get(&request.provider).cloned();
    if catalog.is_none() && existing.is_none() {
        anyhow::bail!("unknown provider: {}", request.provider);
    }
    validate_model(&request.model).map_err(anyhow::Error::msg)?;
    let kind = existing
        .as_ref()
        .map(|entry| entry.kind)
        .or_else(|| catalog.as_ref().map(|entry| entry.kind))
        .ok_or_else(|| anyhow::anyhow!("unknown provider: {}", request.provider))?;
    let api_key_env = existing
        .as_ref()
        .and_then(|entry| entry.api_key_env.clone())
        .or_else(|| catalog.as_ref().map(|entry| entry.api_key_env.to_string()))
        .unwrap_or_else(|| default_env(kind).to_string());
    let base_url = existing
        .as_ref()
        .and_then(|entry| entry.base_url.clone())
        .or_else(|| catalog.as_ref().map(|entry| entry.base_url.to_string()));
    let model = request.model.clone();
    let prefs = crate::load_owner_config(home)?.model;
    if !prefs.enabled(&request.provider, &model, kind != ProviderKind::Aggregator) {
        anyhow::bail!("enable the model before making it the default");
    }
    if request.provider == "openai" {
        crate::oauth::check_selection(home, &model, request.api_key.as_deref().is_some_and(|s| !s.trim().is_empty()))?;
    }
    let mut cfg = load_preset_config(home)?;
    cfg.providers.insert(
        request.provider.clone(),
        ProviderEntryConfig {
            kind,
            preset: existing
                .as_ref()
                .and_then(|entry| entry.preset.clone())
                .or_else(|| (kind == ProviderKind::Aggregator).then(|| "commandcode".into())),
            models: existing.as_ref().map(|entry| entry.models.clone()).unwrap_or_default(),
            base_url,
            api_key_env: Some(api_key_env.clone()),
            default_model: Some(model.clone()),
            require_api_key: existing.as_ref().is_none_or(|e| e.require_api_key),
        },
    );
    if let Ok(text) = std::fs::read_to_string(home.join("config.toml")) {
        for name in ProvidersConfig::from_toml(&text)?.providers.keys() {
            cfg.providers.remove(name);
        }
    }
    cfg.default = Some(format!("{}/{}", request.provider, model));
    let text = toml::to_string_pretty(&cfg)?;
    crate::write_private_file(&home.join(PROVIDERS_CONFIG_FILE), &text)?;
    if let Some(key) = request.api_key.as_deref().map(str::trim).filter(|key| !key.is_empty()) {
        let mut keys = load_api_keys(home)?;
        keys.insert(api_key_env, key.to_string());
        write_api_keys(home, &keys)?;
    }
    provider_settings(home)
}

/// Make one short provider call with the selected key. Used by the settings page button.
pub async fn test_provider(home: &Path, request: SaveProviderRequest) -> ProviderTestResult {
    match test_provider_inner(home, request).await {
        Ok(()) => ProviderTestResult { ok: true, message: "Connected".into() },
        Err(message) => ProviderTestResult { ok: false, message },
    }
}

async fn test_provider_inner(home: &Path, request: SaveProviderRequest) -> Result<(), String> {
    let mut cfg = load_editable_config(home).map_err(|err| err.to_string())?;
    let existing = cfg.providers.get(&request.provider).cloned();
    let catalog = catalog_entry(&request.provider);
    let kind = existing
        .as_ref()
        .map(|entry| entry.kind)
        .or_else(|| catalog.as_ref().map(|entry| entry.kind))
        .ok_or_else(|| format!("unknown provider: {}", request.provider))?;
    validate_model(&request.model)?;
    let api_key_env = existing
        .as_ref()
        .and_then(|entry| entry.api_key_env.clone())
        .or_else(|| catalog.as_ref().map(|entry| entry.api_key_env.to_string()))
        .unwrap_or_else(|| default_env(kind).to_string());
    let base_url = existing
        .as_ref()
        .and_then(|entry| entry.base_url.clone())
        .or_else(|| catalog.as_ref().map(|entry| entry.base_url.to_string()));
    cfg.providers.insert(
        request.provider.clone(),
        ProviderEntryConfig {
            kind,
            preset: existing
                .as_ref()
                .and_then(|entry| entry.preset.clone())
                .or_else(|| (kind == ProviderKind::Aggregator).then(|| "commandcode".into())),
            models: existing.as_ref().map(|entry| entry.models.clone()).unwrap_or_default(),
            base_url,
            api_key_env: Some(api_key_env.clone()),
            default_model: Some(request.model.clone()),
            require_api_key: true,
        },
    );
    cfg.default = Some(format!("{}/{}", request.provider, request.model));
    let stored = load_api_keys(home).map_err(|err| err.to_string())?;
    let override_key = request.api_key.as_deref().map(str::trim).filter(|key| !key.is_empty()).map(str::to_string);
    let registry = ProviderRegistry::from_config_with_env_and_cache(
        &cfg,
        move |name| {
            if name == api_key_env
                && let Some(key) = &override_key
            {
                return Some(key.clone());
            }
            std::env::var(name).ok().or_else(|| stored.get(name).cloned())
        },
        Some(&home.join("cache")),
    )
    .map_err(|err| err.to_string())?;
    let (provider, model, _) =
        registry.resolve(Some(&format!("{}/{}", request.provider, request.model))).map_err(|err| err.to_string())?;
    let response = tokio::time::timeout(Duration::from_secs(15), first_event(provider, model)).await;
    match response {
        Ok(Ok(())) => Ok(()),
        Ok(Err(err)) => Err(err.to_string()),
        Err(_) => Err("connection test timed out".into()),
    }
}

async fn first_event(provider: std::sync::Arc<dyn Provider>, model: String) -> Result<(), ProviderError> {
    use futures::StreamExt as _;
    let request = ChatRequest {
        model,
        system: "You are a connection test.".into(),
        messages: vec![Message::user_text("Reply with OK.")],
        tools: Vec::new(),
        max_tokens: 8,
        temperature: None,
        thinking: ThinkingMode::Off,
        end_user: None,
    };
    let mut stream = provider.stream(request).await?;
    match stream.next().await {
        Some(Ok(_)) => Ok(()),
        Some(Err(err)) => Err(err),
        None => Err(ProviderError::Other("provider returned an empty stream".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_a_provider_keeps_the_key_out_of_providers_toml() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join(PROVIDERS_CONFIG_FILE), "").unwrap();
        let settings = save_provider(
            home.path(),
            SaveProviderRequest {
                provider: "deepseek".into(),
                model: "deepseek-flash".into(),
                api_key: Some("test-secret-key".into()),
            },
        )
        .unwrap();
        assert_eq!(settings.default.as_deref(), Some("deepseek/deepseek-flash"));
        let selected = settings.providers.iter().find(|provider| provider.selected).unwrap();
        assert_eq!(selected.id, "deepseek");
        assert!(selected.has_key);
        assert_eq!(selected.current_model, "deepseek-flash");
        let providers = std::fs::read_to_string(home.path().join(PROVIDERS_CONFIG_FILE)).unwrap();
        assert!(!providers.contains("test-secret-key"));
        let keys = std::fs::read_to_string(home.path().join(API_KEYS_FILE)).unwrap();
        assert!(keys.contains("test-secret-key"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(home.path().join(API_KEYS_FILE)).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        assert!(crate::load_provider_registry(home.path()).is_ok());
    }

    #[test]
    fn rejects_unknown_providers_and_bad_model_ids() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join(PROVIDERS_CONFIG_FILE), "").unwrap();
        let unknown = SaveProviderRequest { provider: "nope".into(), model: "m".into(), api_key: None };
        assert!(save_provider(home.path(), unknown).is_err());
        let bad_model = SaveProviderRequest { provider: "deepseek".into(), model: "bad model".into(), api_key: None };
        assert!(save_provider(home.path(), bad_model).is_err());
    }

    #[test]
    fn saves_and_resolves_model_ids_with_slashes() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join(PROVIDERS_CONFIG_FILE), "").unwrap();
        let settings = save_provider(
            home.path(),
            SaveProviderRequest {
                provider: "deepseek".into(),
                model: "deepseek/deepseek-v4-flash".into(),
                api_key: Some("test-key".into()),
            },
        )
        .unwrap();
        assert_eq!(settings.default.as_deref(), Some("deepseek/deepseek/deepseek-v4-flash"));
        let registry = crate::load_provider_registry(home.path()).unwrap();
        let (provider, model, canonical) = registry.resolve(None).unwrap();
        assert_eq!(provider.id(), "deepseek");
        assert_eq!(model, "deepseek/deepseek-v4-flash");
        assert_eq!(canonical, "deepseek/deepseek/deepseek-v4-flash");

        for model in ["", "/model", "model/", "model with spaces", " model", "model\t"] {
            let request = SaveProviderRequest { provider: "deepseek".into(), model: model.into(), api_key: None };
            assert!(save_provider(home.path(), request).is_err(), "{model:?}");
        }
        assert_eq!(provider_settings(home.path()).unwrap().default, settings.default);
    }

    #[test]
    fn missing_key_falls_back_to_unconfigured_instead_of_failing_startup() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(
            home.path().join(PROVIDERS_CONFIG_FILE),
            r#"default = { provider = "test", model = "test-model" }

[providers.test]
kind = "openai_compat"
base_url = "http://127.0.0.1:9"
api_key_env = "KITH_TEST_MISSING_KEY_31337"
default_model = "test-model"
"#,
        )
        .unwrap();
        let registry = crate::load_provider_registry(home.path()).unwrap();
        assert_eq!(registry.default_spec(), "unconfigured/unconfigured");
    }

    #[test]
    fn discovery_conflict_and_manual_override_survive_reload() {
        use kith_protocol::reasoning::{Capability, ReasoningOverride, Source};
        let home = tempfile::tempdir().unwrap();
        let id = "claude-sonnet-4-6";
        std::fs::create_dir(home.path().join("cache")).unwrap();
        std::fs::write(
            home.path().join("cache/models-commandcode.json"),
            r#"{"data":[{"id":"claude-sonnet-4-6","context_length":12345,"capabilities":{"reasoning":false}}]}"#,
        )
        .unwrap();
        let read = || {
            provider_settings(home.path())
                .unwrap()
                .providers
                .into_iter()
                .find(|p| p.id == "commandcode")
                .unwrap()
                .models
                .remove(0)
        };
        assert_eq!(read().capabilities.reasoning, Capability::Unsupported { source: Source::Api });
        let req = SaveProviderRequest { provider: "commandcode".into(), model: id.into(), api_key: None };
        assert!(save_provider(home.path(), req.clone()).is_err());
        let mut cfg = crate::load_owner_config(home.path()).unwrap();
        let opts = cfg.model.options_mut("commandcode", id);
        opts.enabled = Some(true);
        opts.reasoning = Some(ReasoningOverride::Enabled(true));
        crate::write_owner_config(home.path(), &cfg).unwrap();
        save_provider(home.path(), req).unwrap();
        assert_eq!(read().context_window, 12345);
        assert!(matches!(read().capabilities.reasoning, Capability::Supported { source: Source::User, .. }));
    }

    #[test]
    fn custom_provider_and_model_settings_survive_owner_save() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(
            home.path().join("config.toml"),
            r#"
            [providers.local]
            kind = "openai_compat"
            base_url = " http://LOCALHOST:8000/v1/ "
            require_api_key = false
            default_model = "vendor/name"
            [providers.local.models."vendor/name"]
            protocol = "chat"
            context_window = 64000
            reasoning = { kind = "effort", levels = ["none","medium"], default = "none" }
            compatibility = { max_tokens_field = "max_completion_tokens" }
            extra_body = { store = false }
            [model.thinking.local]
            "vendor/name" = { effort = "medium" }
        "#,
        )
        .unwrap();
        let cfg = crate::load_owner_config(home.path()).unwrap();
        crate::write_owner_config(home.path(), &cfg).unwrap();
        let saved = load_editable_config(home.path()).unwrap();
        let provider = &saved.providers["local"];
        assert_eq!(provider.base_url.as_deref(), Some("http://localhost:8000/v1"));
        let mut body = serde_json::json!({"max_tokens":100});
        provider.models["vendor/name"].apply_body(&mut body);
        assert_eq!(body, serde_json::json!({"max_completion_tokens":100,"store":false}));
        assert_eq!(crate::load_owner_config(home.path()).unwrap().model, cfg.model);
    }

    #[test]
    fn settings_list_catalog_even_before_any_key_is_saved() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join(PROVIDERS_CONFIG_FILE), "").unwrap();
        let settings = provider_settings(home.path()).unwrap();
        assert_eq!(settings.providers.len(), 4);
        assert!(settings.providers.iter().any(|provider| provider.id == "deepseek"));
        assert!(settings.providers.iter().any(|provider| provider.id == "anthropic"));
        assert!(settings.providers.iter().any(|provider| provider.id == "commandcode"));
    }

    #[test]
    fn saving_aggregator_preserves_model_overrides_and_keeps_key_private() {
        let home = tempfile::tempdir().unwrap();
        let mut config = kith_protocol::owner::OwnerConfig::default();
        config.model.options_mut("commandcode", "vendor/model").enabled = Some(true);
        crate::write_owner_config(home.path(), &config).unwrap();
        std::fs::write(
            home.path().join(PROVIDERS_CONFIG_FILE),
            r#"
            [providers.commandcode]
            kind = "aggregator"
            preset = "commandcode"
            [providers.commandcode.models."vendor/model"]
            protocol = "messages"
        "#,
        )
        .unwrap();
        save_provider(
            home.path(),
            SaveProviderRequest {
                provider: "commandcode".into(),
                model: "vendor/model".into(),
                api_key: Some("private-test-key".into()),
            },
        )
        .unwrap();
        let text = std::fs::read_to_string(home.path().join(PROVIDERS_CONFIG_FILE)).unwrap();
        assert!(!text.contains("private-test-key"));
        let cfg = ProvidersConfig::from_toml(&text).unwrap();
        assert_eq!(cfg.providers["commandcode"].models["vendor/model"].protocol, aggregator::ModelProtocol::Messages);
        assert!(crate::load_provider_registry(home.path()).is_ok());
    }
}
