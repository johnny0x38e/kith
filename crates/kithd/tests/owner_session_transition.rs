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
    // Reads inside Kith's private home require approval, even for a nested project.
    let project_dir = tempfile::tempdir().unwrap();
    let work = project_dir.path().canonicalize().unwrap();
    std::fs::write(work.join("note.txt"), "owner content").unwrap();
    std::fs::write(temp.path().join("config.toml"), "locale = \"zh-CN\"\n[memory]\nglobal = true\n[permissions]\nmode = \"auto\"\n[persona]\nsystem_prompt = \"first session settings\"\n")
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
    let first =
        manager.create_session(CreateSessionParams { cwd: Some(work.clone()), ..Default::default() }).await.unwrap();
    assert_eq!(first.permission_mode, PermissionMode::Auto);
    let plugin = BuiltinMemoryPlugin::new(store.clone(), Some(DataLayout::new(temp.path())));
    let context = MemoryContext::new(first.project_id.clone().unwrap());
    plugin
        .provider()
        .remember(&context, MemoryScope::Project, "project fact for session".into(), vec![])
        .await
        .unwrap();
    std::fs::write(temp.path().join("config.toml"), "locale = \"zh-CN\"\n[memory]\nglobal = false\n[permissions]\nmode = \"ask\"\n[persona]\nsystem_prompt = \"second session settings\"\n")
        .unwrap();
    let project = first.project_id.clone().unwrap();
    store
        .call(move |s| kith_store::project_repo::ProjectRepository::new(&s.conn).set_memory_enabled(&project, false))
        .await
        .unwrap();
    let second = manager
        .create_session(CreateSessionParams {
            cwd: Some(work.clone()),
            locale: Some("en".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(second.permission_mode, PermissionMode::Ask);
    assert_eq!(first.project_id, second.project_id);
    manager.send_message(&first.id, "read note".into()).await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(10), manager.wait_idle(&first.id))
        .await
        .expect("project read did not finish without approval");
    let sid = first.id.clone();
    let records = store.call(move |s| OwnerAuditRepository::new(&s.conn).list_session(&sid, 10)).await.unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].project_id, first.project_id);
    assert!(records[0].output_summary.as_deref().unwrap().contains("owner content"));
    assert!(provider.requests()[0].system.contains("project fact for session"));
    let snapshot = manager.snapshot(&first.id).await.unwrap();
    assert_eq!(snapshot.permission_mode, PermissionMode::Auto);
    let resumed_provider = Arc::new(FakeProvider::new(vec![FakeOutcome::text("first"), FakeOutcome::text("second")]));
    let mut resumed_config = SessionManagerConfig::new(resumed_provider.clone());
    resumed_config.default_cwd = work;
    resumed_config.data_layout = Some(DataLayout::new(temp.path()));
    let resumed = SessionManager::new(store, resumed_config);
    resumed.send_message(&first.id, "resume first".into()).await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(10), resumed.wait_idle(&first.id))
        .await
        .expect("first session did not finish after resume");
    resumed.send_message(&second.id, "start second".into()).await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(10), resumed.wait_idle(&second.id))
        .await
        .expect("second session did not finish after resume");
    let requests = resumed_provider.requests();
    assert!(requests[0].system.starts_with("你是 Kith"));
    assert!(requests[1].system.starts_with("You are Kith"));
    assert!(requests[0].system.contains("# Environment"));
    assert!(requests[1].system.contains("# Environment"));
    assert!(requests[0].system.contains("first session settings"));
    assert!(requests[0].system.contains("简体中文"));
    assert!(requests[1].system.contains("Reply in English"));
    assert!(requests[0].system.contains("project fact for session"));
    assert!(!requests[0].system.contains("second session settings"));
    assert!(requests[1].system.contains("second session settings"));
    assert!(!requests[1].system.contains("project fact for session"));
}

#[tokio::test]
async fn projectless_sessions_keep_only_global_memory_and_resume_in_their_workspace() {
    use kith_protocol::work_mode::WorkMode;
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    let layout = DataLayout::new(&home);
    let store = StoreHandle::spawn(Store::open_in_memory().unwrap()).unwrap();
    let manager = |provider: Arc<FakeProvider>| {
        let mut config = SessionManagerConfig::new(provider);
        config.data_layout = Some(layout.clone());
        SessionManager::new(store.clone(), config)
    };
    std::fs::write(home.join("config.toml"), "[memory]\nglobal = true\n").unwrap();
    let first = manager(Arc::new(FakeProvider::new(vec![])));
    let coding = first.create_session(CreateSessionParams::default()).await.unwrap();
    let office = first
        .create_session(CreateSessionParams { work_mode: Some(WorkMode::Office), ..Default::default() })
        .await
        .unwrap();
    for meta in [&coding, &office] {
        assert!(meta.project_id.is_none());
        assert!(!meta.memory_project && meta.memory_global);
        let dir = layout.workspace_dir(meta.work_mode);
        assert_eq!(meta.cwd.as_deref(), dir.to_str());
        assert!(dir.is_dir());
    }
    assert!(store.call(|s| kith_store::project_repo::ProjectRepository::new(&s.conn).list()).await.unwrap().is_empty());
    use kith_core::session::{ChildSessionMeta, SessionStore};
    let child = kith_protocol::ids::SessionId::new("child-office");
    store
        .ensure_child_session(ChildSessionMeta {
            child_id: &child,
            parent_id: &office.id,
            project_id: None,
            subagent: "writer",
            cwd: &layout.workspace_dir(WorkMode::Office),
            model: "fake/test",
            mode: PermissionMode::Auto,
            work_mode: WorkMode::Office,
        })
        .await
        .unwrap();
    let row = store
        .call(move |s| kith_store::owner_session_repo::OwnerSessionRepository::new(&s.conn).get(&child))
        .await
        .unwrap()
        .unwrap();
    assert!(row.project_id.is_none() && row.memory_global && !row.memory_project);
    assert_eq!(row.parent_session_id, Some(office.id));
    assert_eq!(row.work_mode, WorkMode::Office);
    let plugin = BuiltinMemoryPlugin::new(store.clone(), Some(layout.clone()));
    let ctx =
        MemoryContext { project: None, layers: kith_protocol::memory::MemoryLayers { project: false, global: true } };
    let provider = plugin.provider();
    provider.remember(&ctx, MemoryScope::Global, "shared preference".into(), vec![]).await.unwrap();
    assert!(provider.remember(&ctx, MemoryScope::Project, "private".into(), vec![]).await.is_err());
    assert_eq!(provider.recall(&ctx, Some("shared"), 10).await.unwrap().len(), 1);
    let cwd = layout.workspace_dir(WorkMode::Coding);
    std::fs::write(cwd.join("AGENTS.md"), "unassigned project instruction").unwrap();
    std::fs::write(cwd.join("note.txt"), "note").unwrap();
    drop(first);
    let fake = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("read-1", "read", json!({"path":"note.txt"})),
        FakeOutcome::text_with_usage("done", kith_protocol::event::Usage { input_tokens: 42, ..Default::default() }),
        FakeOutcome::text("off"),
    ]));
    let resumed = manager(fake.clone());
    resumed.send_message(&coding.id, "read".into()).await.unwrap();
    resumed.wait_idle(&coding.id).await;
    let sid = coding.id.clone();
    let calls = store.call(move |s| OwnerAuditRepository::new(&s.conn).list_session(&sid, 10)).await.unwrap();
    assert_eq!(calls.len(), 1);
    assert!(calls[0].project_id.is_none());
    let snap = resumed.snapshot(&coding.id).await.unwrap();
    assert_eq!(snap.cwd, coding.cwd);
    let rows = store
        .call(|s| {
            Ok(s.conn.query_row("SELECT COUNT(*) FROM usage_records WHERE project_id IS NULL", [], |row| {
                row.get::<_, i64>(0)
            })?)
        })
        .await
        .unwrap();
    assert!(rows > 0);
    let report = resumed.usage_report(Some(coding.id.clone()), None).await.unwrap();
    assert!(report.project.is_none());
    assert_eq!(report.session.unwrap().usage.input_tokens, 42);
    assert_eq!(report.overall.unwrap().usage.input_tokens, 42);
    assert!(fake.requests()[0].system.contains("shared preference"));
    assert!(!fake.requests()[0].system.contains("unassigned project instruction"));
    std::fs::write(home.join("config.toml"), "[memory]\nglobal = false\n").unwrap();
    let off = resumed.create_session(CreateSessionParams::default()).await.unwrap();
    assert!(!off.memory_global && !off.memory_project);
    resumed.send_message(&off.id, "hello".into()).await.unwrap();
    resumed.wait_idle(&off.id).await;
    let requests = fake.requests();
    let last = requests.last().unwrap();
    assert!(!last.system.contains("shared preference"));
    assert!(last.tools.iter().all(|tool| !tool.name.starts_with("memory.")));
}
