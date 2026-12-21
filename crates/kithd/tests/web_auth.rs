#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use futures::StreamExt;
use http_body_util::BodyExt;
use kith_core::provider::FakeProvider;
use kith_store::{Store, StoreHandle};
use kithd::auth::AuthConfig;
use kithd::routes::{AppState, api_router_with_auth};
use kithd::session::{SessionManager, SessionManagerConfig};
use rusqlite::Connection;
use tower::ServiceExt;

async fn app(origins: &[&str]) -> (Router, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    conn.execute_batch(include_str!("../../kith-store/migrations/0001_init.sql")).unwrap();
    let store = StoreHandle::spawn(Store { conn }).unwrap();
    let manager = SessionManager::new(store, SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![]))));
    let mut auth = AuthConfig::local("local-token");
    auth.set_allowed_origins(origins.iter().map(|value| (*value).to_owned()).collect()).unwrap();
    (api_router_with_auth(AppState::new(manager), auth), dir)
}

fn request(
    method: Method,
    path: &str,
    origin: Option<&str>,
    cookie: Option<&str>,
    bearer: Option<&str>,
) -> Request<Body> {
    let request_ref_needs_json = method == Method::POST && path == "/v1/sessions";
    let mut request = Request::builder().method(method).uri(path).header(header::HOST, "127.0.0.1:19495");
    if let Some(origin) = origin {
        request = request.header(header::ORIGIN, origin);
    }
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    if let Some(bearer) = bearer {
        request = request.header(header::AUTHORIZATION, format!("Bearer {bearer}"));
    }
    if request_ref_needs_json {
        request.header(header::CONTENT_TYPE, "application/json").body(Body::from("{}"))
    } else {
        request.body(Body::empty())
    }
    .unwrap()
}

#[tokio::test]
async fn cookie_session_is_independent_origin_checked_and_revocable() {
    let (app, _dir) = app(&[]).await;
    let origin = "http://127.0.0.1:19495";
    let denied = app
        .clone()
        .oneshot(request(Method::POST, "/v1/auth/session", Some(origin), None, Some("wrong")))
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
    let response = app
        .clone()
        .oneshot(request(Method::POST, "/v1/auth/session", Some(origin), None, Some("local-token")))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let header = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(header.contains("HttpOnly") && header.contains("SameSite=Strict") && header.contains("Max-Age=43200"));
    assert!(!header.contains("local-token"));
    let cookie = header.split(';').next().unwrap().to_owned();

    for origin in [None, Some(origin)] {
        let response =
            app.clone().oneshot(request(Method::GET, "/v1/sessions", origin, Some(&cookie), None)).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    }
    let response = app
        .clone()
        .oneshot(request(Method::POST, "/v1/sessions", Some("http://127.0.0.1:9999"), Some(&cookie), None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let response = app.clone().oneshot(request(Method::POST, "/v1/sessions", None, Some(&cookie), None)).await.unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let response = app
        .clone()
        .oneshot(request(Method::GET, "/v1/sessions", Some(origin), Some(&cookie), Some("wrong")))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let duplicate = format!("{cookie}; {cookie}");
    let response =
        app.clone().oneshot(request(Method::GET, "/v1/sessions", Some(origin), Some(&duplicate), None)).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let response = app
        .clone()
        .oneshot(request(Method::DELETE, "/v1/auth/session", Some(origin), Some(&cookie), None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(response.headers()[header::SET_COOKIE].to_str().unwrap().contains("Max-Age=0"));
    let response =
        app.clone().oneshot(request(Method::GET, "/v1/sessions", Some(origin), Some(&cookie), None)).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let response = app.oneshot(request(Method::GET, "/v1/sessions", None, None, Some("local-token"))).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn cors_preflight_only_accepts_explicit_origins_and_valid_host() {
    let (app, _dir) = app(&["https://app.example.com"]).await;
    for (origin, allowed) in
        [("https://app.example.com", true), ("http://localhost:9999", false), ("https://evil.example", false)]
    {
        let req = Request::builder()
            .method(Method::OPTIONS)
            .uri("/v1/sessions")
            .header(header::HOST, "127.0.0.1:19495")
            .header(header::ORIGIN, origin)
            .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
            .header(header::ACCESS_CONTROL_REQUEST_HEADERS, "authorization,content-type")
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(req).await.unwrap();
        assert_eq!(response.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).is_some(), allowed, "{origin}");
        if allowed {
            assert_eq!(response.headers()[header::ACCESS_CONTROL_ALLOW_CREDENTIALS], "true");
        }
    }
    let req = Request::builder()
        .method(Method::OPTIONS)
        .uri("/v1/sessions")
        .header(header::HOST, "evil.example")
        .header(header::ORIGIN, "https://app.example.com")
        .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
        .body(Body::empty())
        .unwrap();
    assert_eq!(app.oneshot(req).await.unwrap().status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn revoking_cookie_closes_its_active_event_stream() {
    let (app, _dir) = app(&[]).await;
    let origin = "http://127.0.0.1:19495";
    let response = app
        .clone()
        .oneshot(request(Method::POST, "/v1/auth/session", Some(origin), None, Some("local-token")))
        .await
        .unwrap();
    let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_owned();
    let response =
        app.clone().oneshot(request(Method::POST, "/v1/sessions", Some(origin), Some(&cookie), None)).await.unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let path = format!("/v1/sessions/{}/events?after_seq=999999", body["id"].as_str().unwrap());
    let response = app.clone().oneshot(request(Method::GET, &path, Some(origin), Some(&cookie), None)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let mut stream = response.into_body().into_data_stream();
    let response =
        app.oneshot(request(Method::DELETE, "/v1/auth/session", Some(origin), Some(&cookie), None)).await.unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    tokio::time::timeout(std::time::Duration::from_secs(2), async { while stream.next().await.is_some() {} })
        .await
        .expect("revoked stream should close");
}

#[tokio::test]
async fn explicit_origin_can_use_cookie_and_logout_only_revokes_one_session() {
    let (app, _dir) = app(&["http://localhost:3000"]).await;
    let origin = "http://127.0.0.1:19495";
    let mut cookies = Vec::new();
    for _ in 0..2 {
        let response = app
            .clone()
            .oneshot(request(Method::POST, "/v1/auth/session", Some(origin), None, Some("local-token")))
            .await
            .unwrap();
        cookies.push(response.headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_owned());
    }
    assert_ne!(cookies[0], cookies[1]);
    let response = app
        .clone()
        .oneshot(request(Method::POST, "/v1/sessions", Some("http://localhost:3000"), Some(&cookies[1]), None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    assert_eq!(response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], "http://localhost:3000");
    let response = app
        .clone()
        .oneshot(request(Method::DELETE, "/v1/auth/session", Some(origin), Some(&cookies[0]), None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = app.oneshot(request(Method::GET, "/v1/sessions", None, Some(&cookies[1]), None)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn https_session_cookie_is_secure() {
    let (app, _dir) = app(&[]).await;
    let response = app
        .oneshot(request(Method::POST, "/v1/auth/session", Some("https://127.0.0.1:19495"), None, Some("local-token")))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(response.headers()[header::SET_COOKIE].to_str().unwrap().contains("; Secure"));
}

#[tokio::test]
async fn owner_password_login_coexists_with_token_and_rate_limits_failures() {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    conn.execute_batch(include_str!("../../kith-store/migrations/0001_init.sql")).unwrap();
    let store = StoreHandle::spawn(Store { conn }).unwrap();
    let manager = SessionManager::new(store.clone(), SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![]))));
    let auth =
        AuthConfig::with_store("local-token", store.clone()).with_rate_limit(3, std::time::Duration::from_secs(60));
    let app = api_router_with_auth(AppState::new(manager), auth);
    let origin = "http://127.0.0.1:19495";

    // Initially only token login is enabled.
    let resp = app.clone().oneshot(request(Method::GET, "/v1/auth/methods", Some(origin), None, None)).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: serde_json::Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["password_enabled"], false);
    assert_eq!(body["token_enabled"], true);

    // Setting password requires owner authentication and minimum length.
    let unauth = Request::builder()
        .method(Method::PUT)
        .uri("/v1/auth/password")
        .header(header::HOST, "127.0.0.1:19495")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"password":"correct-horse-battery"}"#))
        .unwrap();
    assert_eq!(app.clone().oneshot(unauth).await.unwrap().status(), StatusCode::UNAUTHORIZED);

    let short = Request::builder()
        .method(Method::PUT)
        .uri("/v1/auth/password")
        .header(header::HOST, "127.0.0.1:19495")
        .header(header::AUTHORIZATION, "Bearer local-token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"password":"short"}"#))
        .unwrap();
    assert_eq!(app.clone().oneshot(short).await.unwrap().status(), StatusCode::BAD_REQUEST);

    let set_pw = Request::builder()
        .method(Method::PUT)
        .uri("/v1/auth/password")
        .header(header::HOST, "127.0.0.1:19495")
        .header(header::AUTHORIZATION, "Bearer local-token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"password":"correct-horse-battery"}"#))
        .unwrap();
    assert_eq!(app.clone().oneshot(set_pw).await.unwrap().status(), StatusCode::NO_CONTENT);

    // Stored hash is Argon2id PHC string, never plaintext.
    let stored_hash = store
        .call(|s| kith_store::credential_repo::CredentialRepository::new(&s.conn).get_owner_password_hash())
        .await
        .unwrap()
        .expect("password hash must be stored");
    assert!(stored_hash.starts_with("$argon2id$"));
    assert!(!stored_hash.contains("correct-horse-battery"));

    // Methods endpoint reports password login enabled alongside token login.
    let resp = app.clone().oneshot(request(Method::GET, "/v1/auth/methods", Some(origin), None, None)).await.unwrap();
    let body: serde_json::Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["password_enabled"], true);
    assert_eq!(body["token_enabled"], true);

    // Password login issues a valid HttpOnly SameSite=Strict session cookie.
    let pw_login = |pw: &str| {
        Request::builder()
            .method(Method::POST)
            .uri("/v1/auth/session")
            .header(header::HOST, "127.0.0.1:19495")
            .header(header::ORIGIN, origin)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(serde_json::json!({ "password": pw }).to_string()))
            .unwrap()
    };
    let resp = app.clone().oneshot(pw_login("correct-horse-battery")).await.unwrap();
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    let cookie = resp.headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_owned();
    let resp =
        app.clone().oneshot(request(Method::GET, "/v1/sessions", Some(origin), Some(&cookie), None)).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Bearer token login still coexists with password login.
    let resp = app
        .clone()
        .oneshot(request(Method::POST, "/v1/auth/session", Some(origin), None, Some("local-token")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);

    // Repeated wrong passwords trigger HTTP 429 rate limiting.
    for _ in 0..3 {
        let resp = app.clone().oneshot(pw_login("wrong-password")).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }
    let locked = app.clone().oneshot(pw_login("correct-horse-battery")).await.unwrap();
    assert_eq!(locked.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(locked.headers().contains_key(header::RETRY_AFTER));
    let body: serde_json::Value =
        serde_json::from_slice(&locked.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["error"]["code"], "rate_limited");

    // Clearing owner password disables password login again.
    let clear = app
        .clone()
        .oneshot(request(Method::DELETE, "/v1/auth/password", Some(origin), None, Some("local-token")))
        .await
        .unwrap();
    assert_eq!(clear.status(), StatusCode::NO_CONTENT);
    let resp = app.oneshot(request(Method::GET, "/v1/auth/methods", Some(origin), None, None)).await.unwrap();
    let body: serde_json::Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["password_enabled"], false);
}

#[tokio::test]
async fn device_token_lifecycle_issue_use_for_api_and_cookie_then_revoke() {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    conn.execute_batch(include_str!("../../kith-store/migrations/0001_init.sql")).unwrap();
    let store = StoreHandle::spawn(Store { conn }).unwrap();
    let manager = SessionManager::new(store.clone(), SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![]))));
    let mut auth = AuthConfig::with_store("local-token", store.clone());
    auth.set_tls_enabled(true);
    let app = api_router_with_auth(AppState::new(manager), auth);
    let origin = "http://127.0.0.1:19495";

    // Issue a named device token.
    let issue_req = Request::builder()
        .method(Method::POST)
        .uri("/v1/auth/devices")
        .header(header::HOST, "127.0.0.1:19495")
        .header(header::AUTHORIZATION, "Bearer local-token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"label":"MacBook Air","expires_in_days":30}"#))
        .unwrap();
    let resp = app.clone().oneshot(issue_req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let issued: kith_protocol::auth::IssuedDeviceToken =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(issued.device.label, "MacBook Air");
    assert!(issued.token.starts_with("kith_dev_"));
    assert_eq!(issued.device.expires_at, Some(issued.device.created_at + 30 * 86_400_000));
    for invalid in [
        r#"{"label":"test","expires_in_hours":0}"#,
        r#"{"label":"test","expires_in_hours":1,"expires_in_days":1}"#,
        r#"{"label":"test","expires_in_hours":18446744073709551615}"#,
    ] {
        let request = Request::builder()
            .method(Method::POST)
            .uri("/v1/auth/devices")
            .header(header::HOST, "127.0.0.1:19495")
            .header(header::AUTHORIZATION, "Bearer local-token")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(invalid))
            .unwrap();
        assert_eq!(app.clone().oneshot(request).await.unwrap().status(), StatusCode::BAD_REQUEST);
    }
    assert!(issued.device.revoked_at.is_none());
    let hourly = Request::builder()
        .method(Method::POST)
        .uri("/v1/auth/devices")
        .header(header::HOST, "127.0.0.1:19495")
        .header(header::AUTHORIZATION, "Bearer local-token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"label":"temporary","expires_in_hours":7}"#))
        .unwrap();
    let hourly = app.clone().oneshot(hourly).await.unwrap();
    assert_eq!(hourly.status(), StatusCode::CREATED);
    let hourly: kith_protocol::auth::IssuedDeviceToken =
        serde_json::from_slice(&hourly.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(hourly.device.expires_at, Some(hourly.device.created_at + 7 * 3_600_000));

    // Database stores only the SHA-256 digest, never the raw token.
    let stored = store
        .call({
            let id = issued.device.id.clone();
            move |s| kith_store::credential_repo::CredentialRepository::new(&s.conn).get(&id)
        })
        .await
        .unwrap()
        .expect("device row exists");
    assert_ne!(stored.secret_hash, issued.token);
    assert_eq!(stored.secret_hash.len(), 64);

    // Listing devices exposes metadata only.
    let resp =
        app.clone().oneshot(request(Method::GET, "/v1/auth/devices", None, None, Some("local-token"))).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let body_text = String::from_utf8(body_bytes.to_vec()).unwrap();
    assert!(body_text.contains("MacBook Air"));
    assert!(!body_text.contains(&issued.token));

    // Device token authenticates API requests directly.
    let resp =
        app.clone().oneshot(request(Method::GET, "/v1/sessions", None, None, Some(&issued.token))).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Device token can also exchange for a Secure browser cookie when TLS is enabled.
    let resp = app
        .clone()
        .oneshot(request(Method::POST, "/v1/auth/session", Some(origin), None, Some(&issued.token)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    let set_cookie = resp.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(set_cookie.contains("; Secure"), "TLS-enabled kithd must always set Secure cookie: {set_cookie}");

    // Revoke the device token.
    let revoke_path = format!("/v1/auth/devices/{}", issued.device.id);
    let resp =
        app.clone().oneshot(request(Method::DELETE, &revoke_path, None, None, Some("local-token"))).await.unwrap();
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);

    // Revoked token is immediately rejected, while local token still works.
    let resp =
        app.clone().oneshot(request(Method::GET, "/v1/sessions", None, None, Some(&issued.token))).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let resp = app
        .clone()
        .oneshot(request(Method::POST, "/v1/auth/session", Some(origin), None, Some(&issued.token)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let cookie = set_cookie.split(';').next().unwrap();
    let resp =
        app.clone().oneshot(request(Method::GET, "/v1/sessions", Some(origin), Some(cookie), None)).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let resp =
        app.clone().oneshot(request(Method::GET, "/v1/sessions", None, None, Some("local-token"))).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Revoking an unknown device returns 404.
    let resp = app
        .oneshot(request(Method::DELETE, "/v1/auth/devices/dev-missing", None, None, Some("local-token")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

async fn store_app() -> (Router, StoreHandle) {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    conn.execute_batch(include_str!("../../kith-store/migrations/0001_init.sql")).unwrap();
    let store = StoreHandle::spawn(Store { conn }).unwrap();
    let manager = SessionManager::new(store.clone(), SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![]))));
    let auth = AuthConfig::with_store("local-token", store.clone());
    (api_router_with_auth(AppState::new(manager), auth), store)
}

async fn issue_device(app: &Router, label: &str) -> kith_protocol::auth::IssuedDeviceToken {
    let request = Request::builder()
        .method(Method::POST)
        .uri("/v1/auth/devices")
        .header(header::HOST, "127.0.0.1:19495")
        .header(header::AUTHORIZATION, "Bearer local-token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(format!(r#"{{"label":"{label}"}}"#)))
        .unwrap();
    let resp = app.clone().oneshot(request).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap()
}

async fn login_cookie(app: &Router, origin: &str, bearer: &str) -> String {
    let resp =
        app.clone().oneshot(request(Method::POST, "/v1/auth/session", Some(origin), None, Some(bearer))).await.unwrap();
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    resp.headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_owned()
}

#[tokio::test]
async fn revoking_device_closes_derived_sessions_and_streams_without_affecting_others() {
    let (app, _store) = store_app().await;
    let origin = "http://127.0.0.1:19495";
    let phone = issue_device(&app, "phone").await;
    let laptop = issue_device(&app, "laptop").await;

    let phone_cookie = login_cookie(&app, origin, &phone.token).await;
    let laptop_cookie = login_cookie(&app, origin, &laptop.token).await;
    let local_cookie = login_cookie(&app, origin, "local-token").await;

    let phone_cookie_stream =
        app.clone().oneshot(request(Method::GET, "/v1/events", Some(origin), Some(&phone_cookie), None)).await.unwrap();
    assert_eq!(phone_cookie_stream.status(), StatusCode::OK);
    let mut phone_cookie_stream = phone_cookie_stream.into_body().into_data_stream();

    let phone_bearer_stream =
        app.clone().oneshot(request(Method::GET, "/v1/events", None, None, Some(&phone.token))).await.unwrap();
    assert_eq!(phone_bearer_stream.status(), StatusCode::OK);
    let mut phone_bearer_stream = phone_bearer_stream.into_body().into_data_stream();

    let laptop_stream = app
        .clone()
        .oneshot(request(Method::GET, "/v1/events", Some(origin), Some(&laptop_cookie), None))
        .await
        .unwrap();
    assert_eq!(laptop_stream.status(), StatusCode::OK);
    let mut laptop_stream = laptop_stream.into_body().into_data_stream();
    let first = tokio::time::timeout(std::time::Duration::from_secs(2), laptop_stream.next()).await.unwrap();
    assert!(first.is_some(), "laptop stream should send the initial session list");

    let revoke_path = format!("/v1/auth/devices/{}", phone.device.id);
    let resp =
        app.clone().oneshot(request(Method::DELETE, &revoke_path, None, None, Some("local-token"))).await.unwrap();
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);

    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while phone_cookie_stream.next().await.is_some() {}
    })
    .await
    .expect("revoked cookie stream should close");
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while phone_bearer_stream.next().await.is_some() {}
    })
    .await
    .expect("revoked device stream should close");

    let resp = app
        .clone()
        .oneshot(request(Method::GET, "/v1/sessions", Some(origin), Some(&phone_cookie), None))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let resp = app.clone().oneshot(request(Method::GET, "/v1/sessions", None, None, Some(&phone.token))).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    let resp = app
        .clone()
        .oneshot(request(Method::GET, "/v1/sessions", Some(origin), Some(&laptop_cookie), None))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let resp =
        app.clone().oneshot(request(Method::GET, "/v1/sessions", None, None, Some(&laptop.token))).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = app
        .clone()
        .oneshot(request(Method::GET, "/v1/sessions", Some(origin), Some(&local_cookie), None))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = app.oneshot(request(Method::GET, "/v1/sessions", None, None, Some("local-token"))).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let still_open = tokio::time::timeout(std::time::Duration::from_millis(200), laptop_stream.next()).await;
    assert!(still_open.is_err(), "other device stream should stay open");
}

struct ManagementTestApp {
    app: Router,
    remote: kithd::listen::RemoteAccess,
    _dir: tempfile::TempDir,
}

async fn management_app(allowed_hosts: &[&str], allowed_origins: &[&str]) -> ManagementTestApp {
    let dir = tempfile::tempdir().unwrap();
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    conn.execute_batch(include_str!("../../kith-store/migrations/0001_init.sql")).unwrap();
    let store = StoreHandle::spawn(Store { conn }).unwrap();
    let manager = SessionManager::new(store.clone(), SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![]))));
    let mut auth = AuthConfig::with_store("local-token", store);
    auth.allowed_hosts = allowed_hosts.iter().map(|host| (*host).to_owned()).collect();
    auth.set_allowed_origins(allowed_origins.iter().map(|origin| (*origin).to_owned()).collect()).unwrap();
    let state = AppState::new(manager);
    let app = api_router_with_auth(state.clone(), auth.clone());
    let remote = kithd::listen::RemoteAccess::new(kithd::listen::RemoteAccessConfig {
        home: dir.path().to_path_buf(),
        port: 19495,
        loopback_url: "http://127.0.0.1:19495".into(),
        app: app.clone(),
        auth,
        tls_cert: None,
        tls_key: None,
        cli_locked: false,
    });
    assert!(state.remote.set(remote.clone()).is_ok());
    ManagementTestApp { app, remote, _dir: dir }
}

fn json_request(
    method: Method,
    path: &str,
    origin: Option<&str>,
    cookie: Option<&str>,
    bearer: Option<&str>,
    body: Option<&str>,
) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(path).header(header::HOST, "127.0.0.1:19495");
    if let Some(origin) = origin {
        builder = builder.header(header::ORIGIN, origin);
    }
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    if let Some(bearer) = bearer {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {bearer}"));
    }
    if let Some(body) = body {
        builder.header(header::CONTENT_TYPE, "application/json").body(Body::from(body.to_owned()))
    } else {
        builder.body(Body::empty())
    }
    .unwrap()
}

async fn login_password_cookie(app: &Router, origin: &str, password: &str) -> String {
    let body = serde_json::json!({ "password": password }).to_string();
    let resp = app
        .clone()
        .oneshot(json_request(Method::POST, "/v1/auth/session", Some(origin), None, None, Some(&body)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    resp.headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_owned()
}

#[tokio::test]
async fn local_credentials_can_manage_devices_password_and_remote_access() {
    let env = management_app(&[], &[]).await;
    let origin = "http://127.0.0.1:19495";
    let local_cookie = login_cookie(&env.app, origin, "local-token").await;

    // Exercise every local-only management endpoint with both the local daemon token and a Local browser session.
    for (label, cookie, bearer, req_origin) in [
        ("local-bearer", None, Some("local-token"), None),
        ("local-session", Some(local_cookie.as_str()), None, Some(origin)),
    ] {
        let resp = env
            .app
            .clone()
            .oneshot(json_request(Method::GET, "/v1/remote", req_origin, cookie, bearer, None))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "{label}: GET /v1/remote");
        if cookie.is_some() {
            assert_eq!(resp.headers()[header::CACHE_CONTROL], "no-store");
        }

        let desired_restore = cookie.is_some();
        let update_body = serde_json::json!({
            "enabled": false,
            "restore_on_start": desired_restore,
            "scheme": if desired_restore { "http" } else { "https" },
        })
        .to_string();
        let resp = env
            .app
            .clone()
            .oneshot(json_request(Method::PUT, "/v1/remote", req_origin, cookie, bearer, Some(&update_body)))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "{label}: PUT /v1/remote");
        let status: kith_protocol::remote::RemoteAccessStatus =
            serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(status.restore_on_start, desired_restore);
        assert!(!status.enabled);

        let issue_body = format!(r#"{{"label":"{label}-device"}}"#);
        let resp = env
            .app
            .clone()
            .oneshot(json_request(Method::POST, "/v1/auth/devices", req_origin, cookie, bearer, Some(&issue_body)))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CREATED, "{label}: POST /v1/auth/devices");
        let issued: kith_protocol::auth::IssuedDeviceToken =
            serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();

        let resp = env
            .app
            .clone()
            .oneshot(json_request(Method::GET, "/v1/auth/devices", req_origin, cookie, bearer, None))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "{label}: GET /v1/auth/devices");
        let list_text = String::from_utf8(resp.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
        assert!(list_text.contains(&issued.device.id));

        let revoke_path = format!("/v1/auth/devices/{}", issued.device.id);
        let resp = env
            .app
            .clone()
            .oneshot(json_request(Method::DELETE, &revoke_path, req_origin, cookie, bearer, None))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::NO_CONTENT, "{label}: DELETE /v1/auth/devices/{{id}}");

        let resp = env
            .app
            .clone()
            .oneshot(json_request(
                Method::PUT,
                "/v1/auth/password",
                req_origin,
                cookie,
                bearer,
                Some(r#"{"password":"local-owner-password"}"#),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::NO_CONTENT, "{label}: PUT /v1/auth/password");

        let resp = env
            .app
            .clone()
            .oneshot(json_request(Method::DELETE, "/v1/auth/password", req_origin, cookie, bearer, None))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::NO_CONTENT, "{label}: DELETE /v1/auth/password");
    }

    // Local browser sessions still require Origin on mutating management requests (anti-CSRF).
    let missing_origin = env
        .app
        .clone()
        .oneshot(json_request(
            Method::PUT,
            "/v1/remote",
            None,
            Some(&local_cookie),
            None,
            Some(r#"{"restore_on_start":false}"#),
        ))
        .await
        .unwrap();
    assert_eq!(missing_origin.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn non_local_credentials_are_rejected_on_management_endpoints_but_keep_daily_access() {
    let env = management_app(&[], &[]).await;
    let origin = "http://127.0.0.1:19495";

    let set_pw = env
        .app
        .clone()
        .oneshot(json_request(
            Method::PUT,
            "/v1/auth/password",
            None,
            None,
            Some("local-token"),
            Some(r#"{"password":"correct-horse-battery"}"#),
        ))
        .await
        .unwrap();
    assert_eq!(set_pw.status(), StatusCode::NO_CONTENT);

    let caller_device = issue_device(&env.app, "phone").await;
    let target_device = issue_device(&env.app, "target-laptop").await;
    let local_cookie = login_cookie(&env.app, origin, "local-token").await;
    let device_cookie = login_cookie(&env.app, origin, &caller_device.token).await;
    let password_cookie = login_password_cookie(&env.app, origin, "correct-horse-battery").await;

    let revoke_target = format!("/v1/auth/devices/{}", target_device.device.id);
    let management_cases: [(Method, &str, Option<&str>); 7] = [
        (Method::GET, "/v1/auth/devices", None),
        (Method::POST, "/v1/auth/devices", Some(r#"{"label":"rogue-device"}"#)),
        (Method::DELETE, &revoke_target, None),
        (Method::PUT, "/v1/auth/password", Some(r#"{"password":"hijacked-password"}"#)),
        (Method::DELETE, "/v1/auth/password", None),
        (Method::GET, "/v1/remote", None),
        (Method::PUT, "/v1/remote", Some(r#"{"enabled":true,"restore_on_start":true,"scheme":"http"}"#)),
    ];

    // Device Bearer, Device cookie, Password cookie, and a mixed request carrying both a Local
    // cookie and a Device Bearer (Bearer takes precedence) must all be rejected with 403.
    let non_local_creds = [
        ("device-bearer", None, Some(caller_device.token.as_str()), None),
        ("device-session", Some(device_cookie.as_str()), None, Some(origin)),
        ("password-session", Some(password_cookie.as_str()), None, Some(origin)),
        (
            "local-cookie-with-device-bearer",
            Some(local_cookie.as_str()),
            Some(caller_device.token.as_str()),
            Some(origin),
        ),
    ];

    for (cred_label, cookie, bearer, req_origin) in non_local_creds {
        for (method, path, body) in &management_cases {
            let resp = env
                .app
                .clone()
                .oneshot(json_request(method.clone(), path, req_origin, cookie, bearer, *body))
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::FORBIDDEN, "{cred_label} must be rejected on {method} {path}");
            if bearer.is_none() && cookie.is_some() {
                assert_eq!(resp.headers()[header::CACHE_CONTROL], "no-store");
            }
            let payload: serde_json::Value =
                serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
            assert_eq!(payload["error"]["code"], "forbidden", "{cred_label} on {method} {path}");
        }
    }

    // Confirm none of the rejected management attempts mutated state.
    let remote = env.remote.status();
    assert!(!remote.enabled);
    assert!(!remote.restore_on_start);
    assert_eq!(remote.scheme, kith_protocol::remote::RemoteScheme::Https);

    let list_resp = env
        .app
        .clone()
        .oneshot(json_request(Method::GET, "/v1/auth/devices", None, None, Some("local-token"), None))
        .await
        .unwrap();
    let list: kithd::auth::ListDevicesResponse =
        serde_json::from_slice(&list_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(list.devices.len(), 2);
    assert!(list.devices.iter().all(|d| d.revoked_at.is_none() && d.label != "rogue-device"));

    // Original owner password is still intact and hijacked password does not work.
    let still_valid = env
        .app
        .clone()
        .oneshot(json_request(
            Method::POST,
            "/v1/auth/session",
            Some(origin),
            None,
            None,
            Some(r#"{"password":"correct-horse-battery"}"#),
        ))
        .await
        .unwrap();
    assert_eq!(still_valid.status(), StatusCode::NO_CONTENT);

    // Non-local credentials retain identical access to daily operations and regular settings.
    for (cred_label, cookie, bearer, req_origin) in [
        ("device-bearer", None, Some(caller_device.token.as_str()), None),
        ("device-session", Some(device_cookie.as_str()), None, Some(origin)),
        ("password-session", Some(password_cookie.as_str()), None, Some(origin)),
    ] {
        for (path, expected) in [
            ("/v1/sessions", StatusCode::OK),
            ("/v1/config", StatusCode::OK),
            ("/v1/auth/session", StatusCode::NO_CONTENT),
        ] {
            let resp = env
                .app
                .clone()
                .oneshot(json_request(Method::GET, path, req_origin, cookie, bearer, None))
                .await
                .unwrap();
            assert_eq!(resp.status(), expected, "{cred_label} should access {path}");
        }
    }
}

#[tokio::test]
async fn loopback_reverse_proxy_does_not_grant_local_management_access() {
    let proxy_host = "kith.example.com";
    let proxy_origin = "https://kith.example.com";
    let env = management_app(&[proxy_host], &[proxy_origin]).await;

    let set_pw = env
        .app
        .clone()
        .oneshot(json_request(
            Method::PUT,
            "/v1/auth/password",
            None,
            None,
            Some("local-token"),
            Some(r#"{"password":"proxy-owner-password"}"#),
        ))
        .await
        .unwrap();
    assert_eq!(set_pw.status(), StatusCode::NO_CONTENT);

    let caller_device = issue_device(&env.app, "remote-browser").await;
    let target_device = issue_device(&env.app, "other-device").await;

    // Bind a real loopback listener to simulate a reverse proxy forwarding external traffic over 127.0.0.1.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn({
        let app = env.app.clone();
        async move {
            let _ = axum::serve(listener, app.into_make_service_with_connect_info::<std::net::SocketAddr>())
                .with_graceful_shutdown(async {
                    let _ = shutdown_rx.await;
                })
                .await;
        }
    });

    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let base = format!("http://127.0.0.1:{}", addr.port());

    let exchange_cookie = |auth_header: Option<&str>, password: Option<&str>| {
        let client = client.clone();
        let url = format!("{base}/v1/auth/session");
        let auth_header = auth_header.map(str::to_owned);
        let password = password.map(str::to_owned);
        async move {
            let mut req = client
                .post(url)
                .header(reqwest::header::HOST, proxy_host)
                .header(reqwest::header::ORIGIN, proxy_origin)
                .header("X-Forwarded-For", "203.0.113.10")
                .header("X-Forwarded-Proto", "https");
            if let Some(token) = auth_header {
                req = req.bearer_auth(token);
            }
            if let Some(password) = password {
                req = req.json(&serde_json::json!({ "password": password }));
            }
            let resp = req.send().await.unwrap();
            assert_eq!(resp.status(), reqwest::StatusCode::NO_CONTENT);
            resp.headers()[reqwest::header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_owned()
        }
    };

    let device_cookie = exchange_cookie(Some(&caller_device.token), None).await;
    let password_cookie = exchange_cookie(None, Some("proxy-owner-password")).await;
    let local_cookie = exchange_cookie(Some("local-token"), None).await;

    let revoke_target = format!("/v1/auth/devices/{}", target_device.device.id);
    let management_endpoints: [(reqwest::Method, &str, Option<serde_json::Value>); 7] = [
        (reqwest::Method::GET, "/v1/auth/devices", None),
        (reqwest::Method::POST, "/v1/auth/devices", Some(serde_json::json!({ "label": "proxied-rogue" }))),
        (reqwest::Method::DELETE, &revoke_target, None),
        (reqwest::Method::PUT, "/v1/auth/password", Some(serde_json::json!({ "password": "proxied-hijack" }))),
        (reqwest::Method::DELETE, "/v1/auth/password", None),
        (reqwest::Method::GET, "/v1/remote", None),
        (
            reqwest::Method::PUT,
            "/v1/remote",
            Some(serde_json::json!({ "enabled": true, "restore_on_start": true, "scheme": "http" })),
        ),
    ];

    // Test both proxy styles over real 127.0.0.1 loopback sockets:
    // 1. Proxy preserving external Host (`kith.example.com`) + X-Forwarded-* headers.
    // 2. Proxy rewriting Host to loopback (`127.0.0.1:<port>`).
    let loopback_host = format!("127.0.0.1:{}", addr.port());
    let loopback_origin = format!("http://{loopback_host}");
    for (host, origin) in [(proxy_host, proxy_origin), (loopback_host.as_str(), loopback_origin.as_str())] {
        for (cred_label, cookie, bearer) in [
            ("device-bearer", None, Some(caller_device.token.as_str())),
            ("device-session", Some(device_cookie.as_str()), None),
            ("password-session", Some(password_cookie.as_str()), None),
        ] {
            for (method, path, body) in &management_endpoints {
                let mut req = client
                    .request(method.clone(), format!("{base}{path}"))
                    .header(reqwest::header::HOST, host)
                    .header(reqwest::header::ORIGIN, origin)
                    .header("X-Forwarded-For", "203.0.113.10")
                    .header("X-Forwarded-Proto", "https");
                if let Some(cookie) = cookie {
                    req = req.header(reqwest::header::COOKIE, cookie);
                }
                if let Some(bearer) = bearer {
                    req = req.bearer_auth(bearer);
                }
                if let Some(body) = body {
                    req = req.json(body);
                }
                let resp = req.send().await.unwrap();
                assert_eq!(
                    resp.status(),
                    reqwest::StatusCode::FORBIDDEN,
                    "loopback proxy (host={host}) must reject {cred_label} on {method} {path}"
                );
                let json: serde_json::Value = resp.json().await.unwrap();
                assert_eq!(json["error"]["code"], "forbidden");
            }

            // Daily endpoints continue working through the same 127.0.0.1 reverse proxy.
            let mut daily = client
                .get(format!("{base}/v1/sessions"))
                .header(reqwest::header::HOST, host)
                .header(reqwest::header::ORIGIN, origin)
                .header("X-Forwarded-For", "203.0.113.10");
            if let Some(cookie) = cookie {
                daily = daily.header(reqwest::header::COOKIE, cookie);
            }
            if let Some(bearer) = bearer {
                daily = daily.bearer_auth(bearer);
            }
            assert_eq!(daily.send().await.unwrap().status(), reqwest::StatusCode::OK);
        }
    }

    // Sanity check: local daemon token and Local browser session are accepted on the same loopback listener.
    let local_bearer_ok = client
        .get(format!("{base}/v1/remote"))
        .header(reqwest::header::HOST, &loopback_host)
        .bearer_auth("local-token")
        .send()
        .await
        .unwrap();
    assert_eq!(local_bearer_ok.status(), reqwest::StatusCode::OK);

    let local_cookie_ok = client
        .get(format!("{base}/v1/auth/devices"))
        .header(reqwest::header::HOST, proxy_host)
        .header(reqwest::header::ORIGIN, proxy_origin)
        .header(reqwest::header::COOKIE, &local_cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(local_cookie_ok.status(), reqwest::StatusCode::OK);

    let _ = shutdown_tx.send(());
    let _ = server.await;
}

async fn issue_code(
    app: &Router,
    origin: &str,
    share: bool,
    bearer: &str,
    host: &str,
) -> kith_protocol::auth::IssuedLoginCode {
    let body = serde_json::json!({"origin": origin, "share": share}).to_string();
    let mut req = json_request(Method::POST, "/v1/auth/login-code", None, None, Some(bearer), Some(&body));
    req.headers_mut().insert(header::HOST, host.parse().unwrap());
    let response = app.clone().oneshot(req).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap()
}

async fn redeem_code(
    app: &Router,
    link: &kith_protocol::auth::IssuedLoginCode,
    origin: &str,
    host: &str,
) -> axum::response::Response {
    let code = link.url.split_once("#login=").unwrap().1;
    let body = serde_json::json!({"code": code}).to_string();
    let mut req = json_request(Method::POST, "/v1/auth/session", Some(origin), None, None, Some(&body));
    req.headers_mut().insert(header::HOST, host.parse().unwrap());
    app.clone().oneshot(req).await.unwrap()
}

#[tokio::test]
async fn login_codes_are_single_use_and_preserve_management_boundary() {
    let env = management_app(&["test.example.ts.net", "other.example.ts.net"], &[]).await;
    let local = "http://127.0.0.1:19495";
    let local_host = "127.0.0.1:19495";
    let remote = "https://test.example.ts.net";
    let remote_host = "test.example.ts.net";
    let local_link = issue_code(&env.app, local, false, "local-token", local_host).await;
    assert_eq!(local_link.expires_in_seconds, 120);
    assert!(local_link.url.starts_with(&format!("{local}/?quick-login=1#login=")));
    let response = redeem_code(&env.app, &local_link, local, local_host).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap();
    let devices = env
        .app
        .clone()
        .oneshot(json_request(Method::GET, "/v1/auth/devices", Some(local), Some(cookie), None, None))
        .await
        .unwrap();
    assert_eq!(devices.status(), StatusCode::OK);
    assert_eq!(redeem_code(&env.app, &local_link, local, local_host).await.status(), StatusCode::UNAUTHORIZED);

    let share_link = issue_code(&env.app, remote, true, "local-token", local_host).await;
    let response = redeem_code(&env.app, &share_link, "https://other.example.ts.net", "other.example.ts.net").await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let response = redeem_code(&env.app, &share_link, remote, remote_host).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let header_value = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(
        header_value.contains("HttpOnly")
            && header_value.contains("Secure")
            && header_value.contains("SameSite=Strict")
    );
    let cookie = header_value.split(';').next().unwrap();
    for (path, expected) in [
        ("/v1/sessions", StatusCode::OK),
        ("/v1/auth/devices", StatusCode::FORBIDDEN),
        ("/v1/remote", StatusCode::FORBIDDEN),
    ] {
        let mut req = json_request(Method::GET, path, Some(remote), Some(cookie), None, None);
        req.headers_mut().insert(header::HOST, remote_host.parse().unwrap());
        assert_eq!(env.app.clone().oneshot(req).await.unwrap().status(), expected);
    }
    assert_eq!(redeem_code(&env.app, &share_link, remote, remote_host).await.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn remote_device_can_open_web_without_gaining_local_permissions() {
    let env = management_app(&["test.example.ts.net"], &[]).await;
    let origin = "https://test.example.ts.net";
    let host = "test.example.ts.net";
    let response = env
        .app
        .clone()
        .oneshot(json_request(
            Method::POST,
            "/v1/auth/devices",
            None,
            None,
            Some("local-token"),
            Some(r#"{"label":"desktop"}"#),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let device: kith_protocol::auth::IssuedDeviceToken =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let link = issue_code(&env.app, origin, false, &device.token, host).await;
    let response = redeem_code(&env.app, &link, origin, host).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap();
    let mut req = json_request(Method::GET, "/v1/auth/devices", Some(origin), Some(cookie), None, None);
    req.headers_mut().insert(header::HOST, host.parse().unwrap());
    assert_eq!(env.app.clone().oneshot(req).await.unwrap().status(), StatusCode::FORBIDDEN);
    let body = serde_json::json!({"origin": origin, "share": true}).to_string();
    let mut req = json_request(Method::POST, "/v1/auth/login-code", None, None, Some(&device.token), Some(&body));
    req.headers_mut().insert(header::HOST, host.parse().unwrap());
    assert_eq!(env.app.clone().oneshot(req).await.unwrap().status(), StatusCode::FORBIDDEN);

    let pending = issue_code(&env.app, origin, false, &device.token, host).await;
    let revoke_path = format!("/v1/auth/devices/{}", device.device.id);
    let response = env
        .app
        .clone()
        .oneshot(json_request(Method::DELETE, &revoke_path, None, None, Some("local-token"), None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(redeem_code(&env.app, &pending, origin, host).await.status(), StatusCode::UNAUTHORIZED);
}
