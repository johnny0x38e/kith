#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use kith_core::provider::FakeProvider;
use kith_store::{Store, StoreHandle};
use kithd::auth::AuthConfig;
use kithd::routes::{AppState, api_router_with_web};
use kithd::session::{SessionManager, SessionManagerConfig};
use rusqlite::Connection;
use tower::ServiceExt;

#[tokio::test]
async fn web_assets_are_public_but_api_and_host_checks_remain_protected() {
    let dir = tempfile::tempdir().unwrap();
    let web = dir.path().join("web");
    std::fs::create_dir_all(web.join("pkg")).unwrap();
    std::fs::create_dir_all(web.join("assets")).unwrap();
    for name in ["flying.svg", "perched.svg"] {
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons").join(name);
        std::fs::copy(source, web.join("assets").join(name)).unwrap();
    }
    std::fs::write(web.join("index.html"), "<title>Kith</title>").unwrap();
    std::fs::write(web.join("manifest.webmanifest"), r#"{"name":"Kith"}"#).unwrap();
    std::fs::write(web.join("sw.js"), "self.addEventListener('fetch', () => {});").unwrap();
    std::fs::write(web.join("assets/icon-192.png"), b"\x89PNG\r\n\x1a\n").unwrap();
    std::fs::write(web.join("pkg/app.wasm"), b"wasm").unwrap();
    std::fs::write(dir.path().join("secret"), "private").unwrap();
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    conn.execute_batch(include_str!("../../kith-store/migrations/0001_init.sql")).unwrap();
    let store = StoreHandle::spawn(Store { conn }).unwrap();
    let sessions = SessionManager::new(store, SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![]))));
    let app = api_router_with_web(AppState::new(sessions), AuthConfig::local("token"), web);

    for (path, expected, expected_type) in [
        ("/", StatusCode::OK, Some("text/html")),
        ("/?quick-login=1", StatusCode::OK, Some("text/html")),
        ("/manifest.webmanifest", StatusCode::OK, Some("application/manifest+json")),
        ("/sw.js", StatusCode::OK, Some("application/javascript")),
        ("/pkg/app.wasm", StatusCode::OK, Some("application/wasm")),
        ("/pkg/app.wasm?v=new", StatusCode::OK, Some("application/wasm")),
        ("/assets/flying.svg", StatusCode::OK, Some("image/svg+xml")),
        ("/assets/perched.svg", StatusCode::OK, Some("image/svg+xml")),
        ("/assets/icon-192.png", StatusCode::OK, Some("image/png")),
        ("/pkg/missing.wasm", StatusCode::NOT_FOUND, None),
        ("/pkg/%2e%2e/secret", StatusCode::NOT_FOUND, None),
        ("/v1/sessions", StatusCode::UNAUTHORIZED, None),
    ] {
        let req = Request::builder().uri(path).header(header::HOST, "localhost:19495").body(Body::empty()).unwrap();
        let response = app.clone().oneshot(req).await.unwrap();
        assert_eq!(response.status(), expected, "{path}");
        if matches!(path, "/" | "/?quick-login=1") {
            assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        }
        if path.starts_with("/pkg/app.wasm") || matches!(path, "/sw.js" | "/manifest.webmanifest") {
            assert_eq!(response.headers()[header::CACHE_CONTROL], "no-cache");
        }
        if let Some(mime) = expected_type {
            assert!(response.headers()[header::CONTENT_TYPE].to_str().unwrap().starts_with(mime));
        }
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert!(!body.windows(b"private".len()).any(|part| part == b"private"));
    }
    let req = Request::builder()
        .uri("/v1/sessions")
        .header(header::HOST, "localhost:19495")
        .header(header::AUTHORIZATION, "Bearer token")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(req).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(body["sessions"].is_array());
    let req = Request::builder().uri("/").header(header::HOST, "evil.example").body(Body::empty()).unwrap();
    assert_eq!(app.clone().oneshot(req).await.unwrap().status(), StatusCode::FORBIDDEN);
    let req = Request::builder()
        .uri("/")
        .header(header::HOST, "localhost:19495")
        .header(header::ORIGIN, "https://evil.example")
        .body(Body::empty())
        .unwrap();
    assert_eq!(app.oneshot(req).await.unwrap().status(), StatusCode::FORBIDDEN);
}
