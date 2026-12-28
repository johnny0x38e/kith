#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use kith_core::provider::{FakeOutcome, FakeProvider, Provider};
use kith_core::session::EntryKind;
use kith_protocol::ids::SessionId;
use kith_protocol::message::{ContentBlock, Message};
use kith_protocol::permission::{PermissionMode, PermissionReply};
use kith_store::{SessionStatus, Store, StoreHandle};
use kithd::auth::AuthConfig;
use kithd::routes::{
    AppState, CreateSessionResponse, InterruptResponse, ListProjectsResponse, ListSessionsResponse,
    ResolvePermissionResponse, SendMessageResponse, SetModeResponse, api_router_with_auth,
};
use kithd::session::{SendDisposition, SessionManager, SessionManagerConfig, SessionSnapshot};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

struct RouteTestEnv {
    sessions: SessionManager,
    work: std::path::PathBuf,
    _tmp: tempfile::TempDir,
}

impl RouteTestEnv {
    fn new(provider: Arc<dyn Provider>) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let handle = StoreHandle::spawn(store).unwrap();

        let work = tmp.path().to_path_buf();
        let mut cfg = SessionManagerConfig::new(provider).without_model_titles();
        cfg.default_cwd = work.clone();
        let sessions = SessionManager::new(handle, cfg);

        Self { sessions, work, _tmp: tmp }
    }

    fn app(&self) -> Router {
        api_router_with_auth(AppState::new(self.sessions.clone()), AuthConfig::local("test-token"))
    }
}

async fn send_json(
    app: &Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
    authorized: Option<bool>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if authorized != Some(false) {
        builder = builder.header(header::AUTHORIZATION, "Bearer test-token");
    }
    let body = match body {
        Some(v) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(serde_json::to_vec(&v).unwrap())
        }
        None => Body::empty(),
    };
    let req = builder.body(body).unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()));
    (status, json)
}

#[tokio::test]
async fn create_session_send_message_202_and_get_snapshot() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![FakeOutcome::text("pong from fake")])));
    let app = env.app();

    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();
    assert!(created.project_id.is_none());
    assert_eq!(created.status, SessionStatus::Idle);

    // Initial snapshot has no messages yet.
    let (status, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", created.id), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(snap.id, created.id);
    assert_eq!(snap.status, SessionStatus::Idle);
    assert!(snap.messages.is_empty());

    // POST /messages returns 202 Accepted and executes the turn in the background.
    let (status, body) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({ "text": "ping" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let accepted: SendMessageResponse = serde_json::from_value(body).unwrap();
    assert_eq!(accepted.session_id, created.id);
    assert_eq!(accepted.status, SendDisposition::Started);

    env.sessions.wait_idle(&created.id).await;

    // Snapshot reflects the completed turn.
    let (status, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", created.id), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(snap.status, SessionStatus::Idle);
    assert!(snap.leaf_entry_id.is_some());
    assert!(snap.last_event_seq > 0);
    assert_eq!(snap.messages.len(), 2);
    assert_eq!(snap.messages[0].text(), "ping");
    assert_eq!(snap.messages[1].text(), "pong from fake");
}

#[tokio::test]
async fn image_message_larger_than_the_default_body_limit_is_accepted() {
    use base64::Engine as _;

    let provider = Arc::new(FakeProvider::new(vec![FakeOutcome::text("saw the image")]));
    let env = RouteTestEnv::new(Arc::clone(&provider) as Arc<dyn Provider>);
    let app = env.app();

    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();

    // 3 MiB of raw bytes encode to a 4 MiB base64 string, above axum's 2 MiB default limit.
    let data = base64::engine::general_purpose::STANDARD.encode(vec![b'A'; 3 * 1024 * 1024]);
    let (status, body) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({
            "text": "what is this",
            "images": [{"media_type": "image/png", "data": data, "name": "shot.png"}],
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let accepted: SendMessageResponse = serde_json::from_value(body).unwrap();
    assert_eq!(accepted.status, SendDisposition::Started);

    env.sessions.wait_idle(&created.id).await;
    let reqs = provider.requests();
    assert!(reqs[0].messages.last().unwrap().content.iter().any(|b| matches!(
        b,
        ContentBlock::Image { media_type, .. } if media_type == "image/png"
    )));
}

#[tokio::test]
async fn config_is_authenticated_and_reads_current_file() {
    let temp = tempfile::tempdir().unwrap();
    let handle = StoreHandle::spawn(Store::open_in_memory().unwrap()).unwrap();
    let mut cfg = SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![]))).without_model_titles();
    cfg.data_layout = Some(kith_store::layout::DataLayout::new(temp.path()));
    let app = api_router_with_auth(AppState::new(SessionManager::new(handle, cfg)), AuthConfig::local("test-token"));
    let (status, _) = send_json(&app, Method::GET, "/v1/config", None, Some(false)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    std::fs::write(temp.path().join("config.toml"), "[memory]\nrecall_limit = 7\n").unwrap();
    let (status, body) = send_json(&app, Method::GET, "/v1/config", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["memory"]["recall_limit"], 7);
    let memory = json!({"global": false, "recall_limit": 5, "write_mode": "ask"});
    let config = json!({"locale":"zh-CN","permissions":{"mode":"auto"},"memory":memory,"busy_mode":"follow_up"});
    let previous = body.clone();
    let (status, body) =
        send_json(&app, Method::PUT, "/v1/config", Some(json!({"previous": previous, "config": config})), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["permissions"]["mode"], "auto");
    let saved: Value = toml::from_str(&std::fs::read_to_string(temp.path().join("config.toml")).unwrap()).unwrap();
    assert_eq!(saved["memory"], memory);
    assert!(saved.get("busy_mode").is_none());
    let (_, body) = send_json(&app, Method::GET, "/v1/config", None, None).await;
    assert_eq!(body["memory"], memory);
    // Interface preferences and the reply language are not owner settings (K-229, K-237).
    for key in [
        "locale",
        "display",
        "app_icon",
        "color_mode",
        "accent_color",
        "thinking_display",
        "conversation_width",
        "notifications",
        "busy_mode",
    ] {
        assert!(body.get(key).is_none(), "{key}");
        assert!(saved.get(key).is_none(), "{key}");
    }
    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();
    assert_eq!(created.permission_mode, PermissionMode::Auto);

    // A stale client snapshot (the settings read before the previous save) is rejected with 409
    // and leaves the stored settings untouched.
    let stale = json!({"previous": previous, "config": {"persona": {"name": "Stale"}}});
    let (status, body) = send_json(&app, Method::PUT, "/v1/config", Some(stale), None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "conflict");
    let (_, current) = send_json(&app, Method::GET, "/v1/config", None, None).await;
    assert_eq!(current["memory"], memory);
    assert!(current.get("persona").and_then(|p| p.get("name")).is_none_or(|n| n.is_null()));
}

#[tokio::test]
async fn system_prompt_is_english_and_follows_the_user_language() {
    let temp = tempfile::tempdir().unwrap();
    let provider = Arc::new(FakeProvider::new(vec![FakeOutcome::text("done")]));
    let handle = StoreHandle::spawn(Store::open_in_memory().unwrap()).unwrap();
    let mut cfg = SessionManagerConfig::new(provider.clone()).without_model_titles();
    cfg.data_layout = Some(kith_store::layout::DataLayout::new(temp.path()));
    cfg.default_cwd = temp.path().to_path_buf();
    let sessions = SessionManager::new(handle, cfg);
    let app = api_router_with_auth(AppState::new(sessions.clone()), AuthConfig::local("test-token"));
    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();
    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({"text":"hello"})),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    sessions.wait_idle(&created.id).await;
    assert!(provider.requests()[0].system.contains("Reply in the same language the user writes in."));
}

#[tokio::test]
async fn session_creation_and_errors_use_owner_authentication() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![])));
    let app = env.app();
    let (status, _) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), Some(false)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, body) = send_json(
        &app,
        Method::POST,
        "/v1/sessions",
        Some(json!({"model":{"model":"custom-model"}, "permission_mode":"auto"})),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();
    assert_eq!(created.model.as_deref(), Some("fake/custom-model"));
    assert_eq!(created.permission_mode, PermissionMode::Auto);
    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({"text":"  "})),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = send_json(&app, Method::GET, "/v1/sessions/missing", None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn healthz_and_version_work_without_authentication() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![])));
    let app = env.app();

    let (status, body) = send_json(&app, Method::GET, "/healthz", None, Some(false)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, Value::String("ok".into()));

    let (status, body) = send_json(&app, Method::GET, "/v1/version", None, Some(false)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["name"], "kithd");
    assert_eq!(body["protocol"], kith_protocol::PROTOCOL_VERSION);
}

async fn wait_for_pending_permission(
    app: &Router,
    session_id: &str,
    authorized: Option<bool>,
) -> kith_protocol::ids::PermissionRequestId {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let (status, body) =
                send_json(app, Method::GET, &format!("/v1/sessions/{session_id}"), None, authorized).await;
            assert_eq!(status, StatusCode::OK);
            let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
            if let Some(req) = snap.pending_permissions.first() {
                return req.id.clone();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("timed out waiting for pending permission")
}

#[tokio::test]
async fn resolve_permission_via_http_allows_tool_and_second_resolve_returns_404() {
    let tmp_out = tempfile::tempdir().unwrap();
    let target = tmp_out.path().join("approved.txt");
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("tc-1", "write", json!({ "path": target.to_string_lossy(), "content": "ok-http" })),
        FakeOutcome::text("file written"),
    ]));
    let env = RouteTestEnv::new(provider);
    let app = env.app();

    let (status, body) =
        send_json(&app, Method::POST, "/v1/sessions", Some(json!({ "permission_mode": "ask" })), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();

    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({ "text": "write it" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);

    let pid = wait_for_pending_permission(&app, created.id.as_str(), None).await;

    let (status, body) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/permissions/{pid}", created.id),
        Some(serde_json::to_value(PermissionReply::AllowOnce).unwrap()),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let resolved: ResolvePermissionResponse = serde_json::from_value(body).unwrap();
    assert_eq!(resolved.request_id, pid);
    assert!(resolved.resolved);

    env.sessions.wait_idle(&created.id).await;
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "ok-http");

    // Resolving an already-handled permission request returns 404.
    let (status, body) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/permissions/{pid}", created.id),
        Some(serde_json::to_value(PermissionReply::AllowOnce).unwrap()),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "not_found");
}

#[tokio::test]
async fn interrupt_cancels_waiting_approval() {
    let tmp_out = tempfile::tempdir().unwrap();
    let target = tmp_out.path().join("cancelled.txt");
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("tc-1", "write", json!({ "path": target.to_string_lossy(), "content": "nope" })),
        FakeOutcome::text("unused"),
    ]));
    let env = RouteTestEnv::new(provider);
    let app = env.app();

    let (status, body) =
        send_json(&app, Method::POST, "/v1/sessions", Some(json!({ "permission_mode": "ask" })), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();

    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({ "text": "write cancelled" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);

    wait_for_pending_permission(&app, created.id.as_str(), None).await;

    // Interrupt cancels the pending approval wait.
    let (status, body) =
        send_json(&app, Method::POST, &format!("/v1/sessions/{}/interrupt", created.id), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let int_resp: InterruptResponse = serde_json::from_value(body).unwrap();
    assert!(int_resp.interrupted);

    env.sessions.wait_idle(&created.id).await;
    assert!(!target.exists());

    let (status, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", created.id), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(snap.status, SessionStatus::Interrupted);
    assert!(snap.pending_permissions.is_empty());

    // Interrupting an idle session succeeds with `interrupted: false`.
    let (status, body) =
        send_json(&app, Method::POST, &format!("/v1/sessions/{}/interrupt", created.id), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let int_resp: InterruptResponse = serde_json::from_value(body).unwrap();
    assert!(!int_resp.interrupted);
}

#[tokio::test]
async fn manage_pending_messages_by_id_while_waiting_for_approval() {
    let tmp = tempfile::tempdir().unwrap();
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("tc-1", "write", json!({"path": tmp.path().join("file"), "content":"x"})),
        FakeOutcome::text("urgent reply"),
        FakeOutcome::text("later reply"),
    ]));
    let env = RouteTestEnv::new(provider);
    let app = env.app();
    let create = || send_json(&app, Method::POST, "/v1/sessions", Some(json!({"permission_mode":"ask"})), None);
    let created: CreateSessionResponse = serde_json::from_value(create().await.1).unwrap();
    let other: CreateSessionResponse = serde_json::from_value(create().await.1).unwrap();
    let messages = format!("/v1/sessions/{}/messages", created.id);
    let queue = format!("/v1/sessions/{}/queue", created.id);
    send_json(&app, Method::POST, &messages, Some(json!({"text":"start", "busy_mode":"steer"})), None).await;
    wait_for_pending_permission(&app, created.id.as_str(), None).await;
    for mode in ["steer", "follow_up", "steer"] {
        let (_, body) =
            send_json(&app, Method::POST, &messages, Some(json!({"text":"same", "busy_mode":mode})), None).await;
        assert_eq!(body["status"], "queued");
    }
    let (_, rows) = send_json(&app, Method::GET, &queue, None, None).await;
    assert_eq!(rows.as_array().unwrap().len(), 3);
    assert_eq!(rows[0]["kind"], "steer");
    assert_eq!(rows[1]["kind"], "follow_up");
    let first = format!("{queue}/{}", rows[0]["id"]);
    let second = format!("{queue}/{}", rows[1]["id"]);
    let third = format!("{queue}/{}", rows[2]["id"]);
    let foreign = format!("/v1/sessions/{}/queue/{}", other.id, rows[0]["id"]);
    let withdraw = json!({"action":"withdraw"});
    assert_eq!(send_json(&app, Method::PATCH, &foreign, Some(withdraw.clone()), None).await.0, StatusCode::NOT_FOUND);
    let edit = json!({"action":"edit", "text":"  "});
    assert_eq!(send_json(&app, Method::PATCH, &first, Some(edit), None).await.0, StatusCode::BAD_REQUEST);
    let edit = json!({"action":"edit", "text":"later"});
    let (_, rows) = send_json(&app, Method::PATCH, &first, Some(edit), None).await;
    assert_eq!(rows[0]["text"], "later");
    let change = json!({"action":"set_kind","kind":"follow_up"});
    let (_, rows) = send_json(&app, Method::PATCH, &first, Some(change), None).await;
    assert_eq!(rows[0]["kind"], "follow_up");
    let (_, rows) = send_json(&app, Method::PATCH, &third, Some(withdraw), None).await;
    assert_eq!(rows.as_array().unwrap().len(), 2);
    let now = json!({"action":"send_now"});
    assert_eq!(send_json(&app, Method::PATCH, &third, Some(now.clone()), None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(send_json(&app, Method::PATCH, &second, Some(now), None).await.0, StatusCode::OK);
    env.sessions.wait_idle(&created.id).await;
    assert_eq!(send_json(&app, Method::GET, &queue, None, None).await.1, json!([]));
    let snap = env.sessions.snapshot(&created.id).await.unwrap();
    let texts: Vec<_> = snap.messages.iter().map(|m| m.text()).filter(|t| t == "later" || t == "same").collect();
    assert_eq!(texts, ["same", "later"]);
}

#[tokio::test]
async fn steer_and_send_now_via_http() {
    let tmp_out = tempfile::tempdir().unwrap();
    let target = tmp_out.path().join("steered.txt");
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("tc-1", "write", json!({ "path": target.to_string_lossy(), "content": "v1" })),
        FakeOutcome::text("steered reply"),
        FakeOutcome::tool("tc-2", "write", json!({ "path": target.to_string_lossy(), "content": "v2" })),
        FakeOutcome::text("urgent reply"),
    ]));
    let env = RouteTestEnv::new(Arc::clone(&provider) as Arc<dyn Provider>);
    let app = env.app();

    let (_, body) =
        send_json(&app, Method::POST, "/v1/sessions", Some(json!({ "permission_mode": "ask" })), None).await;
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();

    // Blank steer is rejected with 400.
    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/steer", created.id),
        Some(json!({ "text": "  " })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Pause turn 1 on approval, enqueue a steer, then approve so step 2 sees the steer text.
    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({ "text": "step 1" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let pid = wait_for_pending_permission(&app, created.id.as_str(), None).await;

    let (status, body) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/steer", created.id),
        Some(json!({ "text": "add summary" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let steer_resp: SendMessageResponse = serde_json::from_value(body).unwrap();
    assert_eq!(steer_resp.status, SendDisposition::Queued);

    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/permissions/{pid}", created.id),
        Some(serde_json::to_value(PermissionReply::AllowOnce).unwrap()),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    env.sessions.wait_idle(&created.id).await;

    let reqs = provider.requests();
    assert_eq!(reqs.len(), 2);
    assert!(reqs[1].messages.iter().any(|m| m.text().contains("add summary")));

    // Turn 2 pauses on approval; `steer` with `now: true` interrupts it and delivers immediately.
    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({ "text": "start slow" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let _pid2 = wait_for_pending_permission(&app, created.id.as_str(), None).await;

    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/steer", created.id),
        Some(json!({ "text": "urgent switch", "now": true })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    env.sessions.wait_idle(&created.id).await;

    let (_, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", created.id), None, None).await;
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(snap.status, SessionStatus::Idle);
    assert_eq!(snap.messages.last().unwrap().text(), "urgent reply");
}

#[tokio::test]
async fn create_session_routes_to_selected_provider_and_rejects_unknown_provider() {
    let tmp = tempfile::tempdir().unwrap();
    let store = kithd::open_and_reconcile_store(tmp.path()).unwrap();

    let p_primary = Arc::new(FakeProvider::new(vec![FakeOutcome::text("from-primary")]));
    let p_secondary = Arc::new(FakeProvider::new(vec![FakeOutcome::text("from-secondary")]));
    let registry = kith_core::provider::ProviderRegistry::single(Arc::clone(&p_primary) as Arc<dyn Provider>, "m1")
        .with_provider("secondary", Arc::clone(&p_secondary) as Arc<dyn Provider>);

    let mut cfg = SessionManagerConfig::with_providers(registry).without_model_titles();
    cfg.default_cwd = tmp.path().to_path_buf();
    let sessions = SessionManager::new(store, cfg);
    let app = api_router_with_auth(AppState::new(sessions.clone()), AuthConfig::local("test-token"));

    // Unknown provider -> 400 Bad Request.
    let (status, body) = send_json(
        &app,
        Method::POST,
        "/v1/sessions",
        Some(json!({ "model": {"provider":"missing","model":"m1"} })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");

    // Explicitly selecting `secondary/m2` routes the turn to `p_secondary` with bare model `m2`.
    let (status, body) = send_json(
        &app,
        Method::POST,
        "/v1/sessions",
        Some(json!({ "model": {"provider":"secondary","model":"m2"} })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();
    assert_eq!(created.model.as_deref(), Some("secondary/m2"));

    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({ "text": "hello secondary" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    sessions.wait_idle(&created.id).await;

    assert_eq!(p_primary.stream_calls(), 0);
    let reqs = p_secondary.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].model, "m2");

    let (_, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", created.id), None, None).await;
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(snap.messages.last().unwrap().text(), "from-secondary");
    let path = format!("/v1/sessions/{}", created.id);
    let (status, _) =
        send_json(&app, Method::PATCH, &path, Some(json!({"provider":"fake","model":"vendor/m1"})), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, body) = send_json(&app, Method::GET, &path, None, None).await;
    assert_eq!(body["model"], json!({"provider":"fake","model":"vendor/m1"}));
    sessions.send_message(&created.id, "next".into()).await.unwrap();
    sessions.wait_idle(&created.id).await;
    assert_eq!(p_primary.requests()[0].model, "vendor/m1");
    assert_eq!(p_primary.requests()[0].thinking, kith_core::provider::ThinkingMode::ProviderDefault);
}

#[tokio::test]
async fn list_sessions_filters_by_project() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![])));
    let app = env.app();
    let other = env.work.join("other");
    std::fs::create_dir(&other).unwrap();
    let (_, first) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({"cwd":env.work})), None).await;
    let first: CreateSessionResponse = serde_json::from_value(first).unwrap();
    let (_, second) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({"cwd": other})), None).await;
    let second: CreateSessionResponse = serde_json::from_value(second).unwrap();
    assert_ne!(first.project_id, second.project_id);
    let (status, body) = send_json(
        &app,
        Method::GET,
        &format!("/v1/sessions?project_id={}", first.project_id.as_ref().unwrap()),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let list: ListSessionsResponse = serde_json::from_value(body).unwrap();
    assert_eq!(list.sessions.len(), 1);
    assert_eq!(list.sessions[0].id, first.id);
}

#[tokio::test]
async fn project_listing_groups_git_worktrees_and_tracks_recent_use() {
    fn git(dir: &std::path::Path, args: &[&str]) {
        let output = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    }
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![])));
    let app = env.app();
    let repo = env.work.join("repository");
    let worktree = env.work.join("linked worktree");
    let plain = env.work.join("plain");
    std::fs::create_dir_all(repo.join("nested")).unwrap();
    std::fs::create_dir(&plain).unwrap();
    git(&repo, &["init", "-q"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-qm",
            "init",
        ],
    );
    git(&repo, &["worktree", "add", "-q", "-b", "other", worktree.to_str().unwrap()]);

    let create = |path: &std::path::Path| json!({"cwd": path.to_str().unwrap()});
    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(create(&repo.join("nested"))), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let first: CreateSessionResponse = serde_json::from_value(body).unwrap();
    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(create(&plain)), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let second: CreateSessionResponse = serde_json::from_value(body).unwrap();
    assert_ne!(first.project_id, second.project_id);
    let first_project = first.project_id.clone().unwrap();
    env.sessions
        .store()
        .call(move |store| {
            store.conn.execute("UPDATE projects SET last_used_at = 1", [])?;
            store.conn.execute("UPDATE projects SET last_used_at = 0 WHERE id = ?1", [first_project.as_str()])?;
            Ok(())
        })
        .await
        .unwrap();
    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(create(&worktree)), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let linked: CreateSessionResponse = serde_json::from_value(body).unwrap();
    assert_eq!(linked.project_id, first.project_id);
    assert_eq!(linked.cwd.as_deref(), worktree.canonicalize().unwrap().to_str());

    let (status, _) = send_json(&app, Method::GET, "/v1/projects", None, Some(false)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, body) = send_json(&app, Method::GET, "/v1/projects", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let list: ListProjectsResponse = serde_json::from_value(body).unwrap();
    assert_eq!(list.projects.len(), 2);
    assert_eq!(Some(list.projects[0].id.clone()), first.project_id);
    assert_eq!(list.projects[0].root_path, repo.canonicalize().unwrap().to_str().unwrap());
    assert!(list.projects[0].last_used_at > 0);
    let (_, body) = send_json(
        &app,
        Method::GET,
        &format!("/v1/sessions?project_id={}", first.project_id.as_ref().unwrap()),
        None,
        None,
    )
    .await;
    let sessions: ListSessionsResponse = serde_json::from_value(body).unwrap();
    assert_eq!(sessions.sessions.len(), 2);
    assert!(sessions.sessions.iter().any(|session| session.id == first.id));
    assert!(sessions.sessions.iter().any(|session| session.id == linked.id));
}

#[tokio::test]
async fn daemon_restart_reconciles_running_session_and_resumes_via_http() {
    use kith_core::session::{Entry, EntryKind, INTERRUPTED_TOOL_RESULT};
    use kith_protocol::ids::{EntryId, ToolCallId};
    use kith_protocol::message::{ContentBlock, Message};

    let tmp = tempfile::tempdir().unwrap();
    let sid: kith_protocol::ids::SessionId;

    // Boot 1: create session, finish turn 1, then simulate a crash mid-tool-call while Running.
    {
        let store = kithd::open_and_reconcile_store(tmp.path()).unwrap();
        let mut cfg = SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![FakeOutcome::text("reply-1")])))
            .without_model_titles();
        cfg.default_cwd = tmp.path().to_path_buf();
        let sessions = SessionManager::new(store.clone(), cfg);
        let app = api_router_with_auth(AppState::new(sessions.clone()), AuthConfig::local("test-token"));

        let (_, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), None).await;
        let created: CreateSessionResponse = serde_json::from_value(body).unwrap();
        sid = created.id;

        let (status, _) = send_json(
            &app,
            Method::POST,
            &format!("/v1/sessions/{sid}/messages"),
            Some(json!({ "text": "turn 1" })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED);
        sessions.wait_idle(&sid).await;

        // Simulate a mid-turn crash: append an assistant tool_use without its tool_result and set Running.
        let (_, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{sid}"), None, None).await;
        let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
        let parent_leaf = snap.leaf_entry_id;
        let sid_c = sid.clone();
        store
            .call(move |s| {
                let dangling = Entry {
                    id: EntryId::new("e-crash-tool-use"),
                    parent: parent_leaf,
                    kind: EntryKind::Message(Message::assistant(vec![ContentBlock::ToolUse {
                        id: ToolCallId::new("tc-crash"),
                        name: "read".into(),
                        input: json!({ "path": "README.md" }),
                    }])),
                };
                s.append_entry(&sid_c, &dangling, 2000)?;
                s.set_session_status(&sid_c, SessionStatus::Running, 2000)?;
                Ok(())
            })
            .await
            .unwrap();
    }

    // Boot 2 (simulated daemon restart): reconcile marks the session Interrupted, and HTTP resume works.
    let store2 = kithd::open_and_reconcile_store(tmp.path()).unwrap();
    let provider2 = Arc::new(FakeProvider::new(vec![FakeOutcome::text("resumed-reply")]));
    let mut cfg2 = SessionManagerConfig::new(Arc::clone(&provider2) as Arc<dyn Provider>).without_model_titles();
    cfg2.default_cwd = tmp.path().to_path_buf();
    let sessions2 = SessionManager::new(store2, cfg2);
    let app2 = api_router_with_auth(AppState::new(sessions2.clone()), AuthConfig::local("test-token"));

    let (status, body) = send_json(&app2, Method::GET, "/v1/sessions", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let list: ListSessionsResponse = serde_json::from_value(body).unwrap();
    assert_eq!(list.sessions.len(), 1);
    assert_eq!(list.sessions[0].id, sid);
    assert_eq!(list.sessions[0].status, SessionStatus::Interrupted);

    let (status, body) = send_json(&app2, Method::GET, &format!("/v1/sessions/{sid}"), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(snap.status, SessionStatus::Interrupted);
    // Dangling tool_use was repaired with a synthetic interrupted ToolResult.
    assert!(snap.messages.last().unwrap().content.iter().any(|b| matches!(
        b,
        ContentBlock::ToolResult { tool_use_id, content, status, .. }
            if tool_use_id.as_str() == "tc-crash"
                && content == INTERRUPTED_TOOL_RESULT
                && *status == kith_protocol::message::ToolResultStatus::Interrupted
    )));

    // Continue the old session after restart.
    let (status, _) = send_json(
        &app2,
        Method::POST,
        &format!("/v1/sessions/{sid}/messages"),
        Some(json!({ "text": "continue after restart" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    sessions2.wait_idle(&sid).await;

    let (status, body) = send_json(&app2, Method::GET, &format!("/v1/sessions/{sid}"), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let final_snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(final_snap.status, SessionStatus::Idle);
    assert_eq!(final_snap.messages.last().unwrap().text(), "resumed-reply");
}

fn tool_results(messages: &[Message]) -> Vec<(bool, String)> {
    messages
        .iter()
        .flat_map(|m| m.content.iter())
        .filter_map(|b| match b {
            ContentBlock::ToolResult { content, is_error, .. } => Some((*is_error, content.clone())),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn switching_permission_mode_changes_the_next_tool_decision() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("w1", "write", json!({"path": "note.txt", "content": "hello"})),
        FakeOutcome::text("wrote it"),
        FakeOutcome::tool("w2", "write", json!({"path": "other.txt", "content": "nope"})),
        FakeOutcome::text("blocked"),
    ])));
    let app = env.app();

    let (status, body) =
        send_json(&app, Method::POST, "/v1/sessions", Some(json!({ "permission_mode": "ask" })), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();
    assert_eq!(created.permission_mode, PermissionMode::Ask);

    let (status, body) = send_json(
        &app,
        Method::PUT,
        &format!("/v1/sessions/{}/mode", created.id),
        Some(json!({ "mode": "auto" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let switched: SetModeResponse = serde_json::from_value(body).unwrap();
    assert_eq!(switched.permission_mode, PermissionMode::Auto);

    let (status, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", created.id), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(snap.permission_mode, PermissionMode::Auto);
    let leaf = snap.leaf_entry_id.clone().unwrap();
    let sid = created.id.clone();
    let leaf_for_load = leaf.clone();
    let entries = env.sessions.store().call(move |s| s.load_branch_entries(&sid, &leaf_for_load)).await.unwrap();
    assert!(entries.iter().any(|e| matches!(e.kind, EntryKind::ModeChange(PermissionMode::Auto))));

    // Setting the same mode again does not append another entry.
    let (status, _) = send_json(
        &app,
        Method::PUT,
        &format!("/v1/sessions/{}/mode", created.id),
        Some(json!({ "mode": "auto" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", created.id), None, None).await;
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(status, StatusCode::OK);
    assert_eq!(snap.leaf_entry_id.as_ref(), Some(&leaf));

    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({ "text": "write the note" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    env.sessions.wait_idle(&created.id).await;

    assert_eq!(std::fs::read_to_string(env.work.join("note.txt")).unwrap(), "hello");
    let (status, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", created.id), None, None).await;
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(status, StatusCode::OK);
    assert!(snap.pending_permissions.is_empty());
    let results = tool_results(&snap.messages);
    assert_eq!(results.len(), 1);
    assert!(!results[0].0, "{}", results[0].1);
    assert!(results[0].1.contains("wrote"), "{}", results[0].1);

    let (status, body) = send_json(
        &app,
        Method::PUT,
        &format!("/v1/sessions/{}/mode", created.id),
        Some(json!({ "mode": "beast" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let switched: SetModeResponse = serde_json::from_value(body).unwrap();
    assert_eq!(switched.permission_mode, PermissionMode::Beast);

    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({ "text": "write another file" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    env.sessions.wait_idle(&created.id).await;

    assert_eq!(std::fs::read_to_string(env.work.join("other.txt")).unwrap(), "nope");
    let (status, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", created.id), None, None).await;
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(status, StatusCode::OK);
    assert_eq!(snap.permission_mode, PermissionMode::Beast);
    assert!(snap.pending_permissions.is_empty());
    let results = tool_results(&snap.messages);
    assert_eq!(results.len(), 2);
    assert!(!results[1].0, "{}", results[1].1);
}

#[tokio::test]
async fn child_session_cannot_switch_to_a_looser_mode_than_its_parent() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![])));
    let app = env.app();

    let (status, body) =
        send_json(&app, Method::POST, "/v1/sessions", Some(json!({ "permission_mode": "auto" })), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let parent: CreateSessionResponse = serde_json::from_value(body).unwrap();

    let child_id = SessionId::new("child-writer");
    let child_for_store = child_id.clone();
    let parent_id = parent.id.clone();
    let project = parent.project_id.clone();
    env.sessions
        .store()
        .call(move |s| {
            kith_store::session_repo::SessionRepository::new(&s.conn).create(
                kith_store::session_repo::NewSessionRecord {
                    id: &child_for_store,
                    project_id: project.as_ref(),
                    parent_session_id: Some(&parent_id),
                    subagent: Some("writer"),
                    cwd: parent.cwd.as_deref(),
                    model: None,
                    permission_mode: PermissionMode::Auto,
                    config: Default::default(),
                    created_at: 1,
                },
            )
        })
        .await
        .unwrap();

    let (status, body) =
        send_json(&app, Method::PUT, &format!("/v1/sessions/{child_id}/mode"), Some(json!({ "mode": "auto" })), None)
            .await;
    assert_eq!(status, StatusCode::OK);
    let switched: SetModeResponse = serde_json::from_value(body).unwrap();
    // The child cannot be looser than its Auto-mode parent.
    assert_eq!(switched.permission_mode, PermissionMode::Auto);

    let (status, body) =
        send_json(&app, Method::PUT, &format!("/v1/sessions/{child_id}/mode"), Some(json!({ "mode": "ask" })), None)
            .await;
    assert_eq!(status, StatusCode::OK);
    let switched: SetModeResponse = serde_json::from_value(body).unwrap();
    assert_eq!(switched.permission_mode, PermissionMode::Ask);

    let (status, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{child_id}"), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(snap.permission_mode, PermissionMode::Ask);
}

#[tokio::test]
async fn ask_user_question_can_be_answered_or_interrupted_via_http() {
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("q1", "ask_user", json!({ "question": "Pick target?", "options": ["macOS", "Linux"] })),
        FakeOutcome::text("Building for macOS."),
        FakeOutcome::tool("q2", "ask_user", json!({ "question": "Proceed?" })),
    ]));
    let env = RouteTestEnv::new(Arc::clone(&provider) as Arc<dyn Provider>);
    let app = env.app();

    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();
    let sid = created.id;

    // Turn 1: model asks a question, HTTP client inspects snapshot and posts the answer.
    let (status, _) =
        send_json(&app, Method::POST, &format!("/v1/sessions/{sid}/messages"), Some(json!({ "text": "build" })), None)
            .await;
    assert_eq!(status, StatusCode::ACCEPTED);

    let qid = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let (st, snap_body) = send_json(&app, Method::GET, &format!("/v1/sessions/{sid}"), None, None).await;
            assert_eq!(st, StatusCode::OK);
            let snap: SessionSnapshot = serde_json::from_value(snap_body).unwrap();
            if let Some(q) = snap.pending_questions.first() {
                break q.id.clone();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();

    let (status, ans_body) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{sid}/questions/{qid}"),
        Some(json!({ "answer": "macOS" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ans_body["answered"], true);

    env.sessions.wait_idle(&sid).await;
    assert!(provider.requests()[1].messages.iter().any(|m| {
        m.content.iter().any(|b| {
            matches!(b, kith_protocol::message::ContentBlock::ToolResult { content, is_error: false, .. } if content == "macOS")
        })
    }));

    // Turn 2: model asks another question, HTTP client interrupts instead of answering.
    let (status, _) =
        send_json(&app, Method::POST, &format!("/v1/sessions/{sid}/messages"), Some(json!({ "text": "deploy" })), None)
            .await;
    assert_eq!(status, StatusCode::ACCEPTED);

    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let (_, snap_body) = send_json(&app, Method::GET, &format!("/v1/sessions/{sid}"), None, None).await;
            let snap: SessionSnapshot = serde_json::from_value(snap_body).unwrap();
            if !snap.pending_questions.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();

    let (status, _) = send_json(&app, Method::POST, &format!("/v1/sessions/{sid}/interrupt"), None, None).await;
    assert_eq!(status, StatusCode::OK);
    env.sessions.wait_idle(&sid).await;

    let (_, snap_body) = send_json(&app, Method::GET, &format!("/v1/sessions/{sid}"), None, None).await;
    let snap: SessionSnapshot = serde_json::from_value(snap_body).unwrap();
    assert!(snap.pending_questions.is_empty());
}

#[tokio::test]
async fn rules_can_be_created_edited_and_deleted_on_a_live_beast_session() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("result");
    let write = |id| FakeOutcome::tool(id, "write", json!({"path": file, "content":"ok"}));
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![
        write("one"),
        FakeOutcome::text("denied"),
        write("two"),
        FakeOutcome::text("denied again"),
        write("three"),
        FakeOutcome::text("done"),
    ])));
    let app = env.app();
    let (_, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({"permission_mode":"beast"})), None).await;
    let session: CreateSessionResponse = serde_json::from_value(body).unwrap();
    let mut rule = json!({"scope":"global","effect":"deny","action":"fs.write","resource":"*"});
    assert_eq!(
        send_json(&app, Method::POST, "/v1/rules", Some(rule.clone()), Some(false)).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (status, saved) = send_json(&app, Method::POST, "/v1/rules", Some(rule.clone()), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let path = format!("/v1/rules/{}", saved["id"].as_str().unwrap());
    assert_eq!(send_json(&app, Method::POST, "/v1/rules", Some(rule.clone()), None).await.0, StatusCode::CONFLICT);
    env.sessions.send_message(&session.id, "write".into()).await.unwrap();
    env.sessions.wait_idle(&session.id).await;
    assert!(!file.exists());
    rule["scope"] = json!("session");
    assert_eq!(send_json(&app, Method::PUT, &path, Some(rule.clone()), None).await.0, StatusCode::BAD_REQUEST);
    rule["scope_id"] = json!("missing");
    assert_eq!(send_json(&app, Method::PUT, &path, Some(rule.clone()), None).await.0, StatusCode::NOT_FOUND);
    rule["scope_id"] = json!(session.id);
    assert_eq!(send_json(&app, Method::PUT, &path, Some(rule.clone()), Some(false)).await.0, StatusCode::UNAUTHORIZED);
    let (status, updated) = send_json(&app, Method::PUT, &path, Some(rule.clone()), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["id"], saved["id"]);
    assert_eq!(updated["created_at"], saved["created_at"]);
    assert_eq!(updated["scope_id"], json!(session.id));
    env.sessions.send_message(&session.id, "write again".into()).await.unwrap();
    env.sessions.wait_idle(&session.id).await;
    assert!(!file.exists());
    assert_eq!(send_json(&app, Method::DELETE, &path, None, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(send_json(&app, Method::PUT, &path, Some(rule), None).await.0, StatusCode::NOT_FOUND);
    env.sessions.send_message(&session.id, "try again".into()).await.unwrap();
    env.sessions.wait_idle(&session.id).await;
    assert_eq!(std::fs::read_to_string(file).unwrap(), "ok");
}

#[tokio::test]
async fn stored_rules_require_owner_authentication_and_can_be_deleted() {
    use kith_protocol::ids::RuleId;
    use kith_protocol::permission::{Effect, RuleScope};
    use kith_store::permission_repo::{NewPermissionRule, PermissionRuleRepository};

    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![])));
    let app = env.app();
    let stored = env
        .sessions
        .store()
        .call(|store| {
            PermissionRuleRepository::new(&store.conn).insert(NewPermissionRule {
                id: &RuleId::new("r1"),
                scope: RuleScope::Global,
                scope_id: None,
                effect: Effect::Allow,
                action: "fs.write",
                resource: "*",
                origin: "user",
                created_at: 1,
            })
        })
        .await
        .unwrap();
    assert_eq!(stored.scope, RuleScope::Global);
    let (status, _) = send_json(&app, Method::GET, "/v1/rules", None, Some(false)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, body) = send_json(&app, Method::GET, "/v1/rules", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["rules"][0]["action"], "fs.write");
    assert_eq!(body["rules"][0]["scope"], "global");
    let (status, _) = send_json(&app, Method::DELETE, "/v1/rules/r1", None, Some(false)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = send_json(&app, Method::DELETE, "/v1/rules/r1", None, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, body) = send_json(&app, Method::GET, "/v1/rules", None, None).await;
    assert!(body["rules"].as_array().unwrap().is_empty());
    let (status, _) = send_json(&app, Method::DELETE, "/v1/rules/r1", None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn provider_settings_require_owner_and_store_the_key_outside_providers_toml() {
    let temp = tempfile::tempdir().unwrap();
    let handle = StoreHandle::spawn(Store::open_in_memory().unwrap()).unwrap();
    let mut cfg = SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![]))).without_model_titles();
    cfg.data_layout = Some(kith_store::layout::DataLayout::new(temp.path()));
    let app = api_router_with_auth(AppState::new(SessionManager::new(handle, cfg)), AuthConfig::local("test-token"));
    let (status, _) = send_json(&app, Method::GET, "/v1/providers", None, Some(false)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = send_json(
        &app,
        Method::POST,
        "/v1/providers/models/refresh",
        Some(json!({"provider":"commandcode"})),
        Some(false),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, body) = send_json(&app, Method::GET, "/v1/providers", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["providers"].as_array().unwrap().len() >= 3);
    let (status, body) = send_json(
        &app,
        Method::PUT,
        "/v1/providers",
        Some(json!({"provider":"deepseek","model":"deepseek-flash","api_key":"secret-key"})),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["default"], json!({"provider":"deepseek","model":"deepseek-flash"}));
    assert!(body["providers"].as_array().unwrap().iter().any(|provider| provider["selected"] == true));
    let providers = std::fs::read_to_string(temp.path().join("providers.toml")).unwrap();
    assert!(!providers.contains("secret-key"));
    let keys = std::fs::read_to_string(temp.path().join(kith_paths::API_KEYS)).unwrap();
    assert!(keys.contains("secret-key"));

    // Create a custom provider without changing the default, then delete it.
    let (status, body) = send_json(
        &app,
        Method::PUT,
        "/v1/providers",
        Some(json!({
            "provider": "my-relay",
            "kind": "openai_compat",
            "base_url": "https://relay.example.com/v1",
            "require_api_key": false,
            "add_model": "vendor/m1",
            "set_default": false
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["default"], json!({"provider":"deepseek","model":"deepseek-flash"}));
    assert!(body["providers"].as_array().unwrap().iter().any(|p| p["id"] == "my-relay" && p["custom"] == true));

    let (status, _) = send_json(&app, Method::DELETE, "/v1/providers/my-relay", None, Some(false)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, body) = send_json(&app, Method::DELETE, "/v1/providers/my-relay", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!body["providers"].as_array().unwrap().iter().any(|p| p["id"] == "my-relay"));

    let (status, _) = send_json(&app, Method::DELETE, "/v1/providers/deepseek", None, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn openai_oauth_routes_require_owner_auth_and_cancel_pending_login() {
    let temp = tempfile::tempdir().unwrap();
    let handle = StoreHandle::spawn(Store::open_in_memory().unwrap()).unwrap();
    let mut cfg = SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![]))).without_model_titles();
    cfg.data_layout = Some(kith_store::layout::DataLayout::new(temp.path()));
    let app = api_router_with_auth(AppState::new(SessionManager::new(handle, cfg)), AuthConfig::local("test-token"));

    for path in ["/v1/providers/openai/login", "/v1/providers/openai/finish", "/v1/providers/openai/logout"] {
        let body = (path.ends_with("/finish")).then(|| json!("attempt-id"));
        let (status, _) = send_json(&app, Method::POST, path, body, Some(false)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path} must require owner auth");
    }

    let (status, started) = send_json(&app, Method::POST, "/v1/providers/openai/login", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let id = started["id"].as_str().unwrap().to_string();
    let url = started["url"].as_str().unwrap();
    assert!(url.starts_with("https://auth.openai.com/api/accounts/authorize?"));
    assert!(started["port"].as_u64().unwrap() > 0);

    // Waiting on `finish` must not block `logout` (which cancels the pending login attempt).
    let app_for_finish = app.clone();
    let finish_task = tokio::spawn(async move {
        send_json(&app_for_finish, Method::POST, "/v1/providers/openai/finish", Some(json!(id)), None).await
    });
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let (logout_status, _) = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        send_json(&app, Method::POST, "/v1/providers/openai/logout", None, None),
    )
    .await
    .expect("logout must not deadlock while finish is waiting");
    assert_eq!(logout_status, StatusCode::OK);

    let (finish_status, _) =
        tokio::time::timeout(std::time::Duration::from_secs(2), finish_task).await.unwrap().unwrap();
    assert_eq!(finish_status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn auto_mode_can_be_selected_for_a_session() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![])));
    let app = env.app();
    let (status, body) =
        send_json(&app, Method::POST, "/v1/sessions", Some(json!({"permission_mode":"auto"})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();
    assert_eq!(created.permission_mode, PermissionMode::Auto);
    let (status, body) =
        send_json(&app, Method::PUT, &format!("/v1/sessions/{}/mode", created.id), Some(json!({"mode":"auto"})), None)
            .await;
    assert_eq!(status, StatusCode::OK);
    let switched: SetModeResponse = serde_json::from_value(body).unwrap();
    assert_eq!(switched.permission_mode, PermissionMode::Auto);
}

#[tokio::test]
async fn usage_totals_are_persisted_and_exposed() {
    use kith_protocol::event::Usage;

    let provider = Arc::new(FakeProvider::new(vec![FakeOutcome::text_with_usage(
        "hi",
        Usage {
            input_tokens: 100,
            output_tokens: 20,
            cache_read_tokens: 10,
            cache_write_tokens: 5,
            reasoning_tokens: 0,
        },
    )]));
    let env = RouteTestEnv::new(provider);
    let app = env.app();
    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({"cwd":env.work})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();
    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({"text":"hi"})),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    env.sessions.wait_idle(&created.id).await;

    let (status, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", created.id), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(snap.usage.usage.input_tokens, 100);
    assert_eq!(snap.usage.usage.output_tokens, 20);
    assert_eq!(snap.project_usage.usage.input_tokens, 100);

    let (status, body) =
        send_json(&app, Method::GET, &format!("/v1/usage?session_id={}", created.id), None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["session"]["usage"]["input_tokens"], 100);
    assert_eq!(body["project"]["usage"]["input_tokens"], 100);
    assert_eq!(body["overall"]["usage"]["input_tokens"], 100);
}

#[tokio::test]
async fn session_title_archive_and_delete_routes() {
    let provider = Arc::new(FakeProvider::new(vec![FakeOutcome::text("done"), FakeOutcome::text("Parser bug repair")]));
    let env = RouteTestEnv::new(provider);
    let app = env.app();
    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();
    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({"text":"Fix the parser bug. Then add tests."})),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    env.sessions.wait_idle(&created.id).await;
    let title = loop {
        let (_, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", created.id), None, None).await;
        let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
        if let Some(title) = snap.title {
            break title;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    assert_eq!(title, "Fix the parser bug");

    let (status, _) =
        send_json(&app, Method::POST, &format!("/v1/sessions/{}/regenerate-title", created.id), None, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", created.id), None, None).await;
    assert_eq!(serde_json::from_value::<SessionSnapshot>(body).unwrap().title.as_deref(), Some("Parser bug repair"));

    let (status, _) = send_json(
        &app,
        Method::PATCH,
        &format!("/v1/sessions/{}", created.id),
        Some(json!({"title":"Renamed session"})),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", created.id), None, None).await;
    assert_eq!(serde_json::from_value::<SessionSnapshot>(body).unwrap().title.as_deref(), Some("Renamed session"));

    let (status, _) =
        send_json(&app, Method::PATCH, &format!("/v1/sessions/{}", created.id), Some(json!({"archived":true})), None)
            .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, body) = send_json(&app, Method::GET, "/v1/sessions", None, None).await;
    assert!(serde_json::from_value::<ListSessionsResponse>(body).unwrap().sessions.is_empty());
    let (_, body) = send_json(&app, Method::GET, "/v1/sessions?include_archived=true", None, None).await;
    assert_eq!(serde_json::from_value::<ListSessionsResponse>(body).unwrap().sessions.len(), 1);

    let (status, _) = send_json(&app, Method::DELETE, &format!("/v1/sessions/{}", created.id), None, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", created.id), None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn memories_can_be_listed_edited_and_deleted() {
    use kith_protocol::memory::{MemoryRecord, MemoryScope, MemorySource, MemoryStatus};
    use kith_store::memory_repo::MemoryRepository;

    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![])));
    let app = env.app();
    let (_, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({"cwd":env.work})), None).await;
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();
    let project = created.project_id.clone().unwrap();
    let record = |id: &str, scope: MemoryScope, project_id: Option<kith_protocol::ids::ProjectId>| MemoryRecord {
        id: id.into(),
        scope,
        project_id,
        content: format!("memory {id}"),
        tags: vec![],
        source: MemorySource::Agent,
        status: MemoryStatus::Active,
        source_session_id: None,
        source_entry_id: None,
        source_note: None,
        created_at: 1,
        updated_at: 1,
    };
    let other = kith_protocol::ids::ProjectId::new("other-project");
    let project_for_layer = project.clone();
    env.sessions
        .store()
        .call(move |store| {
            store.conn.execute(
                "INSERT INTO projects (id, root_path, name, created_at, last_used_at) VALUES ('other-project', '/tmp/other', 'other', 0, 0)",
                [],
            )?;
            let repo = MemoryRepository::new(&store.conn);
            repo.insert(&record("global-1", MemoryScope::Global, None))?;
            repo.insert(&record("project-1", MemoryScope::Project, Some(project_for_layer)))?;
            repo.insert(&record("other-1", MemoryScope::Project, Some(other)))?;
            Ok(())
        })
        .await
        .unwrap();

    let (status, _) = send_json(&app, Method::GET, "/v1/memory?scope=global", None, Some(false)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, body) = send_json(&app, Method::GET, "/v1/memory?scope=global", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["memories"].as_array().unwrap().len(), 1);
    assert_eq!(body["memories"][0]["id"], "global-1");

    let project_url = format!("/v1/memory?scope=project&project_id={project}");
    let (status, body) = send_json(&app, Method::GET, &project_url, None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["memories"].as_array().unwrap().len(), 1);
    assert_eq!(body["memories"][0]["id"], "project-1");

    let (status, _) =
        send_json(&app, Method::PATCH, "/v1/memory/global-1", Some(json!({"content":"edited global memory"})), None)
            .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, body) = send_json(&app, Method::GET, "/v1/memory?scope=global", None, None).await;
    assert_eq!(body["memories"][0]["content"], "edited global memory");

    let (status, _) = send_json(&app, Method::DELETE, "/v1/memory/project-1", None, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, body) = send_json(&app, Method::GET, &project_url, None, None).await;
    assert!(body["memories"].as_array().unwrap().is_empty());

    let (status, _) = send_json(&app, Method::GET, "/v1/memory?scope=project", None, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, body) = send_json(
        &app,
        Method::PATCH,
        &format!("/v1/projects/{project}"),
        Some(json!({ "memory_enabled": false, "use_global_memory": "off" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["memory_enabled"], false);
    assert_eq!(body["use_global_memory"], false);
}

#[tokio::test]
async fn compact_session_summarizes_history_and_persists_compaction() {
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::text("first reply"),
        FakeOutcome::text("second reply"),
        FakeOutcome::text("Summary of turns 1 and 2."),
        FakeOutcome::text("third reply after compact"),
    ]));
    let env = RouteTestEnv::new(provider.clone());
    let app = env.app();

    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();

    // Compacting an empty session is a clean no-op.
    let (status, body) =
        send_json(&app, Method::POST, &format!("/v1/sessions/{}/compact", created.id), None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["compacted"], false);

    for prompt in ["turn one", "turn two"] {
        let (status, _) = send_json(
            &app,
            Method::POST,
            &format!("/v1/sessions/{}/messages", created.id),
            Some(json!({ "text": prompt })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED);
        env.sessions.wait_idle(&created.id).await;
    }

    let (status, body) =
        send_json(&app, Method::POST, &format!("/v1/sessions/{}/compact", created.id), None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["compacted"], true);
    assert!(body["tokens_before"].as_u64().unwrap() > 0);
    assert!(body["tokens_after"].as_u64().unwrap() > 0);

    let (status, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", created.id), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(snap.messages.len(), 1);
    assert!(snap.messages[0].text().contains("Summary of turns 1 and 2."));
    assert!(snap.entries.iter().any(|entry| entry.kind == "compaction"));

    // Next turn sends the compacted summary plus the new prompt rather than the old turns.
    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({ "text": "turn three" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    env.sessions.wait_idle(&created.id).await;

    let last_req = provider.requests().pop().unwrap();
    assert_eq!(last_req.messages.len(), 2);
    assert!(last_req.messages[0].text().contains("Summary of turns 1 and 2."));
    assert_eq!(last_req.messages[1].text(), "turn three");
}

#[tokio::test]
async fn fork_session_from_any_entry_clones_prefix_independently() {
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::text("reply one"),
        FakeOutcome::text("reply two"),
        FakeOutcome::text("forked branch reply"),
    ]));
    let env = RouteTestEnv::new(provider);
    let app = env.app();

    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let original: CreateSessionResponse = serde_json::from_value(body).unwrap();

    for prompt in ["prompt one", "prompt two"] {
        let (status, _) = send_json(
            &app,
            Method::POST,
            &format!("/v1/sessions/{}/messages", original.id),
            Some(json!({ "text": prompt })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED);
        env.sessions.wait_idle(&original.id).await;
    }

    let (status, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", original.id), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(snap.entries.len(), 4);
    let turn1_leaf = snap.entries[1].id.clone();

    // Fork from turn 1's assistant entry: only the first 2 messages are cloned.
    let (status, body) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/fork", original.id),
        Some(json!({ "from_entry": turn1_leaf })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let forked: CreateSessionResponse = serde_json::from_value(body).unwrap();
    assert_ne!(forked.id, original.id);
    assert_eq!(forked.project_id, original.project_id);

    let (status, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", forked.id), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let forked_snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(forked_snap.messages.len(), 2);
    assert_eq!(forked_snap.messages[0].text(), "prompt one");
    assert_eq!(forked_snap.messages[1].text(), "reply one");

    // Continue on the forked session without modifying the original.
    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", forked.id),
        Some(json!({ "text": "alternate prompt two" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    env.sessions.wait_idle(&forked.id).await;

    let (_, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", forked.id), None, None).await;
    let forked_after: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(forked_after.messages.len(), 4);
    assert_eq!(forked_after.messages[2].text(), "alternate prompt two");
    assert_eq!(forked_after.messages[3].text(), "forked branch reply");

    let (_, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", original.id), None, None).await;
    let orig_after: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(orig_after.messages.len(), 4);
    assert_eq!(orig_after.messages[2].text(), "prompt two");
    assert_eq!(orig_after.messages[3].text(), "reply two");

    // Forking before the second user prompt keeps only the first turn and leaves the prompt out.
    let second_prompt = snap.entries[2].id.clone();
    let (status, body) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/fork", original.id),
        Some(json!({ "from_entry": second_prompt, "before": true })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let before_fork: CreateSessionResponse = serde_json::from_value(body).unwrap();
    let (_, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", before_fork.id), None, None).await;
    let before_snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(before_snap.messages.len(), 2);
    assert_eq!(before_snap.messages[0].text(), "prompt one");
    assert_eq!(before_snap.messages[1].text(), "reply one");
    assert_eq!(snap.entries[2].text, "prompt two");

    // Forking without `from_entry` clones the full current leaf.
    let (status, body) =
        send_json(&app, Method::POST, &format!("/v1/sessions/{}/fork", original.id), Some(json!({})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let full_fork: CreateSessionResponse = serde_json::from_value(body).unwrap();
    let (_, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", full_fork.id), None, None).await;
    let full_snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(full_snap.messages.len(), 4);

    // Forking from a missing entry returns 404.
    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/fork", original.id),
        Some(json!({ "from_entry": "missing-entry" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn edit_message_rewinds_branch_in_place_and_starts_new_turn() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![
        FakeOutcome::text("reply one"),
        FakeOutcome::text("reply two"),
        FakeOutcome::text("reply two edited"),
    ])));
    let app = env.app();

    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let session: CreateSessionResponse = serde_json::from_value(body).unwrap();

    for prompt in ["prompt one", "prompt two"] {
        let (status, _) = send_json(
            &app,
            Method::POST,
            &format!("/v1/sessions/{}/messages", session.id),
            Some(json!({ "text": prompt })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED);
        env.sessions.wait_idle(&session.id).await;
    }

    let (_, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", session.id), None, None).await;
    let before: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(before.messages.len(), 4);
    let second_prompt_entry = before.entries[2].id.clone();

    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/edit", session.id),
        Some(json!({ "entry_id": second_prompt_entry, "text": "prompt two edited" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    env.sessions.wait_idle(&session.id).await;

    let (_, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", session.id), None, None).await;
    let after: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(after.messages.len(), 4);
    assert_eq!(after.messages[0].text(), "prompt one");
    assert_eq!(after.messages[1].text(), "reply one");
    assert_eq!(after.messages[2].text(), "prompt two edited");
    assert_eq!(after.messages[3].text(), "reply two edited");
    assert_ne!(after.entries[2].id, second_prompt_entry);

    // Editing a missing entry returns 404.
    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/edit", session.id),
        Some(json!({ "entry_id": "missing-entry", "text": "nope" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn checkpoints_capture_multi_turn_edits_block_on_external_conflict_and_restore() {
    use kith_protocol::checkpoint::{CheckpointConflictReason, CheckpointFileAction, RestoreCheckpointResult};
    use kithd::routes::ListCheckpointsResponse;

    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![
        // Turn 1: read alpha.txt then edit v0 -> v1
        FakeOutcome::tool("r1", "read", json!({"path": "alpha.txt"})),
        FakeOutcome::tool("e1", "edit", json!({"path": "alpha.txt", "old_string": "v0", "new_string": "v1"})),
        FakeOutcome::text("turn 1 done"),
        // Turn 2: edit alpha.txt v1 -> v2 and create beta.txt
        FakeOutcome::tool("e2", "edit", json!({"path": "alpha.txt", "old_string": "v1", "new_string": "v2"})),
        FakeOutcome::tool("w1", "write", json!({"path": "beta.txt", "content": "created"})),
        FakeOutcome::text("turn 2 done"),
    ])));
    let alpha = env.work.join("alpha.txt");
    let beta = env.work.join("beta.txt");
    std::fs::write(&alpha, "v0").unwrap();
    let app = env.app();

    let (status, body) =
        send_json(&app, Method::POST, "/v1/sessions", Some(json!({ "permission_mode": "auto" })), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();

    // Turn 1
    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({ "text": "update alpha to v1" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    env.sessions.wait_idle(&created.id).await;
    assert_eq!(std::fs::read_to_string(&alpha).unwrap(), "v1");

    // Turn 2
    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({ "text": "update alpha to v2 and add beta" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    env.sessions.wait_idle(&created.id).await;
    assert_eq!(std::fs::read_to_string(&alpha).unwrap(), "v2");
    assert_eq!(std::fs::read_to_string(&beta).unwrap(), "created");

    // List checkpoints -> newest first (turn 2, turn 1)
    let (status, body) =
        send_json(&app, Method::GET, &format!("/v1/sessions/{}/checkpoints", created.id), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let listed: ListCheckpointsResponse = serde_json::from_value(body).unwrap();
    assert_eq!(listed.checkpoints.len(), 2);
    assert_eq!(listed.checkpoints[0].turn, 2);
    assert_eq!(listed.checkpoints[1].turn, 1);
    let cp2_id = listed.checkpoints[0].id.clone();
    let cp1_id = listed.checkpoints[1].id.clone();

    // Simulate user editing alpha.txt outside Kith -> restore must abort and never overwrite.
    std::fs::write(&alpha, "v2 + local user edit").unwrap();
    let (status, body) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/checkpoints/{cp1_id}/restore", created.id),
        Some(json!({ "dry_run": false })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let blocked: RestoreCheckpointResult = serde_json::from_value(body).unwrap();
    assert!(!blocked.applied);
    assert_eq!(blocked.conflicts.len(), 1);
    assert_eq!(blocked.conflicts[0].reason, CheckpointConflictReason::ModifiedExternally);
    assert_eq!(std::fs::read_to_string(&alpha).unwrap(), "v2 + local user edit");
    assert!(beta.exists());

    // Once user restores alpha.txt back to v2, preview and restore to before turn 2 succeeds.
    std::fs::write(&alpha, "v2").unwrap();
    let (status, body) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/checkpoints/{cp2_id}/restore", created.id),
        Some(json!({ "dry_run": true })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let preview: RestoreCheckpointResult = serde_json::from_value(body).unwrap();
    assert!(!preview.applied);
    assert!(preview.conflicts.is_empty());
    assert!(preview.planned.iter().any(|p| p.action == CheckpointFileAction::Restore && p.path.ends_with("alpha.txt")));
    assert!(preview.planned.iter().any(|p| p.action == CheckpointFileAction::Delete && p.path.ends_with("beta.txt")));

    let (status, body) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/checkpoints/{cp2_id}/restore", created.id),
        Some(json!({ "dry_run": false })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let applied2: RestoreCheckpointResult = serde_json::from_value(body).unwrap();
    assert!(applied2.applied);
    assert_eq!(std::fs::read_to_string(&alpha).unwrap(), "v1");
    assert!(!beta.exists());

    // Now restore to before turn 1 -> alpha.txt returns to v0, conversation history stays intact.
    let (status, body) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/checkpoints/{cp1_id}/restore", created.id),
        Some(json!({ "dry_run": false })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let applied1: RestoreCheckpointResult = serde_json::from_value(body).unwrap();
    assert!(applied1.applied);
    assert_eq!(std::fs::read_to_string(&alpha).unwrap(), "v0");

    let (status, body) =
        send_json(&app, Method::GET, &format!("/v1/sessions/{}/checkpoints", created.id), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let remaining: ListCheckpointsResponse = serde_json::from_value(body).unwrap();
    assert!(remaining.checkpoints.is_empty());

    let (_, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", created.id), None, None).await;
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert!(snap.messages.iter().any(|m| m.text() == "turn 2 done"));
}

#[tokio::test]
async fn extensions_load_skills_custom_agents_and_expand_slash_commands() {
    use kith_protocol::extensions::{ExtensionScope, SessionExtensions};
    use kith_store::layout::DataLayout;

    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();

    // Global skill (outside project_root), global agent (overridden by project), global command
    std::fs::create_dir_all(home.path().join("skills/release")).unwrap();
    std::fs::write(
        home.path().join("skills/release/SKILL.md"),
        "---\nname: release\ndescription: Global release checklist\n---\nRun cargo publish checklist\n",
    )
    .unwrap();
    std::fs::create_dir_all(home.path().join("agents")).unwrap();
    std::fs::write(
        home.path().join("agents/auditor.md"),
        "---\ndescription: Global auditor\nmode: plan\ntools: [read]\n---\nGlobal auditor prompt\n",
    )
    .unwrap();
    std::fs::create_dir_all(home.path().join("commands")).unwrap();
    std::fs::write(
        home.path().join("commands/review.md"),
        "---\ndescription: Global review\n---\nGlobal review of $ARGUMENTS\n",
    )
    .unwrap();

    // Project overrides under .kith/ and compat skill under .agents/skills/
    std::fs::create_dir_all(work.path().join(".agents/skills/style")).unwrap();
    std::fs::write(
        work.path().join(".agents/skills/style/SKILL.md"),
        "---\ndescription: Repo style guide\n---\nKeep functions small.\n",
    )
    .unwrap();
    std::fs::create_dir_all(work.path().join(".kith/agents")).unwrap();
    std::fs::write(
        work.path().join(".kith/agents/auditor.md"),
        "---\ndescription: Project security auditor\nmode: plan\ntools: [read, grep]\n---\nYou are the project auditor.\n",
    )
    .unwrap();
    std::fs::create_dir_all(work.path().join(".kith/commands")).unwrap();
    std::fs::write(
        work.path().join(".kith/commands/review.md"),
        "---\ndescription: Project review\n---\nAudit $ARGUMENTS carefully\n",
    )
    .unwrap();

    let provider = Arc::new(FakeProvider::new(vec![
        // Main session step 1: invoke global skill (R0, no approval) + custom project subagent.
        FakeOutcome::tools(vec![
            ("s1".into(), "skill".into(), json!({"name": "release"})),
            ("t1".into(), "task".into(), json!({"agent": "auditor", "prompt": "check lib"})),
        ]),
        // Custom subagent `auditor` turn
        FakeOutcome::text("auditor found zero issues"),
        // Main session step 2: final answer
        FakeOutcome::text("review complete"),
    ]));

    let store = StoreHandle::spawn(Store::open_in_memory().unwrap()).unwrap();
    let mut cfg = SessionManagerConfig::new(provider.clone()).without_model_titles();
    cfg.default_cwd = work.path().to_path_buf();
    cfg.data_layout = Some(DataLayout::new(home.path()));
    let sessions = SessionManager::new(store, cfg);
    let app = api_router_with_auth(AppState::new(sessions.clone()), AuthConfig::local("test-token"));

    let (status, body) = send_json(
        &app,
        Method::POST,
        "/v1/sessions",
        Some(json!({ "cwd":work.path(), "permission_mode": "ask" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();

    // 1. Inspect discovered extensions via HTTP and confirm precedence.
    let (status, body) =
        send_json(&app, Method::GET, &format!("/v1/sessions/{}/extensions", created.id), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let ext: SessionExtensions = serde_json::from_value(body).unwrap();
    assert_eq!(ext.skills.len(), 2);
    assert!(ext.skills.iter().any(|s| s.name == "release" && s.scope == ExtensionScope::Global));
    assert!(ext.skills.iter().any(|s| s.name == "style" && s.source == ".agents/skills"));
    assert_eq!(ext.agents.len(), 1);
    assert_eq!(ext.agents[0].name, "auditor");
    assert_eq!(ext.agents[0].description, "Project security auditor");
    assert_eq!(ext.agents[0].scope, ExtensionScope::Project);
    assert_eq!(ext.commands.len(), 1);
    assert_eq!(ext.commands[0].name, "review");
    assert_eq!(ext.commands[0].description, "Project review");
    assert!(ext.commands[0].accepts_arguments);

    // 2. Send `/review src/lib.rs` -> expanded server-side, loads global skill on demand, delegates to custom agent.
    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({ "text": "/review src/lib.rs" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    sessions.wait_idle(&created.id).await;

    let reqs = provider.requests();
    assert_eq!(reqs.len(), 3);

    // Main request 0: compact skill index only (no full body), expanded slash command, `skill` + `task` tools present.
    assert!(reqs[0].system.contains("# Available Skills"));
    assert!(reqs[0].system.contains("Global release checklist"));
    assert!(!reqs[0].system.contains("Run cargo publish checklist"));
    assert_eq!(reqs[0].messages[0].text(), "Audit src/lib.rs carefully");
    assert!(reqs[0].tools.iter().any(|t| t.name == "skill"));
    let task_tool = reqs[0].tools.iter().find(|t| t.name == "task").unwrap();
    assert!(task_tool.input_schema.to_string().contains("auditor"));

    // Request 1 (subagent `auditor`): custom prompt and restricted tool allow-list (read, grep).
    assert!(reqs[1].system.contains("You are the project auditor."));
    let sub_tools: Vec<&str> = reqs[1].tools.iter().map(|t| t.name.as_str()).collect();
    assert!(sub_tools.contains(&"read"));
    assert!(sub_tools.contains(&"grep"));
    assert!(!sub_tools.contains(&"write"));
    assert!(!sub_tools.contains(&"shell"));

    // Main request 2: received both the on-demand skill body and custom subagent summary.
    let results = tool_results(&reqs[2].messages);
    assert!(results.iter().any(|(err, text)| !err && text.contains("Run cargo publish checklist")));
    assert!(results.iter().any(|(err, text)| !err && text.contains("auditor found zero issues")));
}

#[tokio::test]
async fn project_extensions_project_search_and_skill_slash_expansion() {
    use kith_protocol::extensions::{ExtensionScope, SessionExtensions};
    use kith_protocol::files::Contents;
    use kith_store::layout::DataLayout;

    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join("skills/global-skill")).unwrap();
    std::fs::write(
        home.path().join("skills/global-skill/SKILL.md"),
        "---\ndescription: Global skill\n---\nGlobal skill body\n",
    )
    .unwrap();
    std::fs::create_dir_all(work.path().join(".kith/skills/proj-skill")).unwrap();
    std::fs::write(
        work.path().join(".kith/skills/proj-skill/SKILL.md"),
        "---\ndescription: Project skill\n---\nProject skill body\n",
    )
    .unwrap();
    std::fs::create_dir_all(work.path().join(".kith/skills/disabled-skill")).unwrap();
    std::fs::write(
        work.path().join(".kith/skills/disabled-skill/SKILL.md"),
        "---\ndescription: Disabled skill\n---\nShould not expand\n",
    )
    .unwrap();
    std::fs::create_dir_all(work.path().join("src/nested")).unwrap();
    std::fs::write(work.path().join("src/nested/alpha.rs"), "pub fn alpha() {}").unwrap();

    let provider =
        Arc::new(FakeProvider::new(vec![FakeOutcome::text("used proj skill"), FakeOutcome::text("kept literal")]));
    let store = StoreHandle::spawn(Store::open_in_memory().unwrap()).unwrap();
    let mut cfg = SessionManagerConfig::new(provider.clone()).without_model_titles();
    cfg.default_cwd = work.path().to_path_buf();
    cfg.data_layout = Some(DataLayout::new(home.path()));
    let sessions = SessionManager::new(store, cfg);
    let app = api_router_with_auth(AppState::new(sessions.clone()), AuthConfig::local("test-token"));

    // Register project without creating a session.
    let (status, body) =
        send_json(&app, Method::POST, "/v1/projects", Some(json!({ "path": work.path() })), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let project: kith_protocol::model::Project = serde_json::from_value(body).unwrap();

    // Disable `disabled-skill` in this project.
    let (status, _) = send_json(
        &app,
        Method::PUT,
        &format!("/v1/projects/{}/skills", project.id),
        Some(json!({ "name": "disabled-skill", "enabled": false })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // 1. Global-only `/v1/extensions` sees global-skill only.
    let (status, body) = send_json(&app, Method::GET, "/v1/extensions", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let global_ext: SessionExtensions = serde_json::from_value(body).unwrap();
    assert!(global_ext.skills.iter().any(|s| s.name == "global-skill" && s.scope == ExtensionScope::Global));
    assert!(!global_ext.skills.iter().any(|s| s.name == "proj-skill"));

    // 2. Project-scoped `/v1/extensions?project_id=...` merges project skills and filters disabled ones.
    let (status, body) =
        send_json(&app, Method::GET, &format!("/v1/extensions?project_id={}", project.id), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let proj_ext: SessionExtensions = serde_json::from_value(body).unwrap();
    assert!(proj_ext.skills.iter().any(|s| s.name == "global-skill"));
    assert!(proj_ext.skills.iter().any(|s| s.name == "proj-skill" && s.scope == ExtensionScope::Project));
    assert!(!proj_ext.skills.iter().any(|s| s.name == "disabled-skill"));

    // 3. `POST /v1/browse` with `project_search` searches project files before a session exists.
    let (status, body) = send_json(
        &app,
        Method::POST,
        "/v1/browse",
        Some(json!({
            "kind": "project_search",
            "project": project.id,
            "query": "salp",
            "show_hidden": false,
            "include_ignored": false
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let contents: Contents = serde_json::from_value(body).unwrap();
    match contents {
        Contents::SearchResults { entries } => {
            assert!(entries.iter().any(|e| e.rel_path == "src/nested/alpha.rs"), "{entries:?}");
        }
        other => panic!("expected SearchResults, got {other:?}"),
    }

    // 4. Enabled skill expands when invoked with `/`, disabled skill stays literal.
    let (status, body) = send_json(
        &app,
        Method::POST,
        "/v1/sessions",
        Some(json!({ "cwd": work.path(), "permission_mode": "ask" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();

    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({ "text": "/proj-skill inspect alpha" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    sessions.wait_idle(&created.id).await;

    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({ "text": "/disabled-skill ignore" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    sessions.wait_idle(&created.id).await;

    let reqs = provider.requests();
    assert_eq!(reqs.len(), 2);
    assert_eq!(
        reqs[0].messages[0].text(),
        "Use the `skill` tool to load and follow the `proj-skill` skill for the following request:\n\ninspect alpha"
    );
    assert_eq!(reqs[1].messages.last().unwrap().text(), "/disabled-skill ignore");
}

/// Local OpenAI-compatible endpoint that answers every chat request with one text reply and
/// records the requested model names.
async fn start_mock_llm(requests: Arc<std::sync::Mutex<Vec<String>>>) -> String {
    let app = Router::new().route(
        "/{*path}",
        axum::routing::post(move |body: String| {
            let requests = Arc::clone(&requests);
            async move {
                let model = serde_json::from_str::<Value>(&body)
                    .ok()
                    .and_then(|v| v["model"].as_str().map(str::to_owned))
                    .unwrap_or_default();
                requests.lock().unwrap().push(model);
                let sse = concat!(
                    "data: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"hello\"},\"finish_reason\":null}]}\n\n",
                    "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                    "data: [DONE]\n\n",
                );
                ([(header::CONTENT_TYPE, "text/event-stream")], sse)
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    format!("http://{addr}/v1")
}

#[tokio::test]
async fn saving_a_provider_key_takes_effect_without_restarting_kithd() {
    let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
    let base_url = start_mock_llm(Arc::clone(&requests)).await;
    let temp = tempfile::tempdir().unwrap();
    let work = temp.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(
        temp.path().join("providers.toml"),
        format!(
            "default = {{ provider = \"deepseek\", model = \"deepseek-flash\" }}\n\n[providers.deepseek]\nkind = \"deepseek\"\nbase_url = \"{base_url}\"\napi_key_env = \"KITH_TEST_RELOAD_KEY_424242\"\ndefault_model = \"deepseek-flash\"\n"
        ),
    )
    .unwrap();
    // Started without a key: the registry is unconfigured.
    let registry = kithd::load_provider_registry(temp.path()).unwrap();
    assert_eq!(registry.default_spec(), "unconfigured/unconfigured");
    let handle = StoreHandle::spawn(Store::open_in_memory().unwrap()).unwrap();
    let mut cfg = SessionManagerConfig::with_providers(registry).without_model_titles();
    cfg.data_layout = Some(kith_store::layout::DataLayout::new(temp.path()));
    cfg.default_cwd = work;
    let sessions = SessionManager::new(handle, cfg);
    let app = api_router_with_auth(AppState::new(sessions.clone()), AuthConfig::local("test-token"));

    let (status, created) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let sid = created["id"].as_str().unwrap().to_owned();
    assert_eq!(created["model"], json!({"provider":"unconfigured","model":"unconfigured"}));
    // Load the live session while it is still unconfigured.
    send_json(&app, Method::GET, &format!("/v1/sessions/{sid}"), None, None).await;

    let (status, body) = send_json(
        &app,
        Method::PUT,
        "/v1/providers",
        Some(json!({"provider":"deepseek","model":"deepseek-flash","api_key":"reload-secret"})),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["default"], json!({"provider":"deepseek","model":"deepseek-flash"}));
    assert_eq!(sessions.default_model_spec(), "deepseek/deepseek-flash");

    // The session created before the key existed shows and uses the new default.
    let (status, list) = send_json(&app, Method::GET, "/v1/sessions", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["sessions"][0]["model"], json!({"provider":"deepseek","model":"deepseek-flash"}), "{list}");
    let (_, snap) = send_json(&app, Method::GET, &format!("/v1/sessions/{sid}"), None, None).await;
    assert_eq!(snap["model"], json!({"provider":"deepseek","model":"deepseek-flash"}), "{snap}");

    let (status, _) =
        send_json(&app, Method::POST, &format!("/v1/sessions/{sid}/messages"), Some(json!({"text": "hi"})), None).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    sessions.wait_idle(&SessionId::new(sid.clone())).await;
    let (_, snap) = send_json(&app, Method::GET, &format!("/v1/sessions/{sid}"), None, None).await;
    let texts: Vec<String> = snap["messages"].as_array().unwrap().iter().map(|m| m.to_string()).collect();
    assert!(texts.iter().any(|t| t.contains("hello")), "{snap}");
    assert!(requests.lock().unwrap().iter().any(|m| m == "deepseek-flash"), "{:?}", requests.lock().unwrap());

    // A session created after saving uses the configured default too.
    let (status, created) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["model"], json!({"provider":"deepseek","model":"deepseek-flash"}));
}

#[tokio::test]
async fn remote_diff_uses_content_captured_before_overwrite() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("read-1", "read", json!({"path":"note.txt"})),
        FakeOutcome::tool("tc-1", "write", json!({"path":"note.txt","content":"after"})),
        FakeOutcome::text("done"),
    ])));
    let app = env.app();
    let file = env.work.join("note.txt");
    std::fs::write(&file, "before").unwrap();
    let (_, created) =
        send_json(&app, Method::POST, "/v1/sessions", Some(json!({"permission_mode":"ask"})), None).await;
    let session: CreateSessionResponse = serde_json::from_value(created).unwrap();
    let id = session.id;
    let _ = send_json(&app, Method::POST, &format!("/v1/sessions/{id}/messages"), Some(json!({"text":"write"})), None)
        .await;
    let pid = wait_for_pending_permission(&app, id.as_str(), None).await;
    let _ = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{id}/permissions/{pid}"),
        Some(serde_json::to_value(PermissionReply::AllowOnce).unwrap()),
        None,
    )
    .await;
    env.sessions.wait_idle(&id).await;
    assert_eq!(std::fs::read_to_string(file).unwrap(), "after");
    let (_, result) =
        send_json(&app, Method::POST, "/v1/browse", Some(json!({"kind":"before","session":id,"tool":"tc-1"})), None)
            .await;
    assert_eq!(result["text"], "before");
}

#[tokio::test]
async fn git_status_uses_the_authenticated_sessions_worktree() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![])));
    let app = env.app();
    let repo = env.work.join("repo");
    std::fs::create_dir(&repo).unwrap();
    let (_, session) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({"cwd":repo})), None).await;
    let url = format!("/v1/sessions/{}/git-status", session["id"].as_str().unwrap());
    assert_eq!(send_json(&app, Method::GET, &url, None, Some(false)).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(send_json(&app, Method::GET, &url, None, None).await, (StatusCode::OK, Value::Null));
    assert!(
        std::process::Command::new("git").current_dir(&repo).args(["init", "-b", "topic"]).status().unwrap().success()
    );
    std::fs::write(repo.join("测试 file"), "new").unwrap();
    let (status, body) = send_json(&app, Method::GET, &url, None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({
            "branch": "topic",
            "changes": [{
                "path": "测试 file",
                "status": "??",
                "staged_additions": null,
                "staged_deletions": null,
                "additions": 1,
                "deletions": 0
            }]
        })
    );
}

#[tokio::test]
async fn project_git_status_reads_registered_project_branch() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![])));
    let app = env.app();
    let repo = env.work.join("draft-repo");
    std::fs::create_dir(&repo).unwrap();
    let (status, project) = send_json(&app, Method::POST, "/v1/projects", Some(json!({"path": repo})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let url = format!("/v1/projects/{}/git-status", project["id"].as_str().unwrap());
    assert_eq!(send_json(&app, Method::GET, &url, None, Some(false)).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(send_json(&app, Method::GET, &url, None, None).await, (StatusCode::OK, Value::Null));
    assert_eq!(
        send_json(&app, Method::GET, "/v1/projects/missing/git-status", None, None).await.0,
        StatusCode::NOT_FOUND
    );
    assert!(
        std::process::Command::new("git")
            .current_dir(&repo)
            .args(["init", "-b", "feature"])
            .status()
            .unwrap()
            .success()
    );
    let (status, body) = send_json(&app, Method::GET, &url, None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["branch"], "feature");
}

#[tokio::test]
async fn desktop_browses_authenticated_server_files_within_session() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![])));
    let app = env.app();
    let repo = env.work.join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/main.rs"), "from A").unwrap();
    std::fs::write(repo.join(".gitignore"), "target\n").unwrap();
    std::fs::create_dir(repo.join("target")).unwrap();
    let folders = json!({"kind":"folders", "path":env.work});
    let (status, _) = send_json(&app, Method::POST, "/v1/browse", Some(folders.clone()), Some(false)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (_, dirs) = send_json(&app, Method::POST, "/v1/browse", Some(folders), None).await;
    assert_eq!(dirs["entries"][0]["name"], "repo");
    let (_, session) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({"cwd":repo})), None).await;
    let request = |kind: &str, path: &str| Some(json!({"kind":kind,"session":session["id"],"path":path}));
    let (_, tree) = send_json(&app, Method::POST, "/v1/browse", request("tree", ""), None).await;
    assert_eq!(tree["entries"][0]["name"], "src");
    // Ignored entries are listed and stamped; the client filters them.
    let target = tree["entries"].as_array().unwrap().iter().find(|e| e["name"] == "target").expect("target listed");
    assert_eq!(target["ignored"], json!(true));
    let (_, file) = send_json(&app, Method::POST, "/v1/browse", request("preview", "src/main.rs"), None).await;
    assert_eq!(file["text"], "from A");
    let (status, _) = send_json(&app, Method::POST, "/v1/browse", request("preview", "../outside"), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn post_projects_registers_git_root_once_and_rejects_bad_paths() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![])));
    let app = env.app();
    let repo = env.work.join("repo");
    std::fs::create_dir_all(repo.join("nested")).unwrap();
    let init = std::process::Command::new("git").arg("-C").arg(&repo).args(["init", "-q"]).output().unwrap();
    assert!(init.status.success());
    let root = repo.canonicalize().unwrap();

    let body = json!({"path": repo.join("nested").to_str().unwrap()});
    let (status, _) = send_json(&app, Method::POST, "/v1/projects", Some(body.clone()), Some(false)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, created) = send_json(&app, Method::POST, "/v1/projects", Some(body), None).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["root_path"], root.to_str().unwrap());
    assert_eq!(created["name"], "repo");

    let (status, again) =
        send_json(&app, Method::POST, "/v1/projects", Some(json!({"path": root.to_str().unwrap()})), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["id"], created["id"]);

    let (_, body) = send_json(&app, Method::GET, "/v1/projects", None, None).await;
    let list: ListProjectsResponse = serde_json::from_value(body).unwrap();
    assert_eq!(list.projects.len(), 1);

    for bad in ["", "relative/dir", env.work.join("missing").to_str().unwrap()] {
        let (status, _) = send_json(&app, Method::POST, "/v1/projects", Some(json!({"path": bad})), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    }
}

#[tokio::test]
async fn image_messages_are_validated_and_persisted() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![FakeOutcome::text("seen")])));
    let app = env.app();
    let (_, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), None).await;
    let session: CreateSessionResponse = serde_json::from_value(body).unwrap();
    let path = format!("/v1/sessions/{}/messages", session.id);

    let image = json!({"media_type": "image/png", "data": "iVBORw0KGgo=", "name": "shot.png"});
    let (status, _) = send_json(&app, Method::POST, &path, Some(json!({"text": "", "images": []})), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = send_json(
        &app,
        Method::POST,
        &path,
        Some(json!({"text": "", "images": [{"media_type": "image/svg+xml", "data": "AAAA"}]})),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = send_json(
        &app,
        Method::POST,
        &path,
        Some(json!({"text": "", "images": [{"media_type": "image/png", "data": "not base64!"}]})),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) =
        send_json(&app, Method::POST, &path, Some(json!({"text": "", "images": vec![image.clone(); 5]})), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = send_json(&app, Method::POST, &path, Some(json!({"text": "", "images": [image]})), None).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    env.sessions.wait_idle(&session.id).await;
    let (_, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", session.id), None, None).await;
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    let user = snap.messages.iter().find(|message| message.role == kith_protocol::message::Role::User).unwrap();
    assert!(matches!(
        &user.content[0],
        ContentBlock::Image { media_type, data, name }
            if media_type == "image/png" && data == "iVBORw0KGgo=" && name.as_deref() == Some("shot.png")
    ));
}

#[tokio::test]
async fn delete_project_removes_project_sessions_rules_and_keeps_disk_files() {
    use kith_protocol::memory::{MemoryRecord, MemoryScope, MemorySource, MemoryStatus};
    use kith_store::memory_repo::MemoryRepository;

    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![])));
    let app = env.app();
    let keep_file = env.work.join("keep.txt");
    std::fs::write(&keep_file, "do not delete").unwrap();

    // Create one project-bound session and one unassigned session.
    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({"cwd": env.work})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let project_session: CreateSessionResponse = serde_json::from_value(body).unwrap();
    let project_id = project_session.project_id.clone().unwrap();

    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let unassigned_session: CreateSessionResponse = serde_json::from_value(body).unwrap();

    // Add a project permission rule and a project memory.
    let (status, _) = send_json(
        &app,
        Method::POST,
        "/v1/rules",
        Some(json!({"scope": "project", "scope_id": project_id, "effect": "allow", "action": "fs.write", "resource": "**"})),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let pid_for_mem = project_id.clone();
    env.sessions
        .store()
        .call(move |store| {
            MemoryRepository::new(&store.conn).insert(&MemoryRecord {
                id: "mem-proj-del".into(),
                scope: MemoryScope::Project,
                project_id: Some(pid_for_mem),
                content: "project memory".into(),
                tags: vec![],
                source: MemorySource::User,
                status: MemoryStatus::Active,
                source_session_id: None,
                source_entry_id: None,
                source_note: None,
                created_at: 1,
                updated_at: 1,
            })
        })
        .await
        .unwrap();

    // Deleting the project returns 204 and cascades sessions, project rules, and project memories.
    let path = format!("/v1/projects/{project_id}");
    let (status, _) = send_json(&app, Method::DELETE, &path, None, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // Deleting again returns 404.
    let (status, _) = send_json(&app, Method::DELETE, &path, None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Project is gone, its session is gone, unassigned session and disk files remain intact.
    let (_, body) = send_json(&app, Method::GET, "/v1/projects", None, None).await;
    assert!(body["projects"].as_array().unwrap().is_empty());
    let (status, _) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", project_session.id), None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) =
        send_json(&app, Method::GET, &format!("/v1/sessions/{}", unassigned_session.id), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let (_, body) = send_json(&app, Method::GET, "/v1/rules", None, None).await;
    assert!(body["rules"].as_array().unwrap().is_empty());
    assert!(keep_file.exists());
}

#[tokio::test]
async fn web_search_registers_from_api_keys_toml_and_respects_toolset() {
    use kith_protocol::context::SessionContext;
    use kith_store::layout::DataLayout;

    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let work = tmp.path().join("work");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&work).unwrap();

    let key = "tvly-test-key-0123456789abcdef";
    std::fs::create_dir_all(home.join("credentials")).unwrap();
    std::fs::write(home.join(kith_paths::API_KEYS), format!("[keys]\nTAVILY_API_KEY = \"{key}\"\n")).unwrap();

    // Default toolset includes `web_fetch`, so `web_search` is registered and the key stays out of context.
    let store = Store::open_in_memory().unwrap();
    let handle = StoreHandle::spawn(store).unwrap();
    let mut cfg = SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![]))).without_model_titles();
    cfg.default_cwd = work.clone();
    cfg.data_layout = Some(DataLayout::new(home.clone()));
    let sessions = SessionManager::new(handle, cfg);
    let app = api_router_with_auth(AppState::new(sessions), AuthConfig::local("test-token"));

    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({"cwd": work})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();
    let (status, body) =
        send_json(&app, Method::GET, &format!("/v1/sessions/{}/context", created.id), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let context_json = body.to_string();
    assert!(!context_json.contains(key), "search API key leaked into session context");
    let ctx: SessionContext = serde_json::from_value(body).unwrap();
    assert!(ctx.tools.iter().any(|tool| tool.name == "web_search"), "expected web_search tool: {:?}", ctx.tools);

    // A custom toolset without `web_fetch` must not inject `web_search` even when a key exists.
    let store = Store::open_in_memory().unwrap();
    let handle = StoreHandle::spawn(store).unwrap();
    let mut cfg = SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![]))).without_model_titles();
    cfg.default_cwd = work.clone();
    cfg.data_layout = Some(DataLayout::new(home.clone()));
    cfg.tools = kith_tools::ToolRegistry::new();
    let sessions = SessionManager::new(handle, cfg);
    let app = api_router_with_auth(AppState::new(sessions), AuthConfig::local("test-token"));

    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({"cwd": work})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();
    let (status, body) =
        send_json(&app, Method::GET, &format!("/v1/sessions/{}/context", created.id), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let ctx: SessionContext = serde_json::from_value(body).unwrap();
    assert!(!ctx.tools.iter().any(|tool| tool.name == "web_search"));

    // Blank key leaves `web_search` unregistered when host env also has no `TAVILY_API_KEY`.
    if std::env::var("TAVILY_API_KEY").ok().is_none_or(|v| v.trim().is_empty()) {
        std::fs::create_dir_all(home.join("credentials")).unwrap();
        std::fs::write(home.join(kith_paths::API_KEYS), "[keys]\nTAVILY_API_KEY = \"   \"\n").unwrap();
        let store = Store::open_in_memory().unwrap();
        let handle = StoreHandle::spawn(store).unwrap();
        let mut cfg = SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![]))).without_model_titles();
        cfg.default_cwd = work.clone();
        cfg.data_layout = Some(DataLayout::new(home));
        let sessions = SessionManager::new(handle, cfg);
        let app = api_router_with_auth(AppState::new(sessions), AuthConfig::local("test-token"));

        let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({"cwd": work})), None).await;
        assert_eq!(status, StatusCode::CREATED);
        let created: CreateSessionResponse = serde_json::from_value(body).unwrap();
        let (status, body) =
            send_json(&app, Method::GET, &format!("/v1/sessions/{}/context", created.id), None, None).await;
        assert_eq!(status, StatusCode::OK);
        let ctx: SessionContext = serde_json::from_value(body).unwrap();
        assert!(!ctx.tools.iter().any(|tool| tool.name == "web_search"));
    }
}

#[tokio::test]
async fn web_search_config_routes_save_and_clear_key_without_returning_secret() {
    use kith_store::layout::DataLayout;

    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();

    let store = Store::open_in_memory().unwrap();
    let handle = StoreHandle::spawn(store).unwrap();
    let mut cfg = SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![]))).without_model_titles();
    cfg.data_layout = Some(DataLayout::new(home.clone()));
    let sessions = SessionManager::new(handle, cfg);
    let app = api_router_with_auth(AppState::new(sessions), AuthConfig::local("test-token"));

    let (status, _) = send_json(&app, Method::GET, "/v1/search/config", None, Some(false)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, body) = send_json(&app, Method::GET, "/v1/search/config", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["has_stored_key"], false);

    let (status, _) = send_json(&app, Method::PUT, "/v1/search/config", Some(json!({"api_key": "   "})), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let key = "tvly-route-secret-0123456789abcd";
    let (status, body) = send_json(&app, Method::PUT, "/v1/search/config", Some(json!({"api_key": key})), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["has_stored_key"], true);
    assert!(!body.to_string().contains(key), "response must never echo the API key");
    let raw_keys = std::fs::read_to_string(home.join(kith_paths::API_KEYS)).unwrap();
    assert!(raw_keys.contains("TAVILY_API_KEY"));

    let (status, body) =
        send_json(&app, Method::PUT, "/v1/search/config", Some(json!({"clear_api_key": true})), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["has_stored_key"], false);
    let raw_keys = std::fs::read_to_string(home.join(kith_paths::API_KEYS)).unwrap();
    assert!(!raw_keys.contains("TAVILY_API_KEY"));
}

#[tokio::test]
async fn patch_session_pinned_orders_first_clears_on_archive_and_rejects_archived() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![])));
    let app = env.app();

    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let first: CreateSessionResponse = serde_json::from_value(body).unwrap();

    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let second: CreateSessionResponse = serde_json::from_value(body).unwrap();

    let (status, _) =
        send_json(&app, Method::PATCH, &format!("/v1/sessions/{}", first.id), Some(json!({ "pinned": true })), None)
            .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, body) = send_json(&app, Method::GET, "/v1/sessions", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let listed: ListSessionsResponse = serde_json::from_value(body).unwrap();
    assert_eq!(listed.sessions[0].id, first.id);
    assert!(listed.sessions[0].pinned_at.is_some());
    assert_eq!(listed.sessions[1].id, second.id);
    assert_eq!(listed.sessions[1].pinned_at, None);

    // Archiving clears pinned_at, and pinning an archived session returns 409.
    let (status, _) =
        send_json(&app, Method::PATCH, &format!("/v1/sessions/{}", first.id), Some(json!({ "archived": true })), None)
            .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, body) = send_json(&app, Method::GET, "/v1/sessions?include_archived=true", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let listed: ListSessionsResponse = serde_json::from_value(body).unwrap();
    let archived = listed.sessions.iter().find(|s| s.id == first.id).unwrap();
    assert!(archived.archived_at.is_some());
    assert_eq!(archived.pinned_at, None);

    let (status, _) =
        send_json(&app, Method::PATCH, &format!("/v1/sessions/{}", first.id), Some(json!({ "pinned": true })), None)
            .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn patch_project_pinned_sets_clears_and_orders_pinned_first() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![])));
    let app = env.app();
    let dir_a = tempfile::tempdir().unwrap();
    let dir_b = tempfile::tempdir().unwrap();

    let (status, body) =
        send_json(&app, Method::POST, "/v1/projects", Some(json!({ "path": dir_a.path() })), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let project_a: kith_protocol::model::Project = serde_json::from_value(body).unwrap();

    let (status, body) =
        send_json(&app, Method::POST, "/v1/projects", Some(json!({ "path": dir_b.path() })), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let project_b: kith_protocol::model::Project = serde_json::from_value(body).unwrap();

    let (status, body) = send_json(
        &app,
        Method::PATCH,
        &format!("/v1/projects/{}", project_a.id),
        Some(json!({ "pinned": true })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let pinned_a: kith_protocol::model::Project = serde_json::from_value(body).unwrap();
    assert!(pinned_a.pinned_at.is_some());
    assert_eq!(pinned_a.last_used_at, project_a.last_used_at);

    let (status, body) = send_json(&app, Method::GET, "/v1/projects", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let listed: ListProjectsResponse = serde_json::from_value(body).unwrap();
    assert_eq!(listed.projects[0].id, project_a.id);
    assert!(listed.projects[0].pinned_at.is_some());
    assert_eq!(listed.projects[1].id, project_b.id);
    assert_eq!(listed.projects[1].pinned_at, None);

    let (status, body) = send_json(
        &app,
        Method::PATCH,
        &format!("/v1/projects/{}", project_a.id),
        Some(json!({ "pinned": false })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let unpinned_a: kith_protocol::model::Project = serde_json::from_value(body).unwrap();
    assert_eq!(unpinned_a.pinned_at, None);
    assert_eq!(unpinned_a.last_used_at, project_a.last_used_at);
}
