#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Work mode (K-158a): defaults, per-session switching, `work_mode_change` entries, the
//! `WorkModeChanged` event, the per-turn system prompt section, and the one-line switch note.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_core::session::EntryKind;
use kith_protocol::event::AgentEvent;
use kith_protocol::model::Project;
use kith_protocol::work_mode::WorkMode;
use kith_store::{Store, StoreHandle};
use kithd::auth::AuthConfig;
use kithd::routes::{AppState, CreateSessionResponse, ListSessionsResponse, SetWorkModeResponse, api_router_with_auth};
use kithd::session::{SessionManager, SessionManagerConfig, SessionSnapshot};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

struct Env {
    sessions: SessionManager,
    _tmp: tempfile::TempDir,
}

fn env(provider: Arc<FakeProvider>) -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let handle = StoreHandle::spawn(Store::open_in_memory().unwrap()).unwrap();
    let mut cfg = SessionManagerConfig::new(provider);
    cfg.default_cwd = tmp.path().to_path_buf();
    Env { sessions: SessionManager::new(handle, cfg), _tmp: tmp }
}

fn app(env: &Env) -> Router {
    api_router_with_auth(AppState::new(env.sessions.clone()), AuthConfig::local("test-token"))
}

async fn send_json(app: &Router, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri).header(header::AUTHORIZATION, "Bearer test-token");
    let body = match body {
        Some(v) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(serde_json::to_vec(&v).unwrap())
        }
        None => Body::empty(),
    };
    let resp = app.clone().oneshot(builder.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn mode_section(mode: WorkMode) -> Vec<String> {
    let key = match mode {
        WorkMode::Coding => "prompt-work-mode-coding",
        WorkMode::Office => "prompt-work-mode-office",
    };
    ["en", "zh-CN"].iter().map(|l| kith_i18n::I18n::global().t(l, key)).collect()
}

fn has_section(system: &str, mode: WorkMode) -> bool {
    mode_section(mode).iter().any(|s| system.contains(s.as_str()))
}

#[tokio::test]
async fn session_work_mode_switch_records_entry_event_prompt_and_note() {
    let provider = Arc::new(FakeProvider::new(vec![FakeOutcome::text("one"), FakeOutcome::text("two")]));
    let env = env(Arc::clone(&provider));
    let app = app(&env);

    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({}))).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();
    assert_eq!(created.work_mode, WorkMode::Coding);
    let sid = created.id.clone();

    send_json(&app, Method::POST, &format!("/v1/sessions/{sid}/messages"), Some(json!({ "text": "hi" }))).await;
    env.sessions.wait_idle(&sid).await;

    let (status, body) =
        send_json(&app, Method::PUT, &format!("/v1/sessions/{sid}/work-mode"), Some(json!({ "mode": "office" }))).await;
    assert_eq!(status, StatusCode::OK);
    let switched: SetWorkModeResponse = serde_json::from_value(body).unwrap();
    assert_eq!(switched.work_mode, WorkMode::Office);

    let (_, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{sid}"), None).await;
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(snap.work_mode, WorkMode::Office);
    let leaf = snap.leaf_entry_id.clone().unwrap();
    let sid_load = sid.clone();
    let entries = env.sessions.store().call(move |s| s.load_branch_entries(&sid_load, &leaf)).await.unwrap();
    assert!(entries.iter().any(|e| matches!(e.kind, EntryKind::WorkModeChange(WorkMode::Office))));

    let mut sub = env.sessions.subscribe(&sid, Some(0)).await.unwrap();
    let mut saw_event = false;
    while let Ok(Ok(env)) = tokio::time::timeout(Duration::from_millis(200), sub.recv()).await {
        if matches!(env.event, AgentEvent::WorkModeChanged { mode: WorkMode::Office }) {
            saw_event = true;
            break;
        }
    }
    assert!(saw_event, "WorkModeChanged must be persisted for replay");

    send_json(&app, Method::POST, &format!("/v1/sessions/{sid}/messages"), Some(json!({ "text": "next" }))).await;
    env.sessions.wait_idle(&sid).await;

    let requests = provider.requests();
    assert_eq!(requests.len(), 2);
    assert!(has_section(&requests[0].system, WorkMode::Coding));
    assert!(!has_section(&requests[0].system, WorkMode::Office));
    assert!(has_section(&requests[1].system, WorkMode::Office));
    assert!(!has_section(&requests[1].system, WorkMode::Coding));
    // The first turn has no switch note; the second has exactly one, right after the prompt.
    let notes = |msgs: &[kith_protocol::message::Message]| {
        msgs.iter().filter(|m| m.text().contains("coding") && m.text().contains("office")).count()
    };
    assert_eq!(notes(&requests[0].messages), 0);
    assert_eq!(notes(&requests[1].messages), 1);
    let last_user = requests[1].messages.iter().rposition(|m| m.text() == "next").unwrap();
    assert!(requests[1].messages[last_user + 1].text().contains("office"));
    // Every tool stays available in office mode (D2).
    let names: Vec<String> = requests[1].tools.iter().map(|t| t.name.clone()).collect();
    for tool in ["read", "write", "edit", "shell"] {
        assert!(names.iter().any(|n| n == tool), "{tool} missing in office mode");
    }

    let (_, body) = send_json(&app, Method::GET, "/v1/sessions", None).await;
    let list: ListSessionsResponse = serde_json::from_value(body).unwrap();
    assert_eq!(list.sessions[0].work_mode, WorkMode::Office);

    // Setting the same mode again is a no-op.
    let before = env.sessions.snapshot(&sid).await.unwrap().leaf_entry_id;
    send_json(&app, Method::PUT, &format!("/v1/sessions/{sid}/work-mode"), Some(json!({ "mode": "office" }))).await;
    assert_eq!(env.sessions.snapshot(&sid).await.unwrap().leaf_entry_id, before);
}

#[tokio::test]
async fn project_default_work_mode_applies_to_new_sessions() {
    let env = env(Arc::new(FakeProvider::new(vec![])));
    let app = app(&env);
    let (_, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({}))).await;
    let first: CreateSessionResponse = serde_json::from_value(body).unwrap();

    let (status, body) = send_json(
        &app,
        Method::PATCH,
        &format!("/v1/projects/{}", first.project_id),
        Some(json!({ "default_work_mode": "office" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let project: Project = serde_json::from_value(body).unwrap();
    assert_eq!(project.default_work_mode, WorkMode::Office);

    let (_, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({}))).await;
    let second: CreateSessionResponse = serde_json::from_value(body).unwrap();
    assert_eq!(second.work_mode, WorkMode::Office);
    let (_, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({ "work_mode": "coding" }))).await;
    let third: CreateSessionResponse = serde_json::from_value(body).unwrap();
    assert_eq!(third.work_mode, WorkMode::Coding);

    let (status, _) =
        send_json(&app, Method::PATCH, "/v1/projects/missing", Some(json!({ "default_work_mode": "office" }))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) =
        send_json(&app, Method::PATCH, &format!("/v1/projects/{}", first.project_id), Some(json!({}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn fresh_config_enables_sandbox_and_project_override_round_trips() {
    let env = env(Arc::new(FakeProvider::new(vec![FakeOutcome::text("ok")])));
    let app = app(&env);
    let (status, body) = send_json(&app, Method::GET, "/v1/config", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["sandbox"]["enabled"], json!(true));
    assert_eq!(body["sandbox"]["network"], json!("restricted"));

    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({}))).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();

    let (status, body) = send_json(
        &app,
        Method::PATCH,
        &format!("/v1/projects/{}", created.project_id),
        Some(json!({ "sandbox": "off" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let project: Project = serde_json::from_value(body).unwrap();
    assert_eq!(project.sandbox, Some(false));

    let (status, body) = send_json(
        &app,
        Method::PATCH,
        &format!("/v1/projects/{}", created.project_id),
        Some(json!({ "sandbox": "inherit" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let project: Project = serde_json::from_value(body).unwrap();
    assert_eq!(project.sandbox, None);
}
