//! Provider catalog, private API key storage and connection tests.

use crate::API_KEYS_FILE;
use crate::PROVIDERS_CONFIG_FILE;
use kith_core::provider::{
    ChatRequest, Provider, ProviderEntryConfig, ProviderError, ProviderKind, ProviderRegistry, ProvidersConfig,
    aggregator, anthropic, deepseek, parse_model_spec,
    registry::{ModelOverride, OPENAI_DEFAULT_MODEL, normalize_base_url},
};
use kith_protocol::message::Message;
use kith_protocol::provider::{
    ProviderModelInfo, ProviderOption, ProviderSettings, ProviderTestResult, SaveProviderRequest, is_valid_provider_id,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Default, Serialize, Deserialize)]
struct ApiKeysFile {
    #[serde(default)]
    keys: BTreeMap<String, String>,
}

/// Read `<home>/credentials/api-keys.toml`; a missing file means no stored keys.
pub fn load_api_keys(home: &Path) -> anyhow::Result<BTreeMap<String, String>> {
    match std::fs::read_to_string(home.join(API_KEYS_FILE)) {
        Ok(text) => Ok(toml::from_str::<ApiKeysFile>(&text)?.keys),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(err) => Err(err.into()),
    }
}

pub(crate) fn write_api_keys(home: &Path, keys: &BTreeMap<String, String>) -> anyhow::Result<()> {
    let file = ApiKeysFile { keys: keys.clone() };
    let text = toml::to_string_pretty(&file)?;
    kith_paths::ensure_credentials(home, &home.join(API_KEYS_FILE))?;
    crate::write_private_file(&home.join(API_KEYS_FILE), &text)
}

/// Save or remove one entry in `<home>/credentials/api-keys.toml` (`0600`).
pub fn set_api_key(home: &Path, name: &str, value: Option<&str>) -> anyhow::Result<()> {
    let mut keys = load_api_keys(home)?;
    match value {
        Some(v) => {
            keys.insert(name.to_owned(), v.to_owned());
        }
        None => {
            keys.remove(name);
        }
    }
    write_api_keys(home, &keys)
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

fn parse_kind(raw: &str) -> anyhow::Result<ProviderKind> {
    match raw {
        "anthropic" => Ok(ProviderKind::Anthropic),
        "deepseek" => Ok(ProviderKind::Deepseek),
        "openai_compat" => Ok(ProviderKind::OpenaiCompat),
        "aggregator" => Ok(ProviderKind::Aggregator),
        other => anyhow::bail!("unsupported provider kind: {other}"),
    }
}

fn custom_api_key_env(id: &str) -> String {
    let normalized: String =
        id.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' }).collect();
    format!("KITH_PROVIDER_{normalized}_API_KEY")
}

fn config_toml_provider_ids(home: &Path) -> BTreeSet<String> {
    let path = home.join("config.toml");
    let Ok(text) = std::fs::read_to_string(path) else { return BTreeSet::new() };
    ProvidersConfig::from_toml(&text).map(|cfg| cfg.providers.into_keys().collect()).unwrap_or_default()
}

fn models_for_entry(
    home: &Path,
    id: &str,
    kind: ProviderKind,
    custom_provider: bool,
    entry: Option<&ProviderEntryConfig>,
    prefs: &kith_protocol::config::ModelPrefs,
) -> Vec<ProviderModelInfo> {
    use kith_core::provider::catalog;
    use kith_protocol::reasoning::Source;
    let mut models = BTreeMap::new();
    let mut base_ids = BTreeSet::new();
    let uses_discovery = kind == ProviderKind::Aggregator || (custom_provider && kind == ProviderKind::OpenaiCompat);
    if uses_discovery && is_valid_provider_id(id) {
        let discovered = aggregator::read_model_cache(&kith_paths::model_cache(
            &kith_paths::data(home).join(kith_paths::MODELS),
            id,
        ))
        .unwrap_or_default();
        for model in &discovered {
            base_ids.insert(model.id.clone());
            models.insert(model.id.clone(), aggregator::resolve_model(id, model));
        }
    } else if !custom_provider {
        for item in catalog::models(id) {
            base_ids.insert(item.info.id.clone());
            models.insert(item.info.id.clone(), item);
        }
    }
    if let Some(config) = entry {
        if let Some(name) = &config.default_model
            && !name.is_empty()
        {
            models.entry(name.clone()).or_insert_with(|| catalog::lookup(id, name));
        }
        for name in config.models.keys() {
            models.entry(name.clone()).or_insert_with(|| catalog::lookup(id, name));
        }
    }
    if let Some(overrides) = prefs.overrides.get(id) {
        for name in overrides.keys() {
            models.entry(name.clone()).or_insert_with(|| catalog::lookup(id, name));
        }
    }

    let detected: BTreeMap<String, (u32, u32, kith_protocol::reasoning::Capabilities)> = models
        .iter()
        .map(|(name, item)| {
            (name.clone(), (item.info.context_window, item.info.max_output, item.info.capabilities.clone()))
        })
        .collect();

    if let Some(config) = entry {
        for (name, item) in &config.models {
            if let Some(resolved) = models.get_mut(name) {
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
    }
    if let Some(overrides) = prefs.overrides.get(id) {
        for (name, opts) in overrides {
            if let Some(resolved) = models.get_mut(name) {
                resolved.apply(opts, Source::User);
            }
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
        .map(|item| {
            let (default_context_window, default_max_output, detected_capabilities) = detected
                .get(&item.info.id)
                .cloned()
                .unwrap_or_else(|| (item.info.context_window, item.info.max_output, item.info.capabilities.clone()));
            let custom = !base_ids.contains(&item.info.id);
            ProviderModelInfo {
                display_name: None,
                id: item.info.id,
                protocol: item.protocol,
                context_window: item.info.context_window,
                max_output: item.info.max_output,
                capabilities: item.info.capabilities,
                custom,
                default_context_window,
                default_max_output,
                detected_capabilities,
            }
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

fn has_stored_key(keys: &BTreeMap<String, String>, env_name: &str) -> bool {
    keys.get(env_name).is_some_and(|key| !key.trim().is_empty())
}

fn has_env_key(env_name: &str) -> bool {
    std::env::var(env_name).is_ok_and(|value| !value.trim().is_empty())
}

/// Current provider settings for the settings page. Secrets are reduced to `has_key`.
pub fn provider_settings(home: &Path) -> anyhow::Result<ProviderSettings> {
    let cfg = load_editable_config(home)?;
    let keys = load_api_keys(home)?;
    let prefs = crate::load_config(home)?.model;
    let config_toml_ids = config_toml_provider_ids(home);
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
        let stored = has_stored_key(&keys, &env_name);
        let from_env = has_env_key(&env_name);
        let key_ready = stored || from_env;
        let selected = match &selected_default {
            Some((provider, _)) => provider == catalog.id,
            None => !selected_assigned && key_ready,
        };
        if selected {
            selected_assigned = true;
        }
        let models = models_for_entry(home, catalog.id, catalog.kind, false, configured, &prefs);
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
            custom: false,
            editable: false,
            require_api_key: true,
            has_stored_key: stored,
            key_from_env: from_env,
            supports_discovery: catalog.kind == ProviderKind::Aggregator,
        });
    }
    for (id, entry) in &cfg.providers {
        if providers.iter().any(|provider| provider.id == *id) {
            continue;
        }
        let env_name = entry.api_key_env.clone().unwrap_or_else(|| custom_api_key_env(id));
        let stored = has_stored_key(&keys, &env_name);
        let from_env = has_env_key(&env_name);
        let key_ready = !entry.require_api_key || stored || from_env;
        let selected = selected_default.as_ref().is_some_and(|(provider, _)| provider == id);
        let models = models_for_entry(home, id, entry.kind, true, Some(entry), &prefs);
        let current_model = selected_default
            .as_ref()
            .filter(|(provider, _)| provider == id)
            .map(|(_, model)| model.clone())
            .or_else(|| entry.default_model.clone())
            .or_else(|| models.first().map(|model| model.id.clone()))
            .unwrap_or_default();
        let editable = !config_toml_ids.contains(id);
        let supports_discovery = matches!(entry.kind, ProviderKind::Aggregator | ProviderKind::OpenaiCompat);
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
            custom: true,
            editable,
            require_api_key: entry.require_api_key,
            has_stored_key: stored,
            key_from_env: from_env,
            supports_discovery,
        });
    }
    let mut settings = ProviderSettings { default, providers };
    crate::oauth::settings(home, &mut settings)?;
    Ok(settings)
}

async fn fetch_and_cache_models(home: &Path, id: &str, base_url: &str, api_key: Option<&str>) -> anyhow::Result<()> {
    let url = format!("{}/models", base_url.trim_end_matches('/'));
    let config = crate::load_config(home)?;
    let client = kith_core::provider::registry::provider_http_client(config.proxy_url.as_deref())?;
    let mut req = client.get(&url).timeout(Duration::from_secs(10));
    if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
        req = req.bearer_auth(key);
    }
    let response = req.send().await.map_err(|_| anyhow::anyhow!("model discovery failed"))?;
    if !response.status().is_success() {
        anyhow::bail!("model discovery returned HTTP {}", response.status().as_u16());
    }
    let body = response.text().await.map_err(|err| anyhow::anyhow!("model list unavailable: {err}"))?;
    let fetched = aggregator::parse_models(&body).map_err(|_| anyhow::anyhow!("invalid model list"))?;
    if fetched.is_empty() {
        anyhow::bail!("empty model list");
    }
    let cache_path = kith_paths::model_cache(&kith_paths::data(home).join(kith_paths::MODELS), id);
    if let Some(parent) = cache_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&cache_path, body)?;
    Ok(())
}

pub async fn refresh_models(home: &Path, id: &str) -> anyhow::Result<ProviderSettings> {
    if !is_valid_provider_id(id) {
        anyhow::bail!("invalid provider id");
    }
    if id == "openai" && crate::oauth::refresh_models(home).await? {
        return provider_settings(home);
    }
    let cfg = load_editable_config(home)?;
    let entry = cfg.providers.get(id);
    let known = catalog_entry(id);
    let kind = entry.map(|e| e.kind).or_else(|| known.as_ref().map(|c| c.kind));
    let is_custom = known.is_none();
    let can_discover = kind == Some(ProviderKind::Aggregator)
        && entry.is_none_or(|e| e.preset.as_deref() == Some("commandcode") || is_custom)
        || (is_custom && kind == Some(ProviderKind::OpenaiCompat));
    if !can_discover {
        anyhow::bail!("provider does not support model discovery");
    }
    let base = entry
        .and_then(|e| e.base_url.clone())
        .or_else(|| known.as_ref().map(|c| c.base_url.to_string()))
        .ok_or_else(|| anyhow::anyhow!("provider base_url is required for model discovery"))?;
    let env_name = entry
        .and_then(|e| e.api_key_env.clone())
        .or_else(|| known.as_ref().map(|c| c.api_key_env.to_string()))
        .unwrap_or_else(|| custom_api_key_env(id));
    let keys = load_api_keys(home)?;
    let key = std::env::var(&env_name).ok().filter(|v| !v.trim().is_empty()).or_else(|| keys.get(&env_name).cloned());
    fetch_and_cache_models(home, id, &base, key.as_deref()).await?;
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

/// Save provider settings, custom provider definitions, model additions/removals, or API keys.
/// Keys go to `api-keys.toml`, never to `providers.toml` or SQLite.
pub fn save_provider(home: &Path, request: SaveProviderRequest) -> anyhow::Result<ProviderSettings> {
    if !is_valid_provider_id(&request.provider) {
        anyhow::bail!("invalid provider id: {}", request.provider);
    }
    let cfg = load_editable_config(home)?;
    let catalog = catalog_entry(&request.provider);
    let existing = cfg.providers.get(&request.provider).cloned();
    let config_toml_ids = config_toml_provider_ids(home);
    let creating_custom = catalog.is_none() && existing.is_none() && request.kind.is_some();
    if catalog.is_none() && existing.is_none() && !creating_custom {
        anyhow::bail!("unknown provider: {}", request.provider);
    }
    if catalog.is_none()
        && config_toml_ids.contains(&request.provider)
        && (request.kind.is_some() || request.base_url.is_some())
    {
        anyhow::bail!("provider {} is defined in config.toml and cannot be edited here", request.provider);
    }

    let kind = if let Some(raw_kind) = request.kind.as_deref() {
        if catalog.is_some() {
            catalog.as_ref().map(|c| c.kind).ok_or_else(|| anyhow::anyhow!("unknown provider"))?
        } else {
            parse_kind(raw_kind)?
        }
    } else {
        existing
            .as_ref()
            .map(|entry| entry.kind)
            .or_else(|| catalog.as_ref().map(|entry| entry.kind))
            .ok_or_else(|| anyhow::anyhow!("unknown provider: {}", request.provider))?
    };

    let base_url = if let Some(raw_url) = request.base_url.as_deref() {
        if catalog.is_some() {
            existing
                .as_ref()
                .and_then(|e| e.base_url.clone())
                .or_else(|| catalog.as_ref().map(|c| c.base_url.to_string()))
        } else {
            Some(normalize_base_url(raw_url).map_err(anyhow::Error::msg)?)
        }
    } else {
        existing
            .as_ref()
            .and_then(|entry| entry.base_url.clone())
            .or_else(|| catalog.as_ref().map(|entry| entry.base_url.to_string()))
    };
    if catalog.is_none() && base_url.as_deref().is_none_or(str::is_empty) {
        anyhow::bail!("base_url is required for custom providers");
    }

    let api_key_env = existing
        .as_ref()
        .and_then(|entry| entry.api_key_env.clone())
        .or_else(|| catalog.as_ref().map(|entry| entry.api_key_env.to_string()))
        .unwrap_or_else(|| {
            if catalog.is_some() { default_env(kind).to_string() } else { custom_api_key_env(&request.provider) }
        });

    let require_api_key = if catalog.is_some() {
        true
    } else {
        request.require_api_key.unwrap_or_else(|| existing.as_ref().is_none_or(|e| e.require_api_key))
    };

    let mut models = existing.as_ref().map(|entry| entry.models.clone()).unwrap_or_default();
    let mut default_model = existing.as_ref().and_then(|entry| entry.default_model.clone());
    let mut cfg = crate::load_config(home)?;
    let mut dirty = false;

    if let Some(added) = request.add_model.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        validate_model(added).map_err(anyhow::Error::msg)?;
        let protocol = match kind {
            ProviderKind::Anthropic => aggregator::ModelProtocol::Messages,
            _ => aggregator::ModelProtocol::Chat,
        };
        models.entry(added.to_string()).or_insert_with(|| ModelOverride {
            protocol,
            options: Default::default(),
            extra_body: BTreeMap::new(),
            compatibility: BTreeMap::new(),
        });
        let opts = cfg.model.options_mut(&request.provider, added);
        if opts.enabled.is_none() {
            opts.enabled = Some(true);
            dirty = true;
        }
        if default_model.is_none() {
            default_model = Some(added.to_string());
        }
    }

    if let Some(removed) = request.remove_model.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        models.remove(removed);
        if default_model.as_deref() == Some(removed) {
            default_model = models.keys().next().cloned();
        }
        if let Some(provider_overrides) = cfg.model.overrides.get_mut(&request.provider)
            && provider_overrides.remove(removed).is_some()
        {
            if provider_overrides.is_empty() {
                cfg.model.overrides.remove(&request.provider);
            }
            dirty = true;
        }
    }

    if let Some(protocol_raw) = request.model_protocol.as_deref() {
        validate_model(&request.model).map_err(anyhow::Error::msg)?;
        let protocol_raw = protocol_raw.trim();
        if protocol_raw.is_empty() {
            if let Some(entry) = models.get(&request.model)
                && entry.options == Default::default()
                && entry.extra_body.is_empty()
                && entry.compatibility.is_empty()
            {
                models.remove(&request.model);
            }
        } else {
            let protocol = match protocol_raw {
                "chat" => aggregator::ModelProtocol::Chat,
                "messages" => aggregator::ModelProtocol::Messages,
                other => anyhow::bail!("unsupported model protocol: {other}"),
            };
            models.entry(request.model.clone()).and_modify(|item| item.protocol = protocol).or_insert_with(|| {
                ModelOverride {
                    protocol,
                    options: Default::default(),
                    extra_body: BTreeMap::new(),
                    compatibility: BTreeMap::new(),
                }
            });
        }
    }

    let updating_default =
        !request.model.is_empty() && request.model_protocol.is_none() && request.set_default.unwrap_or(true);
    let has_new_key = request.api_key.as_deref().is_some_and(|s| !s.trim().is_empty());

    if !request.model.is_empty() && request.model_protocol.is_none() {
        validate_model(&request.model).map_err(anyhow::Error::msg)?;
        if updating_default && !cfg.model.enabled(&request.provider, &request.model, kind != ProviderKind::Aggregator) {
            anyhow::bail!("enable the model before making it the default");
        }
        default_model = Some(request.model.clone());
    }

    if request.provider == "openai" && (has_new_key || updating_default) {
        crate::oauth::check_selection(home, &request.model, has_new_key)?;
    }

    if dirty {
        crate::write_config(home, &cfg)?;
    }

    let mut preset_cfg = load_preset_config(home)?;
    if !config_toml_ids.contains(&request.provider) {
        preset_cfg.providers.insert(
            request.provider.clone(),
            ProviderEntryConfig {
                kind,
                preset: existing
                    .as_ref()
                    .and_then(|entry| entry.preset.clone())
                    .or_else(|| (catalog.is_some() && kind == ProviderKind::Aggregator).then(|| "commandcode".into())),
                models,
                base_url,
                api_key_env: Some(api_key_env.clone()),
                default_model,
                require_api_key,
            },
        );
    }
    for name in &config_toml_ids {
        preset_cfg.providers.remove(name);
    }
    if updating_default {
        preset_cfg.default = Some(format!("{}/{}", request.provider, request.model));
    }
    let text = toml::to_string_pretty(&preset_cfg)?;
    crate::write_private_file(&home.join(PROVIDERS_CONFIG_FILE), &text)?;

    if has_new_key {
        if let Some(key) = request.api_key.as_deref().map(str::trim).filter(|key| !key.is_empty()) {
            let mut keys = load_api_keys(home)?;
            keys.insert(api_key_env, key.to_string());
            write_api_keys(home, &keys)?;
        }
    } else if request.clear_api_key {
        let mut keys = load_api_keys(home)?;
        if keys.remove(&api_key_env).is_some() {
            write_api_keys(home, &keys)?;
        }
    }
    provider_settings(home)
}

/// Remove a UI-managed custom provider, its stored key, and any cached model list.
pub fn delete_provider(home: &Path, id: &str) -> anyhow::Result<ProviderSettings> {
    if !is_valid_provider_id(id) {
        anyhow::bail!("invalid provider id: {id}");
    }
    if catalog_entry(id).is_some() {
        anyhow::bail!("built-in provider {id} cannot be deleted");
    }
    if config_toml_provider_ids(home).contains(id) {
        anyhow::bail!("provider {id} is defined in config.toml and must be removed there");
    }
    let mut cfg = load_preset_config(home)?;
    let Some(removed) = cfg.providers.remove(id) else {
        anyhow::bail!("unknown provider: {id}");
    };
    let prefix = format!("{id}/");
    if cfg.default.as_deref().is_some_and(|spec| spec.starts_with(&prefix)) {
        cfg.default = None;
    }
    let text = toml::to_string_pretty(&cfg)?;
    crate::write_private_file(&home.join(PROVIDERS_CONFIG_FILE), &text)?;

    let env_name = removed.api_key_env.unwrap_or_else(|| custom_api_key_env(id));
    let mut keys = load_api_keys(home)?;
    if keys.remove(&env_name).is_some() {
        write_api_keys(home, &keys)?;
    }

    let cache_path = kith_paths::model_cache(&kith_paths::data(home).join(kith_paths::MODELS), id);
    let _ = std::fs::remove_file(cache_path);

    let mut cfg = crate::load_config(home)?;
    let mut dirty = false;
    if cfg.model.default.as_deref().is_some_and(|spec| spec.starts_with(&prefix)) {
        cfg.model.default = None;
        dirty = true;
    }
    if cfg.model.classifier_model.as_deref().is_some_and(|spec| spec.starts_with(&prefix)) {
        cfg.model.classifier_model = None;
        dirty = true;
    }
    if cfg.model.overrides.remove(id).is_some() {
        dirty = true;
    }
    if cfg.model.thinking.remove(id).is_some() {
        dirty = true;
    }
    if dirty {
        crate::write_config(home, &cfg)?;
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
    if !is_valid_provider_id(&request.provider) {
        return Err(format!("invalid provider id: {}", request.provider));
    }
    let mut cfg = load_editable_config(home).map_err(|err| err.to_string())?;
    let owner_config = crate::load_config(home).map_err(|err| err.to_string())?;
    let existing = cfg.providers.get(&request.provider).cloned();
    let catalog = catalog_entry(&request.provider);
    let kind = if let Some(raw) = request.kind.as_deref() {
        if let Some(c) = &catalog { c.kind } else { parse_kind(raw).map_err(|err| err.to_string())? }
    } else {
        existing
            .as_ref()
            .map(|entry| entry.kind)
            .or_else(|| catalog.as_ref().map(|entry| entry.kind))
            .ok_or_else(|| format!("unknown provider: {}", request.provider))?
    };
    let api_key_env = existing
        .as_ref()
        .and_then(|entry| entry.api_key_env.clone())
        .or_else(|| catalog.as_ref().map(|entry| entry.api_key_env.to_string()))
        .unwrap_or_else(|| {
            if catalog.is_some() { default_env(kind).to_string() } else { custom_api_key_env(&request.provider) }
        });
    let base_url = if let Some(raw) = request.base_url.as_deref() {
        if catalog.is_some() {
            existing
                .as_ref()
                .and_then(|e| e.base_url.clone())
                .or_else(|| catalog.as_ref().map(|c| c.base_url.to_string()))
        } else {
            Some(normalize_base_url(raw).map_err(|err| err.to_string())?)
        }
    } else {
        existing
            .as_ref()
            .and_then(|entry| entry.base_url.clone())
            .or_else(|| catalog.as_ref().map(|entry| entry.base_url.to_string()))
    };
    let require_api_key = if catalog.is_some() {
        true
    } else {
        request.require_api_key.unwrap_or_else(|| existing.as_ref().is_none_or(|e| e.require_api_key))
    };

    let stored = load_api_keys(home).map_err(|err| err.to_string())?;
    let override_key = request.api_key.as_deref().map(str::trim).filter(|key| !key.is_empty()).map(str::to_string);
    let effective_key =
        override_key.clone().or_else(|| std::env::var(&api_key_env).ok()).or_else(|| stored.get(&api_key_env).cloned());

    let model = if !request.model.is_empty() {
        validate_model(&request.model)?;
        request.model.clone()
    } else {
        let prefs = crate::load_config(home).map_err(|err| err.to_string())?.model;
        let models = models_for_entry(home, &request.provider, kind, catalog.is_none(), existing.as_ref(), &prefs);
        models
            .iter()
            .find(|m| prefs.enabled(&request.provider, &m.id, kind != ProviderKind::Aggregator))
            .or_else(|| models.first())
            .map(|m| m.id.clone())
            .or_else(|| existing.as_ref().and_then(|e| e.default_model.clone()))
            .unwrap_or_default()
    };

    if model.is_empty() {
        if matches!(kind, ProviderKind::OpenaiCompat | ProviderKind::Aggregator)
            && let Some(base) = base_url.as_deref()
        {
            let url = format!("{}/models", base.trim_end_matches('/'));
            let client = kith_core::provider::registry::provider_http_client(owner_config.proxy_url.as_deref())
                .map_err(|err| err.to_string())?;
            let mut req = client.get(&url).timeout(Duration::from_secs(10));
            if let Some(key) = effective_key.as_deref().filter(|k| !k.trim().is_empty()) {
                req = req.bearer_auth(key);
            } else if require_api_key {
                return Err(format!("missing API key ({api_key_env})"));
            }
            let response = req.send().await.map_err(|_| "provider request failed".to_string())?;
            if response.status().is_success() {
                return Ok(());
            }
            return Err(format!("HTTP {}", response.status().as_u16()));
        }
        return Err("add or enable a model to test this provider".into());
    }

    cfg.providers.insert(
        request.provider.clone(),
        ProviderEntryConfig {
            kind,
            preset: existing
                .as_ref()
                .and_then(|entry| entry.preset.clone())
                .or_else(|| (catalog.is_some() && kind == ProviderKind::Aggregator).then(|| "commandcode".into())),
            models: existing.as_ref().map(|entry| entry.models.clone()).unwrap_or_default(),
            base_url,
            api_key_env: Some(api_key_env.clone()),
            default_model: Some(model.clone()),
            require_api_key,
        },
    );
    cfg.default = Some(format!("{}/{}", request.provider, model));
    let registry = ProviderRegistry::from_config_with_env_cache_and_proxy(
        &cfg,
        move |name| {
            if name == api_key_env
                && let Some(key) = &override_key
            {
                return Some(key.clone());
            }
            std::env::var(name).ok().or_else(|| stored.get(name).cloned())
        },
        Some(&kith_paths::data(home).join(kith_paths::MODELS)),
        owner_config.proxy_url.as_deref(),
    )
    .map_err(|err| err.to_string())?;
    let (provider, model, _) =
        registry.resolve(Some(&format!("{}/{}", request.provider, model))).map_err(|err| err.to_string())?;
    let response = tokio::time::timeout(Duration::from_secs(15), first_event(provider, model)).await;
    match response {
        Ok(Ok(())) => Ok(()),
        Ok(Err(err)) => Err(err.to_string()),
        Err(_) => Err("connection test timed out".into()),
    }
}

async fn first_event(provider: std::sync::Arc<dyn Provider>, model: String) -> Result<(), ProviderError> {
    use futures::StreamExt as _;
    let thinking = kith_core::provider::cheapest_thinking_for(provider.as_ref(), &model);
    let request = ChatRequest {
        model,
        system: "You are a connection test.".into(),
        messages: vec![Message::user_text("Reply with OK.")],
        tools: Vec::new(),
        max_tokens: 8,
        temperature: None,
        thinking,
        end_user: None,
        session_id: None,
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
    fn registry_reload_reads_current_proxy_and_hides_invalid_credentials() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join(PROVIDERS_CONFIG_FILE), "").unwrap();
        let mut config =
            kith_protocol::config::Config { proxy_url: Some("http://127.0.0.1:1234".into()), ..Default::default() };
        crate::write_config(home.path(), &config).unwrap();
        assert!(crate::load_provider_registry(home.path()).is_ok());
        std::fs::write(home.path().join("config.toml"), "proxy_url = 'ftp://user:secret@host'\n").unwrap();
        let error = crate::load_provider_registry(home.path()).err().unwrap().to_string();
        assert!(!error.contains("secret"));
        config.proxy_url = None;
        crate::write_config(home.path(), &config).unwrap();
        assert!(crate::load_provider_registry(home.path()).is_ok());
    }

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
                ..Default::default()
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
        let unknown = SaveProviderRequest { provider: "nope".into(), model: "m".into(), ..Default::default() };
        assert!(save_provider(home.path(), unknown).is_err());
        let bad_model =
            SaveProviderRequest { provider: "deepseek".into(), model: "bad model".into(), ..Default::default() };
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
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(settings.default.as_deref(), Some("deepseek/deepseek/deepseek-v4-flash"));
        let registry = crate::load_provider_registry(home.path()).unwrap();
        let (provider, model, canonical) = registry.resolve(None).unwrap();
        assert_eq!(provider.id(), "deepseek");
        assert_eq!(model, "deepseek/deepseek-v4-flash");
        assert_eq!(canonical, "deepseek/deepseek/deepseek-v4-flash");

        for model in ["/model", "model/", "model with spaces", " model", "model\t"] {
            let request =
                SaveProviderRequest { provider: "deepseek".into(), model: model.into(), ..Default::default() };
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
        std::fs::create_dir_all(home.path().join("data/cache/models")).unwrap();
        std::fs::write(
            home.path().join("data/cache/models/commandcode.json"),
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
        let req = SaveProviderRequest { provider: "commandcode".into(), model: id.into(), ..Default::default() };
        assert!(save_provider(home.path(), req.clone()).is_err());
        let mut cfg = crate::load_config(home.path()).unwrap();
        let opts = cfg.model.options_mut("commandcode", id);
        opts.enabled = Some(true);
        opts.reasoning = Some(ReasoningOverride::Enabled(true));
        crate::write_config(home.path(), &cfg).unwrap();
        save_provider(home.path(), req).unwrap();
        let updated = read();
        assert_eq!(updated.context_window, 12345);
        assert!(matches!(updated.capabilities.reasoning, Capability::Supported { source: Source::User, .. }));
        assert_eq!(updated.detected_capabilities.reasoning, Capability::Unsupported { source: Source::Api });
    }

    #[test]
    fn custom_provider_and_model_settings_survive_config_save() {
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
        let cfg = crate::load_config(home.path()).unwrap();
        crate::write_config(home.path(), &cfg).unwrap();
        let saved = load_editable_config(home.path()).unwrap();
        let provider = &saved.providers["local"];
        assert_eq!(provider.base_url.as_deref(), Some("http://localhost:8000/v1"));
        let mut body = serde_json::json!({"max_tokens":100});
        provider.models["vendor/name"].apply_body(&mut body);
        assert_eq!(body, serde_json::json!({"max_completion_tokens":100,"store":false}));
        assert_eq!(crate::load_config(home.path()).unwrap().model, cfg.model);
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
        let mut config = kith_protocol::config::Config::default();
        config.model.options_mut("commandcode", "vendor/model").enabled = Some(true);
        crate::write_config(home.path(), &config).unwrap();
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
                ..Default::default()
            },
        )
        .unwrap();
        let text = std::fs::read_to_string(home.path().join(PROVIDERS_CONFIG_FILE)).unwrap();
        assert!(!text.contains("private-test-key"));
        let cfg = ProvidersConfig::from_toml(&text).unwrap();
        assert_eq!(cfg.providers["commandcode"].models["vendor/model"].protocol, aggregator::ModelProtocol::Messages);
        assert!(crate::load_provider_registry(home.path()).is_ok());
    }

    #[test]
    fn saving_key_without_model_does_not_require_enabled_model_or_change_default() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join(PROVIDERS_CONFIG_FILE), "").unwrap();
        save_provider(
            home.path(),
            SaveProviderRequest {
                provider: "deepseek".into(),
                model: "deepseek-flash".into(),
                api_key: Some("ds-key".into()),
                ..Default::default()
            },
        )
        .unwrap();

        let settings = save_provider(
            home.path(),
            SaveProviderRequest {
                provider: "commandcode".into(),
                api_key: Some("cc-key".into()),
                set_default: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(settings.default.as_deref(), Some("deepseek/deepseek-flash"));
        let cc = settings.providers.iter().find(|p| p.id == "commandcode").unwrap();
        assert!(cc.has_key);
        assert!(cc.has_stored_key);

        let cleared = save_provider(
            home.path(),
            SaveProviderRequest {
                provider: "commandcode".into(),
                clear_api_key: true,
                set_default: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
        let cc = cleared.providers.iter().find(|p| p.id == "commandcode").unwrap();
        assert!(!cc.has_stored_key);
    }

    #[test]
    fn custom_provider_crud_and_custom_models_work() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join(PROVIDERS_CONFIG_FILE), "").unwrap();

        let created = save_provider(
            home.path(),
            SaveProviderRequest {
                provider: "my-relay".into(),
                kind: Some("openai_compat".into()),
                base_url: Some("https://relay.example.com/v1/".into()),
                api_key: Some("relay-secret".into()),
                require_api_key: Some(true),
                set_default: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
        let relay = created.providers.iter().find(|p| p.id == "my-relay").unwrap();
        assert!(relay.custom);
        assert!(relay.editable);
        assert!(relay.has_key);
        assert!(relay.has_stored_key);
        assert!(relay.supports_discovery);
        assert_eq!(relay.base_url, "https://relay.example.com/v1");

        let with_model = save_provider(
            home.path(),
            SaveProviderRequest {
                provider: "my-relay".into(),
                add_model: Some("vendor/custom-1".into()),
                set_default: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
        let relay = with_model.providers.iter().find(|p| p.id == "my-relay").unwrap();
        let model = relay.models.iter().find(|m| m.id == "vendor/custom-1").unwrap();
        assert!(model.custom);
        assert!(crate::load_config(home.path()).unwrap().model.enabled("my-relay", "vendor/custom-1", false));

        let with_protocol = save_provider(
            home.path(),
            SaveProviderRequest {
                provider: "my-relay".into(),
                model: "vendor/custom-1".into(),
                model_protocol: Some("messages".into()),
                set_default: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
        let relay = with_protocol.providers.iter().find(|p| p.id == "my-relay").unwrap();
        assert_eq!(relay.models[0].protocol.as_deref(), Some("messages"));

        let removed_model = save_provider(
            home.path(),
            SaveProviderRequest {
                provider: "my-relay".into(),
                remove_model: Some("vendor/custom-1".into()),
                set_default: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
        let relay = removed_model.providers.iter().find(|p| p.id == "my-relay").unwrap();
        assert!(relay.models.is_empty());

        let after_delete = delete_provider(home.path(), "my-relay").unwrap();
        assert!(!after_delete.providers.iter().any(|p| p.id == "my-relay"));
        assert!(delete_provider(home.path(), "deepseek").is_err());
    }
}
