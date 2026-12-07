//! Record and replay provider traffic for deterministic offline tests (K-033).
//!
//! * Default mode is [`CassetteMode::Replay`]: CI reads checked-in JSON cassettes from disk and
//!   never touches the network or requires an API key.
//! * Setting [`RECORD_ENV`] (`KITH_RECORD_PROVIDER=1`) switches [`CassetteProvider::from_env`]
//!   into [`CassetteMode::Record`], proxying to a live provider and persisting the scrubbed
//!   exchanges to disk.
//! * All secret material (API keys, `Authorization` / `x-api-key` headers, `Bearer ...` and
//!   `sk-...` tokens, sensitive query parameters, and any caller-supplied secret strings) is
//!   redacted before writing to disk.

use super::{ChatRequest, ModelInfo, Provider, ProviderError, ProviderEvent, ProviderStop, ProviderStream};
use async_trait::async_trait;
use futures::StreamExt;
use kith_protocol::event::Usage;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Environment variable enabling live recording when set to `1`, `true`, or `yes`.
pub const RECORD_ENV: &str = "KITH_RECORD_PROVIDER";

/// Current cassette schema version.
pub const CASSETTE_VERSION: u32 = 1;

const REDACTED: &str = "<REDACTED>";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CassetteMode {
    Replay,
    Record,
}

impl CassetteMode {
    pub fn from_env() -> Self {
        Self::from_env_value(std::env::var(RECORD_ENV).ok().as_deref())
    }

    pub fn from_env_value(val: Option<&str>) -> Self {
        match val.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some("1" | "true" | "yes" | "on") => Self::Record,
            _ => Self::Replay,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordedModelInfo {
    pub id: String,
    pub context_window: u32,
    pub max_output: u32,
    pub supports_tools: bool,
    pub supports_images: bool,
    pub supports_thinking: bool,
}

impl From<&ModelInfo> for RecordedModelInfo {
    fn from(m: &ModelInfo) -> Self {
        Self {
            id: m.id.clone(),
            context_window: m.context_window,
            max_output: m.max_output,
            supports_tools: m.supports_tools,
            supports_images: m.supports_images,
            supports_thinking: m.supports_thinking,
        }
    }
}

impl From<&RecordedModelInfo> for ModelInfo {
    fn from(m: &RecordedModelInfo) -> Self {
        Self {
            id: m.id.clone(),
            context_window: m.context_window,
            max_output: m.max_output,
            supports_tools: m.supports_tools,
            supports_images: m.supports_images,
            supports_thinking: m.supports_thinking,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordedStop {
    EndTurn,
    ToolUse,
    MaxTokens,
}

impl From<ProviderStop> for RecordedStop {
    fn from(s: ProviderStop) -> Self {
        match s {
            ProviderStop::EndTurn => Self::EndTurn,
            ProviderStop::ToolUse => Self::ToolUse,
            ProviderStop::MaxTokens => Self::MaxTokens,
        }
    }
}

impl From<RecordedStop> for ProviderStop {
    fn from(s: RecordedStop) -> Self {
        match s {
            RecordedStop::EndTurn => Self::EndTurn,
            RecordedStop::ToolUse => Self::ToolUse,
            RecordedStop::MaxTokens => Self::MaxTokens,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RecordedEvent {
    TextDelta { text: String },
    ThinkingDelta { text: String },
    ThinkingSignature { signature: String },
    ThinkingEncrypted { encrypted: String },
    ToolCall { id: String, name: String, input: Value },
    Usage { usage: Usage },
    Done { stop: RecordedStop },
}

impl From<&ProviderEvent> for RecordedEvent {
    fn from(e: &ProviderEvent) -> Self {
        match e {
            ProviderEvent::TextDelta(t) => Self::TextDelta { text: t.clone() },
            ProviderEvent::ThinkingDelta(t) => Self::ThinkingDelta { text: t.clone() },
            ProviderEvent::ThinkingSignature(s) => Self::ThinkingSignature { signature: s.clone() },
            ProviderEvent::ThinkingEncrypted(s) => Self::ThinkingEncrypted { encrypted: s.clone() },
            ProviderEvent::ToolCall { id, name, input } => {
                Self::ToolCall { id: id.clone(), name: name.clone(), input: input.clone() }
            }
            ProviderEvent::Usage(u) => Self::Usage { usage: u.clone() },
            ProviderEvent::Done(s) => Self::Done { stop: (*s).into() },
        }
    }
}

impl From<&RecordedEvent> for ProviderEvent {
    fn from(e: &RecordedEvent) -> Self {
        match e {
            RecordedEvent::TextDelta { text } => Self::TextDelta(text.clone()),
            RecordedEvent::ThinkingDelta { text } => Self::ThinkingDelta(text.clone()),
            RecordedEvent::ThinkingSignature { signature } => Self::ThinkingSignature(signature.clone()),
            RecordedEvent::ThinkingEncrypted { encrypted } => Self::ThinkingEncrypted(encrypted.clone()),
            RecordedEvent::ToolCall { id, name, input } => {
                Self::ToolCall { id: id.clone(), name: name.clone(), input: input.clone() }
            }
            RecordedEvent::Usage { usage } => Self::Usage(usage.clone()),
            RecordedEvent::Done { stop } => Self::Done((*stop).into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RecordedError {
    ContextOverflow,
    RateLimited { retry_after: Option<u64> },
    Auth { message: String },
    Transport { message: String },
    Other { message: String },
}

impl RecordedError {
    fn from_error(err: &ProviderError, secrets: &[String]) -> Self {
        match err {
            ProviderError::ContextOverflow => Self::ContextOverflow,
            ProviderError::RateLimited(r) => Self::RateLimited { retry_after: *r },
            ProviderError::Auth(m) => Self::Auth { message: redact_text(m, secrets) },
            ProviderError::Transport(m) => Self::Transport { message: redact_text(m, secrets) },
            ProviderError::Other(m) => Self::Other { message: redact_text(m, secrets) },
        }
    }

    fn to_provider_error(&self) -> ProviderError {
        match self {
            Self::ContextOverflow => ProviderError::ContextOverflow,
            Self::RateLimited { retry_after } => ProviderError::RateLimited(*retry_after),
            Self::Auth { message } => ProviderError::Auth(message.clone()),
            Self::Transport { message } => ProviderError::Transport(message.clone()),
            Self::Other { message } => ProviderError::Other(message.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordedRequest {
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    pub message_count: usize,
    pub tool_names: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CassetteExchange {
    pub request: RecordedRequest,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<RecordedEvent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<RecordedError>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_sse: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cassette {
    pub version: u32,
    pub provider: String,
    #[serde(default)]
    pub models: Vec<RecordedModelInfo>,
    pub exchanges: Vec<CassetteExchange>,
}

impl Cassette {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ProviderError> {
        let raw = std::fs::read_to_string(path.as_ref())
            .map_err(|e| ProviderError::Other(format!("cannot read cassette {}: {e}", path.as_ref().display())))?;
        serde_json::from_str(&raw)
            .map_err(|e| ProviderError::Other(format!("invalid cassette {}: {e}", path.as_ref().display())))
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), ProviderError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| ProviderError::Other(format!("cannot create cassette dir {}: {e}", parent.display())))?;
        }
        let body =
            serde_json::to_string_pretty(self).map_err(|e| ProviderError::Other(format!("serialize cassette: {e}")))?;
        std::fs::write(path, body)
            .map_err(|e| ProviderError::Other(format!("cannot write cassette {}: {e}", path.display())))
    }
}

/// Scrub sensitive header values (`authorization`, `x-api-key`, `api-key`, `cookie`, etc.).
pub fn redact_headers<'a, I>(headers: I, extra_secrets: &[String]) -> BTreeMap<String, String>
where
    I: IntoIterator<Item = (&'a str, &'a str)>,
{
    headers
        .into_iter()
        .map(|(k, v)| {
            let lower = k.to_ascii_lowercase();
            let sensitive = lower == "authorization"
                || lower == "proxy-authorization"
                || lower == "cookie"
                || lower == "set-cookie"
                || lower.contains("api-key")
                || lower.contains("apikey")
                || lower.contains("token")
                || lower.contains("secret");
            let val = if sensitive { REDACTED.to_string() } else { redact_text(v, extra_secrets) };
            (lower, val)
        })
        .collect()
}

/// Scrub secret query parameters (`key`, `api_key`, `token`, `access_token`) from a URL.
pub fn redact_url(url: &str, extra_secrets: &[String]) -> String {
    let Some((base, query)) = url.split_once('?') else {
        return redact_text(url, extra_secrets);
    };
    let clean_query: Vec<String> = query
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some((k, v)) => {
                let lower = k.to_ascii_lowercase();
                if lower == "key" || lower.contains("api_key") || lower.contains("token") || lower.contains("secret") {
                    format!("{k}={REDACTED}")
                } else {
                    format!("{k}={}", redact_text(v, extra_secrets))
                }
            }
            None => redact_text(pair, extra_secrets),
        })
        .collect();
    format!("{}?{}", redact_text(base, extra_secrets), clean_query.join("&"))
}

/// Scrub explicit secrets, `Bearer <token>` values, and common `sk-...` API keys from arbitrary text.
pub fn redact_text(input: &str, extra_secrets: &[String]) -> String {
    let mut out = input.to_string();
    for secret in extra_secrets {
        if !secret.is_empty() {
            out = out.replace(secret, REDACTED);
        }
    }
    out = redact_prefixed_token(&out, "Bearer ");
    out = redact_prefixed_token(&out, "bearer ");
    out = redact_sk_tokens(&out);
    out
}

fn redact_prefixed_token(input: &str, prefix: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(idx) = rest.find(prefix) {
        out.push_str(&rest[..idx + prefix.len()]);
        let after = &rest[idx + prefix.len()..];
        let end =
            after.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | '}' | ')')).unwrap_or(after.len());
        if end > 0 {
            out.push_str(REDACTED);
        }
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

fn redact_sk_tokens(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let boundary_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if boundary_ok && input[i..].starts_with("sk-") {
            let mut end = i + 3;
            while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || matches!(bytes[end], b'-' | b'_')) {
                end += 1;
            }
            // Match realistic key lengths (>= 8 chars after `sk-`) so ordinary words like `sk-test` aren't mangled unless long.
            if end - (i + 3) >= 8 {
                out.push_str(REDACTED);
                i = end;
                continue;
            }
        }
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Recursively scrub sensitive keys and secret patterns in a JSON value.
pub fn redact_json(value: &Value, extra_secrets: &[String]) -> Value {
    match value {
        Value::String(s) => Value::String(redact_text(s, extra_secrets)),
        Value::Array(items) => Value::Array(items.iter().map(|v| redact_json(v, extra_secrets)).collect()),
        Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                let lower = k.to_ascii_lowercase();
                if lower == "api_key"
                    || lower == "apikey"
                    || lower == "authorization"
                    || lower == "x-api-key"
                    || lower == "secret"
                {
                    out.insert(k.clone(), Value::String(REDACTED.into()));
                } else {
                    out.insert(k.clone(), redact_json(v, extra_secrets));
                }
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

fn summarize_request(req: &ChatRequest, secrets: &[String]) -> RecordedRequest {
    let raw_body = json!({
        "model": req.model,
        "system": req.system,
        "messages": req.messages,
        "max_tokens": req.max_tokens,
        "temperature": req.temperature,
    });
    RecordedRequest {
        model: req.model.clone(),
        url: None,
        headers: BTreeMap::new(),
        message_count: req.messages.len(),
        tool_names: req.tools.iter().map(|t| t.name.clone()).collect(),
        body: Some(redact_json(&raw_body, secrets)),
    }
}

enum State {
    Replay { provider_id: String, models: Vec<ModelInfo>, queue: Mutex<VecDeque<CassetteExchange>> },
    Record { inner: Arc<dyn Provider>, path: PathBuf, secrets: Vec<String>, cassette: Arc<Mutex<Cassette>> },
}

/// A [`Provider`] that either replays a recorded JSON cassette offline or records a live provider's
/// traffic to disk with all API keys scrubbed.
pub struct CassetteProvider {
    state: State,
}

impl CassetteProvider {
    /// Load a cassette from disk for deterministic offline replay.
    pub fn replay(path: impl AsRef<Path>) -> Result<Self, ProviderError> {
        let cassette = Cassette::load(path)?;
        Ok(Self::from_cassette(cassette))
    }

    /// Build a replay provider directly from an in-memory [`Cassette`].
    pub fn from_cassette(cassette: Cassette) -> Self {
        let models = cassette.models.iter().map(ModelInfo::from).collect();
        Self {
            state: State::Replay {
                provider_id: cassette.provider,
                models,
                queue: Mutex::new(cassette.exchanges.into()),
            },
        }
    }

    /// Wrap a live provider and record every streamed exchange to `path`, scrubbing `extra_secrets`
    /// (such as API key env var values) plus standard credential headers/tokens before writing.
    pub fn record(inner: Arc<dyn Provider>, path: impl Into<PathBuf>, extra_secrets: Vec<String>) -> Self {
        let cassette = Cassette {
            version: CASSETTE_VERSION,
            provider: inner.id().to_string(),
            models: inner.models().iter().map(RecordedModelInfo::from).collect(),
            exchanges: Vec::new(),
        };
        Self {
            state: State::Record {
                inner,
                path: path.into(),
                secrets: extra_secrets,
                cassette: Arc::new(Mutex::new(cassette)),
            },
        }
    }

    /// Choose replay or record based on [`RECORD_ENV`]. In replay mode, `live_factory` is never
    /// invoked, so CI tests run without any API key or network access.
    pub fn from_env<F>(
        path: impl Into<PathBuf>,
        extra_secrets: Vec<String>,
        live_factory: F,
    ) -> Result<Self, ProviderError>
    where
        F: FnOnce() -> Result<Arc<dyn Provider>, ProviderError>,
    {
        let path = path.into();
        match CassetteMode::from_env() {
            CassetteMode::Replay => Self::replay(&path),
            CassetteMode::Record => Ok(Self::record(live_factory()?, path, extra_secrets)),
        }
    }
}

#[async_trait]
impl Provider for CassetteProvider {
    fn id(&self) -> &str {
        match &self.state {
            State::Replay { provider_id, .. } => provider_id,
            State::Record { inner, .. } => inner.id(),
        }
    }

    fn models(&self) -> Vec<ModelInfo> {
        match &self.state {
            State::Replay { models, .. } => models.clone(),
            State::Record { inner, .. } => inner.models(),
        }
    }

    async fn stream(&self, req: ChatRequest) -> Result<ProviderStream, ProviderError> {
        match &self.state {
            State::Replay { queue, .. } => {
                let ex = queue
                    .lock()
                    .map_err(|_| ProviderError::Other("cassette lock poisoned".into()))?
                    .pop_front()
                    .ok_or_else(|| ProviderError::Other("cassette exhausted".into()))?;
                if ex.events.is_empty()
                    && let Some(err) = ex.error
                {
                    return Err(err.to_provider_error());
                }
                let mut items: Vec<Result<ProviderEvent, ProviderError>> =
                    ex.events.iter().map(|e| Ok(ProviderEvent::from(e))).collect();
                if let Some(err) = ex.error {
                    items.push(Err(err.to_provider_error()));
                }
                Ok(Box::pin(futures::stream::iter(items)))
            }
            State::Record { inner, path, secrets, cassette } => {
                let recorded_req = summarize_request(&req, secrets);
                match inner.stream(req).await {
                    Err(err) => {
                        let rec_err = RecordedError::from_error(&err, secrets);
                        if let Ok(mut guard) = cassette.lock() {
                            guard.exchanges.push(CassetteExchange {
                                request: recorded_req,
                                events: Vec::new(),
                                error: Some(rec_err),
                                raw_sse: None,
                            });
                            let _ = guard.save(path);
                        }
                        Err(err)
                    }
                    Ok(mut stream) => {
                        let mut events = Vec::new();
                        let mut live_items = Vec::new();
                        let mut stream_err = None;
                        while let Some(item) = stream.next().await {
                            match item {
                                Ok(ev) => {
                                    events.push(scrub_event(&ev, secrets));
                                    live_items.push(Ok(ev));
                                }
                                Err(err) => {
                                    stream_err = Some(RecordedError::from_error(&err, secrets));
                                    live_items.push(Err(err));
                                    break;
                                }
                            }
                        }
                        if let Ok(mut guard) = cassette.lock() {
                            guard.exchanges.push(CassetteExchange {
                                request: recorded_req,
                                events,
                                error: stream_err,
                                raw_sse: None,
                            });
                            let _ = guard.save(path);
                        }
                        Ok(Box::pin(futures::stream::iter(live_items)))
                    }
                }
            }
        }
    }
}

fn scrub_event(ev: &ProviderEvent, secrets: &[String]) -> RecordedEvent {
    match ev {
        ProviderEvent::TextDelta(t) => RecordedEvent::TextDelta { text: redact_text(t, secrets) },
        ProviderEvent::ThinkingDelta(t) => RecordedEvent::ThinkingDelta { text: redact_text(t, secrets) },
        ProviderEvent::ThinkingSignature(s) => RecordedEvent::ThinkingSignature { signature: s.clone() },
        ProviderEvent::ThinkingEncrypted(s) => RecordedEvent::ThinkingEncrypted { encrypted: s.clone() },
        ProviderEvent::ToolCall { id, name, input } => {
            RecordedEvent::ToolCall { id: id.clone(), name: name.clone(), input: redact_json(input, secrets) }
        }
        ProviderEvent::Usage(u) => RecordedEvent::Usage { usage: u.clone() },
        ProviderEvent::Done(s) => RecordedEvent::Done { stop: (*s).into() },
    }
}
