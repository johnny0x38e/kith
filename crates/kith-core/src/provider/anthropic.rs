//! Anthropic Messages API provider (`/v1/messages`, streaming SSE, tools, extended thinking with
//! signature and `redacted_thinking` replay).

pub mod request;
pub mod stream;

use super::retry::parse_retry_after;
use super::sse::SseParser;
use super::{ChatRequest, ModelInfo, Provider, ProviderError, ProviderStream};
use async_trait::async_trait;
use futures::{Stream, StreamExt};
use serde_json::Value;
use std::collections::VecDeque;
use std::fmt;
use std::pin::Pin;
use std::time::SystemTime;

pub const PROVIDER_ID: &str = "anthropic";
pub const BASE_URL: &str = "https://api.anthropic.com";
pub const API_KEY_ENV: &str = "ANTHROPIC_API_KEY";
pub const BASE_URL_ENV: &str = "ANTHROPIC_BASE_URL";
pub const ANTHROPIC_VERSION: &str = "2023-06-01";
pub const MODEL_SONNET: &str = "claude-sonnet-4-5";
pub const MODEL_OPUS: &str = "claude-opus-4-5";
pub const MODEL_HAIKU: &str = "claude-haiku-4-5";

pub fn models() -> Vec<ModelInfo> {
    [MODEL_SONNET, MODEL_OPUS, MODEL_HAIKU].into_iter().map(|id| super::catalog::lookup(PROVIDER_ID, id).info).collect()
}

#[derive(Clone)]
pub struct AnthropicConfig {
    pub id: String,
    pub base_url: String,
    pub api_key: String,
    pub api_version: String,
    pub bearer_auth: bool,
    pub models: Vec<ModelInfo>,
}

impl fmt::Debug for AnthropicConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnthropicConfig")
            .field("id", &self.id)
            .field("base_url", &self.base_url)
            .field("api_key", &"<redacted>")
            .field("api_version", &self.api_version)
            .field("bearer_auth", &self.bearer_auth)
            .field("models", &self.models)
            .finish()
    }
}

pub fn config(api_key: String, base_url: Option<String>) -> AnthropicConfig {
    AnthropicConfig {
        id: PROVIDER_ID.into(),
        base_url: base_url.unwrap_or_else(|| BASE_URL.into()),
        api_key,
        api_version: ANTHROPIC_VERSION.into(),
        bearer_auth: false,
        models: models(),
    }
}

pub fn from_env() -> Result<AnthropicProvider, ProviderError> {
    from_values(std::env::var(API_KEY_ENV).ok(), std::env::var(BASE_URL_ENV).ok())
}

pub fn from_values(api_key: Option<String>, base_url: Option<String>) -> Result<AnthropicProvider, ProviderError> {
    let key = api_key
        .filter(|k| !k.trim().is_empty())
        .ok_or_else(|| ProviderError::Auth(format!("{API_KEY_ENV} is not set")))?;
    let base = base_url.filter(|b| !b.trim().is_empty());
    Ok(AnthropicProvider::new(config(key.trim().to_string(), base)))
}

pub struct AnthropicProvider {
    cfg: AnthropicConfig,
    client: reqwest::Client,
    options: std::collections::BTreeMap<String, super::registry::ModelOverride>,
    headers: Vec<(String, String)>,
    session_id_header: Option<String>,
}

impl AnthropicProvider {
    pub fn new(cfg: AnthropicConfig) -> Self {
        Self {
            cfg,
            client: reqwest::Client::new(),
            headers: Vec::new(),
            session_id_header: None,
            options: Default::default(),
        }
    }

    pub fn with_client(cfg: AnthropicConfig, client: reqwest::Client) -> Self {
        Self { cfg, client, headers: Vec::new(), session_id_header: None, options: Default::default() }
    }

    pub fn with_options(mut self, options: std::collections::BTreeMap<String, super::registry::ModelOverride>) -> Self {
        self.options = options;
        self
    }

    pub fn with_headers(mut self, headers: Vec<(String, String)>) -> Self {
        self.headers = headers;
        self
    }

    pub fn with_session_id_header(mut self, header: Option<String>) -> Self {
        self.session_id_header = header;
        self
    }

    pub fn with_bearer_auth(mut self, enabled: bool) -> Self {
        self.cfg.bearer_auth = enabled;
        self
    }

    fn endpoint(&self) -> String {
        format!("{}/v1/messages", self.cfg.base_url.trim_end_matches('/'))
    }
}

#[async_trait]
impl Provider for AnthropicProvider {
    fn id(&self) -> &str {
        &self.cfg.id
    }

    fn models(&self) -> Vec<ModelInfo> {
        let mut models = self.cfg.models.clone();
        for (id, opts) in &self.options {
            let mut item = super::catalog::lookup(&self.cfg.id, id);
            item.apply(&opts.options, kith_protocol::reasoning::Source::User);
            models.retain(|m| &m.id != id);
            models.push(item.info);
        }
        models
    }

    async fn stream(&self, req: ChatRequest) -> Result<ProviderStream, ProviderError> {
        let mut body = request::build_body(&req, &self.cfg.id);
        if let Some(opts) = self.options.get(&req.model) {
            opts.apply_body(&mut body);
        }
        let mut request = self
            .client
            .post(self.endpoint())
            .header("anthropic-version", &self.cfg.api_version)
            .header(reqwest::header::ACCEPT, "text/event-stream")
            .json(&body);
        request = if self.cfg.bearer_auth {
            request.bearer_auth(&self.cfg.api_key)
        } else {
            request.header("x-api-key", &self.cfg.api_key)
        };
        for (name, value) in &self.headers {
            request = request.header(name, value);
        }
        if let Some(header) = &self.session_id_header {
            request = request.header(header, super::resolve_session_id(req.session_id.as_deref()));
        }
        let resp = request.send().await.map_err(|_| ProviderError::Transport("provider request failed".into()))?;

        let status = resp.status();
        if !status.is_success() {
            let retry_after = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| parse_retry_after(s, SystemTime::now()))
                .map(|d| d.as_secs());
            let text = resp.text().await.unwrap_or_default();
            return Err(map_http_error(status.as_u16(), &text, retry_after));
        }

        let byte_stream = resp.bytes_stream().map(|r| r.map(|b| b.to_vec()).map_err(|e| e.to_string()));
        Ok(normalise_stream(Box::pin(byte_stream)))
    }
}

/// Glue any byte-chunk stream through [`SseParser`] and [`stream::StreamNormaliser`] (also used by
/// offline fixture tests).
pub fn normalise_stream(bytes: Pin<Box<dyn Stream<Item = Result<Vec<u8>, String>> + Send>>) -> ProviderStream {
    let state = (bytes, SseParser::new(), stream::StreamNormaliser::new(), VecDeque::new(), false);
    let out = futures::stream::unfold(state, |(mut bytes, mut sse, mut norm, mut pending, mut ended)| async move {
        loop {
            if let Some(ev) = pending.pop_front() {
                return Some((ev, (bytes, sse, norm, pending, ended)));
            }
            if ended {
                return None;
            }
            match bytes.next().await {
                Some(Ok(chunk)) => {
                    for data in sse.push(&chunk) {
                        match norm.push_data(&data) {
                            Ok(items) => pending.extend(items.into_iter().map(Ok)),
                            Err(err) => {
                                ended = true;
                                pending.push_back(Err(err));
                                break;
                            }
                        }
                    }
                }
                Some(Err(err)) => {
                    ended = true;
                    return Some((Err(ProviderError::Transport(err)), (bytes, sse, norm, pending, ended)));
                }
                None => {
                    ended = true;
                    let mut had_err = false;
                    for data in sse.finish() {
                        match norm.push_data(&data) {
                            Ok(items) => pending.extend(items.into_iter().map(Ok)),
                            Err(err) => {
                                pending.push_back(Err(err));
                                had_err = true;
                                break;
                            }
                        }
                    }
                    if !had_err {
                        match norm.finish() {
                            Ok(items) => pending.extend(items.into_iter().map(Ok)),
                            Err(err) => pending.push_back(Err(err)),
                        }
                    }
                }
            }
        }
    });
    Box::pin(out)
}

pub fn map_http_error(status: u16, body: &str, retry_after: Option<u64>) -> ProviderError {
    let msg = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v.pointer("/error/message").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| body.trim().to_string());
    let detail = if msg.is_empty() { format!("HTTP {status}") } else { format!("HTTP {status}: {msg}") };

    match status {
        401 | 403 => ProviderError::Auth(detail),
        429 => ProviderError::RateLimited(retry_after),
        500..=599 => ProviderError::Transport(detail),
        400 => {
            let lower = msg.to_ascii_lowercase();
            if lower.contains("prompt is too long")
                || lower.contains("context length")
                || (lower.contains("context") && lower.contains("exceed"))
            {
                ProviderError::ContextOverflow
            } else {
                ProviderError::Other(detail)
            }
        }
        _ => ProviderError::Other(detail),
    }
}
