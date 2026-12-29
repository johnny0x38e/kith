//! kith-client: what every frontend (CLI, desktop, web) uses to talk to kithd.
//!
//! Frontends depend only on [`Transport`] (and [`HttpSseTransport`] on native targets); concrete
//! transports are:
//!  - [`HttpSseTransport`] (native, reqwest) — `kith`, desktop talking to local/remote `kithd`
//!  - `FetchSse` (wasm32, web-sys fetch)     — web client (M4)
//!  - `InProcess` (tokio channels)           — `kith --in-process`, tests

#[cfg(target_arch = "wasm32")]
pub mod fetch_sse;
#[cfg(any(target_arch = "wasm32", test))]
mod http_command;
#[cfg(feature = "native")]
pub mod http_sse;
pub mod sse;
pub mod update;

#[cfg(target_arch = "wasm32")]
pub use fetch_sse::FetchSse;
#[cfg(feature = "native")]
pub use http_sse::HttpSseTransport;

use async_trait::async_trait;
#[cfg(not(target_arch = "wasm32"))]
use futures::stream::BoxStream;
#[cfg(target_arch = "wasm32")]
use futures::stream::LocalBoxStream as BoxStream;
use kith_protocol::command::ClientCommand;
use kith_protocol::error::{ErrorCode, ErrorEnvelope, ErrorPayload};
use kith_protocol::event::{EventEnvelope, UserQuestion};
use kith_protocol::ids::{EntryId, ProjectId, SessionId};
use kith_protocol::message::Message;
use kith_protocol::permission::{PermissionMode, PermissionRequest};
use serde::{Deserialize, Serialize};

/// Response of `GET /v1/logs` (developer-mode log viewer).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecentLogs {
    /// Trailing daemon log lines, oldest first.
    pub lines: Vec<String>,
    /// Path of the log file the lines were read from.
    pub path: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("transport: {0}")]
    Transport(String),
    #[error("request timed out")]
    Timeout,
    #[error("unauthorized")]
    Unauthorized,
    #[error("forbidden: {0}")]
    Forbidden(String),
    #[error("not found: {0}")]
    NotFound(String),
    /// Server reported that this subscriber fell behind and must re-fetch the session snapshot.
    #[error("resync required (skipped {skipped} events)")]
    ResyncRequired { skipped: u64 },
    /// Structured error returned by kithd with a stable [`ErrorCode`].
    #[error("HTTP {status}: {}", error.message)]
    Api { status: u16, error: ErrorPayload },
    #[error("server: {0}")]
    Server(String),
}

impl ClientError {
    /// Structured error payload carried by or derived from this error, for localized UI rendering.
    pub fn error_payload(&self) -> Option<ErrorPayload> {
        match self {
            Self::Unauthorized => Some(ErrorPayload::new(ErrorCode::Unauthorized, "authentication required")),
            Self::Forbidden(msg) => Some(ErrorPayload::new(ErrorCode::Forbidden, msg)),
            Self::NotFound(msg) => Some(ErrorPayload::new(ErrorCode::NotFound, msg)),
            Self::Api { error, .. } => Some(error.clone()),
            Self::Transport(_) | Self::Timeout | Self::ResyncRequired { .. } | Self::Server(_) => None,
        }
    }

    /// Whether repeating the same request may succeed: network failures, timeouts, and 5xx.
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Transport(_) | Self::Timeout => true,
            Self::Api { status, .. } => *status >= 500,
            Self::Server(_) => true,
            Self::Unauthorized | Self::Forbidden(_) | Self::NotFound(_) | Self::ResyncRequired { .. } => false,
        }
    }
}

/// Timeout for one `GET /v1/sessions/{id}` attempt (K-260).
pub const SESSION_LOAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// Retry schedule for a slow or flaky session snapshot request (K-260).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Attempts after the first failure.
    pub max_retries: u32,
    /// Delay before the first retry; doubles on every following retry.
    pub base_delay_ms: u64,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self { max_retries: 3, base_delay_ms: 1_000 }
    }
}

impl RetryPolicy {
    /// Delay before retry number `retry` (0-based): base, 2×base, 4×base, …
    pub fn delay_ms(&self, retry: u32) -> u64 {
        self.base_delay_ms.saturating_mul(1u64 << retry.min(16))
    }

    pub fn can_retry(&self, retry: u32) -> bool {
        retry < self.max_retries
    }
}

/// Run `attempt` until it succeeds, fails with a non-retryable error, or exhausts the retries.
///
/// `sleep` waits the given delay in milliseconds; callers pass their platform's timer so this
/// works on both native and wasm builds.
pub async fn retry_async<T, F, Fut, S, Sl>(policy: RetryPolicy, mut attempt: F, sleep: S) -> Result<T, ClientError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, ClientError>>,
    S: Fn(u64) -> Sl,
    Sl: std::future::Future<Output = ()>,
{
    let mut retry = 0u32;
    loop {
        match attempt().await {
            Ok(value) => return Ok(value),
            Err(err) if policy.can_retry(retry) && err.is_retryable() => {
                sleep(policy.delay_ms(retry)).await;
                retry += 1;
            }
            Err(err) => return Err(err),
        }
    }
}

/// Parse an HTTP error response body from kithd into a structured [`ClientError`].
pub fn parse_api_error(status: u16, body: &str) -> ClientError {
    let parsed = serde_json::from_str::<ErrorEnvelope>(body).ok().map(|env| env.error);
    let fallback_msg = if body.is_empty() { status.to_string() } else { body.to_owned() };
    let message = parsed.as_ref().map(|e| e.message.clone()).unwrap_or_else(|| fallback_msg.clone());
    match status {
        401 => ClientError::Unauthorized,
        403 => ClientError::Forbidden(message),
        404 => ClientError::NotFound(message),
        _ => match parsed {
            Some(error) => ClientError::Api { status, error },
            None => ClientError::Server(format!("HTTP {status}: {fallback_msg}")),
        },
    }
}

/// `?Send` so the same trait works on single-threaded wasm.
#[async_trait(?Send)]
pub trait Transport {
    async fn send(&self, command: ClientCommand) -> Result<(), ClientError>;

    /// Subscribe to a session's events, resuming after `after_seq` (maps to SSE `Last-Event-ID`).
    async fn subscribe(
        &self,
        session: &SessionId,
        after_seq: Option<u64>,
    ) -> Result<BoxStream<'static, Result<EventEnvelope, ClientError>>, ClientError>;
}

/// Server location + credential. Local: loopback/UDS + token file. Remote: https URL + bearer token.
#[derive(Debug, Clone)]
pub struct Endpoint {
    pub base_url: String,
    pub token: Option<String>,
}

impl Default for Endpoint {
    fn default() -> Self {
        Self { base_url: "http://127.0.0.1:9495".into(), token: None }
    }
}

/// Request options for creating a session via `POST /v1/sessions`.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct CreateSessionOpts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_project_id: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(with = "kith_protocol::provider::identity")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<PermissionMode>,
}

/// Response from `POST /v1/sessions`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreatedSession {
    pub id: SessionId,
    pub project_id: Option<ProjectId>,
    pub cwd: Option<String>,
    #[serde(with = "kith_protocol::provider::identity")]
    pub model: Option<String>,
    pub permission_mode: PermissionMode,
    pub status: String,
    pub created_at: i64,
}

/// One item of the service-level summary stream `GET /v1/events` (K-230).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServiceSummaryEvent {
    /// Full session list, sent on connect and after sessions are added, removed, or archived.
    Sessions { sessions: Vec<SessionSummary> },
    /// A session started or ended a turn, waits for approval, or was renamed.
    Change {
        session_id: SessionId,
        kind: SummaryChangeKind,
        #[serde(default)]
        stop_reason: Option<kith_protocol::event::StopReason>,
    },
    /// The server asked the client to reload the session list.
    Resync,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SummaryChangeKind {
    Status,
    Approval,
    ApprovalResolved,
    TurnFinished,
    Title,
    List,
}

/// Summary row from `GET /v1/sessions`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: SessionId,
    pub project_id: Option<ProjectId>,
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub title_generating: bool,
    #[serde(default)]
    pub archived_at: Option<i64>,
    #[serde(default)]
    pub pinned_at: Option<i64>,
    pub cwd: Option<String>,
    #[serde(with = "kith_protocol::provider::identity")]
    pub model: Option<String>,
    pub permission_mode: PermissionMode,
    pub status: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pending_attention: bool,
    pub last_event_seq: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

impl SessionSummary {
    pub fn needs_attention(&self) -> bool {
        self.pending_attention || self.status == "waiting_permission"
    }
}

/// Brief summary of one entry in a session's active branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntrySummary {
    pub id: EntryId,
    pub kind: String,
    pub preview: String,
    /// Full message text for restoring a forked prompt. Empty for non-message entries.
    #[serde(default)]
    pub text: String,
    /// Unix timestamp in milliseconds when the entry was created.
    #[serde(default)]
    pub created_at: i64,
}

/// Response from `POST /v1/sessions/{id}/compact`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactResult {
    pub session_id: SessionId,
    pub compacted: bool,
    pub tokens_before: u64,
    pub tokens_after: u64,
}

/// Session snapshot returned by `GET /v1/sessions/{id}`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSnapshot {
    pub id: SessionId,
    pub project_id: Option<ProjectId>,
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub title_generating: bool,
    pub cwd: Option<String>,
    #[serde(with = "kith_protocol::provider::identity")]
    pub model: Option<String>,
    pub permission_mode: PermissionMode,
    pub status: String,
    pub leaf_entry_id: Option<EntryId>,
    pub last_event_seq: u64,
    #[serde(default)]
    pub generation: Option<String>,
    pub messages: Vec<Message>,
    /// Unix millisecond timestamps aligned with `messages`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub message_timestamps: Vec<i64>,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub history_cursor: Option<kith_protocol::history::HistoryCursor>,
    #[serde(default)]
    pub history_outline: Vec<kith_protocol::history::HistoryPrompt>,
    #[serde(default)]
    pub todo_items: Option<Vec<kith_protocol::event::TodoItem>>,
    #[serde(default)]
    pub entries: Vec<EntrySummary>,
    #[serde(default)]
    pub usage: kith_protocol::usage::UsageSummary,
    #[serde(default)]
    pub project_usage: kith_protocol::usage::UsageSummary,
    pub pending_permissions: Vec<PermissionRequest>,
    #[serde(default)]
    pub pending_questions: Vec<UserQuestion>,
    #[serde(default)]
    pub pending_memory_proposals: Vec<kith_protocol::memory::MemoryProposal>,
    /// Approvals and questions already answered, oldest first (K-173).
    #[serde(default)]
    pub resolved_prompts: Vec<kith_protocol::event::PromptRecord>,
    /// Tool calls decided by the auto classifier (`true` = allowed, `false` = blocked).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub classifier_decisions: std::collections::BTreeMap<kith_protocol::ids::ToolCallId, bool>,
    #[serde(default)]
    pub process_timings: kith_protocol::event::timing::ProcessTimings,
    /// Background shell jobs of this session, with their recent output (K-179).
    #[serde(default)]
    pub shell_jobs: Vec<kith_protocol::event::ShellJobView>,
}

/// Cursor for reconnecting a view of a session to the same running service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionResume {
    pub seq: u64,
    pub generation: Option<String>,
}

impl SessionSnapshot {
    pub fn resume_cursor(&self) -> SessionResume {
        SessionResume { seq: self.last_event_seq, generation: self.generation.clone() }
    }
}

/// Response from `POST /v1/sessions/{id}/messages` and `POST /v1/sessions/{id}/steer`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendResult {
    pub session_id: SessionId,
    pub status: String,
}

/// Response from `POST /v1/sessions/{id}/interrupt`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InterruptResult {
    pub session_id: SessionId,
    pub interrupted: bool,
}

/// Response from `PUT /v1/sessions/{id}/mode`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetModeResult {
    pub session_id: SessionId,
    pub permission_mode: PermissionMode,
}

/// Path for `GET /v1/plugins` with an optional project filter.
#[cfg(any(feature = "native", target_arch = "wasm32"))]
pub(crate) fn plugins_path(project: Option<&ProjectId>) -> String {
    let mut params = Vec::new();
    if let Some(project) = project {
        params.push(format!("project={project}"));
    }
    if params.is_empty() { "/v1/plugins".to_owned() } else { format!("/v1/plugins?{}", params.join("&")) }
}

#[cfg(any(feature = "native", target_arch = "wasm32"))]
pub(crate) fn parse_disposition_filename(header: &str) -> Option<String> {
    let idx = header.find("filename=\"")?;
    let rest = &header[idx + "filename=\"".len()..];
    let end = rest.find('"')?;
    let name = &rest[..end];
    (!name.is_empty()).then(|| name.to_owned())
}

/// Response from `GET /v1/auth/methods`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthMethods {
    pub password_enabled: bool,
    pub token_enabled: bool,
}

/// Response from `GET /v1/version`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonVersion {
    #[serde(default)]
    pub uptime_seconds: Option<u64>,
    #[serde(default)]
    pub device_expiry_hours: bool,
    pub name: String,
    pub version: String,
    pub protocol: u32,
    pub plugin_api: u32,
    /// OS id such as `fedora`, `macos`, or `windows`. Absent on older daemons.
    #[serde(default)]
    pub os_id: Option<String>,
    /// Human-readable OS name, for example `Fedora Linux 45 (Workstation Edition)`.
    #[serde(default)]
    pub os: Option<String>,
}

/// Summary row returned by `GET /v1/plugins` and `POST /v1/plugins/{id}/{enable,disable,reload}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginSummary {
    pub id: String,
    pub name: String,
    pub version: String,
    pub runtime: String,
    pub state: String,
    pub description: String,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub error: Option<String>,
    /// OS sandbox status of the running child process (K-180); absent before the first start.
    #[serde(default)]
    pub sandbox: Option<String>,
    /// Toggle layers (K-158); filled by `GET /v1/plugins` and the toggle routes.
    #[serde(default)]
    pub toggleable: bool,
    #[serde(default)]
    pub global: Option<bool>,
    #[serde(default)]
    pub project: Option<bool>,
    #[serde(default)]
    pub effective: Option<bool>,
}

pub use kith_protocol::extensions::SkillToggleState;

/// A QR matrix with the four-module quiet zone required for reliable scanning.
pub fn login_qr(url: &str) -> Result<Vec<Vec<bool>>, ClientError> {
    let code = qrcode::QrCode::new(url.as_bytes()).map_err(|err| ClientError::Transport(err.to_string()))?;
    let width = code.width();
    let size = width + 8;
    let mut matrix = vec![vec![false; size]; size];
    for y in 0..width {
        for x in 0..width {
            matrix[y + 4][x + 4] = code[(x, y)] == qrcode::Color::Dark;
        }
    }
    Ok(matrix)
}
