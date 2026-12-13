#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_plugin_api::memory::{MemoryContext, MemoryProvider};
use kith_protocol::memory::MemoryScope;
use kith_protocol::permission::PermissionMode;
use kith_store::BuiltinMemoryPlugin;
use kith_store::layout::DataLayout;
use kith_store::owner_audit_repo::OwnerAuditRepository;
use kith_store::{Store, StoreHandle};
use kithd::session::{CreateSessionParams, SessionManager, SessionManagerConfig};
use rusqlite::Connection;
use serde_json::json;
use std::sync::Arc;

#[tokio::test]
async fn creates_project_sessions_and_persists_their_audit_records() {
    let temp = tempfile::tempdir().unwrap();
    let work = temp.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("note.txt"), "owner content").unwrap();
    std::fs::write(temp.path().join("config.toml"), "locale = \"zh-CN\"\n[memory]\nglobal = true\n[permissions]\nmode = \"plan\"\n[persona]\nsystem_prompt = \"first session settings\"\n")
        .unwrap();
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    conn.execute_batch(include_str!("../../kith-store/migrations/0001_init.sql")).unwrap();
    let store = StoreHandle::spawn(Store { conn }).unwrap();
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tools(vec![("read-1".into(), "read".into(), json!({"path":"note.txt"}))]),
        FakeOutcome::text("done"),
    ]));
    let mut config = SessionManagerConfig::new(provider.clone());
    config.default_cwd = work.clone();
    config.data_layout = Some(DataLayout::new(temp.path()));
    let manager = SessionManager::new(store.clone(), config);
    let first = manager.create_session(CreateSessionParams::default()).await.unwrap();
    assert_eq!(first.permission_mode, PermissionMode::Plan);
    let plugin = BuiltinMemoryPlugin::new(store.clone(), Some(DataLayout::new(temp.path())));
    let context = MemoryContext::new(first.project_id.clone(), true);
    plugin
        .provider()
        .remember(&context, MemoryScope::Project, "project fact for session".into(), vec![])
        .await
        .unwrap();
    std::fs::write(temp.path().join("config.toml"), "locale = \"zh-CN\"\n[memory]\nglobal = false\n[permissions]\nmode = \"manual\"\n[persona]\nsystem_prompt = \"second session settings\"\n")
        .unwrap();
    let project = first.project_id.clone();
    store
        .call(move |s| kith_store::project_repo::ProjectRepository::new(&s.conn).set_memory_enabled(&project, false))
        .await
        .unwrap();
    let second =
        manager.create_session(CreateSessionParams { locale: Some("en".into()), ..Default::default() }).await.unwrap();
    assert_eq!(second.permission_mode, PermissionMode::Manual);
    assert_eq!(first.project_id, second.project_id);
    manager.send_message(&first.id, "read note".into()).await.unwrap();
    manager.wait_idle(&first.id).await;
    let sid = first.id.clone();
    let records = store.call(move |s| OwnerAuditRepository::new(&s.conn).list_session(&sid, 10)).await.unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].project_id, first.project_id);
    assert!(records[0].output_summary.as_deref().unwrap().contains("owner content"));
    assert!(provider.requests()[0].system.contains("project fact for session"));
    let snapshot = manager.snapshot(&first.id).await.unwrap();
    assert_eq!(snapshot.permission_mode, PermissionMode::Plan);
    let resumed_provider = Arc::new(FakeProvider::new(vec![FakeOutcome::text("first"), FakeOutcome::text("second")]));
    let mut resumed_config = SessionManagerConfig::new(resumed_provider.clone());
    resumed_config.default_cwd = work;
    resumed_config.data_layout = Some(DataLayout::new(temp.path()));
    let resumed = SessionManager::new(store, resumed_config);
    resumed.send_message(&first.id, "resume first".into()).await.unwrap();
    resumed.wait_idle(&first.id).await;
    resumed.send_message(&second.id, "start second".into()).await.unwrap();
    resumed.wait_idle(&second.id).await;
    let requests = resumed_provider.requests();
    assert!(requests[0].system.contains("first session settings"));
    assert!(requests[0].system.contains("简体中文"));
    assert!(requests[1].system.contains("Reply in English"));
    assert!(requests[0].system.contains("project fact for session"));
    assert!(!requests[0].system.contains("second session settings"));
    assert!(requests[1].system.contains("second session settings"));
    assert!(!requests[1].system.contains("project fact for session"));
}
