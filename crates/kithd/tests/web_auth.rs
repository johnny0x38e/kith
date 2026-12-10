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
    let mut request = Request::builder().method(method).uri(path).header(header::HOST, "127.0.0.1:7433");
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
    let origin = "http://127.0.0.1:7433";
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
            .header(header::HOST, "127.0.0.1:7433")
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
    let origin = "http://127.0.0.1:7433";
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
    let origin = "http://127.0.0.1:7433";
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
        .oneshot(request(Method::POST, "/v1/auth/session", Some("https://127.0.0.1:7433"), None, Some("local-token")))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(response.headers()[header::SET_COOKIE].to_str().unwrap().contains("; Secure"));
}
