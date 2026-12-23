#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Response compression (K-260): JSON is compressed when accepted, SSE never is.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use kith_core::provider::FakeProvider;
use kith_store::{Store, StoreHandle};
use kithd::auth::AuthConfig;
use kithd::routes::{AppState, api_router_with_auth};
use kithd::session::{SessionManager, SessionManagerConfig};
use tower::ServiceExt;

fn test_app() -> Router {
    let store = Store::open_in_memory().unwrap();
    let handle = StoreHandle::spawn(store).unwrap();
    let sessions = SessionManager::new(handle, SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![]))));
    api_router_with_auth(AppState::new(sessions), AuthConfig::local("token"))
}

fn get(path: &str, encoding: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder().uri(path).header(header::HOST, "localhost:19495");
    if let Some(encoding) = encoding {
        builder = builder.header(header::ACCEPT_ENCODING, encoding);
    }
    builder.body(Body::empty()).unwrap()
}

#[tokio::test]
async fn json_responses_compress_with_brotli_or_gzip_when_accepted() {
    let app = test_app();
    // Create a session so the list response has a body above the 32-byte minimum.
    let req = Request::builder()
        .method("POST")
        .uri("/v1/sessions")
        .header(header::HOST, "localhost:19495")
        .header(header::AUTHORIZATION, "Bearer token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .unwrap();
    let created = app.clone().oneshot(req).await.unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);

    for (encoding, expected) in [("br", "br"), ("gzip", "gzip")] {
        let mut req = get("/v1/sessions", Some(encoding));
        req.headers_mut().insert(header::AUTHORIZATION, "Bearer token".parse().unwrap());
        let response = app.clone().oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{encoding}");
        assert_eq!(response.headers()[header::CONTENT_ENCODING], expected, "{encoding}");
        assert!(
            response.headers().get_all(header::VARY).iter().any(|value| value
                .to_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("accept-encoding"))
        );
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert!(!body.is_empty());
    }

    // Without Accept-Encoding the body stays plain and still parses as JSON.
    let mut req = get("/v1/sessions", None);
    req.headers_mut().insert(header::AUTHORIZATION, "Bearer token".parse().unwrap());
    let response = app.clone().oneshot(req).await.unwrap();
    assert!(response.headers().get(header::CONTENT_ENCODING).is_none());
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let parsed: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(parsed["sessions"].is_array());
}

#[tokio::test]
async fn event_streams_are_never_compressed() {
    let app = test_app();
    let req = Request::builder()
        .method("POST")
        .uri("/v1/sessions")
        .header(header::HOST, "localhost:19495")
        .header(header::AUTHORIZATION, "Bearer token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .unwrap();
    let created = app.clone().oneshot(req).await.unwrap();
    let body: serde_json::Value =
        serde_json::from_slice(&created.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let id = body["id"].as_str().unwrap();

    let mut req = get(&format!("/v1/sessions/{id}/events"), Some("br, gzip"));
    req.headers_mut().insert(header::AUTHORIZATION, "Bearer token".parse().unwrap());
    req.headers_mut().insert(header::ACCEPT, "text/event-stream".parse().unwrap());
    let response = app.clone().oneshot(req).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers().get(header::CONTENT_ENCODING).is_none());
    assert!(response.headers()[header::CONTENT_TYPE].to_str().unwrap().starts_with("text/event-stream"));
}
