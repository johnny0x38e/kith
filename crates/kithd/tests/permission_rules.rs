#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_protocol::event::ResolvedBy;

use kith_protocol::permission::{PermissionMode, PermissionReply, PermissionRequest, RuleScope};
use kith_store::StoreHandle;
use kith_store::audit_repo::AuditRepository;
use kith_store::layout::DataLayout;
use kith_store::permission_repo::PermissionRuleRepository;
use kithd::open_and_reconcile_store;
use kithd::session::{CreateSessionParams, SessionManager, SessionManagerConfig};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

fn manager(
    store: StoreHandle,
    work: &std::path::Path,
    home: &std::path::Path,
    outcomes: Vec<FakeOutcome>,
) -> SessionManager {
    let mut config = SessionManagerConfig::new(Arc::new(FakeProvider::new(outcomes))).without_model_titles();
    config.default_cwd = work.to_path_buf();
    config.data_layout = Some(DataLayout::new(home));
    SessionManager::new(store, config)
}

async fn wait_for_permission(manager: &SessionManager, session: &kith_protocol::ids::SessionId) -> PermissionRequest {
    for _ in 0..200 {
        let snapshot = manager.snapshot(session).await.unwrap();
        if let Some(request) = snapshot.pending_permissions.first() {
            return request.clone();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("permission prompt did not appear");
}

#[tokio::test]
async fn project_allow_always_rule_survives_restart_and_can_be_deleted() {
    let temp = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let work = project.path().canonicalize().unwrap();
    let store = open_and_reconcile_store(temp.path()).unwrap();
    let write = || FakeOutcome::tool("write-1", "write", json!({"path":"note.txt","content":"ok"}));
    let first_manager = manager(store.clone(), &work, temp.path(), vec![write(), FakeOutcome::text("done")]);
    let ask = || CreateSessionParams {
        cwd: Some(work.clone()),
        permission_mode: Some(PermissionMode::Ask),
        ..Default::default()
    };
    let first = first_manager.create_session(ask()).await.unwrap();
    first_manager.send_message(&first.id, "write".into()).await.unwrap();
    let request = wait_for_permission(&first_manager, &first.id).await;
    first_manager
        .resolve_permission(
            &first.id,
            &request.id,
            PermissionReply::AllowAlways { rule_scope: RuleScope::Project, pattern: "*".into() },
        )
        .await
        .unwrap();
    first_manager.wait_idle(&first.id).await;
    let rules = store.call(|s| PermissionRuleRepository::new(&s.conn).list_all()).await.unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].scope, RuleScope::Project);
    assert_eq!(rules[0].scope_id.as_deref(), Some(first.project_id.as_ref().unwrap().as_str()));
    assert_eq!(rules[0].action, request.action);
    assert_eq!(rules[0].resource, "*");
    drop(first_manager);

    let restarted = manager(store.clone(), &work, temp.path(), vec![write(), FakeOutcome::text("done")]);
    let second = restarted.create_session(ask()).await.unwrap();
    assert_eq!(second.project_id, first.project_id);
    restarted.send_message(&second.id, "write again".into()).await.unwrap();
    restarted.wait_idle(&second.id).await;
    assert!(restarted.snapshot(&second.id).await.unwrap().pending_permissions.is_empty());
    let sid = second.id.clone();
    let calls = store.call(move |s| AuditRepository::new(&s.conn).list_session(&sid, 10)).await.unwrap();
    assert_eq!(calls.iter().find(|call| call.tool == "write").unwrap().decided_by, ResolvedBy::Rule);
    drop(restarted);

    let rule_id = rules[0].id.clone();
    store.call(move |s| PermissionRuleRepository::new(&s.conn).delete(&rule_id)).await.unwrap();
    let after_delete = manager(store.clone(), &work, temp.path(), vec![write(), FakeOutcome::text("unused")]);
    let third = after_delete.create_session(ask()).await.unwrap();
    after_delete.send_message(&third.id, "write once more".into()).await.unwrap();
    let prompt = wait_for_permission(&after_delete, &third.id).await;
    assert_eq!(prompt.tool, "write");
    assert_eq!(prompt.session_id, third.id);
}
