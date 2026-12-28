//! K-179 / K-213: background shell jobs and subagent tasks over HTTP.
//!
//! Uses `PermissionMode::Beast` so the shell call runs without a prompt.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use kith_core::provider::{FakeOutcome, FakeProvider, Provider};
use kith_protocol::event::{ShellJobList, ShellJobStatus, SubagentTaskList};
use kith_store::{Store, StoreHandle};
use kithd::auth::AuthConfig;
use kithd::routes::{AppState, CreateSessionResponse, api_router_with_auth};
use kithd::session::{SessionManager, SessionManagerConfig, SessionSnapshot};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

struct Env {
    sessions: SessionManager,
    _tmp: tempfile::TempDir,
}

impl Env {
    fn new(provider: Arc<dyn Provider>) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let handle = StoreHandle::spawn(store).unwrap();
        let mut cfg = SessionManagerConfig::new(provider).without_model_titles();
        cfg.default_cwd = tmp.path().to_path_buf();
        let sessions = SessionManager::new(handle, cfg);
        Self { sessions, _tmp: tmp }
    }

    fn app(&self) -> Router {
        api_router_with_auth(AppState::new(self.sessions.clone()), AuthConfig::local("test-token"))
    }
}

async fn call(app: &Router, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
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
    let json = serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()));
    (status, json)
}

async fn create_session(app: &Router) -> CreateSessionResponse {
    let (status, body) = call(app, Method::POST, "/v1/sessions", Some(json!({"permission_mode": "beast"}))).await;
    assert_eq!(status, StatusCode::CREATED);
    serde_json::from_value(body).unwrap()
}

async fn send(app: &Router, id: &str, text: &str) {
    let (status, _) =
        call(app, Method::POST, &format!("/v1/sessions/{id}/messages"), Some(json!({"text": text}))).await;
    assert_eq!(status, StatusCode::ACCEPTED);
}

#[cfg(unix)]
#[tokio::test]
async fn background_shell_job_is_listed_in_snapshot_and_routes_and_can_be_stopped() {
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("s1", "shell", json!({"command": "echo job-output; sleep 30", "background": true})),
        FakeOutcome::text("started the watcher"),
    ]));
    let env = Env::new(provider);
    let app = env.app();
    let created = create_session(&app).await;

    send(&app, created.id.as_str(), "start it").await;
    env.sessions.wait_idle(&created.id).await;

    let (status, body) = call(&app, Method::GET, &format!("/v1/sessions/{}/jobs", created.id), None).await;
    assert_eq!(status, StatusCode::OK);
    let list: ShellJobList = serde_json::from_value(body).unwrap();
    assert_eq!(list.jobs.len(), 1);
    assert_eq!(list.jobs[0].job.id, "job-1");
    assert_eq!(list.jobs[0].job.status, ShellJobStatus::Running);
    assert!(list.jobs[0].output.contains("job-output"), "{}", list.jobs[0].output);

    let (status, body) = call(&app, Method::GET, &format!("/v1/sessions/{}", created.id), None).await;
    assert_eq!(status, StatusCode::OK);
    let snap: SessionSnapshot = serde_json::from_value(body).unwrap();
    assert_eq!(snap.shell_jobs.len(), 1);
    assert_eq!(snap.shell_jobs[0].job.id, "job-1");

    let (status, body) = call(&app, Method::POST, &format!("/v1/sessions/{}/jobs/job-1/stop", created.id), None).await;
    assert_eq!(status, StatusCode::OK);
    let stopped: kith_protocol::event::ShellJob = serde_json::from_value(body).unwrap();
    assert_eq!(stopped.status, ShellJobStatus::Stopped);

    let (status, body) = call(&app, Method::GET, &format!("/v1/sessions/{}/jobs", created.id), None).await;
    assert_eq!(status, StatusCode::OK);
    let list: ShellJobList = serde_json::from_value(body).unwrap();
    assert_eq!(list.jobs[0].job.status, ShellJobStatus::Stopped);

    // Unknown job id is a 404.
    let (status, _) = call(&app, Method::POST, &format!("/v1/sessions/{}/jobs/job-9/stop", created.id), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[cfg(unix)]
#[tokio::test]
async fn foreground_timeout_promotes_to_a_listed_job() {
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("s1", "shell", json!({"command": "echo early; sleep 0.5; echo late", "timeout_ms": 100})),
        FakeOutcome::text("moved it to the background"),
        FakeOutcome::tool("s2", "shell_job", json!({"job_id": "job-1", "action": "status"})),
        FakeOutcome::text("checked"),
    ]));
    let env = Env::new(provider);
    let app = env.app();
    let created = create_session(&app).await;

    send(&app, created.id.as_str(), "timeout").await;
    env.sessions.wait_idle(&created.id).await;

    let (status, body) = call(&app, Method::GET, &format!("/v1/sessions/{}/jobs", created.id), None).await;
    assert_eq!(status, StatusCode::OK);
    let list: ShellJobList = serde_json::from_value(body).unwrap();
    assert_eq!(list.jobs.len(), 1);
    assert!(list.jobs[0].job.backgrounded);
    assert!(list.jobs[0].output.contains("early") || list.jobs[0].output.contains("late"), "{}", list.jobs[0].output);

    tokio::time::sleep(Duration::from_millis(700)).await;
    let (_, body) = call(&app, Method::GET, &format!("/v1/sessions/{}/jobs", created.id), None).await;
    let list: ShellJobList = serde_json::from_value(body).unwrap();
    let job = &list.jobs[0].job;
    assert_eq!(job.status, ShellJobStatus::Completed, "{job:?}");
    assert_eq!(job.exit_code, Some(0));
    assert!(list.jobs[0].output.contains("late"), "{}", list.jobs[0].output);
}

#[cfg(unix)]
#[tokio::test]
async fn subagent_tasks_are_listed_and_can_be_stopped_individually() {
    // A slow provider so the subagent is still running when the owner stops it.
    struct SlowProvider {
        fake: FakeProvider,
    }
    #[async_trait::async_trait]
    impl Provider for SlowProvider {
        fn id(&self) -> &str {
            "slow"
        }
        fn models(&self) -> Vec<kith_core::provider::ModelInfo> {
            vec![]
        }
        async fn stream(
            &self,
            req: kith_core::provider::ChatRequest,
        ) -> Result<kith_core::provider::ProviderStream, kith_core::provider::ProviderError> {
            let stream = self.fake.stream(req).await?;
            use futures::StreamExt as _;
            Ok(Box::pin(stream.then(|item| async move {
                tokio::time::sleep(Duration::from_millis(20)).await;
                item
            })))
        }
    }
    let provider = Arc::new(SlowProvider {
        fake: FakeProvider::new(vec![
            // Parent delegates.
            FakeOutcome::tool("t1", "task", json!({"agent": "general", "prompt": "do slow work"})),
            // The child spends a long turn: many text deltas keep it running for ~1s.
            FakeOutcome::Stream(
                (0..50)
                    .map(|_| Ok(kith_core::provider::ProviderEvent::TextDelta("x".into())))
                    .chain(std::iter::once(Ok(kith_core::provider::ProviderEvent::Done(
                        kith_core::provider::ProviderStop::EndTurn,
                    ))))
                    .collect(),
            ),
            FakeOutcome::text("parent done"),
        ]),
    });
    let env = Env::new(provider);
    let app = env.app();
    let created = create_session(&app).await;

    send(&app, created.id.as_str(), "delegate it").await;

    // Wait for the subagent to show up as running.
    let mut found = None;
    for _ in 0..200 {
        let (status, body) = call(&app, Method::GET, &format!("/v1/sessions/{}/subagents", created.id), None).await;
        assert_eq!(status, StatusCode::OK);
        let list: SubagentTaskList = serde_json::from_value(body).unwrap();
        if let Some(task) = list.tasks.first() {
            found = Some(task.child.clone());
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let child = found.expect("subagent task never became visible");

    // Its detail is readable while it runs.
    let (status, body) = call(&app, Method::GET, &format!("/v1/sessions/{}/subagents/{child}", created.id), None).await;
    assert_eq!(status, StatusCode::OK);
    let detail: kith_protocol::event::SubagentDetail = serde_json::from_value(body).unwrap();
    assert_eq!(detail.parent, created.id);
    assert_eq!(detail.task, "do slow work");

    // Stopping it ends the child turn without failing the parent.
    let (status, body) =
        call(&app, Method::POST, &format!("/v1/sessions/{}/subagents/{child}/stop", created.id), None).await;
    assert_eq!(status, StatusCode::OK);
    let stopped: kith_protocol::event::SubagentStopResult = serde_json::from_value(body).unwrap();
    assert!(stopped.stopped);

    env.sessions.wait_idle(&created.id).await;
    // The subagent is no longer listed as running.
    let (_, body) = call(&app, Method::GET, &format!("/v1/sessions/{}/subagents", created.id), None).await;
    let list: SubagentTaskList = serde_json::from_value(body).unwrap();
    assert!(list.tasks.is_empty(), "{list:?}");
    // Its detail now says it was interrupted.
    let (_, body) = call(&app, Method::GET, &format!("/v1/sessions/{}/subagents/{child}", created.id), None).await;
    let detail: kith_protocol::event::SubagentDetail = serde_json::from_value(body).unwrap();
    assert_eq!(detail.stop_reason, Some(kith_protocol::event::StopReason::Interrupted));

    // A child that belongs to no session is 404.
    let (status, _) = call(&app, Method::GET, &format!("/v1/sessions/{}/subagents/sub-nope", created.id), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
