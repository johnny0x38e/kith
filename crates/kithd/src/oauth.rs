//! Provider sign-in lives in the daemon. Clients receive only the initial URL and account metadata.
mod flow;
mod proxy;
mod routes;
#[cfg(test)]
mod tests;
pub(crate) use routes::{LoginSlot, begin, finish, logout};

use anyhow::{Context, Result, bail, ensure};
use kith_core::provider::{ChatRequest, ModelInfo, Provider, ProviderError, ProviderStream, catalog, responses};
use kith_protocol::provider::{ProviderModelInfo, ProviderSettings};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const AUTH: &str = "https://auth.openai.com";
const RESOURCE: &str = "https://api.openai.com/v1";
const FILE: &str = kith_paths::OPENAI;
const DIRECT: &str = "chatgpt.tokens.use.direct";

#[cfg(test)]
fn client() -> Result<Client> {
    Ok(Client::builder().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(25)).build()?)
}

#[derive(Serialize, Deserialize)]
struct Registration {
    host: String,
    client_id: Option<String>,
    subject: Option<String>,
}

impl Registration {
    fn new() -> Self {
        Self { host: format!("urn:uuid:{}", uuid::Uuid::new_v4()), client_id: None, subject: None }
    }
}

#[derive(Serialize, Deserialize)]
struct Account {
    use_plan: bool,
    registration: Registration,
    email: Option<String>,
    tokens: Option<Credentials>,
    #[serde(skip)]
    models: Vec<PlanModel>,
}

#[derive(Serialize, Deserialize)]
struct PlanModel {
    slug: String,
    #[serde(default)]
    display_name: String,
    visibility: String,
    context_window: Option<u32>,
    supported_reasoning_levels: Option<Vec<serde_json::Value>>,
    default_reasoning_level: Option<String>,
}

impl PlanModel {
    fn info(&self) -> ModelInfo {
        use kith_protocol::reasoning::{Efforts, ModelOptions, Reasoning, ReasoningOverride, Source};
        let mut model = catalog::lookup("openai", &self.slug);
        let mut opts = ModelOptions { context_window: self.context_window, ..Default::default() };
        if let Some(levels) = &self.supported_reasoning_levels {
            let known: Vec<_> = levels
                .iter()
                .filter_map(|v| serde_json::from_value(v.get("effort").unwrap_or(v).clone()).ok())
                .collect();
            let default = self
                .default_reasoning_level
                .as_ref()
                .and_then(|s| serde_json::from_value(serde_json::json!(s)).ok())
                .filter(|d| known.contains(d));
            opts.reasoning = Some(if known.is_empty() {
                ReasoningOverride::Enabled(false)
            } else {
                ReasoningOverride::Description(Reasoning::Effort { levels: Efforts::List(known), default })
            });
        }
        model.apply(&opts, Source::Api);
        model.info
    }
}

fn request_error(operation: &str, error: &reqwest::Error) -> anyhow::Error {
    let reason = if error.is_timeout() {
        "timed out"
    } else if error.is_connect() {
        "could not connect"
    } else {
        "request failed"
    };
    anyhow::anyhow!("ChatGPT {operation} {reason}")
}

async fn api_models(http: &Client, token: &str, endpoint: &str) -> Result<Vec<PlanModel>> {
    #[derive(Deserialize)]
    struct List {
        models: Vec<PlanModel>,
    }
    let response = http.get(endpoint).bearer_auth(token).send().await.map_err(|e| request_error("model", &e))?;
    let status = response.status();
    ensure!(status.is_success(), "ChatGPT model endpoint returned {status}");
    let mut models =
        response.json::<List>().await.map_err(|_| anyhow::anyhow!("invalid ChatGPT model response"))?.models;
    models.retain(|m| m.visibility == "list" && kith_protocol::provider::is_valid_model_id(&m.slug));
    ensure!(!models.is_empty(), "no available ChatGPT models");
    Ok(models)
}

#[derive(Serialize, Deserialize)]
struct Credentials {
    access_token: String,
    refresh_token: String,
    id_token: String,
    scope: String,
    expires_at: u64,
}

#[derive(Deserialize)]
struct TokenReply {
    access_token: String,
    refresh_token: String,
    id_token: Option<String>,
    scope: Option<String>,
    expires_in: u64,
    token_type: String,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

impl Credentials {
    fn from_reply(reply: TokenReply, previous: Option<&Self>) -> Result<Self> {
        let scope = reply.scope.or_else(|| previous.map(|t| t.scope.clone())).context("missing OAuth scopes")?;
        ensure!(scope.split_ascii_whitespace().any(|s| s == DIRECT), "ChatGPT plan access was not granted");
        ensure!(
            reply.token_type.eq_ignore_ascii_case("bearer")
                && !reply.access_token.is_empty()
                && !reply.refresh_token.is_empty()
                && reply.expires_in > 0,
            "invalid OAuth credentials"
        );
        let id_token = reply.id_token.or_else(|| previous.map(|t| t.id_token.clone())).context("missing identity")?;
        Ok(Self {
            access_token: reply.access_token,
            refresh_token: reply.refresh_token,
            id_token,
            scope,
            expires_at: now().checked_add(reply.expires_in).context("invalid expiry")?,
        })
    }
}

#[derive(Debug, thiserror::Error)]
#[error("authorization expired; sign in again")]
struct Expired;

async fn token_request(http: &Client, url: &str, form: &[(&str, &str)]) -> Result<TokenReply> {
    let response = http.post(url).form(form).send().await.map_err(|e| request_error("token", &e))?;
    if !response.status().is_success() {
        let status = response.status();
        if status.is_client_error() {
            let data = response.json::<serde_json::Value>().await.unwrap_or_default();
            if matches!(
                data["error"].as_str().or_else(|| data["error"]["code"].as_str()),
                Some(
                    "invalid_grant"
                        | "invalid_refresh_token"
                        | "token_expired"
                        | "refresh_token_expired"
                        | "refresh_token_invalidated"
                        | "refresh_token_reused"
                )
            ) {
                return Err(Expired.into());
            }
        }
        bail!("OAuth token endpoint returned {status}");
    }
    response.json().await.map_err(|_| anyhow::anyhow!("invalid ChatGPT token response"))
}

#[derive(Deserialize)]
struct SavedAccount {
    #[serde(flatten)]
    account: Account,
    models_digest: String,
}

fn model_digest(bytes: &[u8]) -> String {
    use sha2::{Digest as _, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

fn load(home: &Path) -> Result<Option<Account>> {
    let bytes = match std::fs::read(home.join(FILE)) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    let SavedAccount { mut account, models_digest } = serde_json::from_slice(&bytes)?;
    // A cache from another login or an interrupted write must never supply this account's model list.
    if account.tokens.is_some()
        && let Ok(bytes) = std::fs::read(kith_paths::data(home).join(kith_paths::OPENAI_MODELS))
        && model_digest(&bytes) == models_digest
    {
        account.models = serde_json::from_slice(&bytes).unwrap_or_default();
    }
    Ok(Some(account))
}

fn save(home: &Path, account: &Account) -> Result<()> {
    let path = kith_paths::oauth(home, "openai")?;
    kith_paths::ensure_credentials(home, &path)?;
    let models = serde_json::to_string(&account.models)?;
    let mut record = serde_json::to_value(account)?;
    record["models_digest"] = serde_json::Value::String(model_digest(models.as_bytes()));
    crate::write_private_file(&path, &serde_json::to_string(&record)?)?;
    let cache = kith_paths::data(home).join(kith_paths::OPENAI_MODELS);
    if account.tokens.is_none() {
        let _ = std::fs::remove_file(cache);
    } else if let Err(error) = crate::write_private_file(&cache, &models) {
        tracing::warn!(%error, "cannot cache ChatGPT models");
    }
    Ok(())
}

fn open_lock(home: &Path) -> Result<File> {
    let path = kith_paths::oauth_lock(home, "openai")?;
    kith_paths::ensure_parent(&path)?;
    Ok(File::options().write(true).create(true).truncate(false).open(path)?)
}

async fn lock(home: &Path) -> Result<File> {
    std::fs::create_dir_all(home)?;
    let file = open_lock(home)?;
    for _ in 0..600 {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::WouldBlock) => tokio::time::sleep(Duration::from_millis(50)).await,
            Err(err) => return Err(err.into()),
        }
    }
    bail!("ChatGPT credentials busy")
}

async fn access(home: &Path, http: &Client, url: &str) -> Result<String> {
    access_inner(home, http, url, false).await.map(|(token, _)| token)
}

async fn access_inner(home: &Path, http: &Client, url: &str, force_refresh: bool) -> Result<(String, bool)> {
    let _guard = lock(home).await?;
    let mut account = load(home)?.context("sign in with ChatGPT")?;
    let current = account.tokens.as_ref().context("sign in with ChatGPT")?;
    if !force_refresh && current.expires_at > now() + 60 {
        return Ok((current.access_token.clone(), false));
    }
    let client_id = account.registration.client_id.as_deref().context("missing OAuth registration")?;
    let reply = token_request(
        http,
        url,
        &[
            ("grant_type", "refresh_token"),
            ("resource", RESOURCE),
            ("client_id", client_id),
            ("refresh_token", &current.refresh_token),
        ],
    )
    .await;
    let new = match reply {
        Ok(reply) => Credentials::from_reply(reply, Some(current)),
        Err(err) if err.is::<Expired>() => Err(err),
        Err(err) => return Err(err),
    };
    let tokens = match new {
        Ok(tokens) => tokens,
        Err(err) => {
            account.tokens = None;
            save(home, &account)?;
            return Err(err);
        }
    };
    let access = tokens.access_token.clone();
    account.tokens = Some(tokens);
    save(home, &account)?;
    Ok((access, true))
}

async fn refresh_models_from(home: &Path, http: &Client, token_url: &str, models_url: &str) -> Result<bool> {
    let Some(account) = load(home)? else { return Ok(false) };
    if !account.use_plan || account.tokens.is_none() {
        return Ok(false);
    }
    let token = access(home, http, token_url).await?;
    let models = api_models(http, &token, models_url).await?;
    let _guard = lock(home).await?;
    let Some(mut account) = load(home)? else { return Ok(false) };
    if !account.use_plan || account.tokens.is_none() {
        return Ok(false);
    }
    account.models = models;
    save(home, &account)?;
    Ok(true)
}

pub(crate) async fn refresh_models(home: &Path) -> Result<bool> {
    let http = proxy::client(home, false)?;
    refresh_models_from(home, &http, &format!("{AUTH}/api/accounts/oauth/token"), &format!("{RESOURCE}/models")).await
}

async fn sign_out(home: &Path, http: &Client, url: &str) -> Result<bool> {
    sign_out_inner(home, Some(http), url).await
}

async fn sign_out_inner(home: &Path, http: Option<&Client>, url: &str) -> Result<bool> {
    let _guard = lock(home).await?;
    let Some(mut account) = load(home)? else { return Ok(true) };
    let mut confirmed = true;
    if let Some(tokens) = account.tokens.take() {
        confirmed = false;
        if let Some(http) = http {
            let id = account.registration.client_id.as_deref().context("missing client ID")?;
            for delay in [0, 250, 750] {
                tokio::time::sleep(Duration::from_millis(delay)).await;
                let result = http
                    .post(url)
                    .timeout(Duration::from_secs(5))
                    .form(&[
                        ("token", tokens.refresh_token.as_str()),
                        ("token_type_hint", "refresh_token"),
                        ("client_id", id),
                    ])
                    .send()
                    .await;
                if let Ok(resp) = result
                    && !resp.status().is_server_error()
                {
                    confirmed = resp.status() == reqwest::StatusCode::OK;
                    break;
                }
            }
        }
    }
    account.email = None;
    account.models.clear();
    save(home, &account)?;
    Ok(confirmed)
}

struct ChatGpt {
    home: PathBuf,
    models: Vec<ModelInfo>,
    http: Client,
}

impl ChatGpt {
    async fn send_responses(
        &self,
        req: &ChatRequest,
        token_url: &str,
        responses_url: &str,
    ) -> Result<ProviderStream, ProviderError> {
        if self.models.is_empty() {
            return Err(ProviderError::Auth(
                "ChatGPT session is signed out or expired. Sign in again or switch OpenAI to an API key in Settings."
                    .into(),
            ));
        }
        if !self.models.iter().any(|m| m.id == req.model) {
            return Err(ProviderError::Auth("Select an available ChatGPT model".into()));
        }
        let (mut token, mut refreshed) = access_inner(&self.home, &self.http, token_url, false)
            .await
            .map_err(|e| ProviderError::Auth(e.to_string()))?;
        let payload = responses::body(req);
        loop {
            let result = self
                .http
                .post(responses_url)
                .bearer_auth(&token)
                .json(&payload)
                .send()
                .await
                .map_err(|e| ProviderError::Transport(request_error("Responses", &e).to_string()))?;
            let status = result.status();
            match status.as_u16() {
                200 => return Ok(responses::stream(result.bytes_stream())),
                401 if !refreshed => {
                    let (next, _) = access_inner(&self.home, &self.http, token_url, true)
                        .await
                        .map_err(|e| ProviderError::Auth(e.to_string()))?;
                    token = next;
                    refreshed = true;
                }
                401 | 403 => {
                    return Err(ProviderError::Auth(
                        "ChatGPT denied access. Check the selected account and plan.".into(),
                    ));
                }
                429 => {
                    return Err(ProviderError::Other(
                        "ChatGPT usage limit reached. Check https://chatgpt.com/#settings/Usage".into(),
                    ));
                }
                400 => {
                    let data = result.json::<serde_json::Value>().await.unwrap_or_default();
                    if data["error"]["code"] == "context_length_exceeded" || data["code"] == "context_length_exceeded" {
                        return Err(ProviderError::ContextOverflow);
                    }
                    return Err(ProviderError::Other(format!("Responses HTTP {status}")));
                }
                500..=599 => return Err(ProviderError::Transport(format!("Responses HTTP {status}"))),
                _ => return Err(ProviderError::Other(format!("Responses HTTP {status}"))),
            }
        }
    }
}

#[async_trait::async_trait]
impl Provider for ChatGpt {
    fn id(&self) -> &str {
        "openai"
    }
    fn models(&self) -> Vec<ModelInfo> {
        self.models.clone()
    }
    async fn stream(&self, req: ChatRequest) -> Result<ProviderStream, ProviderError> {
        let http = proxy::client(&self.home, true).map_err(|e| ProviderError::Transport(e.to_string()))?;
        let current = Self { home: self.home.clone(), models: self.models.clone(), http };
        current
            .send_responses(&req, &format!("{AUTH}/api/accounts/oauth/token"), &format!("{RESOURCE}/responses"))
            .await
    }
}

pub(crate) fn check_selection(home: &Path, model: &str, key: bool) -> Result<()> {
    let Some(mut account) = load(home)? else { return Ok(()) };
    if !account.use_plan {
        return Ok(());
    }
    if account.tokens.is_some() {
        ensure!(!key, "Sign out of ChatGPT before switching to an API key");
        ensure!(
            model.is_empty() || account.models.iter().any(|m| m.slug == model),
            "Model unavailable on this ChatGPT account"
        );
    } else {
        let file = open_lock(home)?;
        file.try_lock().map_err(|_| anyhow::anyhow!("ChatGPT credentials busy"))?;
        account = load(home)?.context("missing registration")?;
        ensure!(account.tokens.is_none(), "ChatGPT sign-in changed while saving");
        ensure!(
            key || std::env::var("OPENAI_API_KEY").is_ok_and(|v| !v.is_empty())
                || crate::provider_config::load_api_keys(home)?.contains_key("OPENAI_API_KEY"),
            "Add an API key or sign in with ChatGPT"
        );
        account.use_plan = false;
        save(home, &account)?;
    }
    Ok(())
}

pub(crate) fn configure(
    home: &Path,
    cfg: &mut kith_core::provider::ProvidersConfig,
) -> Result<Option<Arc<dyn Provider>>> {
    let Some(account) = load(home)? else { return Ok(None) };
    if !account.use_plan {
        return Ok(None);
    }
    let active = account.tokens.is_some();
    let models: Vec<_> = account.models.iter().map(PlanModel::info).collect();
    let default = models.first().map(|m| m.id.clone()).unwrap_or_else(|| "signed-out".into());
    cfg.providers.insert(
        "openai".into(),
        kith_core::provider::ProviderEntryConfig {
            kind: kith_core::provider::ProviderKind::OpenaiCompat,
            preset: None,
            models: Default::default(),
            base_url: Some(RESOURCE.into()),
            api_key_env: None,
            default_model: Some(default.clone()),
            require_api_key: false,
        },
    );
    if cfg.default.is_none()
        || cfg
            .default
            .as_ref()
            .is_some_and(|s| s.starts_with("openai/") && !models.iter().any(|m| s == &format!("openai/{}", m.id)))
    {
        cfg.default = Some(format!("openai/{default}"));
    }
    let http = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .build()?;
    Ok(Some(Arc::new(ChatGpt { home: home.into(), models: if active { models } else { Vec::new() }, http })))
}

pub(crate) fn settings(home: &Path, settings: &mut ProviderSettings) -> Result<()> {
    let Some(account) = load(home)? else { return Ok(()) };
    if account.tokens.is_none() {
        return Ok(());
    }
    let prefs = crate::load_config(home)?.model;
    let option = settings.providers.iter_mut().find(|p| p.id == "openai").context("missing OpenAI provider")?;
    option.plan_account = Some(account.email.unwrap_or_else(|| "ChatGPT".into()));
    option.has_key = false;
    option.supports_discovery = true;
    option.base_url = RESOURCE.into();
    option.models = account
        .models
        .into_iter()
        .map(|m| {
            let mut entry = catalog::lookup("openai", &m.slug);
            entry.info = m.info();
            let default_context_window = entry.info.context_window;
            let default_max_output = entry.info.max_output;
            let detected_capabilities = entry.info.capabilities.clone();
            if let Some(opts) = prefs.overrides.get("openai").and_then(|items| items.get(&m.slug)) {
                entry.apply(opts, kith_protocol::reasoning::Source::User);
            }
            ProviderModelInfo {
                id: m.slug,
                display_name: Some(m.display_name).filter(|s| !s.is_empty()),
                protocol: Some("responses".into()),
                context_window: entry.info.context_window,
                max_output: entry.info.max_output,
                capabilities: entry.info.capabilities,
                custom: false,
                default_context_window,
                default_max_output,
                detected_capabilities,
            }
        })
        .collect();
    if !option.models.iter().any(|m| m.id == option.current_model)
        && let Some(first) = option.models.first()
    {
        option.current_model.clone_from(&first.id);
    }
    if settings.default.is_none() || settings.default.as_ref().is_some_and(|s| s.starts_with("openai/")) {
        option.selected = true;
        settings.default = Some(format!("openai/{}", option.current_model));
    }
    Ok(())
}
