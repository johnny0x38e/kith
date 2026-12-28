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
async fn records_write_deliverable_artifact_serves_content_and_streams_event() {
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

    // Poll until turn completes and the file artifact is persisted. The link
    // in the reply is a reference, not an artifact, and is not collected.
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
        if !session_artifacts.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }

    assert_eq!(session_artifacts.len(), 1, "expected only the write artifact: {session_artifacts:?}");
    let file_art = session_artifacts.iter().find(|a| a.kind == ArtifactKind::Document).unwrap();
    assert_eq!(file_art.source, ArtifactSource::Write);
    assert_eq!(file_art.target, "docs/summary.md");
    assert!(file_art.created_at > 0);
    assert!(
        session_artifacts.iter().all(|a| a.kind != ArtifactKind::Link),
        "links must not be collected as artifacts: {session_artifacts:?}",
    );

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

    // Live subscribers received a durable `ArtifactsRecorded` event for the write.
    let mut recorded = Vec::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout_at(deadline, sub.recv()).await {
            Ok(Ok(env)) => {
                if let AgentEvent::ArtifactsRecorded { artifacts } = env.event {
                    recorded.extend(artifacts);
                    if !recorded.is_empty() {
                        break;
                    }
                }
            }
            _ => break,
        }
    }
    assert!(recorded.iter().any(|a| a.target == "docs/summary.md"), "recorded={recorded:?}");
    assert!(
        recorded.iter().all(|a| a.kind != ArtifactKind::Link),
        "links must not be recorded as artifacts: {recorded:?}",
    );
}

#[tokio::test]
async fn ignores_preexisting_overwrite_and_non_deliverable_writes() {
    let repo = tempfile::tempdir().unwrap();
    std::process::Command::new("git").current_dir(repo.path()).arg("init").output().unwrap();
    std::fs::write(repo.path().join("README.md"), b"# Pre-existing\n").unwrap();

    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("call_overwrite_readme", "write", json!({ "path": "README.md", "content": "# Updated\n" })),
        FakeOutcome::tool("call_write_json", "write", json!({ "path": "config.json", "content": "{}\n" })),
        FakeOutcome::tool("call_write_txt", "write", json!({ "path": "notes.txt", "content": "plain\n" })),
        FakeOutcome::tool(
            "call_write_new_html",
            "write",
            json!({ "path": "reports/index.html", "content": "<h1>Report</h1>\n" }),
        ),
        FakeOutcome::text("Done"),
    ]));

    let store = StoreHandle::spawn(Store::open_in_memory().unwrap()).unwrap();
    let mut cfg = SessionManagerConfig::new(provider).without_model_titles();
    cfg.default_cwd = repo.path().to_path_buf();
    let manager = SessionManager::new(store.clone(), cfg);
    let auth = AuthConfig::local("test-token");
    let app = api_router_with_auth(AppState::new(manager), auth);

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

    let send_req = Request::builder()
        .method("POST")
        .uri(format!("/v1/sessions/{session_id}/messages"))
        .header("host", "127.0.0.1:9495")
        .header("authorization", "Bearer test-token")
        .header("content-type", "application/json")
        .body(Body::from(json!({ "text": "Generate report" }).to_string()))
        .unwrap();
    let send_resp = app.clone().oneshot(send_req).await.unwrap();
    assert_eq!(send_resp.status(), StatusCode::ACCEPTED);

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
        if !session_artifacts.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }

    assert_eq!(session_artifacts.len(), 1, "only new deliverable should be recorded: {session_artifacts:?}");
    assert_eq!(session_artifacts[0].target, "reports/index.html");
    assert_eq!(session_artifacts[0].kind, ArtifactKind::Document);
}
