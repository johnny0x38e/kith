#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use kith_core::provider::{FakeOutcome, FakeProvider, Provider};
use kith_protocol::ids::{ProfileId, UserId, WorkspaceId};
use kith_protocol::model::{Principal, Role, WorkspaceKind};
use kith_protocol::permission::PermissionMode;
use kith_protocol::profile::{TEMPLATE_CODING, TEMPLATE_DAILY, template_by_id};
use kith_store::{SessionStatus, Store, StoreHandle};
use kithd::routes::{AppState, CreateSessionResponse, SendMessageResponse, api_router};
use kithd::session::{SendDisposition, SessionManager, SessionManagerConfig, SessionSnapshot};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;

struct RouteTestEnv {
    sessions: SessionManager,
    admin_coding: Principal,
    admin_daily_profile: ProfileId,
    member: Principal,
    _tmp: tempfile::TempDir,
}

impl RouteTestEnv {
    fn new(provider: Arc<dyn Provider>) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let ws = WorkspaceId::new("w1");
        let admin_uid = UserId::new("u-admin");
        let member_uid = UserId::new("u-member");
        let admin_coding_pid = ProfileId::new("p-admin-coding");
        let admin_daily_pid = ProfileId::new("p-admin-daily");
        let member_pid = ProfileId::new("p-member-daily");

        store
            .create_workspace_with_admin(&ws, WorkspaceKind::Household, "Home", "en", &admin_uid, "Admin", 100)
            .unwrap();
        let boot = Principal {
            workspace_id: ws.clone(),
            user_id: admin_uid.clone(),
            profile_id: ProfileId::new("boot"),
            role: Role::Admin,
        };
        store
            .create_profile(
                &boot,
                &admin_uid,
                &admin_coding_pid,
                "coding",
                &template_by_id(TEMPLATE_CODING).unwrap(),
                100,
            )
            .unwrap();
        store
            .create_profile(&boot, &admin_uid, &admin_daily_pid, "daily", &template_by_id(TEMPLATE_DAILY).unwrap(), 100)
            .unwrap();
        store.create_user(&boot, &member_uid, "Member", Role::Member, 100).unwrap();
        store
            .create_profile(&boot, &member_uid, &member_pid, "daily", &template_by_id(TEMPLATE_DAILY).unwrap(), 100)
            .unwrap();

        let admin_coding = store.principal(&ws, &admin_uid, &admin_coding_pid).unwrap();
        let member = store.principal(&ws, &member_uid, &member_pid).unwrap();
        let handle = StoreHandle::spawn(store).unwrap();

        let mut cfg = SessionManagerConfig::new(provider);
        cfg.default_cwd = tmp.path().to_path_buf();
        let sessions = SessionManager::new(handle, cfg);

        Self { sessions, admin_coding, admin_daily_profile: admin_daily_pid, member, _tmp: tmp }
    }

    fn app_with_default(&self, principal: Principal) -> Router {
        api_router(AppState::new(self.sessions.clone()).with_default_principal(principal))
    }

    fn app_strict_auth(&self) -> Router {
        api_router(AppState::new(self.sessions.clone()))
    }
}

async fn send_json(
    app: &Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
    principal_ext: Option<Principal>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    let body = match body {
        Some(v) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(serde_json::to_vec(&v).unwrap())
        }
        None => Body::empty(),
    };
    let mut req = builder.body(body).unwrap();
    if let Some(p) = principal_ext {
        req.extensions_mut().insert(p);
    }
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()));
    (status, json)
}

#[tokio::test]
async fn create_session_send_message_202_and_get_snapshot() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![FakeOutcome::text("pong from fake")])));
    let app = env.app_with_default(env.admin_coding.clone());

    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();
    assert_eq!(created.profile_id, env.admin_coding.profile_id);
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
async fn create_session_honors_explicit_own_profile_and_rejects_foreign_profile() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![])));
    let app = env.app_with_default(env.admin_coding.clone());

    let (status, body) = send_json(
        &app,
        Method::POST,
        "/v1/sessions",
        Some(json!({
            "profile_id": env.admin_daily_profile,
            "model": "custom-model",
            "permission_mode": "plan",
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();
    assert_eq!(created.profile_id, env.admin_daily_profile);
    assert_eq!(created.model.as_deref(), Some("custom-model"));
    assert_eq!(created.permission_mode, PermissionMode::Plan);

    // Another user's profile id cannot be used to create a session.
    let (status, body) =
        send_json(&app, Method::POST, "/v1/sessions", Some(json!({ "profile_id": env.member.profile_id })), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "not_found");
}

#[tokio::test]
async fn errors_and_tenancy_isolation_return_expected_statuses() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![])));
    let app = env.app_strict_auth();

    // Missing principal -> 401.
    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");

    // Member creates a session via request extension principal.
    let (status, body) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), Some(env.member.clone())).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();

    // Admin cannot inspect or post to member's private session (404, no existence leak).
    let (status, body) =
        send_json(&app, Method::GET, &format!("/v1/sessions/{}", created.id), None, Some(env.admin_coding.clone()))
            .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "not_found");

    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({ "text": "hello" })),
        Some(env.admin_coding.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Empty message text -> 400.
    let (status, body) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({ "text": "   \n\t " })),
        Some(env.member.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");

    // Unknown session -> 404.
    let (status, _) = send_json(&app, Method::GET, "/v1/sessions/does-not-exist", None, Some(env.member.clone())).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn healthz_and_version_work_without_authentication() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![])));
    let app = env.app_strict_auth();

    let (status, body) = send_json(&app, Method::GET, "/healthz", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, Value::String("ok".into()));

    let (status, body) = send_json(&app, Method::GET, "/v1/version", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["name"], "kithd");
    assert_eq!(body["protocol"], kith_protocol::PROTOCOL_VERSION);
}
