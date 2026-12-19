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
