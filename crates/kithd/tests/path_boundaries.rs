#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_protocol::permission::{PermissionMode, PermissionReply, Risk};
use kith_store::audit_repo::AuditRepository;
use kith_store::layout::DataLayout;
use kithd::open_and_reconcile_store;
use kithd::session::{CreateSessionParams, SessionManager, SessionManagerConfig};
use serde_json::json;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn reads_outside_the_git_root_require_approval_but_project_files_do_not() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("repo");
    let nested = root.join("nested");
    std::fs::create_dir_all(&nested).unwrap();
    let outside = temp.path().join("outside.txt");
    std::fs::write(&outside, "outside").unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git").arg("-C").arg(&root).args(args).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    };
    git(&["init", "-q"]);
    git(&[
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
    ]);
    std::fs::write(nested.join("inside.txt"), "inside").unwrap();

    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("read-1", "read", json!({"path": "inside.txt"})),
        FakeOutcome::text("inside done"),
        FakeOutcome::tool("read-2", "read", json!({"path": outside.display().to_string()})),
        FakeOutcome::text("outside done"),
    ]));
    // Neither file should trigger the separate protection for Kith's private home.
    let home = tempfile::tempdir().unwrap();
    let store = open_and_reconcile_store(home.path()).unwrap();
    let mut config = SessionManagerConfig::new(provider).without_model_titles();
    config.default_cwd = nested.clone();
    config.data_layout = Some(DataLayout::new(home.path()));
    let manager = SessionManager::new(store.clone(), config);
    let session = manager
        .create_session(CreateSessionParams {
            cwd: Some(nested),
            permission_mode: Some(PermissionMode::Ask),
            ..Default::default()
        })
        .await
        .unwrap();
    manager.send_message(&session.id, "read inside".into()).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), manager.wait_idle(&session.id))
        .await
        .expect("project read did not finish without approval");
    assert!(manager.snapshot(&session.id).await.unwrap().pending_permissions.is_empty());
    let sid = session.id.clone();
    let calls = store.call(move |s| AuditRepository::new(&s.conn).list_session(&sid, 10)).await.unwrap();
    assert_eq!(
        calls.iter().find(|call| call.tool == "read").unwrap().decided_by,
        kith_protocol::event::ResolvedBy::Mode
    );

    manager.send_message(&session.id, "read outside".into()).await.unwrap();
    let request = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let snapshot = manager.snapshot(&session.id).await.unwrap();
            if let Some(request) = snapshot.pending_permissions.first() {
                break request.clone();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("outside read did not request approval");
    assert_eq!(request.risk, Risk::Exec);
    manager.resolve_permission(&session.id, &request.id, PermissionReply::Deny { reason: None }).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), manager.wait_idle(&session.id))
        .await
        .expect("outside read did not finish after denial");
}
