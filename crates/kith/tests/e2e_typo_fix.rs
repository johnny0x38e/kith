#![allow(clippy::unwrap_used, clippy::expect_used)]

//! M2 end-to-end acceptance test (K-049):
//! Spawns the real `kith` CLI binary against a live authenticated `kithd` server backed by
//! `FakeProvider`, verifying:
//!   `kith run "把 README 里的拼写错误改掉"` -> read (auto R0) -> edit (R1 approval via stdin) ->
//!   file updated on disk + audit records & session history persisted in SQLite.

use kith_core::provider::{FakeOutcome, FakeProvider, ProviderEvent, ProviderStop};
use kith_protocol::audit::ToolCallStatus;
use kith_protocol::event::ResolvedBy;
use kith_store::owner_audit_repo::OwnerAuditRepository;
use kith_store::owner_session_repo::OwnerSessionRepository;
use kithd::auth::{AuthConfig, load_or_create_token};
use kithd::open_and_reconcile_store;
use kithd::routes::{AppState, api_router_with_auth};
use kithd::session::{SessionManager, SessionManagerConfig};
use serde_json::json;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::Arc;
use tokio::net::TcpListener;

#[tokio::test]
async fn e2e_kith_run_fixes_readme_typo_with_read_edit_and_approval() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let work_dir = tmp.path().join("repo");
    std::fs::create_dir_all(&work_dir).unwrap();

    let readme = work_dir.join("README.md");
    std::fs::write(&readme, "# Kith\n\nWelcom to Kith — your persnal assistant.\n").unwrap();

    let store = open_and_reconcile_store(&home).unwrap();
    let token = load_or_create_token(&home).unwrap();

    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("tc-read", "read", json!({ "path": "README.md" })),
        FakeOutcome::tool(
            "tc-edit",
            "edit",
            json!({
                "path": "README.md",
                "old_string": "Welcom to Kith — your persnal assistant.",
                "new_string": "Welcome to Kith — your personal assistant."
            }),
        ),
        FakeOutcome::Stream(vec![
            Ok(ProviderEvent::TextDelta("已修正 README.md 中的拼写错误：".into())),
            Ok(ProviderEvent::TextDelta("Welcom -> Welcome，persnal -> personal。".into())),
            Ok(ProviderEvent::Done(ProviderStop::EndTurn)),
        ]),
    ]));

    let mut cfg = SessionManagerConfig::new(provider);
    cfg.default_cwd = work_dir.clone();
    let sessions = SessionManager::new(store.clone(), cfg);
    let app = api_router_with_auth(AppState::new(sessions), AuthConfig::local(token));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    // Run the compiled `kith` CLI binary on a blocking thread so the Tokio server stays responsive.
    let kith_bin = env!("CARGO_BIN_EXE_kith").to_string();
    let home_c = home.clone();
    let work_c = work_dir.clone();
    let url = format!("http://{addr}");
    let output = tokio::task::spawn_blocking(move || {
        let mut child = Command::new(kith_bin)
            .env("KITH_HOME", &home_c)
            .env_remove("KITH_TOKEN")
            .args([
                "--url",
                &url,
                "--locale",
                "zh-CN",
                "run",
                "把 README 里的拼写错误改掉",
                "--cwd",
                work_c.to_string_lossy().as_ref(),
                "--mode",
                "manual",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();

        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(b"a\n").unwrap();
        }
        child.wait_with_output().unwrap()
    })
    .await
    .unwrap();

    server.abort();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "expected kith exit 0, got {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        output.status
    );
    assert!(stdout.contains("已修正 README.md 中的拼写错误：Welcom -> Welcome，persnal -> personal。"));
    assert!(stderr.contains("[工具] read"));
    assert!(stderr.contains("需要你的许可"));
    assert!(stderr.contains("[工具] edit"));

    // Verify README.md was updated cleanly on disk.
    let updated = std::fs::read_to_string(&readme).unwrap();
    assert_eq!(updated, "# Kith\n\nWelcome to Kith — your personal assistant.\n");

    // Verify SQLite recorded both tool calls with expected decisions and persisted the session.
    let (calls, sessions_list) = store
        .call(move |s| {
            let sessions = OwnerSessionRepository::new(&s.conn).list(None, 10)?;
            let calls = match sessions.first() {
                Some(session) => OwnerAuditRepository::new(&s.conn).list_session(&session.id, 10)?,
                None => Vec::new(),
            };
            Ok((calls, sessions))
        })
        .await
        .unwrap();
    assert_eq!(sessions_list.len(), 1);
    assert_eq!(calls.len(), 2);
    let read_call = calls.iter().find(|c| c.tool == "read").unwrap();
    let edit_call = calls.iter().find(|c| c.tool == "edit").unwrap();
    assert_eq!(read_call.decided_by, ResolvedBy::Mode);
    assert_eq!(read_call.status, ToolCallStatus::Ok);
    assert_eq!(edit_call.decided_by, ResolvedBy::Human);
    assert_eq!(edit_call.status, ToolCallStatus::Ok);
}
