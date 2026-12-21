//! Local-only saved remote services CRUD and same-origin reverse proxy.

use crate::routes::{ApiError, AppState};
use axum::Json;
use axum::body::Body;
use axum::extract::{Path as RoutePath, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, Request, StatusCode, header};
use axum::response::{IntoResponse, Response};
use kith_protocol::error::{ErrorCode, ErrorEnvelope, ErrorPayload};
use kith_protocol::services::{
    SaveServiceRequest, SavedServiceSummary, SavedServicesResponse, ServiceTestResult, TestServiceRequest,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

/// Maximum request body size forwarded through the reverse proxy (matches image message headroom).
pub const MAX_PROXY_BODY_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct ServiceProfile {
    id: String,
    #[serde(default)]
    name: String,
    url: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ServiceList {
    #[serde(default)]
    services: Vec<ServiceProfile>,
}

#[derive(Serialize, Deserialize)]
struct DeviceCredential {
    url: String,
    token: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct StoredService {
    id: String,
    name: String,
    url: String,
    token: String,
}

impl StoredService {
    fn summary(&self) -> SavedServiceSummary {
        SavedServiceSummary {
            id: self.id.clone(),
            name: self.name.clone(),
            url: self.url.clone(),
            has_token: !self.token.trim().is_empty(),
        }
    }
}

fn write_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn proxy_client(loopback: bool) -> &'static reqwest::Client {
    if loopback {
        static LOOPBACK: OnceLock<reqwest::Client> = OnceLock::new();
        LOOPBACK.get_or_init(|| {
            reqwest::Client::builder()
                .no_proxy()
                .connect_timeout(Duration::from_secs(10))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new())
        })
    } else {
        static REMOTE: OnceLock<reqwest::Client> = OnceLock::new();
        REMOTE.get_or_init(|| {
            reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(10))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new())
        })
    }
}

/// Validate and normalize a remote kithd origin (`http` or `https`, no userinfo, path, query, or fragment).
pub fn server_origin(raw: &str) -> Option<String> {
    let url = reqwest::Url::parse(raw.trim()).ok()?;
    url.host_str()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != "/"
    {
        return None;
    }
    Some(url.origin().ascii_serialization())
}

fn is_loopback_origin(raw: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(raw) else { return false };
    let Some(host) = url.host_str() else { return false };
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    bare.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn valid_service_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric())
}

fn credential_path(home: &Path, id: &str) -> PathBuf {
    home.join(kith_paths::REMOTE_SERVICES).join(format!("{id}.json"))
}

fn write_json(path: &Path, value: &impl Serialize) -> std::io::Result<()> {
    let parent = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(&mut file, value)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

fn enforce_owner_only(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn load_services(home: &Path) -> Vec<StoredService> {
    let list_path = kith_paths::data(home).join(kith_paths::SERVERS);
    let profiles = match std::fs::read(&list_path) {
        Ok(bytes) => serde_json::from_slice::<ServiceList>(&bytes).map(|list| list.services).unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    profiles
        .into_iter()
        .filter(|profile| valid_service_id(&profile.id))
        .map(|profile| {
            let token = std::fs::read(credential_path(home, &profile.id))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<DeviceCredential>(&bytes).ok())
                .filter(|credential| credential.url == profile.url)
                .map(|credential| credential.token)
                .unwrap_or_default();
            StoredService { id: profile.id, name: profile.name, url: profile.url, token }
        })
        .collect()
}

fn save_services(home: &Path, services: &[StoredService]) -> std::io::Result<()> {
    let list = ServiceList {
        services: services
            .iter()
            .map(|s| ServiceProfile { id: s.id.clone(), name: s.name.clone(), url: s.url.clone() })
            .collect(),
    };
    write_json(&kith_paths::data(home).join(kith_paths::SERVERS), &list)
}

fn save_credential(home: &Path, service: &StoredService) -> std::io::Result<()> {
    let path = credential_path(home, &service.id);
    kith_paths::ensure_credentials(home, &path)?;
    write_json(&path, &DeviceCredential { url: service.url.clone(), token: service.token.clone() })?;
    enforce_owner_only(&path)
}

fn new_id(existing: &[StoredService]) -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let mut n = 0u128;
    loop {
        let id = format!("s{nanos:x}{n:x}");
        if !existing.iter().any(|s| s.id == id) {
            return id;
        }
        n += 1;
    }
}

fn require_home(state: &AppState) -> Result<PathBuf, ApiError> {
    state.sessions.home().ok_or_else(|| ApiError::NotFound("local home directory is unavailable".into()))
}

fn error_response(status: StatusCode, code: ErrorCode, message: impl Into<String>) -> Response {
    (status, Json(ErrorEnvelope { error: ErrorPayload::new(code, message) })).into_response()
}

/// `GET /v1/services` — list saved remote services (local credentials only; tokens omitted).
pub(crate) async fn list_services(State(state): State<AppState>) -> Result<Json<SavedServicesResponse>, ApiError> {
    let home = require_home(&state)?;
    let services = tokio::task::spawn_blocking(move || load_services(&home))
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    Ok(Json(SavedServicesResponse { services: services.into_iter().map(|s| s.summary()).collect() }))
}

/// `POST /v1/services` — create a saved remote service (local credentials only).
pub(crate) async fn create_service(
    State(state): State<AppState>,
    Json(req): Json<SaveServiceRequest>,
) -> Result<(StatusCode, Json<SavedServiceSummary>), ApiError> {
    let home = require_home(&state)?;
    let url = server_origin(&req.url)
        .ok_or_else(|| ApiError::BadRequest("service URL must be a valid http or https origin".into()))?;
    let token = req.token.unwrap_or_default().trim().to_owned();
    if token.is_empty() {
        return Err(ApiError::BadRequest("device token is required".into()));
    }
    let name = req.name.trim().to_owned();

    let _guard = write_lock().lock().await;
    let summary = tokio::task::spawn_blocking(move || -> Result<SavedServiceSummary, String> {
        let mut services = load_services(&home);
        let service = StoredService { id: new_id(&services), name, url, token };
        save_credential(&home, &service).map_err(|e| e.to_string())?;
        let summary = service.summary();
        services.push(service);
        save_services(&home, &services).map_err(|e| e.to_string())?;
        Ok(summary)
    })
    .await
    .map_err(|e| ApiError::BadRequest(e.to_string()))?
    .map_err(ApiError::BadRequest)?;
    Ok((StatusCode::CREATED, Json(summary)))
}

/// `PUT /v1/services/{id}` — update a saved remote service (local credentials only).
pub(crate) async fn update_service(
    State(state): State<AppState>,
    RoutePath(id): RoutePath<String>,
    Json(req): Json<SaveServiceRequest>,
) -> Result<Json<SavedServiceSummary>, ApiError> {
    if !valid_service_id(&id) {
        return Err(ApiError::BadRequest("invalid service id".into()));
    }
    let home = require_home(&state)?;
    let url = server_origin(&req.url)
        .ok_or_else(|| ApiError::BadRequest("service URL must be a valid http or https origin".into()))?;
    let name = req.name.trim().to_owned();
    let incoming_token = req.token.unwrap_or_default().trim().to_owned();

    let _guard = write_lock().lock().await;
    let result = tokio::task::spawn_blocking(move || -> Result<SavedServiceSummary, ApiError> {
        let mut services = load_services(&home);
        let Some(pos) = services.iter().position(|s| s.id == id) else {
            return Err(ApiError::NotFound("saved service not found".into()));
        };
        let token = if incoming_token.is_empty() && services[pos].url == url {
            services[pos].token.clone()
        } else {
            incoming_token
        };
        if token.is_empty() {
            return Err(ApiError::BadRequest("device token is required".into()));
        }
        let updated = StoredService { id, name, url, token };
        save_credential(&home, &updated).map_err(|e| ApiError::BadRequest(e.to_string()))?;
        let summary = updated.summary();
        services[pos] = updated;
        save_services(&home, &services).map_err(|e| ApiError::BadRequest(e.to_string()))?;
        Ok(summary)
    })
    .await
    .map_err(|e| ApiError::BadRequest(e.to_string()))??;
    Ok(Json(result))
}

/// `DELETE /v1/services/{id}` — delete a saved remote service and its stored credential.
pub(crate) async fn delete_service(
    State(state): State<AppState>,
    RoutePath(id): RoutePath<String>,
) -> Result<StatusCode, ApiError> {
    if !valid_service_id(&id) {
        return Err(ApiError::BadRequest("invalid service id".into()));
    }
    let home = require_home(&state)?;

    let _guard = write_lock().lock().await;
    tokio::task::spawn_blocking(move || -> Result<(), ApiError> {
        let mut services = load_services(&home);
        let before = services.len();
        services.retain(|s| s.id != id);
        if services.len() == before {
            return Err(ApiError::NotFound("saved service not found".into()));
        }
        save_services(&home, &services).map_err(|e| ApiError::BadRequest(e.to_string()))?;
        let _ = std::fs::remove_file(credential_path(&home, &id));
        Ok(())
    })
    .await
    .map_err(|e| ApiError::BadRequest(e.to_string()))??;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /v1/services/test` — verify connectivity and credentials for a saved or candidate service.
pub(crate) async fn test_service(
    State(state): State<AppState>,
    Json(req): Json<TestServiceRequest>,
) -> Result<Json<ServiceTestResult>, ApiError> {
    let home = require_home(&state)?;
    let (url, token) = tokio::task::spawn_blocking(move || -> Result<(String, String), ApiError> {
        let services = load_services(&home);
        let existing = req.id.as_deref().and_then(|id| services.iter().find(|s| s.id == id));
        let raw_url = if req.url.trim().is_empty() {
            existing.map(|s| s.url.clone()).unwrap_or_default()
        } else {
            req.url.clone()
        };
        let url = server_origin(&raw_url)
            .ok_or_else(|| ApiError::BadRequest("service URL must be a valid http or https origin".into()))?;
        let incoming = req.token.unwrap_or_default().trim().to_owned();
        let token = if incoming.is_empty()
            && let Some(existing) = existing
            && existing.url == url
        {
            existing.token.clone()
        } else {
            incoming
        };
        if token.is_empty() {
            return Err(ApiError::BadRequest("device token is required".into()));
        }
        Ok((url, token))
    })
    .await
    .map_err(|e| ApiError::BadRequest(e.to_string()))??;

    let client = proxy_client(is_loopback_origin(&url));
    let target = format!("{url}/v1/projects");
    let outcome = client.get(&target).bearer_auth(&token).timeout(Duration::from_secs(10)).send().await;
    match outcome {
        Ok(resp) if resp.status().is_success() => Ok(Json(ServiceTestResult { ok: true, error: None })),
        Ok(resp) if resp.status() == reqwest::StatusCode::UNAUTHORIZED => {
            Ok(Json(ServiceTestResult { ok: false, error: Some("unauthorized".into()) }))
        }
        Ok(resp) => {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            let msg = if text.trim().is_empty() {
                format!("HTTP {status}")
            } else {
                format!("HTTP {status}: {}", text.trim())
            };
            Ok(Json(ServiceTestResult { ok: false, error: Some(msg) }))
        }
        Err(err) => Ok(Json(ServiceTestResult { ok: false, error: Some(err.to_string()) })),
    }
}

/// `ANY /v1/services/{id}/{*path}` — same-origin reverse proxy to a saved remote `kithd`.
/// Supports JSON API calls and streaming SSE responses without buffering.
pub(crate) async fn proxy_service_request(
    State(state): State<AppState>,
    RoutePath((id, path)): RoutePath<(String, String)>,
    req: Request<Body>,
) -> Response {
    if !valid_service_id(&id) {
        return error_response(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, "invalid service id");
    }
    let clean_path = path.trim_start_matches('/');
    if clean_path.is_empty() || clean_path == "v1/services" || clean_path.starts_with("v1/services/") {
        return error_response(
            StatusCode::BAD_REQUEST,
            ErrorCode::InvalidRequest,
            "nested service proxy is not allowed",
        );
    }

    let method = match req.method() {
        &Method::GET => reqwest::Method::GET,
        &Method::POST => reqwest::Method::POST,
        &Method::PUT => reqwest::Method::PUT,
        &Method::PATCH => reqwest::Method::PATCH,
        &Method::DELETE => reqwest::Method::DELETE,
        _ => {
            return error_response(StatusCode::METHOD_NOT_ALLOWED, ErrorCode::InvalidRequest, "method not allowed");
        }
    };

    let home = match require_home(&state) {
        Ok(home) => home,
        Err(err) => return err.into_response(),
    };
    let lookup_id = id.clone();
    let service =
        match tokio::task::spawn_blocking(move || load_services(&home).into_iter().find(|s| s.id == lookup_id)).await {
            Ok(Some(service)) => service,
            Ok(None) => return error_response(StatusCode::NOT_FOUND, ErrorCode::NotFound, "saved service not found"),
            Err(err) => {
                return error_response(StatusCode::INTERNAL_SERVER_ERROR, ErrorCode::InternalError, err.to_string());
            }
        };

    let Some(origin) = server_origin(&service.url) else {
        return error_response(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, "saved service URL is invalid");
    };
    if service.token.trim().is_empty() {
        return error_response(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, "saved service has no device token");
    }

    let mut target = format!("{origin}/{clean_path}");
    if let Some(query) = req.uri().query() {
        target.push('?');
        target.push_str(query);
    }

    let (parts, body) = req.into_parts();
    let body_bytes = match axum::body::to_bytes(body, MAX_PROXY_BODY_BYTES).await {
        Ok(bytes) => bytes,
        Err(err) => {
            return error_response(StatusCode::PAYLOAD_TOO_LARGE, ErrorCode::InvalidRequest, err.to_string());
        }
    };

    let client = proxy_client(is_loopback_origin(&origin));
    let mut upstream_req = client.request(method, &target).bearer_auth(service.token.trim());

    for name in
        [header::CONTENT_TYPE, header::ACCEPT, header::ACCEPT_LANGUAGE, HeaderName::from_static("last-event-id")]
    {
        if let Some(val) = parts.headers.get(&name)
            && let Ok(s) = val.to_str()
        {
            upstream_req = upstream_req.header(name.as_str(), s);
        }
    }
    if !body_bytes.is_empty() {
        upstream_req = upstream_req.body(body_bytes.to_vec());
    }

    let upstream = match upstream_req.send().await {
        Ok(resp) => resp,
        Err(err) => {
            return error_response(
                StatusCode::BAD_GATEWAY,
                ErrorCode::InternalError,
                format!("remote service unreachable: {err}"),
            );
        }
    };

    let upstream_status = upstream.status();
    // Map upstream 401 to 502 so the local browser does not confuse a remote token failure
    // with expiry of its own local kithd session cookie.
    if upstream_status == reqwest::StatusCode::UNAUTHORIZED {
        return error_response(StatusCode::BAD_GATEWAY, ErrorCode::Unauthorized, "remote service rejected credentials");
    }

    let status = StatusCode::from_u16(upstream_status.as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut resp_headers = HeaderMap::new();
    for name in [header::CONTENT_TYPE, header::CACHE_CONTROL, HeaderName::from_static("x-accel-buffering")] {
        if let Some(val) = upstream.headers().get(name.as_str())
            && let Ok(hv) = HeaderValue::from_bytes(val.as_bytes())
        {
            resp_headers.insert(name, hv);
        }
    }
    let stream = upstream.bytes_stream();
    let mut response = Response::new(Body::from_stream(stream));
    *response.status_mut() = status;
    *response.headers_mut() = resp_headers;
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_origin_accepts_clean_http_and_https_origins_only() {
        for valid in [
            "http://127.0.0.1:9495",
            "https://kith.example.com:9495",
            "http://[::1]:17433",
            "http://192.168.1.4:19495/",
        ] {
            assert!(server_origin(valid).is_some(), "expected valid: {valid}");
        }
        for invalid in
            ["https://u:pass@host", "https://host/a", "file:///tmp", "https://host?token=t", "https://host#frag"]
        {
            assert!(server_origin(invalid).is_none(), "expected invalid: {invalid}");
        }
    }
}
