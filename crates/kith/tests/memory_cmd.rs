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

async fn cli(url: &str, token: &str, args: &[&str], cwd: Option<&std::path::Path>) -> Output {
    let url = url.to_owned();
    let token = token.to_owned();
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let cwd = cwd.map(|path| path.to_owned());
    tokio::task::spawn_blocking(move || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kith"));
        command.args(["--url", &url, "--token", &token, "--locale", "en"]).args(args);
        if let Some(cwd) = cwd {
            command.current_dir(cwd);
        }
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(b"").unwrap();
        child.wait_with_output().unwrap()
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn memory_on_off_updates_global_and_current_project() {
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("workspace");
    std::fs::create_dir(&work).unwrap();
    let store = open_and_reconcile_store(tmp.path()).unwrap();
    let token = load_or_create_token(tmp.path()).unwrap();
    let mut cfg = SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![FakeOutcome::text("unused")])));
    cfg.data_layout = Some(kith_store::layout::DataLayout::new(tmp.path()));
    let sessions = SessionManager::new(store, cfg);
    let app = api_router_with_auth(AppState::new(sessions), AuthConfig::local(token.clone()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = HttpSseTransport::new(Endpoint { base_url: url.clone(), token: Some(token.clone()) });
    let created = client
        .create_session(CreateSessionOpts {
            cwd: Some(work.to_string_lossy().into_owned()),
            ..CreateSessionOpts::default()
        })
        .await
        .unwrap();

    let off = cli(&url, &token, &["memory", "off"], None).await;
    assert!(off.status.success(), "{}", String::from_utf8_lossy(&off.stderr));
    assert!(String::from_utf8_lossy(&off.stdout).contains("off"));
    assert!(!client.owner_config().await.unwrap().memory.global);

    let project_off = cli(&url, &token, &["memory", "off", "--project"], Some(&work)).await;
    assert!(project_off.status.success(), "{}", String::from_utf8_lossy(&project_off.stderr));
    let project = client
        .list_projects()
        .await
        .unwrap()
        .into_iter()
        .find(|item| Some(&item.id) == created.project_id.as_ref())
        .unwrap();
    assert!(!project.memory_enabled);

    let missing = cli(&url, &token, &["memory", "on", "--project"], Some(tmp.path())).await;
    assert!(!missing.status.success());
    assert!(!missing.stderr.is_empty());

    let on = cli(&url, &token, &["memory", "on"], None).await;
    assert!(on.status.success(), "{}", String::from_utf8_lossy(&on.stderr));
    assert!(client.owner_config().await.unwrap().memory.global);
    server.abort();
}
