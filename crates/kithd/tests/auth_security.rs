#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_store::{Store, StoreHandle};
#[cfg(unix)]
use kithd::auth::token_path;
use kithd::auth::{AuthConfig, load_or_create_token};
use kithd::routes::{AppState, CreateSessionResponse, api_router_with_auth};
use kithd::session::{SessionManager, SessionManagerConfig};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;

struct AuthTestEnv {
    app: Router,
    token: String,
    sessions: SessionManager,
    _tmp: tempfile::TempDir,
}

impl AuthTestEnv {
    async fn new(outcomes: Vec<FakeOutcome>) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        conn.execute_batch(include_str!("../../kith-store/migrations/0001_init.sql")).unwrap();
        let store = StoreHandle::spawn(Store { conn }).unwrap();
        let token = load_or_create_token(tmp.path()).unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(token_path(tmp.path())).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let mut cfg = SessionManagerConfig::new(Arc::new(FakeProvider::new(outcomes))).without_model_titles();
        cfg.default_cwd = tmp.path().to_path_buf();
        let sessions = SessionManager::new(store, cfg);
        let app = api_router_with_auth(AppState::new(sessions.clone()), AuthConfig::local(token.clone()));
        Self { app, token, sessions, _tmp: tmp }
    }

    async fn call(&self, req: Request<Body>) -> (StatusCode, axum::http::HeaderMap, Value) {
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let headers = resp.headers().clone();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let json =
            serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()));
        (status, headers, json)
    }
}

#[tokio::test]
async fn bearer_token_authenticates_owner_and_rejects_invalid_credentials() {
    let env = AuthTestEnv::new(vec![FakeOutcome::text("hi local")]).await;

    // Public endpoints work without Authorization when Host is loopback.
    let req = Request::builder()
        .method(Method::GET)
        .uri("/healthz")
        .header(header::HOST, "127.0.0.1:19495")
        .body(Body::empty())
        .unwrap();
    let (status, _, _) = env.call(req).await;
    assert_eq!(status, StatusCode::OK);

    // Missing Authorization -> 401 + WWW-Authenticate: Bearer.
    let req = Request::builder()
        .method(Method::POST)
        .uri("/v1/sessions")
        .header(header::HOST, "127.0.0.1:19495")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .unwrap();
    let (status, headers, body) = env.call(req).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(headers.get(header::WWW_AUTHENTICATE).unwrap(), "Bearer");
    assert_eq!(body["error"]["code"], "unauthorized");

    // Wrong token -> 401.
    let req = Request::builder()
        .method(Method::POST)
        .uri("/v1/sessions")
        .header(header::HOST, "127.0.0.1:19495")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, "Bearer deadbeef")
        .body(Body::from("{}"))
        .unwrap();
    let (status, _, _) = env.call(req).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Valid token creates a project session.
    let req = Request::builder()
        .method(Method::POST)
        .uri("/v1/sessions")
        .header(header::HOST, "127.0.0.1:19495")
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::AUTHORIZATION, format!("Bearer {}", env.token))
        .body(Body::from("{}"))
        .unwrap();
    let (status, _, body) = env.call(req).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();
    assert!(created.project_id.is_none());

    // Send a message with the same token.
    let req = Request::builder()
        .method(Method::POST)
        .uri(format!("/v1/sessions/{}/messages", created.id))
        .header(header::HOST, "localhost:19495")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {}", env.token))
        .body(Body::from(serde_json::to_vec(&json!({ "text": "hello" })).unwrap()))
        .unwrap();
    let (status, _, _) = env.call(req).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    env.sessions.wait_idle(&created.id).await;
}

#[tokio::test]
async fn host_header_blocks_dns_rebinding_and_allows_loopback_variants() {
    let env = AuthTestEnv::new(vec![]).await;

    for good_host in ["127.0.0.1:19495", "localhost:19495", "[::1]:19495", "localhost"] {
        let req = Request::builder()
            .method(Method::GET)
            .uri("/v1/version")
            .header(header::HOST, good_host)
            .body(Body::empty())
            .unwrap();
        let (status, _, _) = env.call(req).await;
        assert_eq!(status, StatusCode::OK, "expected loopback host {good_host} to be allowed");
    }

    for bad_host in ["evil.example", "evil.example:19495", "127.0.0.1.evil.com:19495", "192.168.1.5:19495"] {
        let req = Request::builder()
            .method(Method::GET)
            .uri("/v1/version")
            .header(header::HOST, bad_host)
            .body(Body::empty())
            .unwrap();
        let (status, _, body) = env.call(req).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "expected host {bad_host} to be rejected");
        assert_eq!(body["error"]["code"], "forbidden");
    }
}

#[tokio::test]
async fn remote_mode_allows_ip_hosts_and_blocks_unlisted_domains() {
    let tmp = tempfile::tempdir().unwrap();
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    conn.execute_batch(include_str!("../../kith-store/migrations/0001_init.sql")).unwrap();
    let store = StoreHandle::spawn(Store { conn }).unwrap();
    let mut cfg = SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![]))).without_model_titles();
    cfg.default_cwd = tmp.path().to_path_buf();
    let sessions = SessionManager::new(store, cfg);
    let mut auth = AuthConfig::local("remote-token");
    auth.set_allow_ip_hosts(true);
    auth.allowed_hosts = vec!["https://kith.lan:9495".into()];
    let app = api_router_with_auth(AppState::new(sessions), auth);

    let call = |req: Request<Body>| {
        let app = app.clone();
        async move {
            let resp = app.oneshot(req).await.unwrap();
            let status = resp.status();
            let bytes = resp.into_body().collect().await.unwrap().to_bytes();
            let json = serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()));
            (status, json)
        }
    };

    for (host, origin) in [
        ("192.168.1.109:9495", None),
        ("192.168.1.109:9495", Some("http://192.168.1.109:9495")),
        ("[2001:db8::1]:9495", None),
        ("kith.lan:9495", Some("http://kith.lan:9495")),
    ] {
        let mut builder = Request::builder().method(Method::GET).uri("/v1/version").header(header::HOST, host);
        if let Some(origin) = origin {
            builder = builder.header(header::ORIGIN, origin);
        }
        let (status, _) = call(builder.body(Body::empty()).unwrap()).await;
        assert_eq!(status, StatusCode::OK, "expected host {host} (origin {origin:?}) to be allowed");
    }

    let req = Request::builder()
        .method(Method::GET)
        .uri("/v1/version")
        .header(header::HOST, "evil.example:9495")
        .body(Body::empty())
        .unwrap();
    let (status, body) = call(req).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let message = body["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("evil.example"), "expected rejected host in error message: {message}");
    assert!(message.contains("--allowed-hosts"), "expected flag hint in error message: {message}");

    // Cross-origin browser requests to an IP literal are still blocked by Origin validation.
    let req = Request::builder()
        .method(Method::GET)
        .uri("/v1/version")
        .header(header::HOST, "192.168.1.109:9495")
        .header(header::ORIGIN, "http://evil.example")
        .body(Body::empty())
        .unwrap();
    let (status, _) = call(req).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn origin_header_blocks_cross_origin_browser_requests() {
    let env = AuthTestEnv::new(vec![]).await;

    for good_origin in ["http://127.0.0.1:19495", "http://localhost:3000", "https://[::1]:8443"] {
        let req = Request::builder()
            .method(Method::GET)
            .uri("/v1/version")
            .header(header::HOST, "127.0.0.1:19495")
            .header(header::ORIGIN, good_origin)
            .body(Body::empty())
            .unwrap();
        let (status, _, _) = env.call(req).await;
        assert_eq!(status, StatusCode::OK, "expected origin {good_origin} to be allowed");
    }

    for bad_origin in ["https://evil.example", "http://localhost.evil.com", "null", "file://"] {
        let req = Request::builder()
            .method(Method::GET)
            .uri("/v1/version")
            .header(header::HOST, "127.0.0.1:19495")
            .header(header::ORIGIN, bad_origin)
            .body(Body::empty())
            .unwrap();
        let (status, _, body) = env.call(req).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "expected origin {bad_origin} to be rejected");
        assert_eq!(body["error"]["code"], "forbidden");
    }
}

#[tokio::test]
async fn content_type_rejects_non_json_mutations_and_allows_bodyless_interrupt() {
    let env = AuthTestEnv::new(vec![]).await;

    // Create a session first.
    let req = Request::builder()
        .method(Method::POST)
        .uri("/v1/sessions")
        .header(header::HOST, "127.0.0.1:19495")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {}", env.token))
        .body(Body::from("{}"))
        .unwrap();
    let (status, _, body) = env.call(req).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();

    // Non-JSON Content-Type -> 415.
    for ct in ["text/plain", "application/x-www-form-urlencoded", "multipart/form-data"] {
        let req = Request::builder()
            .method(Method::POST)
            .uri(format!("/v1/sessions/{}/messages", created.id))
            .header(header::HOST, "127.0.0.1:19495")
            .header(header::CONTENT_TYPE, ct)
            .header(header::AUTHORIZATION, format!("Bearer {}", env.token))
            .body(Body::from("text=hi"))
            .unwrap();
        let (status, _, body) = env.call(req).await;
        assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "expected {ct} to be rejected");
        assert_eq!(body["error"]["code"], "unsupported_media_type");
    }

    // Non-empty body with omitted Content-Type -> 415.
    let req = Request::builder()
        .method(Method::POST)
        .uri("/v1/sessions")
        .header(header::HOST, "127.0.0.1:19495")
        .header(header::CONTENT_LENGTH, "2")
        .header(header::AUTHORIZATION, format!("Bearer {}", env.token))
        .body(Body::from("{}"))
        .unwrap();
    let (status, _, _) = env.call(req).await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);

    // Body-less POST /interrupt without Content-Type -> 200 OK.
    let req = Request::builder()
        .method(Method::POST)
        .uri(format!("/v1/sessions/{}/interrupt", created.id))
        .header(header::HOST, "127.0.0.1:19495")
        .header(header::AUTHORIZATION, format!("Bearer {}", env.token))
        .body(Body::empty())
        .unwrap();
    let (status, _, _) = env.call(req).await;
    assert_eq!(status, StatusCode::OK);

    // POST /interrupt with non-JSON Content-Type -> 415.
    let req = Request::builder()
        .method(Method::POST)
        .uri(format!("/v1/sessions/{}/interrupt", created.id))
        .header(header::HOST, "127.0.0.1:19495")
        .header(header::CONTENT_TYPE, "text/plain")
        .header(header::AUTHORIZATION, format!("Bearer {}", env.token))
        .body(Body::empty())
        .unwrap();
    let (status, _, _) = env.call(req).await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
}
