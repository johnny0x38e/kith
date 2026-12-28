//! HTTP/JSON routes for `kithd` (docs §2.3).

use crate::auth::{
    AuthConfig, AuthLifetime, auth_methods, clear_owner_password, create_web_session, delete_web_session, issue_device,
    list_devices, require_local_credential_middleware, revoke_device, security_and_auth_middleware, set_owner_password,
    web_security_middleware,
};
use crate::plugins::{PluginSummary, PluginToggleState};
use crate::session::{
    CompactOutcome, CreateSessionParams, SendDisposition, SessionError, SessionManager, SessionSnapshot,
    SubscriptionError, SummaryChangeKind,
};
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, delete, get, patch, post, put};
use axum::{Extension, Json, Router};
use futures::stream::{self, Stream};
use kith_plugin_api::{PluginError, PluginHost};
use kith_protocol::artifact::{ArtifactKind, ArtifactListResponse};
use kith_protocol::checkpoint::{CheckpointSummary, RestoreCheckpointRequest, RestoreCheckpointResult};
use kith_protocol::extensions::{SessionExtensions, SkillSummary, SkillToggleState};
use kith_protocol::ids::{
    ArtifactId, CheckpointId, EntryId, PermissionRequestId, PluginId, ProjectId, QuestionId, RuleId, SessionId,
};
use kith_protocol::message::{ImageAttachment, MAX_IMAGE_BYTES, MAX_IMAGES_PER_MESSAGE};
use kith_protocol::model::Project;
use kith_protocol::permission::{PermissionMode, PermissionReply, PermissionRule, RuleInput};
use kith_protocol::provider::{ProviderSettings, ProviderTestResult, SaveProviderRequest};
use kith_protocol::usage::UsageReport;
use kith_store::{SessionStatus, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::convert::Infallible;
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::broadcast;
use tower_http::compression::CompressionLayer;
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};

/// Shared state passed to API route handlers.
#[derive(Clone)]
pub struct AppState {
    pub(crate) login: crate::oauth::LoginSlot,
    pub sessions: SessionManager,
    pub remote: std::sync::Arc<std::sync::OnceLock<crate::listen::RemoteAccess>>,
    mcp_write: std::sync::Arc<tokio::sync::Mutex<()>>,
    generation: String,
}

impl AppState {
    pub fn new(sessions: SessionManager) -> Self {
        Self {
            sessions,
            login: Default::default(),
            remote: std::sync::Arc::new(std::sync::OnceLock::new()),
            mcp_write: Default::default(),
            generation: uuid::Uuid::new_v4().to_string(),
        }
    }
}

/// Request body for `POST /v1/sessions`.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct CreateSessionRequest {
    #[serde(default)]
    pub expected_project_id: Option<ProjectId>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    #[serde(with = "kith_protocol::provider::identity")]
    pub model: Option<String>,
    #[serde(default)]
    pub permission_mode: Option<PermissionMode>,
}

/// Response body for `POST /v1/sessions` (`201 Created`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateSessionResponse {
    pub id: SessionId,
    pub project_id: Option<ProjectId>,
    pub cwd: Option<String>,
    #[serde(with = "kith_protocol::provider::identity")]
    pub model: Option<String>,
    pub permission_mode: PermissionMode,
    pub status: SessionStatus,
    pub created_at: i64,
}

/// Request body limit for `POST /v1/sessions/{id}/messages`.
///
/// Base64 inflates each image by 4/3; leave room for the maximum number of images plus one MiB
/// for text and JSON framing.
const MAX_MESSAGE_BODY_BYTES: usize = MAX_IMAGES_PER_MESSAGE * MAX_IMAGE_BYTES.div_ceil(3) * 4 + 1024 * 1024;

/// Request body for `POST /v1/sessions/{id}/messages`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendMessageRequest {
    pub text: String,
    #[serde(default)]
    pub images: Vec<ImageAttachment>,
    pub busy_mode: Option<kith_protocol::command::BusyMode>,
}

/// Response body for `POST /v1/sessions/{id}/messages` and `POST /v1/sessions/{id}/steer` (`202 Accepted`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendMessageResponse {
    pub session_id: SessionId,
    pub status: SendDisposition,
}

/// Request body for `POST /v1/sessions/{id}/steer`.
///
/// When `now` is `true`, interrupts the running turn before delivering `text` (L4 `SendNow`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SteerRequest {
    pub text: String,
    #[serde(default)]
    pub now: bool,
}

/// Response body for `GET /v1/sessions/{id}/checkpoints`.
#[derive(Debug, Serialize, Deserialize)]
pub struct ListCheckpointsResponse {
    pub checkpoints: Vec<CheckpointSummary>,
}

/// Request body for `POST /v1/sessions/{id}/fork`.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct ForkSessionRequest {
    #[serde(default)]
    pub from_entry: Option<EntryId>,
    /// When true, copy history before `from_entry` instead of through it.
    #[serde(default)]
    pub before: bool,
}

/// Request body for `POST /v1/sessions/{id}/edit`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EditMessageRequest {
    pub entry_id: EntryId,
    pub text: String,
    /// Optional checkpoint to restore atomically alongside the rewind-and-edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_checkpoint: Option<CheckpointId>,
}

/// Response body for `POST /v1/sessions/{id}/interrupt`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InterruptResponse {
    pub session_id: SessionId,
    pub interrupted: bool,
}

/// Request body for `POST /v1/sessions/{id}/questions/{qid}`.
#[derive(Debug, Deserialize)]
pub struct AnswerQuestionRequest {
    pub answer: String,
}

/// Response body for `POST /v1/sessions/{id}/questions/{qid}`.
#[derive(Debug, Serialize, Deserialize)]
pub struct AnswerQuestionResponse {
    pub session_id: SessionId,
    pub question_id: QuestionId,
    pub answered: bool,
}

/// Response body for `POST /v1/sessions/{id}/permissions/{pid}`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvePermissionResponse {
    pub session_id: SessionId,
    pub request_id: PermissionRequestId,
    pub resolved: bool,
}

/// Request body for `PUT /v1/sessions/{id}/mode`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetModeRequest {
    pub mode: PermissionMode,
}

/// Response body for `PUT /v1/sessions/{id}/mode`.
///
/// `permission_mode` is the mode that took effect. A child session is tightened to its parent
/// when the requested mode would have been looser.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetModeResponse {
    pub session_id: SessionId,
    pub permission_mode: PermissionMode,
}

/// Request body for `POST /v1/projects` (K-170): a directory on the kithd machine.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AddProjectRequest {
    pub path: String,
}

/// Request body for `PATCH /v1/projects/{id}` (K-158).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateProjectRequest {
    /// `inherit` clears the project override. Absent leaves it unchanged.
    #[serde(default)]
    pub sandbox: Option<kith_protocol::config::ProjectSandboxSetting>,
    /// Project memory layer. Absent leaves it unchanged.
    #[serde(default)]
    pub memory_enabled: Option<bool>,
    /// `inherit` follows `[memory] global`. Absent leaves it unchanged.
    #[serde(default)]
    pub use_global_memory: Option<kith_protocol::config::ProjectSandboxSetting>,
    /// Pin (`true`) or unpin (`false`) the project. Absent leaves it unchanged.
    #[serde(default)]
    pub pinned: Option<bool>,
}

/// Query parameters for `GET /v1/sessions`.
#[derive(Debug, Default, Deserialize)]
pub struct ListSessionsQuery {
    #[serde(default)]
    pub project_id: Option<ProjectId>,
    #[serde(default)]
    pub include_archived: bool,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Default, Deserialize)]
pub struct UpdateSessionRequest {
    pub provider: Option<String>,
    pub model: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub archived: Option<bool>,
    #[serde(default)]
    pub pinned: Option<bool>,
}

/// Summary row returned inside `GET /v1/sessions`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: SessionId,
    pub project_id: Option<ProjectId>,
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub title_generating: bool,
    pub archived_at: Option<i64>,
    #[serde(default)]
    pub pinned_at: Option<i64>,
    pub cwd: Option<String>,
    #[serde(with = "kith_protocol::provider::identity")]
    pub model: Option<String>,
    pub permission_mode: PermissionMode,
    pub status: SessionStatus,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pending_attention: bool,
    pub last_event_seq: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Response body for `GET /v1/sessions`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListSessionsResponse {
    #[serde(default)]
    pub running_sessions: usize,
    pub sessions: Vec<SessionSummary>,
}

/// Projects registered by sessions, ordered by most recent use.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListProjectsResponse {
    pub projects: Vec<Project>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListRulesResponse {
    pub rules: Vec<PermissionRule>,
}

/// Optional query parameters for `GET /v1/sessions/{id}/events`.
#[derive(Debug, Default, Deserialize)]
pub struct EventsQuery {
    #[serde(default)]
    pub after_seq: Option<u64>,
    pub generation: Option<String>,
}

/// Response body for `GET /v1/plugins`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListPluginsResponse {
    pub plugins: Vec<PluginToggleState>,
}

/// Query for `GET /v1/plugins`: effective state is computed for this project.
#[derive(Debug, Default, Deserialize)]
pub struct ListPluginsQuery {
    #[serde(default)]
    pub project: Option<String>,
}

/// Body for `PUT /v1/plugins/{id}/global` and `PUT /v1/projects/{pid}/plugins/{id}`;
/// `null` (or a missing field) clears the override.
#[derive(Debug, Default, Deserialize)]
pub struct SetPluginToggleRequest {
    #[serde(default)]
    pub enabled: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
pub struct SetSkillToggleRequest {
    pub name: String,
    #[serde(default)]
    pub enabled: Option<bool>,
}

/// Consistent JSON error response returned by HTTP handlers.
#[derive(Debug)]
pub enum ApiError {
    Unauthorized,
    Forbidden(String),
    BadRequest(String),
    NotFound(String),
    Session(SessionError),
    Plugin(PluginError),
}

impl From<SessionError> for ApiError {
    fn from(err: SessionError) -> Self {
        Self::Session(err)
    }
}

impl From<PluginError> for ApiError {
    fn from(err: PluginError) -> Self {
        Self::Plugin(err)
    }
}

impl From<StoreError> for ApiError {
    fn from(err: StoreError) -> Self {
        Self::Session(SessionError::Store(err))
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        use kith_protocol::error::{ErrorCode, ErrorEnvelope, ErrorPayload};

        let (status, payload) = match self {
            Self::Unauthorized => {
                (StatusCode::UNAUTHORIZED, ErrorPayload::new(ErrorCode::Unauthorized, "authentication required"))
            }
            Self::Forbidden(msg) => (StatusCode::FORBIDDEN, ErrorPayload::new(ErrorCode::Forbidden, msg)),
            Self::BadRequest(msg) => (StatusCode::BAD_REQUEST, ErrorPayload::new(ErrorCode::InvalidRequest, msg)),
            Self::NotFound(msg) => (StatusCode::NOT_FOUND, ErrorPayload::new(ErrorCode::NotFound, msg)),
            Self::Plugin(err) => match err {
                PluginError::Manifest(msg) => {
                    (StatusCode::BAD_REQUEST, ErrorPayload::new(ErrorCode::InvalidManifest, msg))
                }
                PluginError::CapabilityDenied(msg) => {
                    (StatusCode::FORBIDDEN, ErrorPayload::new(ErrorCode::CapabilityDenied, msg))
                }
                PluginError::Unavailable(msg) => {
                    (StatusCode::BAD_GATEWAY, ErrorPayload::new(ErrorCode::PluginUnavailable, msg))
                }
                PluginError::Other(msg) => {
                    if msg.contains("not found") {
                        (StatusCode::NOT_FOUND, ErrorPayload::new(ErrorCode::NotFound, msg))
                    } else {
                        (StatusCode::INTERNAL_SERVER_ERROR, ErrorPayload::new(ErrorCode::PluginError, msg))
                    }
                }
            },
            Self::Session(err) => match err {
                SessionError::NotFound(_) | SessionError::Store(StoreError::NotFound(_)) => {
                    (StatusCode::NOT_FOUND, ErrorPayload::new(ErrorCode::NotFound, err.to_string()))
                }
                SessionError::Invalid(_) | SessionError::Store(StoreError::Invalid(_)) => {
                    (StatusCode::BAD_REQUEST, ErrorPayload::new(ErrorCode::InvalidRequest, err.to_string()))
                }
                SessionError::Store(StoreError::Conflict(_)) | SessionError::Conflict(_) | SessionError::Busy(_) => {
                    (StatusCode::CONFLICT, ErrorPayload::new(ErrorCode::Conflict, err.to_string()))
                }
                SessionError::Provider(_) => {
                    (StatusCode::BAD_GATEWAY, ErrorPayload::new(ErrorCode::Unknown, err.to_string()))
                }
                other => {
                    tracing::error!(%other, "internal session error");
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        ErrorPayload::new(ErrorCode::InternalError, "internal server error"),
                    )
                }
            },
        };
        (status, Json(ErrorEnvelope { error: payload })).into_response()
    }
}

/// Stateless health/version router (used before full daemon wiring in M2).
pub fn router() -> Router {
    let started = std::time::Instant::now();
    Router::new().route("/healthz", get(|| async { "ok" })).route("/v1/version", get(move || version(started)))
}

/// Full HTTP API router with health, version, and session endpoints.
fn api_router(state: AppState) -> Router {
    let started = std::time::Instant::now();
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/v1/version", get(move || version(started)))
        .route("/v1/config", get(config).put(save_config))
        .route("/v1/search/config", get(web_search_settings).put(save_web_search_settings))
        .route("/v1/rules", get(list_rules).post(create_rule))
        .route("/v1/rules/{id}", delete(delete_rule).put(update_rule))
        .route("/v1/providers", get(provider_settings).put(save_provider))
        .route("/v1/providers/{id}", delete(delete_provider))
        .route("/v1/providers/test", post(test_provider))
        .route("/v1/providers/openai/login", post(crate::oauth::begin))
        .route("/v1/providers/openai/finish", post(crate::oauth::finish))
        .route("/v1/providers/openai/logout", post(crate::oauth::logout))
        .route("/v1/providers/models/refresh", post(refresh_provider_models))
        .route("/v1/usage", get(usage_report))
        .route("/v1/logs", get(recent_logs))
        .route("/v1/artifacts", get(list_artifacts))
        .route("/v1/artifacts/{id}/content", get(artifact_content))
        .route("/v1/sessions/{id}/artifacts", get(list_session_artifacts))
        .route("/v1/memory", get(list_memories))
        .route("/v1/memory/{id}", patch(update_memory).delete(delete_memory))
        .route("/v1/projects", get(list_projects).post(add_project))
        .route("/v1/browse", post(browse))
        .route(
            "/v1/sessions/{id}/upload",
            post(upload_file).layer(DefaultBodyLimit::max(kith_protocol::files::MAX_UPLOAD_BYTES as usize)),
        )
        .route("/v1/projects/{id}", patch(update_project).delete(delete_project))
        .route("/v1/projects/{id}/git-status", get(project_git_status))
        .route("/v1/sessions", get(list_sessions).post(create_session))
        .route("/v1/sessions/{id}", patch(update_session).delete(delete_session))
        .route("/v1/sessions/{id}", get(get_session))
        .route("/v1/sessions/{id}/history", get(session_history))
        .route("/v1/sessions/{id}/regenerate-title", post(regenerate_session_title))
        .route("/v1/sessions/{id}/messages", post(send_message).layer(DefaultBodyLimit::max(MAX_MESSAGE_BODY_BYTES)))
        .route("/v1/sessions/{id}/queue", get(list_queued))
        .route("/v1/sessions/{id}/queue/{row}", patch(update_queued))
        .route("/v1/sessions/{id}/events", get(session_events))
        .route("/v1/events", get(service_events))
        .route("/v1/sessions/{id}/steer", post(steer_session))
        .route("/v1/sessions/{id}/interrupt", post(interrupt_session))
        .route("/v1/sessions/{id}/compact", post(compact_session))
        .route("/v1/sessions/{id}/fork", post(fork_session))
        .route("/v1/sessions/{id}/edit", post(edit_message))
        .route("/v1/sessions/{id}/checkpoints", get(list_checkpoints))
        .route("/v1/sessions/{id}/jobs", get(list_shell_jobs))
        .route("/v1/sessions/{id}/jobs/{job_id}/stop", post(stop_shell_job))
        .route("/v1/sessions/{id}/subagents", get(list_subagents))
        .route("/v1/sessions/{id}/subagents/{child}/stop", post(stop_subagent))
        .route("/v1/sessions/{id}/subagents/{child}", get(subagent_detail))
        .route("/v1/sessions/{id}/checkpoints/{cid}/restore", post(restore_checkpoint))
        .route("/v1/extensions", get(list_extensions))
        .route("/v1/sessions/{id}/extensions", get(session_extensions))
        .route("/v1/sessions/{id}/permissions/{pid}", post(resolve_permission))
        .route("/v1/sessions/{id}/questions/{qid}", post(answer_question))
        .route("/v1/sessions/{id}/memory-proposals/{pid}", post(resolve_memory_proposal))
        .route("/v1/sessions/{id}/git-status", get(git_status))
        .route("/v1/sessions/{id}/git-diff", get(git_diff))
        .route("/v1/sessions/{id}/turn-files", get(turn_files))
        .route("/v1/sessions/{id}/turn-files/{turn}", get(turn_file_content))
        .route("/v1/sessions/{id}/mode", put(set_session_mode))
        .route("/v1/sessions/{id}/context", get(session_context))
        .route("/v1/plugins", get(list_plugins))
        .route("/v1/plugins/{id}/global", put(set_plugin_global))
        .route("/v1/projects/{pid}/plugins/{id}", put(set_project_plugin))
        .route("/v1/skills", get(list_skills).put(set_global_skill))
        .route("/v1/mcp", get(get_global_mcp).put(put_global_mcp))
        .route("/v1/projects/{pid}/skills", get(list_project_skills).put(set_project_skill))
        .route("/v1/plugins/{id}/enable", post(enable_plugin))
        .route("/v1/plugins/{id}/disable", post(disable_plugin))
        .route("/v1/plugins/{id}/reload", post(reload_plugin))
        .with_state(state)
}

/// Full HTTP API router with origin checks and Bearer or browser session authentication.
pub fn api_router_with_auth(state: AppState, auth: AuthConfig) -> Router {
    let origins: Vec<HeaderValue> =
        auth.allowed_origins().iter().filter_map(|value| HeaderValue::from_str(value).ok()).collect();
    let cors = CorsLayer::new()
        .allow_origin(origins)
        .allow_credentials(true)
        .allow_methods([Method::GET, Method::HEAD, Method::POST, Method::PUT, Method::DELETE])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            header::ACCEPT,
            HeaderName::from_static("last-event-id"),
        ]);
    let sessions = Router::new()
        .route("/v1/auth/methods", get(auth_methods))
        .route("/v1/auth/login-code", post(crate::auth::issue_login_code))
        .route("/v1/auth/session", get(web_session_status).post(create_web_session).delete(delete_web_session))
        .with_state(auth.clone());
    let local_management = Router::new()
        .route("/v1/remote", get(remote_status).put(update_remote_status))
        .route("/v1/services", get(crate::services::list_services).post(crate::services::create_service))
        .route("/v1/services/test", post(crate::services::test_service))
        .route("/v1/services/{id}", put(crate::services::update_service).delete(crate::services::delete_service))
        .route(
            "/v1/services/{id}/{*path}",
            any(crate::services::proxy_service_request)
                .layer(DefaultBodyLimit::max(crate::services::MAX_PROXY_BODY_BYTES)),
        )
        .with_state(state.clone())
        .merge(
            Router::new()
                .route("/v1/auth/password", put(set_owner_password).delete(clear_owner_password))
                .route("/v1/auth/devices", get(list_devices).post(issue_device))
                .route("/v1/auth/devices/{id}", delete(revoke_device))
                .with_state(auth.clone()),
        )
        .layer(middleware::from_fn(require_local_credential_middleware));
    api_router(state)
        .merge(sessions)
        .merge(local_management)
        .layer(middleware::from_fn_with_state(auth.clone(), security_and_auth_middleware))
        .layer(cors)
        .layer(middleware::from_fn_with_state(auth, web_security_middleware))
        // Compress JSON and web assets with brotli or gzip when the client accepts it. The default
        // predicate skips SSE streams, images, and tiny bodies (K-260).
        .layer(CompressionLayer::new())
}

/// Add public web assets while keeping API routes protected by bearer authentication.
pub fn api_router_with_web(state: AppState, auth: AuthConfig, web_dir: PathBuf) -> Router {
    let web_files = |name: &str| ServeFile::new(web_dir.join(name)).precompressed_br().precompressed_gzip();
    let web = Router::new()
        .route_service("/", web_files("index.html"))
        .route_service("/manifest.webmanifest", web_files("manifest.webmanifest"))
        .route_service("/sw.js", web_files("sw.js"))
        .nest_service("/pkg", ServeDir::new(web_dir.join("pkg")).precompressed_br().precompressed_gzip())
        .nest_service("/assets", ServeDir::new(web_dir.join("assets")).precompressed_br().precompressed_gzip())
        .layer(middleware::from_fn_with_state(auth.clone(), web_security_middleware));
    api_router_with_auth(state, auth).merge(web)
}

async fn web_session_status() -> Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn remote_status(
    State(state): State<AppState>,
) -> Result<Json<kith_protocol::remote::RemoteAccessStatus>, ApiError> {
    let remote =
        state.remote.get().ok_or_else(|| ApiError::NotFound("remote entrance control is unavailable".into()))?;
    Ok(Json(remote.refresh_tailscale().await))
}

async fn update_remote_status(
    State(state): State<AppState>,
    Json(req): Json<kith_protocol::remote::UpdateRemoteAccessRequest>,
) -> Result<Json<kith_protocol::remote::RemoteAccessStatus>, ApiError> {
    let remote =
        state.remote.get().ok_or_else(|| ApiError::NotFound("remote entrance control is unavailable".into()))?;
    remote.apply(req).await.map(Json).map_err(ApiError::BadRequest)
}

async fn version(started: std::time::Instant) -> Json<Value> {
    let (os_id, os) = crate::host::host_os();
    Json(json!({
        "name": "kithd",
        "uptime_seconds": started.elapsed().as_secs(),
        "device_expiry_hours": true,
        "version": env!("CARGO_PKG_VERSION"),
        "protocol": kith_protocol::PROTOCOL_VERSION,
        "plugin_api": kith_plugin_api::manifest::PLUGIN_API_VERSION,
        "os_id": os_id,
        "os": os,
    }))
}

async fn upload_file(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<UploadQuery>,
    body: axum::body::Bytes,
) -> Result<Json<kith_protocol::files::UploadFileResult>, ApiError> {
    use kith_protocol::files::UploadFileResult;
    if body.len() as u64 > kith_protocol::files::MAX_UPLOAD_BYTES {
        return Err(ApiError::BadRequest("file exceeds the 50 MiB upload limit".into()));
    }
    let raw_name = query.name.as_deref().unwrap_or("").trim();
    let name = raw_name.rsplit(['/', '\\']).next().unwrap_or("");
    if name.is_empty() || name == "." || name == ".." || name.contains('\0') {
        return Err(ApiError::BadRequest("upload name must be a plain file name".into()));
    }
    let session_id = SessionId::new(id);
    let cwd = state
        .sessions
        .store()
        .call({
            let sid = session_id.clone();
            move |s| Ok(kith_store::session_repo::SessionRepository::new(&s.conn).get(&sid)?.and_then(|row| row.cwd))
        })
        .await?
        .ok_or_else(|| ApiError::NotFound("session has no working directory".into()))?;
    let bytes = body.to_vec();
    let name_owned = name.to_owned();
    let path = tokio::task::spawn_blocking(move || crate::files::write_upload(&cwd, &name_owned, &bytes))
        .await
        .map_err(|err| ApiError::BadRequest(err.to_string()))?
        .map_err(|err| ApiError::BadRequest(err.to_string()))?;
    Ok(Json(UploadFileResult { path }))
}

#[derive(Deserialize)]
struct UploadQuery {
    #[serde(default)]
    name: Option<String>,
}

async fn browse(
    State(state): State<AppState>,
    Json(req): Json<kith_protocol::files::Browse>,
) -> Result<Json<kith_protocol::files::Contents>, ApiError> {
    use kith_protocol::files::Browse;
    let cwd = match &req {
        Browse::Before { session, tool } => {
            let text =
                state.sessions.before_write(session, tool).ok_or_else(|| ApiError::NotFound("write preview".into()))?;
            return Ok(Json(kith_protocol::files::Contents::Text { text }));
        }
        Browse::Folders { .. } => None,
        Browse::ProjectSearch { project, .. } => match project {
            Some(project_id) => Some(project_or_404(&state, project_id.clone()).await?.root_path),
            None => match state.sessions.home() {
                Some(home) => kith_store::layout::DataLayout::new(&home)
                    .ensure_workspace_dir()
                    .ok()
                    .map(|p| p.display().to_string()),
                None => None,
            },
        },
        Browse::Tree { session, .. }
        | Browse::Preview { session, .. }
        | Browse::Download { session, .. }
        | Browse::Search { session, .. } => {
            let id = session.clone();
            state
                .sessions
                .store()
                .call(move |s| {
                    Ok(kith_store::session_repo::SessionRepository::new(&s.conn).get(&id)?.and_then(|row| row.cwd))
                })
                .await?
        }
    };
    let home = state.sessions.home();
    tokio::task::spawn_blocking(move || crate::files::browse(req, cwd.as_deref(), home.as_deref()))
        .await
        .map_err(|err| ApiError::BadRequest(err.to_string()))?
        .map(Json)
        .map_err(|err| ApiError::BadRequest(err.to_string()))
}

async fn list_projects(State(state): State<AppState>) -> Result<Json<ListProjectsResponse>, ApiError> {
    let projects =
        state.sessions.store().call(|s| kith_store::project_repo::ProjectRepository::new(&s.conn).list()).await?;
    Ok(Json(ListProjectsResponse { projects }))
}

/// Register a project by path without starting a session (K-170). `201` when new, `200` when the
/// root was already registered.
async fn add_project(
    State(state): State<AppState>,
    Json(req): Json<AddProjectRequest>,
) -> Result<(StatusCode, Json<Project>), ApiError> {
    let (project, created) = state.sessions.add_project(&req.path).await?;
    Ok((if created { StatusCode::CREATED } else { StatusCode::OK }, Json(project)))
}

async fn update_project(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<UpdateProjectRequest>,
) -> Result<Json<Project>, ApiError> {
    let project_id = ProjectId::new(id);
    if req.sandbox.is_none() && req.memory_enabled.is_none() && req.use_global_memory.is_none() && req.pinned.is_none()
    {
        return Err(ApiError::BadRequest("nothing to update".into()));
    }
    let mut project = None;
    if let Some(setting) = req.sandbox {
        project = Some(state.sessions.set_project_sandbox(&project_id, setting).await?);
    }
    if let Some(enabled) = req.memory_enabled {
        project = Some(state.sessions.set_project_memory_enabled(&project_id, enabled).await?);
    }
    if let Some(setting) = req.use_global_memory {
        project = Some(state.sessions.set_project_use_global_memory(&project_id, setting.override_value()).await?);
    }
    if let Some(pinned) = req.pinned {
        project = Some(state.sessions.set_project_pinned(&project_id, pinned).await?);
    }
    project.ok_or_else(|| ApiError::BadRequest("nothing to update".into())).map(Json)
}

async fn delete_project(State(state): State<AppState>, Path(id): Path<String>) -> Result<StatusCode, ApiError> {
    state.sessions.delete_project(&ProjectId::new(id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn config(State(state): State<AppState>) -> Result<Json<kith_protocol::config::Config>, ApiError> {
    Ok(Json(state.sessions.config().await?))
}

async fn web_search_settings(
    State(state): State<AppState>,
) -> Result<Json<kith_protocol::config::WebSearchSettings>, ApiError> {
    Ok(Json(state.sessions.web_search_settings()?))
}

async fn save_web_search_settings(
    State(state): State<AppState>,
    Json(req): Json<kith_protocol::config::SaveWebSearchRequest>,
) -> Result<Json<kith_protocol::config::WebSearchSettings>, ApiError> {
    Ok(Json(state.sessions.save_web_search_settings(&req)?))
}

#[derive(Debug, Deserialize)]
pub struct ListMemoryQuery {
    pub scope: kith_protocol::memory::MemoryScope,
    #[serde(default)]
    pub project_id: Option<String>,
}

async fn list_memories(
    State(state): State<AppState>,
    Query(query): Query<ListMemoryQuery>,
) -> Result<Json<MemoryListResponse>, ApiError> {
    let project = match (query.scope, query.project_id) {
        (kith_protocol::memory::MemoryScope::Global, None) => None,
        (kith_protocol::memory::MemoryScope::Project, Some(id)) => Some(ProjectId::new(id)),
        _ => return Err(ApiError::BadRequest("memory scope and project_id do not match".into())),
    };
    let scope = query.scope;
    let memories = state
        .sessions
        .store()
        .call(move |store| {
            kith_store::memory_repo::MemoryRepository::new(&store.conn).list_scope(scope, project.as_ref())
        })
        .await?;
    Ok(Json(MemoryListResponse { memories }))
}

#[derive(Debug, Default, Deserialize)]
pub struct UpdateMemoryRequest {
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryListResponse {
    pub memories: Vec<kith_protocol::memory::MemoryRecord>,
}

#[derive(Debug, Default, Deserialize)]
pub struct UsageQuery {
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
}

async fn update_memory(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(request): Json<UpdateMemoryRequest>,
) -> Result<StatusCode, ApiError> {
    if request.content.is_none() && request.tags.is_none() {
        return Err(ApiError::BadRequest("empty memory update".into()));
    }
    let now = kith_core::audit::now_ms();
    state
        .sessions
        .store()
        .call(move |store| {
            let repo = kith_store::memory_repo::MemoryRepository::new(&store.conn);
            let existing = repo.get(&id)?.ok_or(StoreError::NotFound("memory"))?;
            let content = request.content.unwrap_or(existing.content);
            let tags = request.tags.unwrap_or(existing.tags);
            repo.update(&id, &content, &tags, now)
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_memory(State(state): State<AppState>, Path(id): Path<String>) -> Result<StatusCode, ApiError> {
    let now = kith_core::audit::now_ms();
    state
        .sessions
        .store()
        .call(move |store| kith_store::memory_repo::MemoryRepository::new(&store.conn).archive(&id, now))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn usage_report(
    State(state): State<AppState>,
    Query(query): Query<UsageQuery>,
) -> Result<Json<UsageReport>, ApiError> {
    let session = query.session_id.map(SessionId::new);
    let project = query.project_id.map(ProjectId::new);
    Ok(Json(state.sessions.usage_report(session, project).await?))
}

/// Query parameters for `GET /v1/logs`.
#[derive(Debug, Deserialize)]
struct LogsQuery {
    /// Number of trailing log lines to return (default 200, clamped to 1..=2000).
    #[serde(default)]
    limit: Option<usize>,
}

/// Response body for `GET /v1/logs`: the trailing lines of the daemon log file.
#[derive(Debug, Serialize)]
struct LogsResponse {
    lines: Vec<String>,
    /// Path of the log file the lines came from, for the UI's "open folder" hint.
    path: String,
}

async fn recent_logs(
    State(state): State<AppState>,
    Query(query): Query<LogsQuery>,
) -> Result<Json<LogsResponse>, ApiError> {
    let home = state.sessions.home().ok_or_else(|| ApiError::BadRequest("logs unavailable".into()))?;
    let limit = query.limit.unwrap_or(200).clamp(1, 2000);
    let response = tokio::task::spawn_blocking(move || -> Result<LogsResponse, String> {
        let path = crate::logging::LogConfig::from_env(&home).log_path();
        let lines = if path.is_file() {
            let text = std::fs::read_to_string(&path).map_err(|err| err.to_string())?;
            let mut tail: std::collections::VecDeque<String> =
                text.lines().map(kith_core::redact::redact_secrets).collect();
            while tail.len() > limit {
                tail.pop_front();
            }
            tail.into_iter().collect()
        } else {
            Vec::new()
        };
        Ok(LogsResponse { lines, path: path.display().to_string() })
    })
    .await
    .map_err(|err| ApiError::BadRequest(err.to_string()))?
    .map_err(ApiError::BadRequest)?;
    Ok(Json(response))
}

async fn provider_settings(State(state): State<AppState>) -> Result<Json<ProviderSettings>, ApiError> {
    let home = state.sessions.home().ok_or_else(|| ApiError::BadRequest("provider settings unavailable".into()))?;
    let settings = tokio::task::spawn_blocking(move || crate::provider_config::provider_settings(&home))
        .await
        .map_err(|err| ApiError::BadRequest(err.to_string()))?
        .map_err(|err| ApiError::BadRequest(err.to_string()))?;
    Ok(Json(settings))
}

async fn save_provider(
    State(state): State<AppState>,
    Json(request): Json<SaveProviderRequest>,
) -> Result<Json<ProviderSettings>, ApiError> {
    let home = state.sessions.home().ok_or_else(|| ApiError::BadRequest("provider settings unavailable".into()))?;
    let sessions = state.sessions.clone();
    let settings = tokio::task::spawn_blocking(move || {
        crate::with_config_lock(&home, || {
            let settings = crate::provider_config::save_provider(&home, request)?;
            // Rebuild the registry so the saved key or default model is used without restarting kithd.
            // Runs in the same critical section as the file writes so a concurrent config save
            // cannot install a registry built from an older snapshot (K-259).
            let registry = crate::load_provider_registry(&home)?;
            sessions.set_providers(registry);
            Ok::<_, anyhow::Error>(settings)
        })
    })
    .await
    .map_err(|err| ApiError::BadRequest(err.to_string()))?
    .map_err(|err| ApiError::BadRequest(err.to_string()))?;
    Ok(Json(settings))
}

async fn delete_provider(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<ProviderSettings>, ApiError> {
    let home = state.sessions.home().ok_or_else(|| ApiError::BadRequest("provider settings unavailable".into()))?;
    let sessions = state.sessions.clone();
    let settings = tokio::task::spawn_blocking(move || {
        crate::with_config_lock(&home, || {
            let settings = crate::provider_config::delete_provider(&home, &id)?;
            let registry = crate::load_provider_registry(&home)?;
            sessions.set_providers(registry);
            Ok::<_, anyhow::Error>(settings)
        })
    })
    .await
    .map_err(|err| ApiError::BadRequest(err.to_string()))?
    .map_err(|err| ApiError::BadRequest(err.to_string()))?;
    Ok(Json(settings))
}

async fn test_provider(
    State(state): State<AppState>,
    Json(request): Json<SaveProviderRequest>,
) -> Result<Json<ProviderTestResult>, ApiError> {
    let home = state.sessions.home().ok_or_else(|| ApiError::BadRequest("provider settings unavailable".into()))?;
    Ok(Json(crate::provider_config::test_provider(&home, request).await))
}

async fn refresh_provider_models(
    State(state): State<AppState>,
    Json(request): Json<serde_json::Value>,
) -> Result<Json<ProviderSettings>, ApiError> {
    let id = request
        .get("provider")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| ApiError::BadRequest("provider is required".into()))?;
    let home = state.sessions.home().ok_or_else(|| ApiError::BadRequest("provider settings unavailable".into()))?;
    let settings =
        crate::provider_config::refresh_models(&home, id).await.map_err(|err| ApiError::BadRequest(err.to_string()))?;
    if id == "openai" {
        let sessions = state.sessions.clone();
        let _ = tokio::task::spawn_blocking(move || {
            crate::with_config_lock(&home, || {
                if let Ok(registry) = crate::load_provider_registry(&home) {
                    sessions.set_providers(registry);
                }
            });
        })
        .await;
    }
    Ok(Json(settings))
}

async fn list_rules(State(state): State<AppState>) -> Result<Json<ListRulesResponse>, ApiError> {
    let rules = state
        .sessions
        .store()
        .call(|store| kith_store::permission_repo::PermissionRuleRepository::new(&store.conn).list_all())
        .await?;
    Ok(Json(ListRulesResponse { rules }))
}

async fn create_rule(
    State(state): State<AppState>,
    Json(input): Json<RuleInput>,
) -> Result<(StatusCode, Json<PermissionRule>), ApiError> {
    let id = crate::session::SessionManager::next_rule_id()?;
    Ok((StatusCode::CREATED, save_rule(state, id, input, false).await?))
}

async fn update_rule(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<RuleInput>,
) -> Result<Json<PermissionRule>, ApiError> {
    save_rule(state, RuleId::new(id), input, true).await
}

async fn save_rule(
    state: AppState,
    id: RuleId,
    input: RuleInput,
    editing: bool,
) -> Result<Json<PermissionRule>, ApiError> {
    let rule = state
        .sessions
        .store()
        .call(move |store| {
            kith_store::permission_repo::PermissionRuleRepository::new(&store.conn).save_user_rule(
                &id,
                input,
                editing,
                kith_core::audit::now_ms(),
            )
        })
        .await?;
    Ok(Json(rule))
}

async fn delete_rule(State(state): State<AppState>, Path(id): Path<String>) -> Result<StatusCode, ApiError> {
    let id = RuleId::new(id);
    let deleted = state
        .sessions
        .store()
        .call(move |store| kith_store::permission_repo::PermissionRuleRepository::new(&store.conn).delete(&id))
        .await?;
    if deleted { Ok(StatusCode::NO_CONTENT) } else { Err(ApiError::NotFound("rule".into())) }
}

async fn save_config(
    State(state): State<AppState>,
    Json(request): Json<kith_protocol::config::SaveConfigRequest>,
) -> Result<Json<kith_protocol::config::Config>, ApiError> {
    Ok(Json(state.sessions.save_config(request).await?))
}

async fn create_session(
    State(state): State<AppState>,
    Json(req): Json<CreateSessionRequest>,
) -> Result<(StatusCode, Json<CreateSessionResponse>), ApiError> {
    let meta = state
        .sessions
        .create_session(CreateSessionParams {
            expected_project_id: req.expected_project_id,
            cwd: req.cwd.map(PathBuf::from),
            model: req.model,
            permission_mode: req.permission_mode,
        })
        .await?;

    Ok((
        StatusCode::CREATED,
        Json(CreateSessionResponse {
            id: meta.id,
            project_id: meta.project_id,
            cwd: meta.cwd,
            model: meta.model,
            permission_mode: meta.permission_mode,
            status: meta.status,
            created_at: meta.created_at,
        }),
    ))
}

async fn update_session(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(request): Json<UpdateSessionRequest>,
) -> Result<StatusCode, ApiError> {
    let session = SessionId::new(id);
    if let Some(model) = request.model {
        state.sessions.select_model(&session, request.provider.unwrap_or_default(), model).await?;
    }
    if let Some(title) = request.title {
        state.sessions.rename_session(&session, title).await?;
    }
    if let Some(archived) = request.archived {
        state.sessions.set_session_archived(&session, archived).await?;
    }
    if let Some(pinned) = request.pinned {
        state.sessions.set_session_pinned(&session, pinned).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_session(State(state): State<AppState>, Path(id): Path<String>) -> Result<StatusCode, ApiError> {
    state.sessions.delete_session(&SessionId::new(id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn regenerate_session_title(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.sessions.regenerate_title(&SessionId::new(id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_sessions(
    State(state): State<AppState>,
    Query(query): Query<ListSessionsQuery>,
) -> Result<Json<ListSessionsResponse>, ApiError> {
    let limit = query.limit.unwrap_or(50);
    let metas = state.sessions.list_sessions_with_archived(query.project_id, query.include_archived, limit).await?;
    let generating = state.sessions.generating_title_sessions();
    let attention = state.sessions.attention_sessions();
    let sessions = metas
        .into_iter()
        .map(|m| {
            let title_generating = generating.contains(&m.id);
            let pending_attention = attention.contains(&m.id);
            SessionSummary {
                id: m.id,
                project_id: m.project_id,
                title: m.title,
                title_generating,
                archived_at: m.archived_at,
                pinned_at: m.pinned_at,
                cwd: m.cwd,
                model: m.model,
                permission_mode: m.permission_mode,
                status: m.status,
                pending_attention,
                last_event_seq: m.last_event_seq,
                created_at: m.created_at,
                updated_at: m.updated_at,
            }
        })
        .collect();
    let running_sessions = state.sessions.running_session_count();
    Ok(Json(ListSessionsResponse { running_sessions, sessions }))
}

#[derive(Deserialize)]
struct SessionSnapshotQuery {
    #[serde(default)]
    tail: bool,
}

async fn get_session(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<SessionSnapshotQuery>,
) -> Result<Json<SessionSnapshot>, ApiError> {
    let mut snap = state.sessions.snapshot(&SessionId::new(id)).await?;
    snap.generation = Some(state.generation);
    Ok(Json(if query.tail { snap.into_tail() } else { snap }))
}

#[derive(Deserialize)]
struct HistoryQuery {
    leaf: kith_protocol::ids::EntryId,
    before: usize,
    #[serde(default)]
    from: Option<usize>,
}

async fn session_history(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<HistoryQuery>,
) -> Result<Json<kith_protocol::history::HistoryPage>, ApiError> {
    Ok(Json(state.sessions.history_page(&SessionId::new(id), query.leaf, query.before, query.from).await?))
}

async fn send_message(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<SendMessageRequest>,
) -> Result<(StatusCode, Json<SendMessageResponse>), ApiError> {
    if req.text.trim().is_empty() && req.images.is_empty() {
        return Err(ApiError::BadRequest("message text or images must not be empty".into()));
    }
    validate_images(&req.images)?;
    let session_id = SessionId::new(id);
    let status = state
        .sessions
        .send_with_mode_and_images(
            &session_id,
            req.text,
            req.images,
            req.busy_mode.unwrap_or(kith_protocol::command::BusyMode::FollowUp),
        )
        .await?;
    Ok((StatusCode::ACCEPTED, Json(SendMessageResponse { session_id, status })))
}

fn validate_images(images: &[ImageAttachment]) -> Result<(), ApiError> {
    use base64::Engine as _;
    if images.len() > MAX_IMAGES_PER_MESSAGE {
        return Err(ApiError::BadRequest("too many images".into()));
    }
    for image in images {
        if !matches!(image.media_type.as_str(), "image/png" | "image/jpeg" | "image/gif" | "image/webp") {
            return Err(ApiError::BadRequest("unsupported image type".into()));
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&image.data)
            .map_err(|_| ApiError::BadRequest("invalid image data".into()))?;
        if bytes.len() > MAX_IMAGE_BYTES {
            return Err(ApiError::BadRequest("image is too large".into()));
        }
    }
    Ok(())
}

async fn list_queued(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<kith_protocol::command::QueuedMessage>>, ApiError> {
    Ok(Json(state.sessions.list_queued(&SessionId::new(id)).await?))
}

async fn update_queued(
    State(state): State<AppState>,
    Path((id, row)): Path<(String, i64)>,
    Json(action): Json<kith_protocol::command::QueueAction>,
) -> Result<Json<Vec<kith_protocol::command::QueuedMessage>>, ApiError> {
    let id = SessionId::new(id);
    state.sessions.update_queued(&id, row, action).await?;
    Ok(Json(state.sessions.list_queued(&id).await?))
}

async fn steer_session(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<SteerRequest>,
) -> Result<(StatusCode, Json<SendMessageResponse>), ApiError> {
    if req.text.trim().is_empty() {
        return Err(ApiError::BadRequest("steer text must not be empty".into()));
    }
    let session_id = SessionId::new(id);
    let status = if req.now {
        state.sessions.send_now(&session_id, req.text).await?
    } else {
        state.sessions.steer(&session_id, req.text).await?
    };
    Ok((StatusCode::ACCEPTED, Json(SendMessageResponse { session_id, status })))
}

async fn interrupt_session(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<InterruptResponse>, ApiError> {
    let session_id = SessionId::new(id);
    let interrupted = state.sessions.interrupt(&session_id).await?;
    Ok(Json(InterruptResponse { session_id, interrupted }))
}

async fn compact_session(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<CompactOutcome>, ApiError> {
    let outcome = state.sessions.compact_session(&SessionId::new(id)).await?;
    Ok(Json(outcome))
}

async fn fork_session(
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<ForkSessionRequest>>,
) -> Result<(StatusCode, Json<CreateSessionResponse>), ApiError> {
    let (from_entry, before) = body.map(|Json(req)| (req.from_entry, req.before)).unwrap_or((None, false));
    let meta = state.sessions.fork_session(&SessionId::new(id), from_entry, before).await?;
    Ok((
        StatusCode::CREATED,
        Json(CreateSessionResponse {
            id: meta.id,
            project_id: meta.project_id,
            cwd: meta.cwd,
            model: meta.model,
            permission_mode: meta.permission_mode,
            status: meta.status,
            created_at: meta.created_at,
        }),
    ))
}

async fn edit_message(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<EditMessageRequest>,
) -> Result<(StatusCode, Json<SendMessageResponse>), ApiError> {
    let session_id = SessionId::new(id);
    let status =
        state.sessions.edit_message_with_restore(&session_id, req.entry_id, req.text, req.restore_checkpoint).await?;
    Ok((StatusCode::ACCEPTED, Json(SendMessageResponse { session_id, status })))
}

async fn list_checkpoints(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<ListCheckpointsResponse>, ApiError> {
    let checkpoints = state.sessions.list_checkpoints(&SessionId::new(id)).await?;
    Ok(Json(ListCheckpointsResponse { checkpoints }))
}

async fn list_shell_jobs(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<kith_protocol::event::ShellJobList>, ApiError> {
    let jobs = state.sessions.list_shell_jobs(&SessionId::new(id)).await?;
    Ok(Json(kith_protocol::event::ShellJobList { jobs }))
}

async fn stop_shell_job(
    State(state): State<AppState>,
    Path((id, job_id)): Path<(String, String)>,
) -> Result<Json<kith_protocol::event::ShellJob>, ApiError> {
    let job = state.sessions.stop_shell_job(&SessionId::new(id), &job_id).await?;
    Ok(Json(job))
}

async fn list_subagents(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<kith_protocol::event::SubagentTaskList>, ApiError> {
    let tasks = state.sessions.list_subagent_tasks(&SessionId::new(id)).await?;
    Ok(Json(kith_protocol::event::SubagentTaskList { tasks }))
}

async fn stop_subagent(
    State(state): State<AppState>,
    Path((id, child)): Path<(String, String)>,
) -> Result<Json<kith_protocol::event::SubagentStopResult>, ApiError> {
    let child = SessionId::new(child);
    let stopped = state.sessions.stop_subagent(&SessionId::new(id), &child).await?;
    Ok(Json(kith_protocol::event::SubagentStopResult { child, stopped }))
}

async fn subagent_detail(
    State(state): State<AppState>,
    Path((id, child)): Path<(String, String)>,
) -> Result<Json<kith_protocol::event::SubagentDetail>, ApiError> {
    let detail = state.sessions.subagent_detail(&SessionId::new(id), &SessionId::new(child)).await?;
    Ok(Json(detail))
}

async fn restore_checkpoint(
    State(state): State<AppState>,
    Path((id, cid)): Path<(String, String)>,
    body: Option<Json<RestoreCheckpointRequest>>,
) -> Result<Json<RestoreCheckpointResult>, ApiError> {
    let dry_run = body.map(|Json(req)| req.dry_run).unwrap_or(false);
    let result = state.sessions.restore_checkpoint(&SessionId::new(id), &CheckpointId::new(cid), dry_run).await?;
    Ok(Json(result))
}

#[derive(Debug, Deserialize)]
struct ExtensionsQuery {
    #[serde(default)]
    project_id: Option<String>,
}

async fn list_extensions(
    State(state): State<AppState>,
    Query(query): Query<ExtensionsQuery>,
) -> Result<Json<SessionExtensions>, ApiError> {
    let project_id = query.project_id.filter(|id| !id.is_empty()).map(ProjectId::new);
    let extensions = state.sessions.extensions_for_project(project_id.as_ref()).await?;
    Ok(Json(extensions))
}

async fn session_extensions(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<SessionExtensions>, ApiError> {
    let extensions = state.sessions.session_extensions(&SessionId::new(id)).await?;
    Ok(Json(extensions))
}

async fn set_session_mode(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<SetModeRequest>,
) -> Result<Json<SetModeResponse>, ApiError> {
    let session_id = SessionId::new(id);
    let permission_mode = state.sessions.set_permission_mode(&session_id, req.mode).await?;
    Ok(Json(SetModeResponse { session_id, permission_mode }))
}

async fn resolve_permission(
    State(state): State<AppState>,
    Path((id, pid)): Path<(String, String)>,
    Json(reply): Json<PermissionReply>,
) -> Result<Json<ResolvePermissionResponse>, ApiError> {
    let session_id = SessionId::new(id);
    let request_id = PermissionRequestId::new(pid);
    state.sessions.resolve_permission(&session_id, &request_id, reply).await?;
    Ok(Json(ResolvePermissionResponse { session_id, request_id, resolved: true }))
}

#[derive(Debug, Deserialize)]
struct ResolveMemoryProposalRequest {
    accepted: bool,
}

async fn resolve_memory_proposal(
    State(state): State<AppState>,
    Path((id, pid)): Path<(String, String)>,
    Json(req): Json<ResolveMemoryProposalRequest>,
) -> Result<StatusCode, ApiError> {
    let session_id = SessionId::new(id);
    state.sessions.resolve_memory_proposal(&session_id, &pid, req.accepted).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn answer_question(
    State(state): State<AppState>,
    Path((id, qid)): Path<(String, String)>,
    Json(req): Json<AnswerQuestionRequest>,
) -> Result<Json<AnswerQuestionResponse>, ApiError> {
    let session_id = SessionId::new(id);
    let question_id = QuestionId::new(qid);
    state.sessions.answer_question(&session_id, &question_id, req.answer).await?;
    Ok(Json(AnswerQuestionResponse { session_id, question_id, answered: true }))
}

fn parse_last_event_id(headers: &HeaderMap, query: &EventsQuery) -> Result<Option<u64>, ApiError> {
    if let Some(raw) = headers.get("last-event-id") {
        let text =
            raw.to_str().map_err(|_| ApiError::BadRequest("Last-Event-ID header must be valid ASCII".into()))?.trim();
        if !text.is_empty() {
            let seq = text
                .parse::<u64>()
                .map_err(|_| ApiError::BadRequest("Last-Event-ID header must be an unsigned integer".into()))?;
            return Ok(Some(seq));
        }
    }
    Ok(query.after_seq)
}

async fn session_events(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<EventsQuery>,
    auth_lifetime: Option<Extension<AuthLifetime>>,
    headers: HeaderMap,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, ApiError> {
    let after_seq = parse_last_event_id(&headers, &query)?;
    let session_id = SessionId::new(id);
    let sub = if query.generation.as_ref().is_some_and(|generation| generation != &state.generation) {
        None
    } else {
        Some(state.sessions.subscribe(&session_id, after_seq).await?)
    };

    let stream = stream::unfold(
        (sub, session_id, false, auth_lifetime.map(|Extension(lifetime)| lifetime)),
        |(mut sub, session_id, ended, auth_lifetime)| async move {
            if ended {
                return None;
            }
            let Some(subscription) = sub.as_mut() else {
                let event = Event::default().event("resync").data(json!({ "reason": "service_restarted" }).to_string());
                return Some((Ok(event), (sub, session_id, true, auth_lifetime)));
            };
            let result = if let Some(lifetime) = &auth_lifetime {
                tokio::select! {
                    biased;
                    _ = lifetime.closed() => return None,
                    result = subscription.recv() => {
                        if !lifetime.is_active() { return None; }
                        result
                    }
                }
            } else {
                subscription.recv().await
            };
            match result {
                Ok(envelope) => {
                    let event = match Event::default().id(envelope.seq.to_string()).json_data(&envelope) {
                        Ok(ev) => ev,
                        Err(err) => {
                            tracing::error!(session_id = %session_id, seq = envelope.seq, %err, "failed to serialize SSE event");
                            Event::default()
                                .event("resync")
                                .data(json!({ "session_id": session_id, "reason": "serialization_error" }).to_string())
                        }
                    };
                    Some((Ok(event), (sub, session_id, false, auth_lifetime)))
                }
                Err(SubscriptionError::ResyncRequired { skipped }) => {
                    let payload = json!({ "session_id": session_id, "skipped": skipped });
                    let event = Event::default().event("resync").data(payload.to_string());
                    Some((Ok(event), (sub, session_id, true, auth_lifetime)))
                }
                Err(SubscriptionError::Closed) => None,
            }
        },
    );

    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)).text("keep-alive")))
}

/// Service-level summary stream (K-230): one lightweight SSE stream per client connection.
///
/// Sends `sessions` with the full session list on connect and after list changes, and `change`
/// with a [`SummaryChange`] when a session starts or ends a turn, waits for approval, or is renamed.
async fn service_events(
    State(state): State<AppState>,
    auth_lifetime: Option<Extension<AuthLifetime>>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, ApiError> {
    let changes = state.sessions.subscribe_summary();
    let sessions = summary_sessions(&state).await?;
    let stream = stream::unfold(
        (state, changes, Some(sessions), auth_lifetime.map(|Extension(lifetime)| lifetime), false),
        |(state, mut changes, first, auth_lifetime, ended)| async move {
            if ended {
                return None;
            }
            if let Some(sessions) = first {
                let event = Event::default()
                    .event("sessions")
                    .json_data(serde_json::json!({ "sessions": sessions }))
                    .unwrap_or_else(|_| Event::default());
                return Some((Ok(event), (state, changes, None, auth_lifetime, false)));
            }
            let received = if let Some(lifetime) = &auth_lifetime {
                tokio::select! {
                    biased;
                    _ = lifetime.closed() => return None,
                    result = changes.recv() => {
                        if !lifetime.is_active() { return None; }
                        result
                    }
                }
            } else {
                changes.recv().await
            };
            let (event, ended) = match received {
                Ok(change) if change.kind == SummaryChangeKind::List => match summary_sessions(&state).await {
                    Ok(sessions) => (
                        Event::default()
                            .event("sessions")
                            .json_data(serde_json::json!({ "sessions": sessions }))
                            .unwrap_or_else(|_| Event::default()),
                        false,
                    ),
                    Err(_) => (Event::default().event("resync").data("{}"), false),
                },
                Ok(change) => {
                    (Event::default().event("change").json_data(&change).unwrap_or_else(|_| Event::default()), false)
                }
                Err(broadcast::error::RecvError::Lagged(_)) => match summary_sessions(&state).await {
                    Ok(sessions) => (
                        Event::default()
                            .event("sessions")
                            .json_data(serde_json::json!({ "sessions": sessions }))
                            .unwrap_or_else(|_| Event::default()),
                        false,
                    ),
                    Err(_) => (Event::default().event("resync").data("{}"), false),
                },
                Err(broadcast::error::RecvError::Closed) => (Event::default().comment("closed"), true),
            };
            Some((Ok(event), (state, changes, None, auth_lifetime, ended)))
        },
    );
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)).text("keep-alive")))
}

async fn summary_sessions(state: &AppState) -> Result<Vec<SessionSummary>, ApiError> {
    let metas = state.sessions.list_sessions_with_archived(None, false, 200).await?;
    let generating = state.sessions.generating_title_sessions();
    let attention = state.sessions.attention_sessions();
    Ok(metas
        .into_iter()
        .map(|m| {
            let title_generating = generating.contains(&m.id);
            let pending_attention = attention.contains(&m.id);
            SessionSummary {
                id: m.id,
                project_id: m.project_id,
                title: m.title,
                title_generating,
                archived_at: m.archived_at,
                pinned_at: m.pinned_at,
                cwd: m.cwd,
                model: m.model,
                permission_mode: m.permission_mode,
                status: m.status,
                pending_attention,
                last_event_seq: m.last_event_seq,
                created_at: m.created_at,
                updated_at: m.updated_at,
            }
        })
        .collect())
}

async fn list_plugins(
    State(state): State<AppState>,
    Query(query): Query<ListPluginsQuery>,
) -> Result<Json<ListPluginsResponse>, ApiError> {
    let project = match query.project {
        Some(id) => Some(project_or_404(&state, ProjectId::new(id)).await?),
        None => None,
    };
    let mut plugins = state
        .sessions
        .plugins()
        .toggle_states(project.as_ref().map(|p| &p.id), project.as_ref().map(|p| std::path::Path::new(&p.root_path)))
        .await?;
    if let Some(memory) = plugins.iter_mut().find(|plugin| plugin.summary.id.as_str() == kith_protocol::plugins::MEMORY)
    {
        let config = state.sessions.config().await?;
        memory.global = Some(config.memory.global);
        match &project {
            Some(project) => {
                memory.project = Some(project.memory_enabled);
                memory.effective = config.memory.layers(project.memory_enabled, project.use_global_memory).any();
            }
            None => {
                memory.project = None;
                memory.effective = config.memory.global;
            }
        }
    }
    Ok(Json(ListPluginsResponse { plugins }))
}

async fn project_or_404(state: &AppState, id: ProjectId) -> Result<Project, ApiError> {
    state
        .sessions
        .store()
        .call(move |s| kith_store::project_repo::ProjectRepository::new(&s.conn).get(&id))
        .await?
        .ok_or_else(|| ApiError::NotFound("project not found".into()))
}

async fn get_global_mcp(State(state): State<AppState>) -> Result<Json<kith_protocol::mcp::McpConfig>, ApiError> {
    let home = state.sessions.home().ok_or_else(|| ApiError::BadRequest("MCP home is unavailable".into()))?;
    let config = crate::plugins::mcp_config::load_config(&home)?;
    Ok(Json(config))
}

async fn put_global_mcp(
    State(state): State<AppState>,
    Json(req): Json<kith_protocol::mcp::SaveMcpConfig>,
) -> Result<Json<kith_protocol::mcp::McpConfig>, ApiError> {
    let _guard = state.mcp_write.lock().await;
    let home = state.sessions.home().ok_or_else(|| ApiError::BadRequest("MCP home is unavailable".into()))?;
    let saved = crate::plugins::mcp_config::save_config(&home, req).map_err(|err| match err {
        crate::plugins::mcp_config::SaveMcpError::Conflict => ApiError::Session(SessionError::Store(
            StoreError::Conflict("MCP configuration changed; reload before saving".into()),
        )),
        crate::plugins::mcp_config::SaveMcpError::Plugin(err) => ApiError::from(err),
    })?;
    state.sessions.plugins().refresh_from_dir().await;
    state.sessions.plugins().sync_registry().await;
    Ok(Json(saved))
}

fn reject_builtin_toggle(id: &PluginId) -> Result<(), ApiError> {
    if id.as_str() == kith_protocol::plugins::MEMORY {
        return Err(ApiError::BadRequest(format!("plugin `{id}` follows `kith memory on/off`")));
    }
    Ok(())
}

async fn toggle_state_of(
    state: &AppState,
    project: Option<&Project>,
    id: &PluginId,
) -> Result<Json<PluginToggleState>, ApiError> {
    state
        .sessions
        .plugins()
        .toggle_states(project.map(|p| &p.id), project.map(|p| std::path::Path::new(&p.root_path)))
        .await?
        .into_iter()
        .find(|p| &p.summary.id == id)
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("plugin `{id}` not found")))
}

/// Set or clear the global override. Turning a plugin off stops it; turning it on only records
/// the override, and the next turn that needs it starts it (K-158 D3).
async fn set_plugin_global(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<SetPluginToggleRequest>,
) -> Result<Json<PluginToggleState>, ApiError> {
    let pid = PluginId::new(id);
    reject_builtin_toggle(&pid)?;
    state.sessions.plugins().set_global(&pid, req.enabled).await?;
    toggle_state_of(&state, None, &pid).await
}

/// Set or clear a project override; effective state is reported for Coding.
async fn set_project_plugin(
    State(state): State<AppState>,
    Path((project_id, id)): Path<(String, String)>,
    Json(req): Json<SetPluginToggleRequest>,
) -> Result<Json<PluginToggleState>, ApiError> {
    let pid = PluginId::new(id);
    reject_builtin_toggle(&pid)?;
    let project = project_or_404(&state, ProjectId::new(project_id)).await?;
    state.sessions.plugins().set_project_override(&project.id, &pid, req.enabled).await?;
    let next = toggle_state_of(&state, Some(&project), &pid).await?;
    if !next.0.effective {
        state.sessions.plugins().stop_stdio_for_cwd(std::path::Path::new(&project.root_path), Some(&pid)).await;
    }
    Ok(next)
}

async fn skill_states(state: &AppState, project: Option<&Project>) -> Result<Vec<SkillToggleState>, ApiError> {
    let home = state.sessions.home();
    let root = project.map(|p| std::path::PathBuf::from(&p.root_path));
    let user_home = state.sessions.user_home();
    let registry =
        kith_core::extensions::ExtensionRegistry::discover(home.as_deref(), user_home.as_deref(), root.as_deref());
    let project_id = project.map(|p| p.id.clone());
    let (global, project_overrides) = state
        .sessions
        .store()
        .call(move |s| {
            let repo = kith_store::skill_prefs_repo::SkillPrefsRepository::new(&s.conn);
            let global = repo.global_overrides()?;
            let project = project_id.as_ref().map(|id| repo.project_overrides(id)).transpose()?.unwrap_or_default();
            Ok((global, project))
        })
        .await?;
    Ok(registry
        .skills()
        .map(|skill| {
            let global = global.get(&skill.name).copied();
            let project = project_overrides.get(&skill.name).copied();
            SkillToggleState {
                skill: SkillSummary {
                    name: skill.name.clone(),
                    description: skill.description.clone(),
                    scope: skill.scope,
                    source: skill.source.clone(),
                },
                global,
                project,
                effective: project.or(global).unwrap_or(true),
            }
        })
        .collect())
}

async fn list_skills(State(state): State<AppState>) -> Result<Json<Vec<SkillToggleState>>, ApiError> {
    Ok(Json(skill_states(&state, None).await?))
}

async fn list_project_skills(
    State(state): State<AppState>,
    Path(pid): Path<String>,
) -> Result<Json<Vec<SkillToggleState>>, ApiError> {
    let project = project_or_404(&state, ProjectId::new(pid)).await?;
    Ok(Json(skill_states(&state, Some(&project)).await?))
}

async fn set_global_skill(
    State(state): State<AppState>,
    Json(req): Json<SetSkillToggleRequest>,
) -> Result<Json<Vec<SkillToggleState>>, ApiError> {
    let name = req.name.trim().to_owned();
    if name.is_empty() {
        return Err(ApiError::BadRequest("skill name is required".into()));
    }
    state
        .sessions
        .store()
        .call(move |s| kith_store::skill_prefs_repo::SkillPrefsRepository::new(&s.conn).set_global(&name, req.enabled))
        .await?;
    Ok(Json(skill_states(&state, None).await?))
}

async fn set_project_skill(
    State(state): State<AppState>,
    Path(pid): Path<String>,
    Json(req): Json<SetSkillToggleRequest>,
) -> Result<Json<Vec<SkillToggleState>>, ApiError> {
    let name = req.name.trim().to_owned();
    if name.is_empty() {
        return Err(ApiError::BadRequest("skill name is required".into()));
    }
    let project = project_or_404(&state, ProjectId::new(pid)).await?;
    let project_id = project.id.clone();
    state
        .sessions
        .store()
        .call(move |s| {
            kith_store::skill_prefs_repo::SkillPrefsRepository::new(&s.conn).set_project(
                &project_id,
                &name,
                req.enabled,
            )
        })
        .await?;
    Ok(Json(skill_states(&state, Some(&project)).await?))
}

async fn session_context(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<kith_protocol::context::SessionContext>, ApiError> {
    Ok(Json(state.sessions.context(&SessionId::new(id)).await?))
}

async fn enable_plugin(State(state): State<AppState>, Path(id): Path<String>) -> Result<Json<PluginSummary>, ApiError> {
    let pid = PluginId::new(id);
    state.sessions.plugins().enable(&pid).await?;
    let summary = state
        .sessions
        .plugins()
        .summary(&pid)
        .await
        .ok_or_else(|| ApiError::NotFound(format!("plugin `{pid}` not found")))?;
    Ok(Json(summary))
}

async fn disable_plugin(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<PluginSummary>, ApiError> {
    let pid = PluginId::new(id);
    state.sessions.plugins().disable(&pid).await?;
    let summary = state
        .sessions
        .plugins()
        .summary(&pid)
        .await
        .ok_or_else(|| ApiError::NotFound(format!("plugin `{pid}` not found")))?;
    Ok(Json(summary))
}

async fn reload_plugin(State(state): State<AppState>, Path(id): Path<String>) -> Result<Json<PluginSummary>, ApiError> {
    let pid = PluginId::new(id);
    state.sessions.plugins().reload(&pid).await?;
    let summary = state
        .sessions
        .plugins()
        .summary(&pid)
        .await
        .ok_or_else(|| ApiError::NotFound(format!("plugin `{pid}` not found")))?;
    Ok(Json(summary))
}

async fn git_status(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Option<kith_protocol::files::GitStatus>>, ApiError> {
    let session = SessionId::new(id);
    let cwd = state
        .sessions
        .store()
        .call(move |s| {
            Ok(kith_store::session_repo::SessionRepository::new(&s.conn).get(&session)?.and_then(|row| row.cwd))
        })
        .await?;
    let Some(cwd) = cwd else { return Ok(Json(None)) };
    Ok(Json(crate::git::status(std::path::Path::new(&cwd)).await))
}

async fn turn_files(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<kith_protocol::files::TurnFileResult>>, ApiError> {
    let session = SessionId::new(id);
    let result = state
        .sessions
        .store()
        .call(move |store| {
            kith_store::session_repo::SessionRepository::new(&store.conn)
                .get(&session)?
                .ok_or(kith_store::StoreError::NotFound("session"))?;
            kith_store::turn_files_repo::TurnFilesRepository::new(&store.conn).list(&session)
        })
        .await?;
    Ok(Json(result))
}

#[derive(Deserialize)]
struct TurnFileQuery {
    path: String,
}

async fn turn_file_content(
    State(state): State<AppState>,
    Path((id, turn)): Path<(String, u32)>,
    Query(query): Query<TurnFileQuery>,
) -> Result<Json<Option<kith_protocol::files::TurnFileContent>>, ApiError> {
    let session = SessionId::new(id);
    let result = state
        .sessions
        .store()
        .call(move |store| {
            kith_store::session_repo::SessionRepository::new(&store.conn)
                .get(&session)?
                .ok_or(kith_store::StoreError::NotFound("session"))?;
            kith_store::turn_files_repo::TurnFilesRepository::new(&store.conn).file(&session, turn, &query.path)
        })
        .await?;
    Ok(Json(result))
}

async fn project_git_status(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Option<kith_protocol::files::GitStatus>>, ApiError> {
    let project_id = ProjectId::new(id);
    let project = state
        .sessions
        .store()
        .call(move |s| kith_store::project_repo::ProjectRepository::new(&s.conn).get(&project_id))
        .await?
        .ok_or_else(|| ApiError::NotFound("project".into()))?;
    Ok(Json(crate::git::status(std::path::Path::new(&project.root_path)).await))
}

#[derive(Deserialize)]
struct GitDiffQuery {
    path: String,
    #[serde(default)]
    staged: bool,
}

async fn git_diff(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<GitDiffQuery>,
) -> Result<Json<Option<kith_protocol::files::GitDiff>>, ApiError> {
    let session = SessionId::new(id);
    let cwd = state
        .sessions
        .store()
        .call(move |s| {
            Ok(kith_store::session_repo::SessionRepository::new(&s.conn).get(&session)?.and_then(|row| row.cwd))
        })
        .await?;
    let Some(cwd) = cwd else { return Ok(Json(None)) };
    Ok(Json(crate::git::diff(std::path::Path::new(&cwd), &query.path, query.staged).await))
}

#[derive(Deserialize)]
struct ArtifactsQuery {
    #[serde(default)]
    session_id: Option<String>,
    #[serde(default)]
    project_id: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
}

async fn list_artifacts(
    State(state): State<AppState>,
    Query(query): Query<ArtifactsQuery>,
) -> Result<Json<ArtifactListResponse>, ApiError> {
    let session_id = query.session_id.filter(|s| !s.is_empty()).map(SessionId::new);
    let project_id = query.project_id.filter(|s| !s.is_empty()).map(ProjectId::new);
    let kind = match query.kind.as_deref().filter(|s| !s.is_empty()) {
        Some(raw) => Some(raw.parse::<ArtifactKind>().map_err(ApiError::BadRequest)?),
        None => None,
    };
    let limit = query.limit.unwrap_or(200);
    let artifacts = state
        .sessions
        .store()
        .call(move |s| {
            kith_store::artifact_repo::ArtifactRepository::new(&s.conn).list(
                session_id.as_ref(),
                project_id.as_ref(),
                kind,
                limit,
            )
        })
        .await?;
    Ok(Json(ArtifactListResponse { artifacts }))
}

async fn list_session_artifacts(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<ArtifactListResponse>, ApiError> {
    let session_id = SessionId::new(id);
    let artifacts = state
        .sessions
        .store()
        .call(move |s| {
            kith_store::artifact_repo::ArtifactRepository::new(&s.conn).list(Some(&session_id), None, None, 500)
        })
        .await?;
    Ok(Json(ArtifactListResponse { artifacts }))
}

#[derive(Deserialize)]
struct ArtifactContentQuery {
    #[serde(default)]
    download: bool,
}

async fn artifact_content(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<ArtifactContentQuery>,
) -> Result<Response, ApiError> {
    let artifact_id = ArtifactId::new(id);
    let artifact = state
        .sessions
        .store()
        .call(move |s| kith_store::artifact_repo::ArtifactRepository::new(&s.conn).get(&artifact_id))
        .await?
        .ok_or_else(|| ApiError::NotFound("artifact not found".into()))?;
    if artifact.kind == ArtifactKind::Link {
        return Err(ApiError::BadRequest("link artifacts do not have downloadable content".into()));
    }
    let abs =
        artifact.absolute_path.as_deref().ok_or_else(|| ApiError::NotFound("artifact has no file path".into()))?;
    let path = std::path::PathBuf::from(abs);
    if crate::artifacts::is_sensitive_artifact_path(&path, state.sessions.home().as_deref()) {
        return Err(ApiError::Forbidden("access to sensitive artifact path is forbidden".into()));
    }
    let meta =
        tokio::fs::metadata(&path).await.map_err(|_| ApiError::NotFound("artifact file no longer exists".into()))?;
    if !meta.is_file() {
        return Err(ApiError::NotFound("artifact file no longer exists".into()));
    }
    if meta.len() > crate::artifacts::MAX_ARTIFACT_CONTENT_BYTES {
        return Err(ApiError::BadRequest("artifact file exceeds 25 MiB preview/download limit".into()));
    }
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|err| ApiError::BadRequest(format!("failed to read artifact file: {err}")))?;
    let media_type = crate::artifacts::media_type_for_path(&path);
    let safe_name: String = artifact
        .title
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
        .collect();
    let safe_name = if safe_name.is_empty() { "artifact".to_owned() } else { safe_name };
    let disposition = if query.download {
        format!("attachment; filename=\"{safe_name}\"")
    } else {
        format!("inline; filename=\"{safe_name}\"")
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, media_type)
        .header(header::CONTENT_DISPOSITION, disposition)
        .body(axum::body::Body::from(bytes))
        .map_err(|err| ApiError::BadRequest(err.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn version_reports_protocol() {
        let Json(v) = version(std::time::Instant::now()).await;
        assert!(v["uptime_seconds"].is_u64());
        assert_eq!(v["protocol"], kith_protocol::PROTOCOL_VERSION);
        assert!(v["os_id"].as_str().is_some_and(|id| !id.is_empty()));
        assert!(v["os"].as_str().is_some_and(|name| !name.is_empty()));
    }

    /// A provider save and a config save that overlap must neither lose an update nor leave the
    /// registry built from an older snapshot (K-259). The provider save starts first and is paused
    /// inside the lock; the config save cannot read or write until it finishes.
    ///
    /// Multi-threaded because the test blocks a worker on a condvar while tasks run.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_config_and_provider_saves_keep_both_updates_and_one_registry() {
        use crate::session::SessionManagerConfig;
        use axum::{
            body::Body,
            http::{Method, Request, StatusCode, header},
        };
        use http_body_util::BodyExt;
        use kith_protocol::config::{Config, SaveConfigRequest};
        use kith_protocol::provider::SaveProviderRequest;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Condvar, Mutex};
        use tower::ServiceExt;

        let home = tempfile::tempdir().unwrap();
        let store = kith_store::StoreHandle::spawn(kith_store::Store::open_in_memory().unwrap()).unwrap();
        let mut cfg =
            SessionManagerConfig::new(Arc::new(kith_core::provider::FakeProvider::new(vec![]))).without_model_titles();
        cfg.data_layout = Some(kith_store::layout::DataLayout::new(home.path()));
        let sessions = SessionManager::new(store, cfg);
        let app = api_router_with_auth(AppState::new(sessions.clone()), AuthConfig::local("test-token"));

        let entered = Arc::new((Mutex::new(false), Condvar::new()));
        let release = Arc::new((Mutex::new(false), Condvar::new()));
        let paused = Arc::new(AtomicBool::new(true));
        let (e, r, p) = (Arc::clone(&entered), Arc::clone(&release), Arc::clone(&paused));
        let target = home.path().to_path_buf();
        crate::test_hooks::set_after_lock(Some(Arc::new(move |path| {
            if path != target.as_path() || !p.swap(false, Ordering::SeqCst) {
                return;
            }
            *e.0.lock().unwrap() = true;
            e.1.notify_all();
            let mut released = r.0.lock().unwrap();
            while !*released {
                released = r.1.wait(released).unwrap();
            }
        })));

        let send = |method: Method, uri: String, body: Option<serde_json::Value>| {
            let app = app.clone();
            async move {
                let mut builder =
                    Request::builder().method(method).uri(uri).header(header::AUTHORIZATION, "Bearer test-token");
                let body = match body {
                    Some(value) => {
                        builder = builder.header(header::CONTENT_TYPE, "application/json");
                        Body::from(serde_json::to_vec(&value).unwrap())
                    }
                    None => Body::empty(),
                };
                let resp = app.oneshot(builder.body(body).unwrap()).await.unwrap();
                let status = resp.status();
                let bytes = resp.into_body().collect().await.unwrap().to_bytes();
                (status, serde_json::from_slice::<serde_json::Value>(&bytes).unwrap_or_default())
            }
        };

        // Provider save (paused inside the lock after it gains the lock).
        let provider_task = {
            let request = SaveProviderRequest {
                provider: "deepseek".into(),
                model: "deepseek-flash".into(),
                api_key: Some("test-key".into()),
                ..Default::default()
            };
            let send = send(Method::PUT, "/v1/providers".into(), Some(serde_json::to_value(request).unwrap()));
            tokio::spawn(send)
        };
        wait_flag(&entered);
        // Config save starts while the provider save is paused in its critical section.
        let config_previous = sessions.config().await.unwrap();
        let config = Config { proxy_url: Some("http://127.0.0.1:8080".into()), ..Config::default() };
        let config_task = {
            let request = SaveConfigRequest { previous: config_previous, config: config.clone() };
            let send = send(Method::PUT, "/v1/config".into(), Some(serde_json::to_value(request).unwrap()));
            tokio::spawn(send)
        };
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        set_flag(&release);
        let (provider_status, _) = provider_task.await.unwrap();
        assert_eq!(provider_status, StatusCode::OK);
        let (config_status, _) = config_task.await.unwrap();
        assert_eq!(config_status, StatusCode::OK);
        crate::test_hooks::set_after_lock(None);

        // Both updates landed in config.toml and providers.toml.
        let on_disk = crate::load_config(home.path()).unwrap();
        assert_eq!(on_disk.proxy_url.as_deref(), Some("http://127.0.0.1:8080"));
        let providers = std::fs::read_to_string(home.path().join(crate::PROVIDERS_CONFIG_FILE)).unwrap();
        assert!(providers.contains("deepseek"), "{providers}");
        // The live registry reflects the provider that was just saved.
        let (_, model, spec) = sessions.providers().resolve(None).unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(spec, "deepseek/deepseek-flash");
        assert_eq!(model, "deepseek-flash");
    }

    /// Block the calling thread until the condvar flag is set.
    fn wait_flag(flag: &(std::sync::Mutex<bool>, std::sync::Condvar)) {
        let (lock, cv) = flag;
        let mut ready = lock.lock().unwrap();
        while !*ready {
            ready = cv.wait(ready).unwrap();
        }
    }

    /// Set the condvar flag and wake waiters.
    fn set_flag(flag: &(std::sync::Mutex<bool>, std::sync::Condvar)) {
        let (lock, cv) = flag;
        *lock.lock().unwrap() = true;
        cv.notify_all();
    }
}
