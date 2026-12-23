#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt as _;
use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_protocol::artifact::{ArtifactKind, ArtifactListResponse, ArtifactSource};
use kith_protocol::event::AgentEvent;
use kith_store::{Store, StoreHandle};
use kithd::auth::AuthConfig;
use kithd::routes::{AppState, api_router_with_auth};
use kithd::session::{SessionManager, SessionManagerConfig};
use serde_json::json;
use tower::ServiceExt as _;

#[tokio::test]
async fn records_write_and_link_artifacts_serves_content_and_streams_event() {
    let repo = tempfile::tempdir().unwrap();
    std::process::Command::new("git").current_dir(repo.path()).arg("init").output().unwrap();

    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool(
            "call_write_1",
            "write",
            json!({
                "path": "docs/summary.md",
                "content": "# Summary\nSee [Kith](https://example.com/kith)\n"
            }),
        ),
        FakeOutcome::text("Wrote docs/summary.md. Reference: [Kith](https://example.com/kith)"),
    ]));

    let store = StoreHandle::spawn(Store::open_in_memory().unwrap()).unwrap();
    let mut cfg = SessionManagerConfig::new(provider).without_model_titles();
    cfg.default_cwd = repo.path().to_path_buf();
    let manager = SessionManager::new(store.clone(), cfg);
    let auth = AuthConfig::local("test-token");
    let app = api_router_with_auth(AppState::new(manager.clone()), auth);

    let create_req = Request::builder()
        .method("POST")
        .uri("/v1/sessions")
        .header("host", "127.0.0.1:9495")
        .header("authorization", "Bearer test-token")
        .header("content-type", "application/json")
        .body(Body::from(json!({ "cwd": repo.path().display().to_string() }).to_string()))
        .unwrap();
    let create_resp = app.clone().oneshot(create_req).await.unwrap();
    assert_eq!(create_resp.status(), StatusCode::CREATED);
    let created: serde_json::Value =
        serde_json::from_slice(&create_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let session_id = created["id"].as_str().unwrap().to_owned();
    let mut sub = manager.subscribe(&kith_protocol::ids::SessionId::new(&session_id), None).await.unwrap();

    let send_req = Request::builder()
        .method("POST")
        .uri(format!("/v1/sessions/{session_id}/messages"))
        .header("host", "127.0.0.1:9495")
        .header("authorization", "Bearer test-token")
        .header("content-type", "application/json")
        .body(Body::from(json!({ "text": "Write summary" }).to_string()))
        .unwrap();
    let send_resp = app.clone().oneshot(send_req).await.unwrap();
    assert_eq!(send_resp.status(), StatusCode::ACCEPTED);

    // Poll until turn completes and both file and link artifacts are persisted.
    let mut session_artifacts = Vec::new();
    for _ in 0..80 {
        let req = Request::builder()
            .method("GET")
            .uri(format!("/v1/sessions/{session_id}/artifacts"))
            .header("host", "127.0.0.1:9495")
            .header("authorization", "Bearer test-token")
            .body(Body::empty())
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let list: ArtifactListResponse =
            serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
        session_artifacts = list.artifacts;
        if session_artifacts.len() >= 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }

    assert_eq!(session_artifacts.len(), 2, "expected write + link artifacts: {session_artifacts:?}");
    let file_art = session_artifacts.iter().find(|a| a.kind == ArtifactKind::Document).unwrap();
    assert_eq!(file_art.source, ArtifactSource::Write);
    assert_eq!(file_art.target, "docs/summary.md");
    assert!(file_art.created_at > 0);

    let link_art = session_artifacts.iter().find(|a| a.kind == ArtifactKind::Link).unwrap();
    assert_eq!(link_art.source, ArtifactSource::Message);
    assert_eq!(link_art.target, "https://example.com/kith");

    // Global list filtered by kind=document returns only the file artifact.
    let filter_req = Request::builder()
        .method("GET")
        .uri("/v1/artifacts?kind=document")
        .header("host", "127.0.0.1:9495")
        .header("authorization", "Bearer test-token")
        .body(Body::empty())
        .unwrap();
    let filter_resp = app.clone().oneshot(filter_req).await.unwrap();
    assert_eq!(filter_resp.status(), StatusCode::OK);
    let filtered: ArtifactListResponse =
        serde_json::from_slice(&filter_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(filtered.artifacts.len(), 1);
    assert_eq!(filtered.artifacts[0].id, file_art.id);

    // Inline preview returns bytes + text/markdown content-type.
    let preview_req = Request::builder()
        .method("GET")
        .uri(format!("/v1/artifacts/{}/content", file_art.id))
        .header("host", "127.0.0.1:9495")
        .header("authorization", "Bearer test-token")
        .body(Body::empty())
        .unwrap();
    let preview_resp = app.clone().oneshot(preview_req).await.unwrap();
    assert_eq!(preview_resp.status(), StatusCode::OK);
    assert_eq!(preview_resp.headers().get("content-type").unwrap(), "text/markdown; charset=utf-8");
    assert!(preview_resp.headers().get("content-disposition").unwrap().to_str().unwrap().starts_with("inline;"));
    let body = preview_resp.into_body().collect().await.unwrap().to_bytes();
    assert!(String::from_utf8_lossy(&body).contains("# Summary"));

    // Download sets attachment disposition.
    let dl_req = Request::builder()
        .method("GET")
        .uri(format!("/v1/artifacts/{}/content?download=true", file_art.id))
        .header("host", "127.0.0.1:9495")
        .header("authorization", "Bearer test-token")
        .body(Body::empty())
        .unwrap();
    let dl_resp = app.clone().oneshot(dl_req).await.unwrap();
    assert_eq!(dl_resp.status(), StatusCode::OK);
    assert!(dl_resp.headers().get("content-disposition").unwrap().to_str().unwrap().starts_with("attachment;"));

    // Link artifacts cannot be fetched as binary content.
    let link_content_req = Request::builder()
        .method("GET")
        .uri(format!("/v1/artifacts/{}/content", link_art.id))
        .header("host", "127.0.0.1:9495")
        .header("authorization", "Bearer test-token")
        .body(Body::empty())
        .unwrap();
    let link_content_resp = app.clone().oneshot(link_content_req).await.unwrap();
    assert_eq!(link_content_resp.status(), StatusCode::BAD_REQUEST);

    // Live subscribers received durable `ArtifactsRecorded` events for both the write and the link.
    let mut recorded = Vec::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout_at(deadline, sub.recv()).await {
            Ok(Ok(env)) => {
                if let AgentEvent::ArtifactsRecorded { artifacts } = env.event {
                    recorded.extend(artifacts);
                    if recorded.len() >= 2 {
                        break;
                    }
                }
            }
            _ => break,
        }
    }
    assert!(recorded.iter().any(|a| a.target == "docs/summary.md"), "recorded={recorded:?}");
    assert!(recorded.iter().any(|a| a.target == "https://example.com/kith"), "recorded={recorded:?}");
}
