#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use axum::response::sse::{Event, Sse};
use axum::routing::{get, post};
use futures::stream;
use http_body_util::BodyExt;
use kith_core::provider::FakeProvider;
use kith_store::layout::DataLayout;
use kith_store::{Store, StoreHandle};
use kithd::auth::AuthConfig;
use kithd::routes::{AppState, api_router_with_auth};
use kithd::session::{SessionManager, SessionManagerConfig};
use rusqlite::Connection;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tower::ServiceExt;

async fn test_app() -> (Router, tempfile::TempDir, StoreHandle) {
    let dir = tempfile::tempdir().unwrap();
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    conn.execute_batch(include_str!("../../kith-store/migrations/0001_init.sql")).unwrap();
    let store = StoreHandle::spawn(Store { conn }).unwrap();
    let mut cfg = SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![])));
    cfg.data_layout = Some(DataLayout::new(dir.path()));
    let manager = SessionManager::new(store.clone(), cfg);
    let auth = AuthConfig::with_store("local-token", store.clone());
    (api_router_with_auth(AppState::new(manager), auth), dir, store)
}

fn json_req(method: Method, path: &str, bearer: &str, body: Option<Value>) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "127.0.0.1:19495")
        .header(header::AUTHORIZATION, format!("Bearer {bearer}"));
    if let Some(body) = body {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
        builder.body(Body::from(body.to_string())).unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    }
}

#[tokio::test]
async fn saved_services_crud_requires_local_credential_and_never_exposes_tokens() {
    let (app, _dir, _store) = test_app().await;

    // Issue a non-local device token via local credential.
    let issued_resp = app
        .clone()
        .oneshot(json_req(Method::POST, "/v1/auth/devices", "local-token", Some(json!({ "label": "phone" }))))
        .await
        .unwrap();
    assert_eq!(issued_resp.status(), StatusCode::CREATED);
    let issued_body: Value =
        serde_json::from_slice(&issued_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let device_token = issued_body["token"].as_str().unwrap().to_owned();

    // Non-local device token is rejected on /v1/services and proxy routes.
    let denied_list = app.clone().oneshot(json_req(Method::GET, "/v1/services", &device_token, None)).await.unwrap();
    assert_eq!(denied_list.status(), StatusCode::FORBIDDEN);
    let denied_proxy =
        app.clone().oneshot(json_req(Method::GET, "/v1/services/s1/v1/projects", &device_token, None)).await.unwrap();
    assert_eq!(denied_proxy.status(), StatusCode::FORBIDDEN);

    // Local credential can create, list, update (preserving token), and delete services.
    let created = app
        .clone()
        .oneshot(json_req(
            Method::POST,
            "/v1/services",
            "local-token",
            Some(json!({
                "name": "Fedora",
                "url": "https://fedora.example.com:9495",
                "token": "kith_dev_secret_123"
            })),
        ))
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);
    let created_bytes = created.into_body().collect().await.unwrap().to_bytes();
    let created_text = String::from_utf8_lossy(&created_bytes);
    assert!(!created_text.contains("kith_dev_secret_123"), "raw token must never be returned");
    let created_json: Value = serde_json::from_slice(&created_bytes).unwrap();
    let id = created_json["id"].as_str().unwrap().to_owned();
    assert_eq!(created_json["name"], "Fedora");
    assert_eq!(created_json["has_token"], true);

    // Update name while omitting token preserves stored token when URL is unchanged.
    let updated = app
        .clone()
        .oneshot(json_req(
            Method::PUT,
            &format!("/v1/services/{id}"),
            "local-token",
            Some(json!({
                "name": "Fedora Lab",
                "url": "https://fedora.example.com:9495"
            })),
        ))
        .await
        .unwrap();
    assert_eq!(updated.status(), StatusCode::OK);
    let updated_json: Value = serde_json::from_slice(&updated.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(updated_json["name"], "Fedora Lab");
    assert_eq!(updated_json["has_token"], true);

    // Changing URL without providing a new token is rejected.
    let bad_update = app
        .clone()
        .oneshot(json_req(
            Method::PUT,
            &format!("/v1/services/{id}"),
            "local-token",
            Some(json!({
                "name": "Fedora Lab",
                "url": "https://other.example.com:9495"
            })),
        ))
        .await
        .unwrap();
    assert_eq!(bad_update.status(), StatusCode::BAD_REQUEST);

    // Delete removes the service.
    let deleted = app
        .clone()
        .oneshot(json_req(Method::DELETE, &format!("/v1/services/{id}"), "local-token", None))
        .await
        .unwrap();
    assert_eq!(deleted.status(), StatusCode::NO_CONTENT);

    let list_after = app.clone().oneshot(json_req(Method::GET, "/v1/services", "local-token", None)).await.unwrap();
    let list_json: Value = serde_json::from_slice(&list_after.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(list_json["services"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn same_origin_proxy_forwards_json_sse_and_strips_browser_headers() {
    // Spin up a mock upstream kithd on loopback.
    let upstream = Router::new()
        .route(
            "/v1/echo",
            post(|headers: HeaderMap, body: String| async move {
                let auth = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).unwrap_or("");
                let has_cookie = headers.contains_key(header::COOKIE);
                let has_origin = headers.contains_key(header::ORIGIN);
                axum::Json(json!({
                    "auth": auth,
                    "has_cookie": has_cookie,
                    "has_origin": has_origin,
                    "body": body,
                }))
            }),
        )
        .route("/v1/unauthorized", get(|| async { StatusCode::UNAUTHORIZED }))
        .route(
            "/v1/events",
            get(|| async {
                let events = vec![
                    Ok::<Event, std::convert::Infallible>(Event::default().data("chunk-1")),
                    Ok::<Event, std::convert::Infallible>(Event::default().data("chunk-2")),
                ];
                Sse::new(stream::iter(events))
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, upstream).await;
    });

    let (app, _dir, _store) = test_app().await;
    let created = app
        .clone()
        .oneshot(json_req(
            Method::POST,
            "/v1/services",
            "local-token",
            Some(json!({
                "name": "Upstream",
                "url": format!("http://{addr}"),
                "token": "kith_dev_upstream_tok"
            })),
        ))
        .await
        .unwrap();
    let id = serde_json::from_slice::<Value>(&created.into_body().collect().await.unwrap().to_bytes()).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Forward POST JSON, verify Authorization header swapped and Cookie/Origin stripped.
    let req = Request::builder()
        .method(Method::POST)
        .uri(format!("/v1/services/{id}/v1/echo?x=1"))
        .header(header::HOST, "127.0.0.1:19495")
        .header(header::ORIGIN, "http://127.0.0.1:19495")
        .header(header::COOKIE, "kith_session=deadbeef")
        .header(header::AUTHORIZATION, "Bearer local-token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"hello":"world"}"#))
        .unwrap();
    let echoed = app.clone().oneshot(req).await.unwrap();
    assert_eq!(echoed.status(), StatusCode::OK);
    let echo_json: Value = serde_json::from_slice(&echoed.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(echo_json["auth"], "Bearer kith_dev_upstream_tok");
    assert_eq!(echo_json["has_cookie"], false);
    assert_eq!(echo_json["has_origin"], false);
    assert_eq!(echo_json["body"], r#"{"hello":"world"}"#);

    // Reject nested /v1/services/ recursion.
    let nested = app
        .clone()
        .oneshot(json_req(Method::GET, &format!("/v1/services/{id}/v1/services/{id}/v1/projects"), "local-token", None))
        .await
        .unwrap();
    assert_eq!(nested.status(), StatusCode::BAD_REQUEST);

    // Map upstream 401 to 502 so browser does not mistake it for local session expiry.
    let unauth = app
        .clone()
        .oneshot(json_req(Method::GET, &format!("/v1/services/{id}/v1/unauthorized"), "local-token", None))
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::BAD_GATEWAY);

    // Forward streaming SSE response.
    let sse = app
        .clone()
        .oneshot(json_req(Method::GET, &format!("/v1/services/{id}/v1/events"), "local-token", None))
        .await
        .unwrap();
    assert_eq!(sse.status(), StatusCode::OK);
    let ct = sse.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
    assert!(ct.contains("text/event-stream"), "expected SSE content-type, got {ct}");
    let sse_body = String::from_utf8(sse.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(sse_body.contains("data: chunk-1") && sse_body.contains("data: chunk-2"), "got: {sse_body}");
}
