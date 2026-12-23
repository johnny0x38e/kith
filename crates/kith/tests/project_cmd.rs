#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith_client::{CreateSessionOpts, Endpoint, HttpSseTransport};
use kith_core::provider::{FakeOutcome, FakeProvider};
use kithd::auth::{AuthConfig, load_or_create_token};
use kithd::open_and_reconcile_store;
use kithd::routes::{AppState, api_router_with_auth};
use kithd::session::{SessionManager, SessionManagerConfig};
use std::io::Write;
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use tokio::net::TcpListener;

async fn cli(url: &str, token: &str, args: &[&str], input: &str) -> Output {
    let url = url.to_owned();
    let token = token.to_owned();
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let input = input.to_owned();
    tokio::task::spawn_blocking(move || {
        let mut child = Command::new(env!("CARGO_BIN_EXE_kith"))
            .args(["--url", &url, "--token", &token, "--locale", "en"])
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        child.wait_with_output().unwrap()
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn project_list_run_and_chat_use_registered_project() {
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("project with spaces");
    std::fs::create_dir(&work).unwrap();
    let store = open_and_reconcile_store(tmp.path()).unwrap();
    let token = load_or_create_token(tmp.path()).unwrap();
    let mut cfg = SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![
        FakeOutcome::text("run answer"),
        FakeOutcome::text("chat answer"),
        FakeOutcome::text("office answer"),
    ])))
    .without_model_titles();
    cfg.data_layout = Some(kith_store::layout::DataLayout::new(tmp.path()));
    let sessions = SessionManager::new(store, cfg);
    let app = api_router_with_auth(AppState::new(sessions), AuthConfig::local(token.clone()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = HttpSseTransport::new(Endpoint { base_url: url.clone(), token: Some(token.clone()) });
    let initial = client
        .create_session(CreateSessionOpts {
            cwd: Some(work.to_string_lossy().into_owned()),
            ..CreateSessionOpts::default()
        })
        .await
        .unwrap();
    let id = initial.project_id.as_ref().unwrap().as_str();

    let list = cli(&url, &token, &["project", "list"], "").await;
    assert!(list.status.success());
    let list = String::from_utf8(list.stdout).unwrap();
    assert!(list.contains(id));
    assert!(list.contains(work.canonicalize().unwrap().to_str().unwrap()));

    let run = cli(&url, &token, &["run", "hello", "--project", id], "").await;
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    assert!(String::from_utf8_lossy(&run.stdout).contains("run answer"));
    let chat = cli(&url, &token, &["chat", "--project", id], "hello\n/exit\n").await;
    assert!(chat.status.success(), "{}", String::from_utf8_lossy(&chat.stderr));
    assert!(String::from_utf8_lossy(&chat.stdout).contains("chat answer"));

    for args in [
        vec!["run", "hello", "--project", "unknown"],
        vec!["chat", "--project", id, "--cwd", "."],
        vec!["run", "hello", "--project", id, "--session", initial.id.as_str()],
    ] {
        let output = cli(&url, &token, &args, "").await;
        assert!(!output.status.success());
        assert!(!output.stderr.is_empty());
    }
    let sessions = client.list_sessions(initial.project_id.as_ref(), None).await.unwrap();
    assert_eq!(sessions.len(), 3);
    for session in sessions {
        assert_eq!(session.cwd.as_deref(), work.canonicalize().unwrap().to_str());
    }

    let init = Command::new("git").arg("-C").arg(tmp.path()).args(["init", "-q"]).output().unwrap();
    assert!(init.status.success());
    for args in [vec!["run", "hello", "--project", id], vec!["chat", "--project", id]] {
        let output = cli(&url, &token, &args, "").await;
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("different project"));
    }
    assert_eq!(client.list_sessions(initial.project_id.as_ref(), None).await.unwrap().len(), 3);
    assert_eq!(client.list_sessions(None, None).await.unwrap().len(), 3);
    assert_eq!(client.list_projects().await.unwrap().len(), 1);
    let output = cli(&url, &token, &["run", "hello", "--no-project"], "").await;
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let rows = client.list_sessions(None, None).await.unwrap();
    let workspace = rows.iter().find(|s| s.project_id.is_none()).unwrap();
    assert_eq!(
        workspace.cwd.as_deref().unwrap(),
        tmp.path().canonicalize().unwrap().join("workspace").to_str().unwrap()
    );
    assert_eq!(client.list_projects().await.unwrap().len(), 1);
    server.abort();
}
