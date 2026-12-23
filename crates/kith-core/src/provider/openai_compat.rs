//! OpenAI-compatible `/chat/completions` provider (OpenAI, OpenRouter, vLLM, Ollama, DeepSeek, ...).
//!
//! One implementation, vendor differences expressed as [`Quirks`]:
//! see [`Quirks::generic`] and [`Quirks::deepseek`]. The adapter is split into
//! * [`request`]: `ChatRequest` -> JSON body (pure, unit-tested),
//! * [`stream`]: SSE `data` payloads -> [`ProviderEvent`]s (pure, unit-tested),
//! * this module: HTTP transport, error mapping, and gluing bytes to events.

pub mod request;
pub mod stream;

use super::sse::SseParser;
use super::{ChatRequest, ModelInfo, Provider, ProviderError, ProviderEvent, ProviderStream};
use async_trait::async_trait;
use futures::{Stream, StreamExt};
use serde_json::Value;
use std::collections::VecDeque;
use std::fmt;
use std::pin::Pin;

/// How earlier assistant `reasoning` is sent back to the vendor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReasoningReplay {
    /// Never send it (OpenAI-style servers ignore or reject unknown fields).
    Never,
    /// DeepSeek: required on every assistant message iff the request carries `tools` (and thinking is on).
    WhenToolsPresent,
}

/// Vendor-specific behaviour switches.
#[derive(Debug, Clone, Copy)]
pub struct Quirks {
    pub reasoning_replay: ReasoningReplay,
    /// Vendor takes a `thinking: {type: enabled|disabled}` parameter (DeepSeek).
    pub thinking_param: bool,
    /// Thinking is on when the request does not say (DeepSeek: yes).
    pub thinking_default_on: bool,
    /// Body field carrying the opaque end-user id (`user` for OpenAI, `user_id` for DeepSeek).
    pub end_user_field: Option<&'static str>,
    /// `max_tokens` or `max_completion_tokens`.
    pub max_tokens_field: &'static str,
    /// Send `stream_options.include_usage`.
    pub stream_usage_option: bool,
    /// Wire value sent in `reasoning_effort` for `ReasoningEffort::None` when `thinking_param`
    /// is false (`"none"` for OpenAI-style endpoints, `"off"` for Command Code).
    pub reasoning_effort_none: &'static str,
}

impl Quirks {
    pub const fn generic() -> Self {
        Self {
            reasoning_replay: ReasoningReplay::Never,
            thinking_param: false,
            thinking_default_on: false,
            end_user_field: Some("user"),
            max_tokens_field: "max_tokens",
            stream_usage_option: true,
            reasoning_effort_none: "none",
        }
    }

    pub const fn deepseek() -> Self {
        Self {
            reasoning_replay: ReasoningReplay::WhenToolsPresent,
            thinking_param: true,
            thinking_default_on: true,
            end_user_field: Some("user_id"),
            max_tokens_field: "max_tokens",
            stream_usage_option: true,
            reasoning_effort_none: "none",
        }
    }
}

#[derive(Clone)]
pub struct CompatConfig {
    /// Provider id used in `provider/model` strings.
    pub id: String,
    /// e.g. `https://api.deepseek.com` (no trailing `/chat/completions`).
    pub base_url: String,
    pub api_key: Option<String>,
    pub models: Vec<ModelInfo>,
    pub quirks: Quirks,
}

impl fmt::Debug for CompatConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompatConfig")
            .field("id", &self.id)
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("models", &self.models)
            .field("quirks", &self.quirks)
            .finish()
    }
}

pub struct OpenAiCompatProvider {
    cfg: CompatConfig,
    client: reqwest::Client,
    options: std::collections::BTreeMap<String, super::registry::ModelOverride>,
    headers: Vec<(String, String)>,
    session_id_header: Option<String>,
    cache_path: Option<std::path::PathBuf>,
}

impl OpenAiCompatProvider {
    pub fn new(cfg: CompatConfig) -> Self {
        Self {
            cfg,
            client: reqwest::Client::new(),
            headers: Vec::new(),
            session_id_header: None,
            options: Default::default(),
            cache_path: None,
        }
    }

    pub fn with_client(cfg: CompatConfig, client: reqwest::Client) -> Self {
        Self {
            cfg,
            client,
            headers: Vec::new(),
            session_id_header: None,
            options: Default::default(),
            cache_path: None,
        }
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

    pub fn with_cache_path(mut self, cache_path: Option<std::path::PathBuf>) -> Self {
        self.cache_path = cache_path;
        self
    }

    pub fn with_quirks(mut self, quirks: Quirks) -> Self {
        self.cfg.quirks = quirks;
        self
    }

    pub fn config(&self) -> &CompatConfig {
        &self.cfg
    }

    fn url(&self) -> String {
        format!("{}/chat/completions", self.cfg.base_url.trim_end_matches('/'))
    }
}

#[async_trait]
impl Provider for OpenAiCompatProvider {
    fn id(&self) -> &str {
        &self.cfg.id
    }

    fn models(&self) -> Vec<ModelInfo> {
        let mut models = self.cfg.models.clone();
        if let Some(discovered) = self.cache_path.as_deref().and_then(super::aggregator::read_model_cache) {
            for model in discovered {
                let info = super::aggregator::resolve_model(&self.cfg.id, &model).info;
                models.retain(|existing| existing.id != info.id);
                models.push(info);
            }
        }
        for (id, opts) in &self.options {
            let mut item = super::catalog::lookup(&self.cfg.id, id);
            if let Some(existing) = models.iter().find(|model| model.id == *id) {
                item.info = existing.clone();
            }
            item.apply(&opts.options, kith_protocol::reasoning::Source::User);
            models.retain(|m| &m.id != id);
            models.push(item.info);
        }
        models
    }

    async fn stream(&self, req: ChatRequest) -> Result<ProviderStream, ProviderError> {
        let mut body =
            if self.options.get(&req.model).is_some_and(|opts| opts.compatibility.contains_key("reasoning_field")) {
                let mut config = self.cfg.clone();
                config.quirks.reasoning_replay = ReasoningReplay::WhenToolsPresent;
                config.quirks.thinking_default_on = true;
                request::build_body(&config, &req)
            } else {
                request::build_body(&self.cfg, &req)
            };
        if let Some(opts) = self.options.get(&req.model) {
            opts.apply_body(&mut body);
        }
        let mut http = self.client.post(self.url()).json(&body);
        if let Some(key) = &self.cfg.api_key {
            http = http.bearer_auth(key);
        }
        for (name, value) in &self.headers {
            http = http.header(name, value);
        }
        if let Some(header) = &self.session_id_header {
            http = http.header(header, super::resolve_session_id(req.session_id.as_deref()));
        }
        let resp = http.send().await.map_err(|_| ProviderError::Transport("provider request failed".into()))?;
        let status = resp.status();
        if !status.is_success() {
            let retry_after =
                resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| {
                    super::retry::parse_retry_after(v, std::time::SystemTime::now()).map(|d| d.as_secs())
                });
            let text = resp.text().await.unwrap_or_default();
            return Err(map_http_error(status.as_u16(), retry_after, &text));
        }
        Ok(normalise_stream(resp.bytes_stream()))
    }
}

/// Map a non-2xx response to the normalised error (DeepSeek codes: 400/422 format, 401 key, 402
/// balance, 429 rate, 500/503 server; see <https://api-docs.deepseek.com/quick_start/error_codes>).
pub fn map_http_error(status: u16, retry_after: Option<u64>, body: &str) -> ProviderError {
    let message = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v.pointer("/error/message").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_else(|| body.trim().chars().take(300).collect());
    let lower = message.to_lowercase();
    match status {
        401 | 403 => ProviderError::Auth(format!("HTTP {status}: {message}")),
        402 => ProviderError::Auth(format!("insufficient balance (HTTP 402): {message}")),
        429 => ProviderError::RateLimited(retry_after),
        400 | 413 | 422
            if lower.contains("context length")
                || lower.contains("context_length")
                || lower.contains("maximum context")
                || lower.contains("too many tokens") =>
        {
            ProviderError::ContextOverflow
        }
        408 | 500 | 502 | 503 | 504 | 529 => ProviderError::Transport(format!("HTTP {status}: {message}")),
        _ => ProviderError::Other(format!("HTTP {status}: {message}")),
    }
}

struct Pump<S> {
    bytes: Pin<Box<S>>,
    sse: SseParser,
    acc: stream::StreamAccumulator,
    queue: VecDeque<Result<ProviderEvent, ProviderError>>,
    finished: bool,
}

impl<S> Pump<S> {
    fn handle(&mut self, data: &str) {
        match self.acc.push_data(data) {
            Ok(evs) => self.queue.extend(evs.into_iter().map(Ok)),
            Err(e) => {
                self.queue.push_back(Err(e));
                self.finished = true;
            }
        }
        if self.acc.is_done() {
            self.finished = true;
        }
    }
}

/// Turn a raw HTTP body stream into normalised events. Public so recorded/faked byte streams can be
/// replayed in tests exactly like a live response.
pub fn normalise_stream<S, B, E>(bytes: S) -> ProviderStream
where
    S: Stream<Item = Result<B, E>> + Send + 'static,
    B: AsRef<[u8]> + Send + 'static,
    E: fmt::Display + Send + 'static,
{
    let pump = Pump {
        bytes: Box::pin(bytes),
        sse: SseParser::new(),
        acc: stream::StreamAccumulator::new(),
        queue: VecDeque::new(),
        finished: false,
    };
    Box::pin(futures::stream::unfold(pump, |mut p| async move {
        loop {
            if let Some(ev) = p.queue.pop_front() {
                return Some((ev, p));
            }
            if p.finished {
                return None;
            }
            match p.bytes.next().await {
                Some(Ok(chunk)) => {
                    for data in p.sse.push(chunk.as_ref()) {
                        p.handle(&data);
                        if p.finished {
                            break;
                        }
                    }
                }
                Some(Err(e)) => {
                    p.queue.push_back(Err(ProviderError::Transport(e.to_string())));
                    p.finished = true;
                }
                None => {
                    for data in p.sse.finish() {
                        p.handle(&data);
                    }
                    if !p.acc.is_done() {
                        match p.acc.finish() {
                            Ok(evs) => p.queue.extend(evs.into_iter().map(Ok)),
                            Err(e) => p.queue.push_back(Err(e)),
                        }
                    }
                    p.finished = true;
                }
            }
        }
    }))
}
