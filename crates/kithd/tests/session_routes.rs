#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use kith_core::provider::{FakeOutcome, FakeProvider, Provider};
use kith_core::session::EntryKind;
use kith_protocol::ids::{ProfileId, SessionId, UserId, WorkspaceId};
use kith_protocol::message::{ContentBlock, Message};
use kith_protocol::model::{Principal, Role, WorkspaceKind};
use kith_protocol::permission::{PermissionMode, PermissionReply, RuleScope};
use kith_protocol::profile::{TEMPLATE_CODING, TEMPLATE_DAILY, template_by_id};
use kith_store::{SessionStatus, Store, StoreHandle};
use kithd::routes::{
    AppState, CreateSessionResponse, InterruptResponse, ListSessionsResponse, ResolvePermissionResponse,
    SendMessageResponse, SetModeResponse, api_router,
};
use kithd::session::{SendDisposition, SessionManager, SessionManagerConfig, SessionSnapshot};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

struct RouteTestEnv {
    sessions: SessionManager,
    admin_coding: Principal,
    admin_daily_profile: ProfileId,
    member: Principal,
    work: std::path::PathBuf,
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
        store.conn.execute("INSERT INTO users(id, workspace_id, display_name, role, created_at) VALUES (?1, ?2, 'Member', 'member', 100)", [member_uid.as_str(), ws.as_str()]).unwrap();
        store
            .create_profile(&boot, &member_uid, &member_pid, "daily", &template_by_id(TEMPLATE_DAILY).unwrap(), 100)
            .unwrap();

        let admin_coding = store.principal(&ws, &admin_uid, &admin_coding_pid).unwrap();
        let member = store.principal(&ws, &member_uid, &member_pid).unwrap();
        let handle = StoreHandle::spawn(store).unwrap();

        let work = tmp.path().to_path_buf();
        let mut cfg = SessionManagerConfig::new(provider);
        cfg.default_cwd = work.clone();
        let sessions = SessionManager::new(handle, cfg);

        Self { sessions, admin_coding, admin_daily_profile: admin_daily_pid, member, work, _tmp: tmp }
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
    assert_eq!(created.model.as_deref(), Some("fake/custom-model"));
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

async fn wait_for_pending_permission(
    app: &Router,
    session_id: &str,
    principal: Option<Principal>,
) -> kith_protocol::ids::PermissionRequestId {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let (status, body) =
                send_json(app, Method::GET, &format!("/v1/sessions/{session_id}"), None, principal.clone()).await;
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
    let app = env.app_with_default(env.admin_coding.clone());

    let (status, body) =
        send_json(&app, Method::POST, "/v1/sessions", Some(json!({ "permission_mode": "manual" })), None).await;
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
async fn interrupt_cancels_waiting_approval_and_rejects_member_workspace_rule() {
    let tmp_out = tempfile::tempdir().unwrap();
    let target = tmp_out.path().join("cancelled.txt");
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("tc-1", "write", json!({ "path": target.to_string_lossy(), "content": "nope" })),
        FakeOutcome::text("unused"),
    ]));
    let env = RouteTestEnv::new(provider);
    let app = env.app_strict_auth();

    let (status, body) = send_json(
        &app,
        Method::POST,
        "/v1/sessions",
        Some(json!({ "permission_mode": "manual" })),
        Some(env.member.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();

    let (status, _) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/messages", created.id),
        Some(json!({ "text": "write cancelled" })),
        Some(env.member.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);

    let pid = wait_for_pending_permission(&app, created.id.as_str(), Some(env.member.clone())).await;

    // Non-admin member cannot grant a workspace-level AllowAlways rule.
    let (status, body) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/permissions/{pid}", created.id),
        Some(
            serde_json::to_value(PermissionReply::AllowAlways {
                rule_scope: RuleScope::Workspace,
                pattern: "*".into(),
            })
            .unwrap(),
        ),
        Some(env.member.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");

    // Interrupt cancels the pending approval wait.
    let (status, body) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/interrupt", created.id),
        None,
        Some(env.member.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let int_resp: InterruptResponse = serde_json::from_value(body).unwrap();
    assert!(int_resp.interrupted);

    env.sessions.wait_idle(&created.id).await;
    assert!(!target.exists());

    let (status, body) =
        send_json(&app, Method::GET, &format!("/v1/sessions/{}", created.id), None, Some(env.member.clone())).await;
    assert_eq!(status, StatusCode::OK);
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(snap.status, SessionStatus::Interrupted);
    assert!(snap.pending_permissions.is_empty());

    // Interrupting an idle session succeeds with `interrupted: false`.
    let (status, body) = send_json(
        &app,
        Method::POST,
        &format!("/v1/sessions/{}/interrupt", created.id),
        None,
        Some(env.member.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let int_resp: InterruptResponse = serde_json::from_value(body).unwrap();
    assert!(!int_resp.interrupted);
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
    let app = env.app_with_default(env.admin_coding.clone());

    let (_, body) =
        send_json(&app, Method::POST, "/v1/sessions", Some(json!({ "permission_mode": "manual" })), None).await;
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
    let principal = store.call(kithd::auth::ensure_personal_principal).await.unwrap();

    let p_primary = Arc::new(FakeProvider::new(vec![FakeOutcome::text("from-primary")]));
    let p_secondary = Arc::new(FakeProvider::new(vec![FakeOutcome::text("from-secondary")]));
    let registry = kith_core::provider::ProviderRegistry::single(Arc::clone(&p_primary) as Arc<dyn Provider>, "m1")
        .with_provider("secondary", Arc::clone(&p_secondary) as Arc<dyn Provider>);

    let mut cfg = SessionManagerConfig::with_providers(registry);
    cfg.default_cwd = tmp.path().to_path_buf();
    let sessions = SessionManager::new(store, cfg);
    let app = api_router(AppState::new(sessions.clone()).with_default_principal(principal));

    // Unknown provider -> 400 Bad Request.
    let (status, body) =
        send_json(&app, Method::POST, "/v1/sessions", Some(json!({ "model": "missing/m1" })), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");

    // Explicitly selecting `secondary/m2` routes the turn to `p_secondary` with bare model `m2`.
    let (status, body) =
        send_json(&app, Method::POST, "/v1/sessions", Some(json!({ "model": "secondary/m2" })), None).await;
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
}

#[tokio::test]
async fn list_sessions_filters_by_owner_and_profile() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![])));
    let app = env.app_strict_auth();

    // Admin creates two sessions on two different profiles; member creates one session.
    let (_, b1) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), Some(env.admin_coding.clone())).await;
    let s1: CreateSessionResponse = serde_json::from_value(b1).unwrap();

    let (_, b2) = send_json(
        &app,
        Method::POST,
        "/v1/sessions",
        Some(json!({ "profile_id": env.admin_daily_profile })),
        Some(env.admin_coding.clone()),
    )
    .await;
    let s2: CreateSessionResponse = serde_json::from_value(b2).unwrap();

    let (_, b3) = send_json(&app, Method::POST, "/v1/sessions", Some(json!({})), Some(env.member.clone())).await;
    let s3: CreateSessionResponse = serde_json::from_value(b3).unwrap();

    // Admin lists all own sessions (sees s1 and s2, never member's s3).
    let (status, body) = send_json(&app, Method::GET, "/v1/sessions", None, Some(env.admin_coding.clone())).await;
    assert_eq!(status, StatusCode::OK);
    let list: ListSessionsResponse = serde_json::from_value(body).unwrap();
    let ids: Vec<_> = list.sessions.iter().map(|s| &s.id).collect();
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&&s1.id));
    assert!(ids.contains(&&s2.id));
    assert!(!ids.contains(&&s3.id));

    // Profile filter narrows down to the requested profile.
    let (status, body) = send_json(
        &app,
        Method::GET,
        &format!("/v1/sessions?profile_id={}", env.admin_daily_profile),
        None,
        Some(env.admin_coding.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let filtered: ListSessionsResponse = serde_json::from_value(body).unwrap();
    assert_eq!(filtered.sessions.len(), 1);
    assert_eq!(filtered.sessions[0].id, s2.id);

    // Member only sees their own session.
    let (status, body) = send_json(&app, Method::GET, "/v1/sessions", None, Some(env.member.clone())).await;
    assert_eq!(status, StatusCode::OK);
    let member_list: ListSessionsResponse = serde_json::from_value(body).unwrap();
    assert_eq!(member_list.sessions.len(), 1);
    assert_eq!(member_list.sessions[0].id, s3.id);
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
        let principal = store.call(kithd::auth::ensure_personal_principal).await.unwrap();
        let mut cfg = SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![FakeOutcome::text("reply-1")])));
        cfg.default_cwd = tmp.path().to_path_buf();
        let sessions = SessionManager::new(store.clone(), cfg);
        let app = api_router(AppState::new(sessions.clone()).with_default_principal(principal));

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
    let principal2 = store2.call(kithd::auth::ensure_personal_principal).await.unwrap();
    let provider2 = Arc::new(FakeProvider::new(vec![FakeOutcome::text("resumed-reply")]));
    let mut cfg2 = SessionManagerConfig::new(Arc::clone(&provider2) as Arc<dyn Provider>);
    cfg2.default_cwd = tmp.path().to_path_buf();
    let sessions2 = SessionManager::new(store2, cfg2);
    let app2 = api_router(AppState::new(sessions2.clone()).with_default_principal(principal2));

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
        ContentBlock::ToolResult { tool_use_id, content, is_error: true }
            if tool_use_id.as_str() == "tc-crash" && content == INTERRUPTED_TOOL_RESULT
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
    let app = env.app_with_default(env.admin_coding.clone());

    let (status, body) =
        send_json(&app, Method::POST, "/v1/sessions", Some(json!({ "permission_mode": "manual" })), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: CreateSessionResponse = serde_json::from_value(body).unwrap();
    assert_eq!(created.permission_mode, PermissionMode::Manual);

    let (status, body) = send_json(
        &app,
        Method::PUT,
        &format!("/v1/sessions/{}/mode", created.id),
        Some(json!({ "mode": "accept_edits" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let switched: SetModeResponse = serde_json::from_value(body).unwrap();
    assert_eq!(switched.permission_mode, PermissionMode::AcceptEdits);

    let (status, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", created.id), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(snap.permission_mode, PermissionMode::AcceptEdits);
    let leaf = snap.leaf_entry_id.clone().unwrap();
    let sid = created.id.clone();
    let leaf_for_load = leaf.clone();
    let entries = env.sessions.store().call(move |s| s.load_branch_entries(&sid, &leaf_for_load)).await.unwrap();
    assert!(entries.iter().any(|e| matches!(e.kind, EntryKind::ModeChange(PermissionMode::AcceptEdits))));

    // Setting the same mode again does not append another entry.
    let (status, _) = send_json(
        &app,
        Method::PUT,
        &format!("/v1/sessions/{}/mode", created.id),
        Some(json!({ "mode": "accept_edits" })),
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
        Some(json!({ "mode": "plan" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let switched: SetModeResponse = serde_json::from_value(body).unwrap();
    assert_eq!(switched.permission_mode, PermissionMode::Plan);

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

    assert!(!env.work.join("other.txt").exists());
    let (status, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{}", created.id), None, None).await;
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(status, StatusCode::OK);
    assert_eq!(snap.permission_mode, PermissionMode::Plan);
    assert!(snap.pending_permissions.is_empty());
    let results = tool_results(&snap.messages);
    assert!(
        results.iter().any(|(is_error, content)| *is_error && content.contains("plan mode is read-only")),
        "{results:?}"
    );

    let (status, body) = send_json(
        &app,
        Method::PUT,
        &format!("/v1/sessions/{}/mode", created.id),
        Some(json!({ "mode": "dont_ask" })),
        Some(env.member.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "not_found");
}

#[tokio::test]
async fn child_session_cannot_switch_to_a_looser_mode_than_its_parent() {
    let env = RouteTestEnv::new(Arc::new(FakeProvider::new(vec![])));
    let app = env.app_with_default(env.admin_coding.clone());

    let (status, body) =
        send_json(&app, Method::POST, "/v1/sessions", Some(json!({ "permission_mode": "accept_edits" })), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let parent: CreateSessionResponse = serde_json::from_value(body).unwrap();

    let child_id = SessionId::new("child-writer");
    let child_for_store = child_id.clone();
    let parent_id = parent.id.clone();
    let principal = env.admin_coding.clone();
    env.sessions
        .store()
        .call(move |s| {
            s.create_session(
                &principal,
                &child_for_store,
                None,
                None,
                PermissionMode::Auto,
                Some(&parent_id),
                Some("writer"),
                1,
            )
        })
        .await
        .unwrap();

    let (status, body) =
        send_json(&app, Method::PUT, &format!("/v1/sessions/{child_id}/mode"), Some(json!({ "mode": "auto" })), None)
            .await;
    assert_eq!(status, StatusCode::OK);
    let switched: SetModeResponse = serde_json::from_value(body).unwrap();
    assert_eq!(switched.permission_mode, PermissionMode::AcceptEdits);

    let (status, body) =
        send_json(&app, Method::PUT, &format!("/v1/sessions/{child_id}/mode"), Some(json!({ "mode": "plan" })), None)
            .await;
    assert_eq!(status, StatusCode::OK);
    let switched: SetModeResponse = serde_json::from_value(body).unwrap();
    assert_eq!(switched.permission_mode, PermissionMode::Plan);

    let (status, body) = send_json(&app, Method::GET, &format!("/v1/sessions/{child_id}"), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(snap.permission_mode, PermissionMode::Plan);
}

#[tokio::test]
async fn ask_user_question_can_be_answered_or_interrupted_via_http() {
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("q1", "ask_user", json!({ "question": "Pick target?", "options": ["macOS", "Linux"] })),
        FakeOutcome::text("Building for macOS."),
        FakeOutcome::tool("q2", "ask_user", json!({ "question": "Proceed?" })),
    ]));
    let env = RouteTestEnv::new(Arc::clone(&provider) as Arc<dyn Provider>);
    let app = env.app_with_default(env.admin_coding.clone());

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
