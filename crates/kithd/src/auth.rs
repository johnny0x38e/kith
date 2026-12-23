//! Authentication, local token management, loopback listener guard, and HTTP security middleware
//! (docs §13, Q5).
//!
//! Request pipeline:
//! 1. Validate `Host` (anti-DNS-rebinding) and `Origin` (anti-CSRF) against loopback + allow-lists.
//! 2. Reject non-JSON `Content-Type` on mutating methods (`POST`/`PUT`/`PATCH`/`DELETE`).
//! 3. Authenticate non-public routes with a Bearer token or browser session cookie.
//! 4. Restrict remote-access, device-token, and owner-password management routes to local daemon
//!    credentials (`LocalBearer` or `LocalSession`), never by loopback IP or UDS.

use argon2::Argon2;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, Extension, Path as AxumPath, State};
use axum::http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use kith_core::audit::now_ms;
use kith_protocol::auth::{DeviceTokenSummary, IssueDeviceTokenRequest, IssuedDeviceToken};
use kith_protocol::error::{ErrorCode, ErrorEnvelope, ErrorPayload};
use kith_store::StoreHandle;
use kith_store::credential_repo::{CredentialRecord, CredentialRepository, OWNER_PASSWORD_ID};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest as _, Sha256};
use std::collections::HashMap;
use std::io::Write;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

/// Minimum character length for an owner password.
pub const MIN_PASSWORD_LEN: usize = 8;
/// Maximum byte length accepted for a password to cap hashing work.
pub const MAX_PASSWORD_BYTES: usize = 1024;
/// Default maximum failed login attempts before temporary lockout.
pub const DEFAULT_MAX_LOGIN_FAILURES: u32 = 5;
/// Default lockout window for repeated login failures (15 minutes).
pub const DEFAULT_LOGIN_WINDOW: Duration = Duration::from_secs(15 * 60);

struct FailureBucket {
    failures: u32,
    reset_at: Instant,
}

/// In-memory per-client failed-login rate limiter (K-079).
pub struct LoginRateLimiter {
    max_failures: u32,
    window: Duration,
    buckets: Mutex<HashMap<String, FailureBucket>>,
}

impl LoginRateLimiter {
    pub fn new(max_failures: u32, window: Duration) -> Self {
        Self { max_failures: max_failures.max(1), window, buckets: Mutex::new(HashMap::new()) }
    }

    pub fn check_locked(&self, key: &str, now: Instant) -> Option<u64> {
        let mut buckets = self.buckets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let bucket = buckets.get(key)?;
        if bucket.reset_at <= now {
            buckets.remove(key);
            return None;
        }
        if bucket.failures >= self.max_failures {
            Some(bucket.reset_at.saturating_duration_since(now).as_secs().max(1))
        } else {
            None
        }
    }

    pub fn record_failure(&self, key: &str, now: Instant) {
        let mut buckets = self.buckets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if buckets.len() >= 4096 {
            buckets.retain(|_, b| b.reset_at > now);
            if buckets.len() >= 4096 {
                buckets.clear();
            }
        }
        let entry = buckets.entry(key.to_owned()).or_insert(FailureBucket { failures: 0, reset_at: now + self.window });
        if entry.reset_at <= now {
            entry.failures = 0;
            entry.reset_at = now + self.window;
        }
        entry.failures = entry.failures.saturating_add(1);
    }

    pub fn reset(&self, key: &str) {
        let mut buckets = self.buckets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        buckets.remove(key);
    }
}

/// Hash an owner password with Argon2id and a 16-byte OS-random salt, returning a PHC string.
pub fn hash_password(password: &str) -> Result<String, String> {
    if password.chars().count() < MIN_PASSWORD_LEN {
        return Err(format!("password must be at least {MIN_PASSWORD_LEN} characters"));
    }
    if password.len() > MAX_PASSWORD_BYTES {
        return Err(format!("password must be at most {MAX_PASSWORD_BYTES} bytes"));
    }
    let mut salt_bytes = [0u8; 16];
    getrandom::fill(&mut salt_bytes).map_err(|err| format!("OS RNG failed: {err}"))?;
    let salt = SaltString::encode_b64(&salt_bytes).map_err(|err| format!("salt encoding failed: {err}"))?;
    let hash = Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|err| format!("password hashing failed: {err}"))?;
    Ok(hash.to_string())
}

/// Verify a plaintext password against a stored Argon2id PHC hash string.
pub fn verify_password(password: &str, phc_hash: &str) -> bool {
    if password.is_empty() || password.len() > MAX_PASSWORD_BYTES {
        return false;
    }
    let Ok(parsed) = PasswordHash::new(phc_hash) else {
        return false;
    };
    Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok()
}

/// Prefix for all issued device tokens (also matched by log/output redaction).
pub const DEVICE_TOKEN_PREFIX: &str = "kith_dev_";

/// Hash a high-entropy device token using SHA-256 hex for SQLite storage and lookup.
pub fn hash_device_token(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

fn generate_device_token() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|err| format!("OS RNG failed: {err}"))?;
    let mut token = String::with_capacity(DEVICE_TOKEN_PREFIX.len() + 64);
    token.push_str(DEVICE_TOKEN_PREFIX);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(token, "{byte:02x}");
    }
    Ok(token)
}

fn generate_device_id() -> Result<String, String> {
    let mut bytes = [0u8; 12];
    getrandom::fill(&mut bytes).map_err(|err| format!("OS RNG failed: {err}"))?;
    let mut id = String::with_capacity(28);
    id.push_str("dev-");
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(id, "{byte:02x}");
    }
    Ok(id)
}

/// TLS certificate and private key paths for HTTPS serving (K-145).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsConfigPaths {
    pub cert_path: PathBuf,
    pub key_path: PathBuf,
}

/// Default loopback listen address for `kithd`.
pub const DEFAULT_LISTEN_ADDR: &str = "127.0.0.1:9495";
/// Default remote listen address when `--allow-remote` is set without `--listen`.
pub const DEFAULT_REMOTE_LISTEN_ADDR: &str = "0.0.0.0:9495";
/// Default subdirectory under `$KITH_HOME` holding built-in TLS files (`cert.pem` and `key.pem`).
pub const DEFAULT_TLS_DIR: &str = "tls";
/// Default PEM certificate chain file name under `$KITH_HOME/tls/`.
pub const DEFAULT_TLS_CERT_FILE: &str = "cert.pem";
/// Default PEM private key file name under `$KITH_HOME/tls/`.
pub const DEFAULT_TLS_KEY_FILE: &str = "key.pem";

impl TlsConfigPaths {
    /// Default TLS certificate and private key paths under `<home>/tls/`.
    pub fn default_in(home: &Path) -> Self {
        let dir = home.join(DEFAULT_TLS_DIR);
        Self { cert_path: dir.join(DEFAULT_TLS_CERT_FILE), key_path: dir.join(DEFAULT_TLS_KEY_FILE) }
    }
}

/// Resolve TLS certificate and key paths from explicit overrides or `<home>/tls/{cert,key}.pem`.
///
/// Explicit `--tls-cert` / `--tls-key` (or env vars) must always be paired. When neither is set
/// and `allow_default` is `true` (remote non-loopback listener without `--allow-insecure-http`),
/// `<home>/tls/cert.pem` and `<home>/tls/key.pem` are loaded if both exist.
pub fn resolve_tls_paths(
    home: &Path,
    explicit_cert: Option<PathBuf>,
    explicit_key: Option<PathBuf>,
    allow_default: bool,
) -> Result<Option<TlsConfigPaths>, String> {
    match (explicit_cert, explicit_key) {
        (Some(cert_path), Some(key_path)) => Ok(Some(TlsConfigPaths { cert_path, key_path })),
        (Some(_), None) | (None, Some(_)) => Err("both --tls-cert and --tls-key must be set together".into()),
        (None, None) if !allow_default => Ok(None),
        (None, None) => {
            let default_paths = TlsConfigPaths::default_in(home);
            match (default_paths.cert_path.is_file(), default_paths.key_path.is_file()) {
                (true, true) => Ok(Some(default_paths)),
                (true, false) => Err(format!(
                    "found default TLS certificate {} without matching private key {}",
                    default_paths.cert_path.display(),
                    default_paths.key_path.display()
                )),
                (false, true) => Err(format!(
                    "found default TLS private key {} without matching certificate {}",
                    default_paths.key_path.display(),
                    default_paths.cert_path.display()
                )),
                (false, false) => Ok(None),
            }
        }
    }
}

/// Token file name under `$KITH_HOME` (default `~/.kith/credentials/token`).
pub const TOKEN_FILE_NAME: &str = kith_paths::TOKEN;

/// Configuration for the daemon TCP listener.
#[derive(Debug, Clone)]
pub struct ListenConfig {
    pub addr: SocketAddr,
    /// When `false` (default), binding any non-loopback address fails immediately.
    pub allow_remote: bool,
    /// Optional TLS certificate/key pair. Required for non-loopback addresses unless plaintext HTTP is explicitly allowed (K-145).
    pub tls: Option<TlsConfigPaths>,
    /// Allow plaintext HTTP on a non-loopback address. Requires `allow_remote` and authentication.
    pub allow_insecure_http: bool,
    /// Whether owner authentication is configured (required for non-loopback binds).
    pub has_auth: bool,
}

impl ListenConfig {
    pub fn loopback(addr: SocketAddr) -> Self {
        Self { addr, allow_remote: false, tls: None, allow_insecure_http: false, has_auth: true }
    }

    /// Reject non-loopback addresses unless `allow_remote`, authentication, and TLS (or an explicit plaintext opt-in) are configured.
    pub fn validate(&self) -> Result<(), String> {
        if !self.addr.ip().is_loopback() {
            if !self.allow_remote {
                return Err(format!(
                    "refusing to bind non-loopback address {} without explicit remote exposure (`--allow-remote` or `KITHD_ALLOW_REMOTE=1`)",
                    self.addr
                ));
            }
            if self.tls.is_none() && !self.allow_insecure_http {
                return Err(format!(
                    "refusing to bind non-loopback address {} without TLS (place `tls/{DEFAULT_TLS_CERT_FILE}` and `tls/{DEFAULT_TLS_KEY_FILE}` in `$KITH_HOME`, pass `--tls-cert` and `--tls-key`, or pass `--allow-insecure-http` / `KITHD_ALLOW_INSECURE_HTTP=1`)",
                    self.addr
                ));
            }
            if !self.has_auth {
                return Err(format!(
                    "refusing to bind non-loopback address {} without configured authentication",
                    self.addr
                ));
            }
        }
        Ok(())
    }
}

/// Configuration for [`security_and_auth_middleware`].
#[derive(Clone)]
pub struct AuthConfig {
    /// Expected Bearer token for local single-user authentication.
    pub local_token: String,
    /// Extra allowed `Host` names (lowercase, without port) in addition to loopback hosts.
    pub allowed_hosts: Vec<String>,
    /// When `true`, accept any IPv4 or bracketed IPv6 literal in the `Host` header (remote mode).
    /// Domain names still require explicit entries in `allowed_hosts` to block DNS rebinding.
    allow_ip_hosts: Arc<std::sync::atomic::AtomicBool>,
    /// Extra allowed `Origin` values (e.g. `https://kith.example.com`) in addition to loopback.
    allowed_origins: Vec<String>,
    /// When `true`, `kithd` is serving over TLS and all session cookies include `; Secure`.
    tls_enabled: bool,
    /// Optional SQLite store backing owner password and device credentials.
    store: Option<StoreHandle>,
    rate_limiter: Arc<LoginRateLimiter>,
    web_sessions: Arc<Mutex<HashMap<String, BrowserSession>>>,
    login_codes: Arc<Mutex<HashMap<String, LoginCode>>>,
    tailscale_host: Arc<Mutex<Option<String>>>,
    /// Per-device cancellation used to close Bearer event streams after revoke.
    device_lives: Arc<Mutex<HashMap<String, CancellationToken>>>,
}

impl AuthConfig {
    pub fn local(token: impl Into<String>) -> Self {
        Self {
            local_token: token.into(),
            allowed_hosts: Vec::new(),
            allow_ip_hosts: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            allowed_origins: Vec::new(),
            tls_enabled: false,
            store: None,
            rate_limiter: Arc::new(LoginRateLimiter::new(DEFAULT_MAX_LOGIN_FAILURES, DEFAULT_LOGIN_WINDOW)),
            web_sessions: Arc::new(Mutex::new(HashMap::new())),
            login_codes: Arc::new(Mutex::new(HashMap::new())),
            tailscale_host: Arc::new(Mutex::new(None)),
            device_lives: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn with_store(token: impl Into<String>, store: StoreHandle) -> Self {
        let mut cfg = Self::local(token);
        cfg.store = Some(store);
        cfg
    }

    pub fn set_tls_enabled(&mut self, enabled: bool) {
        self.tls_enabled = enabled;
    }

    /// Allow raw IPv4 and bracketed IPv6 literals in the `Host` header without listing them in
    /// `allowed_hosts`. Only enable this when `kithd` is explicitly serving on a non-loopback
    /// address; domain names still require `allowed_hosts` to prevent DNS rebinding.
    pub fn set_allow_ip_hosts(&self, allow: bool) {
        self.allow_ip_hosts.store(allow, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn allow_ip_hosts(&self) -> bool {
        self.allow_ip_hosts.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn with_rate_limit(mut self, max_failures: u32, window: Duration) -> Self {
        self.rate_limiter = Arc::new(LoginRateLimiter::new(max_failures, window));
        self
    }

    pub async fn verify_bearer(&self, token: &str) -> bool {
        self.authenticate_bearer(token).await.is_some()
    }

    async fn authenticate_bearer(&self, token: &str) -> Option<BearerKind> {
        if !self.local_token.is_empty() && constant_time_eq(token.as_bytes(), self.local_token.as_bytes()) {
            return Some(BearerKind::Local);
        }
        if !token.starts_with(DEVICE_TOKEN_PREFIX) {
            return None;
        }
        let store = self.store.as_ref()?;
        let hash = hash_device_token(token);
        let now = now_ms();
        let found = store
            .call(move |s| CredentialRepository::new(&s.conn).find_active_device_by_hash(&hash, now))
            .await
            .ok()
            .flatten()?;
        let id = found.id;
        let touch_id = id.clone();
        let _ = store.send(move |s| {
            let _ = CredentialRepository::new(&s.conn).touch_last_used(&touch_id, now);
        });
        Some(BearerKind::Device(id))
    }

    pub async fn has_owner_password(&self) -> bool {
        let Some(store) = &self.store else {
            return false;
        };
        store.call(|s| CredentialRepository::new(&s.conn).get_owner_password_hash()).await.ok().flatten().is_some()
    }

    /// Configure exact HTTP origins for cross-origin browser access.
    pub fn set_allowed_origins(&mut self, origins: Vec<String>) -> Result<(), String> {
        for origin in &origins {
            parse_origin(origin).ok_or_else(|| format!("invalid CORS origin: {origin}"))?;
        }
        self.allowed_origins = origins;
        Ok(())
    }

    pub(crate) fn set_tailscale_host(&self, host: Option<String>) {
        *self.tailscale_host.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = host;
    }

    fn effective_allowed_hosts(&self) -> Vec<String> {
        let mut hosts = self.allowed_hosts.clone();
        if let Some(host) = self.tailscale_host.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref() {
            hosts.push(host.clone());
        }
        hosts
    }

    fn redeem_login_code(&self, code: &str, origin: &str) -> Option<SessionSource> {
        if code.len() != 64 {
            return None;
        }
        let mut codes = self.login_codes.lock().ok()?;
        codes.retain(|_, entry| entry.expires_at > Instant::now());
        let hash = hash_device_token(code);
        if codes.get(&hash)?.origin != origin {
            return None;
        }
        codes.remove(&hash).map(|entry| entry.source)
    }

    pub fn allowed_origins(&self) -> &[String] {
        &self.allowed_origins
    }

    fn create_web_session(&self, source: SessionSource) -> Result<String, Response> {
        if let SessionSource::Device(id) = &source
            && !self.device_lifetime(id).is_active()
        {
            return Err(unauthorized_response("valid credentials required"));
        }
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
        sessions.retain(|_, session| session.is_active());
        if sessions.len() >= 1024 {
            return Err(error_response(StatusCode::SERVICE_UNAVAILABLE, "unavailable", "too many browser sessions"));
        }
        sessions.insert(
            token.clone(),
            BrowserSession {
                expires_at: now + Duration::from_secs(SESSION_MAX_AGE),
                revoked: CancellationToken::new(),
                source: source.clone(),
            },
        );
        drop(sessions);
        if let SessionSource::Device(id) = &source
            && !self.device_lifetime(id).is_active()
        {
            self.remove_web_session(&token);
            return Err(unauthorized_response("valid credentials required"));
        }
        Ok(token)
    }

    fn get_web_session(&self, token: &str) -> Option<BrowserSession> {
        let mut sessions = self.web_sessions.lock().ok()?;
        sessions.retain(|_, session| session.is_active());
        sessions.get(token).cloned()
    }

    fn remove_web_session(&self, token: &str) {
        if let Ok(mut sessions) = self.web_sessions.lock()
            && let Some(session) = sessions.remove(token)
        {
            session.revoked.cancel();
        }
    }

    fn device_lifetime(&self, device_id: &str) -> AuthLifetime {
        let mut lives = self.device_lives.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let revoked = lives.entry(device_id.to_owned()).or_default().clone();
        AuthLifetime { expires_at: None, revoked }
    }

    /// Invalidate browser sessions and Bearer streams that belong to `device_id`.
    fn invalidate_device(&self, device_id: &str) {
        self.device_lifetime(device_id).revoked.cancel();
        if let Ok(mut sessions) = self.web_sessions.lock() {
            sessions.retain(|_, session| {
                if session.source.device_id() == Some(device_id) {
                    session.revoked.cancel();
                    false
                } else {
                    true
                }
            });
        }
    }
}

/// Credential that created a browser session.
#[derive(Clone, PartialEq, Eq)]
enum SessionSource {
    /// Exchanged from the local daemon token (or a local one-time login code).
    Local,
    Password,
    SharedLink,
    Device(String),
}

impl SessionSource {
    fn device_id(&self) -> Option<&str> {
        match self {
            Self::Device(id) => Some(id),
            Self::Local | Self::Password | Self::SharedLink => None,
        }
    }
}

enum BearerKind {
    Local,
    Device(String),
}

/// Authenticated credential kind attached to every non-public request by
/// [`security_and_auth_middleware`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthCredential {
    /// Local daemon token sent as `Authorization: Bearer`.
    LocalBearer,
    /// Browser session cookie exchanged from the local daemon token (or a local one-time login code).
    LocalSession,
    /// Named device token (`kith_dev_...`) sent as `Authorization: Bearer`.
    DeviceBearer(String),
    /// Browser session cookie exchanged from a named device token.
    DeviceSession(String),
    /// Browser session cookie exchanged from the owner password.
    PasswordSession,
    SharedLinkSession,
}

impl AuthCredential {
    /// Whether this credential may manage remote access, device tokens, and the owner password.
    ///
    /// Strictly based on credential type; never inferred from loopback IP or UDS.
    pub fn is_local(&self) -> bool {
        matches!(self, Self::LocalBearer | Self::LocalSession)
    }

    fn kind_label(&self) -> &'static str {
        match self {
            Self::LocalBearer => "local_bearer",
            Self::LocalSession => "local_session",
            Self::DeviceBearer(_) => "device_bearer",
            Self::DeviceSession(_) => "device_session",
            Self::PasswordSession => "password_session",
            Self::SharedLinkSession => "shared_link_session",
        }
    }
}

/// Lifetime of an authenticated request that may outlive a single HTTP round-trip.
#[derive(Clone)]
pub struct AuthLifetime {
    expires_at: Option<Instant>,
    revoked: CancellationToken,
}

impl AuthLifetime {
    pub fn is_active(&self) -> bool {
        self.expires_at.is_none_or(|expires_at| expires_at > Instant::now()) && !self.revoked.is_cancelled()
    }

    pub async fn closed(&self) {
        match self.expires_at {
            Some(expires_at) => {
                tokio::select! {
                    _ = self.revoked.cancelled() => {}
                    _ = tokio::time::sleep_until(expires_at.into()) => {}
                }
            }
            None => self.revoked.cancelled().await,
        }
    }
}

/// Marker inserted on TLS connections so session cookies can set `Secure` per listener.
#[derive(Clone, Copy, Debug)]
pub struct SecureTransport;

/// Lifetime of a browser-authenticated request.
#[derive(Clone)]
pub struct BrowserSession {
    expires_at: Instant,
    revoked: CancellationToken,
    source: SessionSource,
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

    fn lifetime(&self) -> AuthLifetime {
        AuthLifetime { expires_at: Some(self.expires_at), revoked: self.revoked.clone() }
    }
}

/// Return the path to the local Bearer token file under `home` (`<home>/credentials/token`).
pub fn token_path(home: &Path) -> PathBuf {
    home.join(TOKEN_FILE_NAME)
}

/// Load the local Bearer token from `<home>/credentials/token`, or generate a new 32-byte random hex token and
/// persist it atomically with `0600` permissions on Unix.
pub fn load_or_create_token(home: &Path) -> std::io::Result<String> {
    std::fs::create_dir_all(home)?;
    let path = token_path(home);
    kith_paths::ensure_credentials(home, &path)?;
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

    let mut temp = tempfile::NamedTempFile::new_in(kith_paths::credentials(home))?;
    temp.write_all(token.as_bytes())?;
    temp.write_all(b"\n")?;
    temp.as_file().sync_all()?;
    temp.persist(&path)?;
    enforce_owner_only_file(&path)?;
    Ok(token)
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

/// Validate the origin and host of requests for public web assets.
pub async fn web_security_middleware(State(cfg): State<AuthConfig>, req: Request<Body>, next: Next) -> Response {
    if let Err(resp) = validate_host(
        req.headers(),
        req.uri().authority().map(|a| a.as_str()),
        &cfg.effective_allowed_hosts(),
        cfg.allow_ip_hosts(),
    ) {
        return resp;
    }
    if let Err(resp) = validate_origin(req.headers(), &cfg.allowed_origins) {
        return resp;
    }
    let path = req.uri().path();
    // `/pkg/*` URLs with a `v` version parameter are content-addressed by the build, so the browser
    // may keep them forever; everything else must revalidate (K-260).
    let versioned_pkg = path.starts_with("/pkg/")
        && req.uri().query().is_some_and(|query| query.split('&').any(|pair| pair.starts_with("v=") && pair.len() > 2));
    let cache_policy = match path {
        "/" | "/index.html" | "/sw.js" | "/manifest.webmanifest" => Some("no-cache"),
        p if versioned_pkg && p.starts_with("/pkg/") => Some("public, max-age=31536000, immutable"),
        p if p.starts_with("/pkg/") => Some("no-cache"),
        _ => None,
    };
    let forced_content_type = match path {
        "/manifest.webmanifest" => Some("application/manifest+json"),
        "/sw.js" => Some("application/javascript; charset=utf-8"),
        _ => None,
    };
    let mut response = next.run(req).await;
    if let Some(policy) = cache_policy {
        response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static(policy));
    }
    if response.status().is_success()
        && let Some(content_type) = forced_content_type
    {
        response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    }
    response
}

/// Axum middleware enforcing host, origin, content type, and credential checks.
pub async fn security_and_auth_middleware(
    State(cfg): State<AuthConfig>,
    mut req: Request<Body>,
    next: Next,
) -> Response {
    if let Err(resp) = validate_host(
        req.headers(),
        req.uri().authority().map(|a| a.as_str()),
        &cfg.effective_allowed_hosts(),
        cfg.allow_ip_hosts(),
    ) {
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
    let is_public = (*req.method() == Method::GET && matches!(path, "/healthz" | "/v1/version" | "/v1/auth/methods"))
        || (*req.method() == Method::POST && path == "/v1/auth/session");
    if !is_public {
        let bearer = match extract_bearer(req.headers()) {
            Some(token) => cfg.authenticate_bearer(token).await,
            None => None,
        };
        let credential = if let Some(kind) = bearer {
            match kind {
                BearerKind::Local => AuthCredential::LocalBearer,
                BearerKind::Device(id) => {
                    let lifetime = cfg.device_lifetime(&id);
                    if !lifetime.is_active() {
                        return unauthorized_response("missing or invalid credentials");
                    }
                    req.extensions_mut().insert(lifetime);
                    AuthCredential::DeviceBearer(id)
                }
            }
        } else if !req.headers().contains_key(header::AUTHORIZATION)
            && let Some(session) = extract_session_cookie(req.headers()).and_then(|token| cfg.get_web_session(token))
        {
            if let Err(resp) = validate_cookie_origin(req.headers(), req.method(), &cfg.allowed_origins) {
                return resp;
            }
            req.extensions_mut().insert(session.lifetime());
            cookie_authenticated = true;
            match &session.source {
                SessionSource::Local => AuthCredential::LocalSession,
                SessionSource::Password => AuthCredential::PasswordSession,
                SessionSource::SharedLink => AuthCredential::SharedLinkSession,
                SessionSource::Device(id) => AuthCredential::DeviceSession(id.clone()),
            }
        } else {
            return unauthorized_response("missing or invalid credentials");
        };
        req.extensions_mut().insert(credential);
    }

    let mut response = next.run(req).await;
    if cookie_authenticated {
        response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

/// Axum middleware restricting remote-access, device-token, and owner-password management routes
/// to local daemon credentials ([`AuthCredential::LocalBearer`] and [`AuthCredential::LocalSession`]).
pub async fn require_local_credential_middleware(req: Request<Body>, next: Next) -> Response {
    let credential = req.extensions().get::<AuthCredential>();
    if credential.is_some_and(AuthCredential::is_local) {
        return next.run(req).await;
    }
    tracing::warn!(
        method = %req.method(),
        path = %req.uri().path(),
        credential = credential.map_or("missing", AuthCredential::kind_label),
        "rejected non-local credential on local management endpoint"
    );
    (
        StatusCode::FORBIDDEN,
        Json(ErrorEnvelope {
            error: ErrorPayload::new(
                ErrorCode::Forbidden,
                "local daemon credentials required to manage remote access, device tokens, and owner password",
            ),
        }),
    )
        .into_response()
}

fn validate_host(
    headers: &HeaderMap,
    authority: Option<&str>,
    extra_hosts: &[String],
    allow_ip_hosts: bool,
) -> Result<(), Response> {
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
    let host = canonical_host(raw);
    if is_loopback_host(&host)
        || (allow_ip_hosts && is_ip_literal_host(&host))
        || extra_hosts.iter().any(|h| normalize_allowed_host(h).is_some_and(|allowed| allowed == host))
    {
        Ok(())
    } else {
        tracing::warn!(
            host = %raw,
            allow_ip_hosts,
            allowed_hosts = ?extra_hosts,
            "rejected request with disallowed Host header"
        );
        let message = if !host.is_empty() && host.len() <= 128 && host.bytes().all(|b| (0x21..=0x7e).contains(&b)) {
            format!("disallowed Host header `{host}`; add this server host to --allowed-hosts")
        } else {
            "disallowed Host header; add the server host to --allowed-hosts".to_owned()
        };
        Err(error_response(StatusCode::FORBIDDEN, "forbidden", &message))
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
    if headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|host| rest.eq_ignore_ascii_case(host.trim()))
    {
        return Ok(());
    }
    let host = strip_port(rest).to_ascii_lowercase();
    if is_loopback_host(&host) {
        Ok(())
    } else {
        Err(error_response(StatusCode::FORBIDDEN, "forbidden", "disallowed Origin header"))
    }
}

const LOGIN_CODE_TTL: Duration = Duration::from_secs(120);

struct LoginCode {
    origin: String,
    source: SessionSource,
    expires_at: Instant,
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

/// Response body for `GET /v1/auth/methods`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthMethodsResponse {
    pub password_enabled: bool,
    pub token_enabled: bool,
}

/// Optional JSON body for `POST /v1/auth/session` when signing in with the owner password.
#[derive(Debug, Default, Deserialize)]
struct CreateWebSessionRequest {
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    code: Option<String>,
}

/// Request body for `PUT /v1/auth/password`.
#[derive(Debug, Deserialize)]
pub struct SetPasswordRequest {
    pub password: String,
}

/// Report which login methods are currently available (`GET /v1/auth/methods`).
pub async fn auth_methods(State(cfg): State<AuthConfig>) -> Response {
    let password_enabled = cfg.has_owner_password().await;
    let mut response = Json(AuthMethodsResponse { password_enabled, token_enabled: true }).into_response();
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// Set or replace the owner's Argon2id password hash (`PUT /v1/auth/password`).
pub async fn set_owner_password(State(cfg): State<AuthConfig>, Json(req): Json<SetPasswordRequest>) -> Response {
    let Some(store) = cfg.store.clone() else {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "credential storage unavailable");
    };
    let password = req.password;
    let hashed = match tokio::task::spawn_blocking(move || hash_password(&password)).await {
        Ok(Ok(hash)) => hash,
        Ok(Err(msg)) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(ErrorEnvelope { error: ErrorPayload::new(ErrorCode::InvalidRequest, msg) }),
            )
                .into_response();
        }
        Err(_) => {
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "password hashing failed");
        }
    };
    let now = now_ms();
    match store.call(move |s| CredentialRepository::new(&s.conn).set_owner_password(&hashed, now)).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => {
            tracing::error!(%err, "failed to store owner password");
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "failed to store password")
        }
    }
}

fn record_to_device_summary(record: CredentialRecord) -> DeviceTokenSummary {
    DeviceTokenSummary {
        id: record.id,
        label: record.label.unwrap_or_default(),
        created_at: record.created_at,
        last_used_at: record.last_used_at,
        expires_at: record.expires_at,
        revoked_at: record.revoked_at,
    }
}

/// Response body for `GET /v1/auth/devices`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListDevicesResponse {
    pub devices: Vec<DeviceTokenSummary>,
}

/// List all issued device tokens (`GET /v1/auth/devices`).
pub async fn list_devices(State(cfg): State<AuthConfig>) -> Response {
    let Some(store) = cfg.store.clone() else {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "credential storage unavailable");
    };
    match store.call(|s| CredentialRepository::new(&s.conn).list_devices()).await {
        Ok(records) => {
            let devices = records.into_iter().map(record_to_device_summary).collect();
            let mut resp = Json(ListDevicesResponse { devices }).into_response();
            resp.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            resp
        }
        Err(err) => {
            tracing::error!(%err, "failed to list device tokens");
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "failed to list device tokens")
        }
    }
}

/// Issue a new named device token (`POST /v1/auth/devices`). The raw token is returned once.
pub async fn issue_device(State(cfg): State<AuthConfig>, Json(req): Json<IssueDeviceTokenRequest>) -> Response {
    let Some(store) = cfg.store.clone() else {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "credential storage unavailable");
    };
    let label = req.label.trim().to_owned();
    if label.is_empty() || label.chars().any(char::is_control) || label.chars().count() > 120 {
        return (
            StatusCode::BAD_REQUEST,
            Json(ErrorEnvelope {
                error: ErrorPayload::new(ErrorCode::InvalidRequest, "device label must be 1 to 120 characters"),
            }),
        )
            .into_response();
    }
    let now = now_ms();
    let expires_at = match (req.expires_in_days, req.expires_in_hours) {
        (None, None) => None,
        (days, hours) => {
            let lifetime = match (days, hours) {
                (Some(days), None) => days.checked_mul(24),
                (None, hours) => hours,
                _ => None,
            };
            let Some(expiry) = lifetime
                .filter(|&h| h > 0)
                .and_then(|h| i64::try_from(h).ok())
                .and_then(|h| h.checked_mul(3_600_000))
                .and_then(|ms| now.checked_add(ms))
            else {
                return error_response(
                    StatusCode::BAD_REQUEST,
                    "invalid_request",
                    "specify one positive lifetime in days or hours",
                );
            };
            Some(expiry)
        }
    };
    let Ok(token) = generate_device_token() else {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "random number generator failed");
    };
    let Ok(id) = generate_device_id() else {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "random number generator failed");
    };
    let hash = hash_device_token(&token);
    match store
        .call(move |s| CredentialRepository::new(&s.conn).insert_device(&id, &hash, &label, expires_at, now))
        .await
    {
        Ok(record) => {
            let mut resp =
                (StatusCode::CREATED, Json(IssuedDeviceToken { device: record_to_device_summary(record), token }))
                    .into_response();
            resp.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            resp
        }
        Err(err) => {
            tracing::error!(%err, "failed to issue device token");
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "failed to issue device token")
        }
    }
}

/// Revoke a device token by ID (`DELETE /v1/auth/devices/{id}`).
pub async fn revoke_device(State(cfg): State<AuthConfig>, AxumPath(id): AxumPath<String>) -> Response {
    let Some(store) = cfg.store.clone() else {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "credential storage unavailable");
    };
    let now = now_ms();
    match store
        .call({
            let id = id.clone();
            move |s| CredentialRepository::new(&s.conn).revoke_device(&id, now)
        })
        .await
    {
        Ok(true) => {
            cfg.invalidate_device(&id);
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(false) => (
            StatusCode::NOT_FOUND,
            Json(ErrorEnvelope { error: ErrorPayload::new(ErrorCode::NotFound, "device token not found") }),
        )
            .into_response(),
        Err(err) => {
            tracing::error!(%err, "failed to revoke device token");
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "failed to revoke device token")
        }
    }
}

/// Remove the owner password so only token login remains (`DELETE /v1/auth/password`).
pub async fn clear_owner_password(State(cfg): State<AuthConfig>) -> Response {
    let Some(store) = cfg.store.clone() else {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "credential storage unavailable");
    };
    match store.call(|s| CredentialRepository::new(&s.conn).clear_owner_password()).await {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => {
            tracing::error!(%err, "failed to clear owner password");
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "failed to clear password")
        }
    }
}

/// Issue a code bound to the destination origin and the issuer's permissions.
pub async fn issue_login_code(
    State(cfg): State<AuthConfig>,
    Extension(credential): Extension<AuthCredential>,
    headers: HeaderMap,
    Json(req): Json<kith_protocol::auth::IssueLoginCodeRequest>,
) -> Response {
    let Some(origin) = parse_origin(&req.origin) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "invalid browser origin");
    };
    let Some(authority) = origin.authority() else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "invalid browser origin");
    };
    let host = canonical_host(authority.as_str());
    let same_host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case(authority.as_str()));
    let source = match credential {
        AuthCredential::LocalBearer if !req.share && same_host && is_loopback_host(&host) => SessionSource::Local,
        AuthCredential::LocalBearer | AuthCredential::LocalSession => SessionSource::SharedLink,
        AuthCredential::DeviceBearer(id) if !req.share && same_host => SessionSource::Device(id),
        _ => return error_response(StatusCode::FORBIDDEN, "forbidden", "local credentials required for shared links"),
    };
    let allowed = is_loopback_host(&host)
        || (cfg.allow_ip_hosts() && is_ip_literal_host(&host))
        || cfg.effective_allowed_hosts().iter().any(|h| normalize_allowed_host(h).is_some_and(|h| h == host));
    if !allowed || (req.share && is_loopback_host(&host)) {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "browser address is not available for sharing",
        );
    }
    let mut bytes = [0u8; 32];
    if getrandom::fill(&mut bytes).is_err() {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal", "random number generator failed");
    }
    let code = bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    let Ok(mut codes) = cfg.login_codes.lock() else {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal", "login code storage unavailable");
    };
    let now = Instant::now();
    codes.retain(|_, entry| entry.expires_at > now);
    if codes.len() >= 256 {
        return error_response(StatusCode::SERVICE_UNAVAILABLE, "unavailable", "too many pending login codes");
    }
    let url = format!("{}/?quick-login=1#login={code}", req.origin);
    codes.insert(hash_device_token(&code), LoginCode { origin: req.origin, source, expires_at: now + LOGIN_CODE_TTL });
    let mut response = Json(kith_protocol::auth::IssuedLoginCode { url, expires_in_seconds: LOGIN_CODE_TTL.as_secs() })
        .into_response();
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// Exchange credentials or a one-time login code for a browser session.
pub async fn create_web_session(
    State(cfg): State<AuthConfig>,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    secure_transport: Option<Extension<SecureTransport>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(response) = validate_cookie_origin(&headers, &Method::POST, &cfg.allowed_origins) {
        return response;
    }

    let client_key =
        connect_info.map(|Extension(ConnectInfo(addr))| addr.ip().to_string()).unwrap_or_else(|| "local".into());
    let now = Instant::now();
    if let Some(retry_after) = cfg.rate_limiter.check_locked(&client_key, now) {
        return rate_limited_response(retry_after);
    }

    let source = if headers.contains_key(header::AUTHORIZATION) {
        match extract_bearer(&headers) {
            Some(token) => match cfg.authenticate_bearer(token).await {
                Some(BearerKind::Local) => Some(SessionSource::Local),
                Some(BearerKind::Device(id)) => Some(SessionSource::Device(id)),
                None => None,
            },
            None => None,
        }
    } else if !body.is_empty() {
        let Ok(parsed) = serde_json::from_slice::<CreateWebSessionRequest>(&body) else {
            return (
                StatusCode::BAD_REQUEST,
                Json(ErrorEnvelope {
                    error: ErrorPayload::new(ErrorCode::InvalidRequest, "invalid login request body"),
                }),
            )
                .into_response();
        };
        if let Some(code) = parsed.code {
            if parsed.password.is_some() {
                return error_response(StatusCode::BAD_REQUEST, "invalid_request", "provide only one login credential");
            }
            headers
                .get(header::ORIGIN)
                .and_then(|value| value.to_str().ok())
                .filter(|origin| {
                    parse_origin(origin).and_then(|uri| uri.authority().map(ToString::to_string)).is_some_and(
                        |authority| {
                            headers
                                .get(header::HOST)
                                .and_then(|host| host.to_str().ok())
                                .is_some_and(|host| host.eq_ignore_ascii_case(&authority))
                        },
                    )
                })
                .and_then(|origin| cfg.redeem_login_code(&code, origin))
        } else if let Some(password) = parsed.password.filter(|p| !p.is_empty())
            && let Some(store) = &cfg.store
        {
            let stored_hash =
                store.call(|s| CredentialRepository::new(&s.conn).get_owner_password_hash()).await.ok().flatten();
            if let Some(hash) = stored_hash {
                let matched =
                    tokio::task::spawn_blocking(move || verify_password(&password, &hash)).await.unwrap_or(false);
                if matched {
                    let ts = now_ms();
                    let _ = store.send(move |s| {
                        let _ = CredentialRepository::new(&s.conn).touch_last_used(OWNER_PASSWORD_ID, ts);
                    });
                    Some(SessionSource::Password)
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    let Some(source) = source else {
        cfg.rate_limiter.record_failure(&client_key, now);
        return unauthorized_response("valid credentials required");
    };

    cfg.rate_limiter.reset(&client_key);
    let token = match cfg.create_web_session(source) {
        Ok(token) => token,
        Err(response) => return response,
    };
    let secure = cfg.tls_enabled
        || secure_transport.is_some()
        || headers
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
pub async fn delete_web_session(
    State(cfg): State<AuthConfig>,
    secure_transport: Option<Extension<SecureTransport>>,
    headers: HeaderMap,
) -> Response {
    if let Some(token) = extract_session_cookie(&headers) {
        cfg.remove_web_session(token);
    }
    let secure = cfg.tls_enabled
        || secure_transport.is_some()
        || headers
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

/// Normalize an `--allowed-hosts` / `KITHD_ALLOWED_HOSTS` entry to the canonical host form used by
/// `validate_host` (lowercase, no scheme or port, canonical bracketed IPv6).
pub fn normalize_allowed_host(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_scheme = if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("http://") {
        &trimmed[7..]
    } else if trimmed.len() >= 8 && trimmed[..8].eq_ignore_ascii_case("https://") {
        &trimmed[8..]
    } else {
        trimmed
    };
    let host_port = without_scheme.trim_end_matches('/');
    if host_port.is_empty() || host_port.contains('/') {
        return None;
    }
    if let Ok(ip) = host_port.parse::<Ipv6Addr>() {
        return Some(format!("[{ip}]"));
    }
    let host = canonical_host(host_port);
    (!host.is_empty()).then_some(host)
}

fn canonical_host(host_port: &str) -> String {
    let stripped = strip_port(host_port).to_ascii_lowercase();
    if let Some(v6) = stripped.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
        && let Ok(ip) = v6.parse::<Ipv6Addr>()
    {
        return format!("[{ip}]");
    }
    stripped
}

fn is_ip_literal_host(host: &str) -> bool {
    if let Some(v6) = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        v6.parse::<Ipv6Addr>().is_ok()
    } else {
        host.parse::<Ipv4Addr>().is_ok()
    }
}

fn strip_port(host_port: &str) -> &str {
    if let Some(bracketed) = host_port.strip_prefix('[') {
        if let Some(end) = bracketed.find(']') {
            let suffix = &bracketed[end + 1..];
            if suffix.is_empty() || suffix.starts_with(':') {
                return &host_port[..=end + 1];
            }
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

fn rate_limited_response(retry_after_secs: u64) -> Response {
    let payload = ErrorPayload::new(
        ErrorCode::RateLimited,
        format!("too many failed login attempts; try again in {retry_after_secs} seconds"),
    )
    .with_param("seconds", retry_after_secs.to_string());
    let mut resp = (StatusCode::TOO_MANY_REQUESTS, Json(ErrorEnvelope { error: payload })).into_response();
    if let Ok(value) = HeaderValue::from_str(&retry_after_secs.to_string()) {
        resp.headers_mut().insert(header::RETRY_AFTER, value);
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::IpAddr;

    #[test]
    fn listen_config_allows_loopback_and_rejects_remote_by_default() {
        let v4_lo = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 19495);
        let v6_lo = SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 19495);
        let any = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 19495);
        let tls = Some(TlsConfigPaths { cert_path: PathBuf::from("cert.pem"), key_path: PathBuf::from("key.pem") });

        assert!(ListenConfig::loopback(v4_lo).validate().is_ok());
        assert!(ListenConfig::loopback(v6_lo).validate().is_ok());
        assert!(ListenConfig::loopback(any).validate().is_err());
        // Remote without TLS must fail unless plaintext HTTP is explicitly allowed.
        assert!(
            ListenConfig { addr: any, allow_remote: true, tls: None, allow_insecure_http: false, has_auth: true }
                .validate()
                .is_err()
        );
        assert!(
            ListenConfig { addr: any, allow_remote: true, tls: None, allow_insecure_http: true, has_auth: true }
                .validate()
                .is_ok()
        );
        // Plaintext still needs remote exposure and authentication.
        assert!(
            ListenConfig { addr: any, allow_remote: false, tls: None, allow_insecure_http: true, has_auth: true }
                .validate()
                .is_err()
        );
        // Remote without authentication must fail.
        assert!(
            ListenConfig {
                addr: any,
                allow_remote: true,
                tls: tls.clone(),
                allow_insecure_http: false,
                has_auth: false
            }
            .validate()
            .is_err()
        );
        // Remote with explicit opt-in, TLS, and authentication succeeds.
        assert!(
            ListenConfig { addr: any, allow_remote: true, tls, allow_insecure_http: false, has_auth: true }
                .validate()
                .is_ok()
        );
    }

    #[test]
    fn resolve_tls_paths_uses_default_dir_when_remote_and_respects_overrides() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let expected = TlsConfigPaths::default_in(home);

        // No files yet: allowed to return None so ListenConfig::validate reports missing TLS.
        assert_eq!(resolve_tls_paths(home, None, None, true).unwrap(), None);
        assert_eq!(resolve_tls_paths(home, None, None, false).unwrap(), None);

        // Unpaired explicit flags always error.
        assert!(resolve_tls_paths(home, Some(PathBuf::from("a.pem")), None, true).is_err());
        assert!(resolve_tls_paths(home, None, Some(PathBuf::from("b.pem")), false).is_err());

        // Only cert.pem present in default dir: error when default TLS is enabled, ignored otherwise.
        std::fs::create_dir_all(home.join(DEFAULT_TLS_DIR)).unwrap();
        std::fs::write(&expected.cert_path, "cert").unwrap();
        assert!(resolve_tls_paths(home, None, None, true).is_err());
        assert_eq!(resolve_tls_paths(home, None, None, false).unwrap(), None);

        // Both default files present: auto-loaded when allow_default = true, ignored when false.
        std::fs::write(&expected.key_path, "key").unwrap();
        assert_eq!(resolve_tls_paths(home, None, None, true).unwrap(), Some(expected.clone()));
        assert_eq!(resolve_tls_paths(home, None, None, false).unwrap(), None);

        // Explicit pair overrides default files.
        let explicit = TlsConfigPaths { cert_path: PathBuf::from("/etc/c.pem"), key_path: PathBuf::from("/etc/k.pem") };
        assert_eq!(
            resolve_tls_paths(home, Some(explicit.cert_path.clone()), Some(explicit.key_path.clone()), true).unwrap(),
            Some(explicit)
        );

        // Only key.pem present: error when default TLS is enabled.
        std::fs::remove_file(&expected.cert_path).unwrap();
        assert!(resolve_tls_paths(home, None, None, true).is_err());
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
            let directory = std::fs::metadata(kith_paths::credentials(dir.path())).unwrap();
            assert_eq!(directory.permissions().mode() & 0o777, 0o700);
            let mode = std::fs::metadata(token_path(dir.path())).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let t2 = load_or_create_token(dir.path()).unwrap();
        assert_eq!(t1, t2);
    }

    #[tokio::test]
    async fn expired_browser_session_is_rejected_and_stream_lifetime_ends() {
        let auth = AuthConfig::local("token");
        let token = auth.create_web_session(SessionSource::Local).unwrap();
        let mut session = auth.get_web_session(&token).unwrap();
        session.expires_at = Instant::now() - Duration::from_millis(1);
        auth.web_sessions.lock().unwrap().insert(token.clone(), session.clone());
        assert!(auth.get_web_session(&token).is_none());
        assert!(!session.is_active());
        tokio::time::timeout(Duration::from_secs(1), session.closed()).await.unwrap();
    }

    #[test]
    fn cors_origins_must_be_explicit_http_origins() {
        let mut auth = AuthConfig::local("token");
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
    fn origin_validation_allows_same_host_on_remote_names() {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, HeaderValue::from_static("kith.lan:9495"));
        headers.insert(header::ORIGIN, HeaderValue::from_static("http://kith.lan:9495"));
        assert!(validate_origin(&headers, &[]).is_ok());

        headers.insert(header::ORIGIN, HeaderValue::from_static("https://KITH.LAN:9495"));
        assert!(validate_origin(&headers, &[]).is_ok());

        headers.insert(header::ORIGIN, HeaderValue::from_static("http://kith.lan:9496"));
        assert!(validate_origin(&headers, &[]).is_err());

        headers.insert(header::ORIGIN, HeaderValue::from_static("http://evil.example"));
        assert!(validate_origin(&headers, &[]).is_err());
        assert!(validate_origin(&headers, &["http://evil.example".into()]).is_ok());
    }

    #[test]
    fn normalize_allowed_host_handles_schemes_ports_and_ipv6() {
        assert_eq!(normalize_allowed_host("kith.example.com").as_deref(), Some("kith.example.com"));
        assert_eq!(normalize_allowed_host(" KITH.LAN:9495 ").as_deref(), Some("kith.lan"));
        assert_eq!(normalize_allowed_host("http://192.168.1.4:9495/").as_deref(), Some("192.168.1.4"));
        assert_eq!(normalize_allowed_host("https://Kith.Example.com:8443").as_deref(), Some("kith.example.com"));
        assert_eq!(normalize_allowed_host("2001:0DB8::1").as_deref(), Some("[2001:db8::1]"));
        assert_eq!(normalize_allowed_host("[2001:db8::1]:9495").as_deref(), Some("[2001:db8::1]"));
        assert_eq!(normalize_allowed_host("http://[2001:0db8::1]:9495/").as_deref(), Some("[2001:db8::1]"));
        assert_eq!(normalize_allowed_host(""), None);
        assert_eq!(normalize_allowed_host("   "), None);
        assert_eq!(normalize_allowed_host("http://"), None);
        assert_eq!(normalize_allowed_host("http://evil.example/path"), None);
    }

    #[test]
    fn host_validation_allows_ip_literals_only_when_remote_enabled() {
        let host_headers = |value: &'static str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::HOST, HeaderValue::from_static(value));
            headers
        };

        // Loopback-only mode rejects non-loopback IPs and domains.
        assert!(validate_host(&host_headers("127.0.0.1:9495"), None, &[], false).is_ok());
        assert!(validate_host(&host_headers("[::1]:9495"), None, &[], false).is_ok());
        assert!(validate_host(&host_headers("192.168.1.109:9495"), None, &[], false).is_err());
        assert!(validate_host(&host_headers("[2001:db8::1]:9495"), None, &[], false).is_err());
        assert!(validate_host(&host_headers("[::1]evil.example"), None, &[], false).is_err());

        // Remote mode accepts IPv4 and bracketed IPv6 literals without --allowed-hosts.
        for ip_host in ["192.168.1.109:9495", "192.168.1.109", "203.0.113.10:80", "[2001:db8::1]:9495", "[fe80::1]"] {
            assert!(validate_host(&host_headers(ip_host), None, &[], true).is_ok(), "{ip_host}");
        }

        // Remote mode still blocks unlisted domains and malformed hosts against DNS rebinding.
        for bad in [
            "evil.example:9495",
            "192.168.1.109.nip.io:9495",
            "[192.168.1.109]:9495",
            "[::1]evil.example",
            "2001:db8::1",
        ] {
            assert!(validate_host(&host_headers(bad), None, &[], true).is_err(), "{bad}");
        }

        // Configured --allowed-hosts values with scheme, port, or unbracketed IPv6 still match.
        let extra = vec!["https://kith.lan:9495".into(), "2001:0db8::1".into()];
        assert!(validate_host(&host_headers("kith.lan:9495"), None, &extra, false).is_ok());
        assert!(validate_host(&host_headers("[2001:db8::1]:9495"), None, &extra, false).is_ok());
    }

    #[test]
    fn constant_time_eq_checks_length_and_bytes() {
        assert!(constant_time_eq(b"secret", b"secret"));
        assert!(!constant_time_eq(b"secret", b"secreT"));
        assert!(!constant_time_eq(b"secret", b"secret1"));
    }

    #[test]
    fn argon2id_hash_and_verify_round_trips_and_rejects_short_passwords() {
        assert!(hash_password("short").is_err());
        let h1 = hash_password("correct-horse-battery").unwrap();
        let h2 = hash_password("correct-horse-battery").unwrap();
        assert!(h1.starts_with("$argon2id$"));
        assert_ne!(h1, h2, "each hash must use a fresh random salt");
        assert!(verify_password("correct-horse-battery", &h1));
        assert!(!verify_password("wrong-password", &h1));
        assert!(!verify_password("correct-horse-battery", "not-a-phc-hash"));
    }

    #[test]
    fn auth_credential_local_predicate_matches_only_local_credentials() {
        assert!(AuthCredential::LocalBearer.is_local());
        assert!(AuthCredential::LocalSession.is_local());
        assert!(!AuthCredential::DeviceBearer("dev-1".into()).is_local());
        assert!(!AuthCredential::DeviceSession("dev-1".into()).is_local());
        assert!(!AuthCredential::PasswordSession.is_local());
        assert!(!AuthCredential::SharedLinkSession.is_local());
    }

    #[test]
    fn expired_login_codes_cannot_be_redeemed() {
        let auth = AuthConfig::local("local-token");
        let code = "a".repeat(64);
        let origin = "http://127.0.0.1:9495";
        auth.login_codes.lock().unwrap().insert(
            hash_device_token(&code),
            LoginCode { origin: origin.into(), source: SessionSource::Local, expires_at: Instant::now() },
        );
        assert!(auth.redeem_login_code(&code, origin).is_none());
        assert!(auth.login_codes.lock().unwrap().is_empty());
    }

    #[test]
    fn login_rate_limiter_locks_after_threshold_and_resets_on_success() {
        let limiter = LoginRateLimiter::new(3, Duration::from_secs(60));
        let start = Instant::now();
        for _ in 0..2 {
            limiter.record_failure("127.0.0.1", start);
            assert!(limiter.check_locked("127.0.0.1", start).is_none());
        }
        limiter.record_failure("127.0.0.1", start);
        assert!(limiter.check_locked("127.0.0.1", start).is_some());
        // Other clients are unaffected.
        assert!(limiter.check_locked("10.0.0.2", start).is_none());
        // Expires after window.
        assert!(limiter.check_locked("127.0.0.1", start + Duration::from_secs(61)).is_none());
        // Reset clears failures.
        limiter.record_failure("127.0.0.1", start);
        limiter.record_failure("127.0.0.1", start);
        limiter.record_failure("127.0.0.1", start);
        limiter.reset("127.0.0.1");
        assert!(limiter.check_locked("127.0.0.1", start).is_none());
    }
}
