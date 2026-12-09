//! Authentication, local token management, loopback listener guard, and HTTP security middleware
//! (docs §13, Q5).
//!
//! Request pipeline:
//! 1. Validate `Host` (anti-DNS-rebinding) and `Origin` (anti-CSRF) against loopback + allow-lists.
//! 2. Reject non-JSON `Content-Type` on mutating methods (`POST`/`PUT`/`PATCH`/`DELETE`).
//! 3. Authenticate non-public routes with a Bearer token or browser session cookie and insert
//!    the resolved [`Principal`] into request extensions.
//! 4. Handlers extract [`RequestPrincipal`] and pass it to every repository and
//!    [`crate::session::SessionManager`] call.

use crate::routes::{ApiError, AppState};
use axum::Json;
use axum::body::Body;
use axum::extract::{FromRef, FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use kith_core::audit::now_ms;
use kith_protocol::authz::{Action, Denied, authorize};
use kith_protocol::model::Principal;
use kith_store::{Store, StoreError};
use serde_json::json;
use std::collections::HashMap;
use std::io::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

/// Default loopback listen address for `kithd`.
pub const DEFAULT_LISTEN_ADDR: &str = "127.0.0.1:7433";

/// Token file name under `$KITH_HOME` (default `~/.kith/token`).
pub const TOKEN_FILE_NAME: &str = "token";

/// Configuration for the daemon TCP listener.
#[derive(Debug, Clone)]
pub struct ListenConfig {
    pub addr: SocketAddr,
    /// When `false` (default), binding any non-loopback address fails immediately.
    pub allow_remote: bool,
}

impl ListenConfig {
    pub fn loopback(addr: SocketAddr) -> Self {
        Self { addr, allow_remote: false }
    }

    /// Reject non-loopback addresses unless `allow_remote` was explicitly enabled.
    pub fn validate(&self) -> Result<(), String> {
        if !self.allow_remote && !self.addr.ip().is_loopback() {
            return Err(format!(
                "refusing to bind non-loopback address {} without explicit remote exposure",
                self.addr
            ));
        }
        Ok(())
    }
}

/// Configuration for [`security_and_auth_middleware`].
#[derive(Clone)]
pub struct AuthConfig {
    /// Expected Bearer token for local single-user authentication.
    pub local_token: String,
    /// Principal resolved when `local_token` matches.
    pub local_principal: Principal,
    /// Extra allowed `Host` names (lowercase, without port) in addition to loopback hosts.
    pub allowed_hosts: Vec<String>,
    /// Extra allowed `Origin` values (e.g. `https://kith.example.com`) in addition to loopback.
    allowed_origins: Vec<String>,
    web_sessions: Arc<Mutex<HashMap<String, BrowserSession>>>,
}

impl AuthConfig {
    pub fn local(token: impl Into<String>, principal: Principal) -> Self {
        Self {
            local_token: token.into(),
            local_principal: principal,
            allowed_hosts: Vec::new(),
            allowed_origins: Vec::new(),
            web_sessions: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Configure exact HTTP origins for cross-origin browser access.
    pub fn set_allowed_origins(&mut self, origins: Vec<String>) -> Result<(), String> {
        for origin in &origins {
            parse_origin(origin).ok_or_else(|| format!("invalid CORS origin: {origin}"))?;
        }
        self.allowed_origins = origins;
        Ok(())
    }

    pub fn allowed_origins(&self) -> &[String] {
        &self.allowed_origins
    }

    fn create_web_session(&self) -> Result<String, Response> {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|_| {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal", "random number generator failed")
        })?;
        let mut token = String::with_capacity(64);
        for byte in bytes {
            use std::fmt::Write as _;
            let _ = write!(token, "{byte:02x}");
        }
        let mut sessions = self.web_sessions.lock().map_err(|_| {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal", "session storage unavailable")
        })?;
        let now = Instant::now();
        sessions.retain(|_, session| session.expires_at > now);
        if sessions.len() >= 1024 {
            return Err(error_response(StatusCode::SERVICE_UNAVAILABLE, "unavailable", "too many browser sessions"));
        }
        sessions.insert(
            token.clone(),
            BrowserSession {
                expires_at: now + Duration::from_secs(SESSION_MAX_AGE),
                revoked: CancellationToken::new(),
            },
        );
        Ok(token)
    }

    fn get_web_session(&self, token: &str) -> Option<BrowserSession> {
        let mut sessions = self.web_sessions.lock().ok()?;
        let now = Instant::now();
        sessions.retain(|_, session| session.expires_at > now);
        sessions.get(token).cloned()
    }

    fn remove_web_session(&self, token: &str) {
        if let Ok(mut sessions) = self.web_sessions.lock()
            && let Some(session) = sessions.remove(token)
        {
            session.revoked.cancel();
        }
    }
}

/// Lifetime of a browser-authenticated request.
#[derive(Clone)]
pub struct BrowserSession {
    expires_at: Instant,
    revoked: CancellationToken,
}

impl BrowserSession {
    pub fn is_active(&self) -> bool {
        self.expires_at > Instant::now() && !self.revoked.is_cancelled()
    }

    pub async fn closed(&self) {
        tokio::select! {
            _ = self.revoked.cancelled() => {}
            _ = tokio::time::sleep_until(self.expires_at.into()) => {}
        }
    }
}

/// Authenticated caller extracted from request extensions (populated by auth middleware) or from
/// [`AppState::default_principal`] in tests that bypass HTTP middleware.
#[derive(Debug, Clone)]
pub struct RequestPrincipal(pub Principal);

impl<S> FromRequestParts<S> for RequestPrincipal
where
    S: Send + Sync,
    AppState: FromRef<S>,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        if let Some(principal) = parts.extensions.get::<Principal>() {
            return Ok(Self(principal.clone()));
        }
        let app_state = AppState::from_ref(state);
        if let Some(principal) = app_state.default_principal {
            return Ok(Self(principal));
        }
        Err(ApiError::Unauthorized)
    }
}

/// Return the path to the local Bearer token file under `home` (`<home>/token`).
pub fn token_path(home: &Path) -> PathBuf {
    home.join(TOKEN_FILE_NAME)
}

/// Load the local Bearer token from `<home>/token`, or generate a new 32-byte random hex token and
/// persist it atomically with `0600` permissions on Unix.
pub fn load_or_create_token(home: &Path) -> std::io::Result<String> {
    std::fs::create_dir_all(home)?;
    let path = token_path(home);
    if path.exists() {
        let existing = std::fs::read_to_string(&path)?.trim().to_string();
        if !existing.is_empty() {
            enforce_owner_only_file(&path)?;
            return Ok(existing);
        }
    }

    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| std::io::Error::other(format!("OS RNG failed: {e}")))?;
    let mut token = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut token, "{b:02x}");
    }

    let tmp = home.join(format!("{TOKEN_FILE_NAME}.tmp.{}", std::process::id()));
    {
        let mut file = create_owner_only_file(&tmp)?;
        file.write_all(token.as_bytes())?;
        file.write_all(b"\n")?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, &path)?;
    enforce_owner_only_file(&path)?;
    Ok(token)
}

fn create_owner_only_file(path: &Path) -> std::io::Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)
}

fn enforce_owner_only_file(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Ensure a local `personal` workspace, admin user, and default profile exist in `store`, and
/// return the corresponding [`Principal`].
pub fn ensure_personal_principal(store: &Store) -> Result<Principal, StoreError> {
    store.ensure_personal_principal(now_ms())
}

/// Validate the origin and host of requests for public web assets.
pub async fn web_security_middleware(State(cfg): State<AuthConfig>, req: Request<Body>, next: Next) -> Response {
    if let Err(resp) = validate_host(req.headers(), req.uri().authority().map(|a| a.as_str()), &cfg.allowed_hosts) {
        return resp;
    }
    if let Err(resp) = validate_origin(req.headers(), &cfg.allowed_origins) {
        return resp;
    }
    next.run(req).await
}

/// Axum middleware enforcing host, origin, content type, and credential checks.
pub async fn security_and_auth_middleware(
    State(cfg): State<AuthConfig>,
    mut req: Request<Body>,
    next: Next,
) -> Response {
    if let Err(resp) = validate_host(req.headers(), req.uri().authority().map(|a| a.as_str()), &cfg.allowed_hosts) {
        return resp;
    }
    if let Err(resp) = validate_origin(req.headers(), &cfg.allowed_origins) {
        return resp;
    }
    if let Err(resp) = validate_content_type(req.method(), req.headers()) {
        return resp;
    }

    let mut cookie_authenticated = false;
    let path = req.uri().path();
    let is_public = *req.method() == Method::GET && matches!(path, "/healthz" | "/v1/version");
    if !is_public {
        let valid_bearer = extract_bearer(req.headers())
            .is_some_and(|token| constant_time_eq(token.as_bytes(), cfg.local_token.as_bytes()));
        if valid_bearer {
            req.extensions_mut().insert(cfg.local_principal.clone());
        } else if !req.headers().contains_key(header::AUTHORIZATION)
            && let Some(session) = extract_session_cookie(req.headers()).and_then(|token| cfg.get_web_session(token))
        {
            if let Err(resp) = validate_cookie_origin(req.headers(), req.method(), &cfg.allowed_origins) {
                return resp;
            }
            req.extensions_mut().insert(cfg.local_principal.clone());
            req.extensions_mut().insert(session);
            cookie_authenticated = true;
        } else {
            return unauthorized_response("missing or invalid credentials");
        }
    }

    let mut response = next.run(req).await;
    if cookie_authenticated {
        response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

fn validate_host(headers: &HeaderMap, authority: Option<&str>, extra_hosts: &[String]) -> Result<(), Response> {
    let raw = match headers.get(header::HOST) {
        Some(v) => match v.to_str() {
            Ok(s) => Some(s.trim()),
            Err(_) => return Err(error_response(StatusCode::FORBIDDEN, "forbidden", "invalid Host header")),
        },
        None => authority,
    };
    let Some(raw) = raw else {
        return Ok(());
    };
    let host = strip_port(raw).to_ascii_lowercase();
    if is_loopback_host(&host) || extra_hosts.iter().any(|h| h.eq_ignore_ascii_case(&host)) {
        Ok(())
    } else {
        Err(error_response(StatusCode::FORBIDDEN, "forbidden", "disallowed Host header"))
    }
}

fn validate_origin(headers: &HeaderMap, extra_origins: &[String]) -> Result<(), Response> {
    let Some(raw) = headers.get(header::ORIGIN) else {
        return Ok(());
    };
    let Ok(origin) = raw.to_str() else {
        return Err(error_response(StatusCode::FORBIDDEN, "forbidden", "invalid Origin header"));
    };
    let origin = origin.trim();
    if extra_origins.iter().any(|allowed| allowed.eq_ignore_ascii_case(origin)) {
        return Ok(());
    }
    let Some(rest) = origin.strip_prefix("http://").or_else(|| origin.strip_prefix("https://")) else {
        return Err(error_response(StatusCode::FORBIDDEN, "forbidden", "disallowed Origin header"));
    };
    if rest.contains('/') {
        return Err(error_response(StatusCode::FORBIDDEN, "forbidden", "malformed Origin header"));
    }
    let host = strip_port(rest).to_ascii_lowercase();
    if is_loopback_host(&host) {
        Ok(())
    } else {
        Err(error_response(StatusCode::FORBIDDEN, "forbidden", "disallowed Origin header"))
    }
}

const SESSION_COOKIE: &str = "kith_session";
const SESSION_MAX_AGE: u64 = 12 * 60 * 60;

fn parse_origin(value: &str) -> Option<axum::http::Uri> {
    let uri: axum::http::Uri = value.parse().ok()?;
    let scheme = uri.scheme_str()?;
    let authority = uri.authority()?.as_str();
    if !matches!(scheme, "http" | "https")
        || value != format!("{scheme}://{authority}")
        || value.contains('@')
        || value.contains('*')
    {
        return None;
    }
    Some(uri)
}

fn validate_cookie_origin(headers: &HeaderMap, method: &Method, allowed: &[String]) -> Result<(), Response> {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return if matches!(*method, Method::GET | Method::HEAD) {
            Ok(())
        } else {
            Err(error_response(StatusCode::FORBIDDEN, "forbidden", "Origin required for cookie mutations"))
        };
    };
    let value =
        origin.to_str().map_err(|_| error_response(StatusCode::FORBIDDEN, "forbidden", "invalid Origin header"))?;
    let parsed = parse_origin(value)
        .ok_or_else(|| error_response(StatusCode::FORBIDDEN, "forbidden", "invalid Origin header"))?;
    if allowed.iter().any(|item| item == value) {
        return Ok(());
    }
    let host = headers.get(header::HOST).and_then(|host| host.to_str().ok());
    if host
        .is_some_and(|host| parsed.authority().is_some_and(|authority| authority.as_str().eq_ignore_ascii_case(host)))
    {
        Ok(())
    } else {
        Err(error_response(StatusCode::FORBIDDEN, "forbidden", "cookie origin is not allowed"))
    }
}

fn extract_session_cookie(headers: &HeaderMap) -> Option<&str> {
    let mut found = None;
    for value in headers.get_all(header::COOKIE) {
        for part in value.to_str().ok()?.split(';') {
            let Some((name, token)) = part.trim().split_once('=') else {
                continue;
            };
            if name == SESSION_COOKIE {
                if found.is_some() || token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return None;
                }
                found = Some(token);
            }
        }
    }
    found
}

/// Exchange a local Bearer token for an independent, short-lived browser session.
pub async fn create_web_session(State(cfg): State<AuthConfig>, headers: HeaderMap) -> Response {
    if !extract_bearer(&headers).is_some_and(|token| constant_time_eq(token.as_bytes(), cfg.local_token.as_bytes())) {
        return unauthorized_response("valid bearer token required");
    }
    if let Err(response) = validate_cookie_origin(&headers, &Method::POST, &cfg.allowed_origins) {
        return response;
    }
    let token = match cfg.create_web_session() {
        Ok(token) => token,
        Err(response) => return response,
    };
    let secure = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .and_then(parse_origin)
        .is_some_and(|origin| origin.scheme_str() == Some("https"));
    let cookie = format!(
        "{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={SESSION_MAX_AGE}{}",
        if secure { "; Secure" } else { "" }
    );
    let Ok(value) = HeaderValue::from_str(&cookie) else {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal", "invalid session cookie");
    };
    let mut response = StatusCode::NO_CONTENT.into_response();
    response.headers_mut().insert(header::SET_COOKIE, value);
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// Revoke a browser session and remove its cookie.
pub async fn delete_web_session(State(cfg): State<AuthConfig>, headers: HeaderMap) -> Response {
    if let Some(token) = extract_session_cookie(&headers) {
        cfg.remove_web_session(token);
    }
    let secure = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .and_then(parse_origin)
        .is_some_and(|origin| origin.scheme_str() == Some("https"));
    let cookie = format!(
        "{SESSION_COOKIE}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0{}",
        if secure { "; Secure" } else { "" }
    );
    let Ok(value) = HeaderValue::from_str(&cookie) else {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal", "invalid session cookie");
    };
    let mut response = StatusCode::NO_CONTENT.into_response();
    response.headers_mut().insert(header::SET_COOKIE, value);
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn validate_content_type(method: &Method, headers: &HeaderMap) -> Result<(), Response> {
    if !matches!(*method, Method::POST | Method::PUT | Method::PATCH | Method::DELETE) {
        return Ok(());
    }
    if let Some(raw) = headers.get(header::CONTENT_TYPE) {
        let Ok(ct) = raw.to_str() else {
            return Err(error_response(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "unsupported_media_type",
                "invalid Content-Type header",
            ));
        };
        let mime = ct.split(';').next().unwrap_or("").trim();
        if mime.eq_ignore_ascii_case("application/json") {
            return Ok(());
        }
        return Err(error_response(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            "Content-Type must be application/json",
        ));
    }

    // Allow body-less mutations such as `POST /v1/sessions/{id}/interrupt`, but reject any
    // non-empty body that omitted `Content-Type: application/json`.
    let has_non_zero_length = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .is_some_and(|n| n > 0);
    let has_transfer_encoding = headers.contains_key(header::TRANSFER_ENCODING);
    if has_non_zero_length || has_transfer_encoding {
        return Err(error_response(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            "Content-Type must be application/json",
        ));
    }
    Ok(())
}

fn extract_bearer(headers: &HeaderMap) -> Option<&str> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    let (scheme, token) = raw.split_once(' ')?;
    if scheme.eq_ignore_ascii_case("bearer") && !token.trim().is_empty() { Some(token.trim()) } else { None }
}

fn strip_port(host_port: &str) -> &str {
    if let Some(bracketed) = host_port.strip_prefix('[') {
        if let Some(end) = bracketed.find(']') {
            return &host_port[..=end + 1];
        }
        return host_port;
    }
    host_port.rsplit_once(':').map(|(h, _)| h).unwrap_or(host_port)
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]")
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn error_response(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({ "error": { "code": code, "message": message } }))).into_response()
}

fn unauthorized_response(message: &str) -> Response {
    let mut resp = error_response(StatusCode::UNAUTHORIZED, "unauthorized", message);
    resp.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    resp
}

/// Workspace-wide rules/settings are admin-only.
pub fn can_manage_workspace_rules(p: &Principal) -> Result<(), Denied> {
    authorize(p, &Action::ManageWorkspace)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::ids::{ProfileId, UserId, WorkspaceId};
    use kith_protocol::model::Role;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    #[test]
    fn only_admins_manage_workspace_rules() {
        let p = |role| Principal {
            workspace_id: WorkspaceId::new("w"),
            user_id: UserId::new("u"),
            profile_id: ProfileId::new("p"),
            role,
        };
        assert!(can_manage_workspace_rules(&p(Role::Admin)).is_ok());
        assert!(can_manage_workspace_rules(&p(Role::Member)).is_err());
    }

    #[test]
    fn listen_config_allows_loopback_and_rejects_remote_by_default() {
        let v4_lo = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7433);
        let v6_lo = SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 7433);
        let any = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 7433);

        assert!(ListenConfig::loopback(v4_lo).validate().is_ok());
        assert!(ListenConfig::loopback(v6_lo).validate().is_ok());
        assert!(ListenConfig::loopback(any).validate().is_err());
        assert!(ListenConfig { addr: any, allow_remote: true }.validate().is_ok());
    }

    #[test]
    fn token_file_is_created_with_0600_and_reused() {
        let dir = tempfile::tempdir().unwrap();
        let t1 = load_or_create_token(dir.path()).unwrap();
        assert_eq!(t1.len(), 64);
        assert!(t1.chars().all(|c| c.is_ascii_hexdigit()));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(token_path(dir.path())).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let t2 = load_or_create_token(dir.path()).unwrap();
        assert_eq!(t1, t2);
    }

    #[test]
    fn ensure_personal_principal_bootstraps_and_is_idempotent() {
        let store = Store::open_in_memory().unwrap();
        let p1 = ensure_personal_principal(&store).unwrap();
        assert_eq!(p1.role, Role::Admin);
        assert_eq!(p1.workspace_id, WorkspaceId::new("default"));
        assert_eq!(p1.profile_id, ProfileId::new("default"));

        let p2 = ensure_personal_principal(&store).unwrap();
        assert_eq!(p1, p2);
    }

    #[tokio::test]
    async fn expired_browser_session_is_rejected_and_stream_lifetime_ends() {
        let store = Store::open_in_memory().unwrap();
        let principal = ensure_personal_principal(&store).unwrap();
        let auth = AuthConfig::local("token", principal);
        let token = auth.create_web_session().unwrap();
        let mut session = auth.get_web_session(&token).unwrap();
        session.expires_at = Instant::now() - Duration::from_millis(1);
        auth.web_sessions.lock().unwrap().insert(token.clone(), session.clone());
        assert!(auth.get_web_session(&token).is_none());
        assert!(!session.is_active());
        tokio::time::timeout(Duration::from_secs(1), session.closed()).await.unwrap();
    }

    #[test]
    fn cors_origins_must_be_explicit_http_origins() {
        let store = Store::open_in_memory().unwrap();
        let principal = ensure_personal_principal(&store).unwrap();
        let mut auth = AuthConfig::local("token", principal);
        for origin in [
            "*",
            "null",
            "https://*.example.com",
            "https://example.com/path",
            "https://example.com/",
            "https://user@example.com",
            "file://localhost",
        ] {
            assert!(auth.set_allowed_origins(vec![origin.into()]).is_err(), "{origin}");
        }
        assert!(
            auth.set_allowed_origins(vec!["https://app.example.com".into(), "http://localhost:3000".into()]).is_ok()
        );
    }

    #[test]
    fn constant_time_eq_checks_length_and_bytes() {
        assert!(constant_time_eq(b"secret", b"secret"));
        assert!(!constant_time_eq(b"secret", b"secreT"));
        assert!(!constant_time_eq(b"secret", b"secret1"));
    }
}
