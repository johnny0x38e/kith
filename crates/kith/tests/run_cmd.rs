#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith::run::{RunOptions, execute_run};
use kith_client::{Endpoint, HttpSseTransport};
use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_protocol::permission::PermissionMode;
use kithd::auth::{AuthConfig, load_or_create_token};
use kithd::open_and_reconcile_store;
use kithd::routes::{AppState, api_router_with_auth};
use kithd::session::{SessionManager, SessionManagerConfig};
use serde_json::json;
use std::io::Cursor;
use std::sync::Arc;
use tokio::net::TcpListener;

struct TestDaemon {
    client: HttpSseTransport,
    work_dir: std::path::PathBuf,
    _tmp: tempfile::TempDir,
    handle: tokio::task::JoinHandle<()>,
}

impl Drop for TestDaemon {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl TestDaemon {
    async fn start(outcomes: Vec<FakeOutcome>) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let work_dir = tmp.path().join("work");
        std::fs::create_dir_all(&work_dir).unwrap();

        let store = open_and_reconcile_store(tmp.path()).unwrap();
        let token = load_or_create_token(tmp.path()).unwrap();

        let mut cfg = SessionManagerConfig::new(Arc::new(FakeProvider::new(outcomes)));
        cfg.default_cwd = work_dir.clone();
        let sessions = SessionManager::new(store, cfg);
        let app = api_router_with_auth(AppState::new(sessions), AuthConfig::local(token.clone()));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = HttpSseTransport::new(Endpoint { base_url: format!("http://{addr}"), token: Some(token) });
        Self { client, work_dir, _tmp: tmp, handle }
    }
}

#[tokio::test]
async fn kith_run_streams_answer_and_handles_localized_approval() {
    let daemon = TestDaemon::start(vec![
        FakeOutcome::tool("tc-1", "write", json!({ "path": "hello.txt", "content": "from-kith-run" })),
        FakeOutcome::text("Done writing hello.txt."),
    ])
    .await;

    let mut input = Cursor::new(b"a\n".to_vec());
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = execute_run(
        &daemon.client,
        RunOptions {
            prompt: "create hello.txt".into(),
            session: None,
            project: None,
            no_project: false,
            locale: None,
            model: None,
            cwd: Some(daemon.work_dir.to_string_lossy().into_owned()),
            mode: Some(PermissionMode::Ask),
            work_mode: None,
        },
        "zh-CN",
        &mut input,
        &mut out,
        &mut err,
    )
    .await
    .unwrap();

    assert_eq!(code, 0);
    assert_eq!(String::from_utf8(out).unwrap(), "Done writing hello.txt.\n");
    let stderr_text = String::from_utf8(err).unwrap();
    assert!(stderr_text.contains("需要你的许可"));
    assert!(stderr_text.contains("[工具] write"));
    assert_eq!(std::fs::read_to_string(daemon.work_dir.join("hello.txt")).unwrap(), "from-kith-run");
}

#[tokio::test]
async fn kith_run_returns_exit_code_2_when_user_denies_approval() {
    let daemon = TestDaemon::start(vec![
        FakeOutcome::tool("tc-1", "write", json!({ "path": "nope.txt", "content": "never" })),
        FakeOutcome::text("unused"),
    ])
    .await;

    let mut input = Cursor::new(b"d\n".to_vec());
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = execute_run(
        &daemon.client,
        RunOptions {
            prompt: "write nope.txt".into(),
            session: None,
            project: None,
            no_project: false,
            locale: None,
            model: None,
            cwd: Some(daemon.work_dir.to_string_lossy().into_owned()),
            mode: Some(PermissionMode::Ask),
            work_mode: None,
        },
        "en",
        &mut input,
        &mut out,
        &mut err,
    )
    .await
    .unwrap();

    assert_eq!(code, 2);
    assert!(!daemon.work_dir.join("nope.txt").exists());
    let stderr_text = String::from_utf8(err).unwrap();
    assert!(stderr_text.contains("Permission needed"));
    assert!(stderr_text.contains("Stopped: denied"));
}
