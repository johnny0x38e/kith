#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith_core::agent::{Agent, VecSink};
use kith_core::permission::{DenyAll, PermissionEngine};
use kith_core::provider::fake::{FakeOutcome, FakeProvider};
use kith_core::session::SessionState;
use kith_plugin_api::memory::{MemoryContext, MemoryProvider};
use kith_plugin_api::{Plugin, PluginRuntime};
use kith_protocol::ids::ProjectId;
use kith_protocol::memory::{MemoryScope, MemorySource, MemoryStatus};
use kith_protocol::permission::{PermissionMode, Risk};
use kith_protocol::plugins;
use kith_store::layout::DataLayout;
use kith_store::owner_memory_markdown::path as memory_markdown_path;
use kith_store::owner_memory_repo::OwnerMemoryRepository;
use kith_store::{BuiltinMemoryPlugin, Store, StoreHandle};
use kith_tools::{ToolContext, ToolRegistry};
use serde_json::json;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

struct TestEnv {
    _tmp: tempfile::TempDir,
    layout: DataLayout,
    handle: StoreHandle,
    mem_ctx: MemoryContext,
    plugin: BuiltinMemoryPlugin,
}

async fn setup(auto_adopt: bool) -> TestEnv {
    let tmp = tempfile::tempdir().unwrap();
    let layout = DataLayout::new(tmp.path());
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    conn.execute_batch(include_str!("../migrations/0001_init.sql")).unwrap();
    conn.execute("INSERT INTO projects(id,root_path,name,created_at,last_used_at) VALUES ('p1','/p1','P1',0,0)", [])
        .unwrap();
    let handle = StoreHandle::spawn(Store { conn }).unwrap();
    let plugin = BuiltinMemoryPlugin::new(handle.clone(), Some(layout.clone()));
    let mem_ctx = MemoryContext::new(ProjectId::new("p1"), auto_adopt);
    TestEnv { _tmp: tmp, layout, handle, mem_ctx, plugin }
}

#[tokio::test]
async fn memory_plugin_defaults_to_pending_and_auto_adopts_both_layers() {
    let env = setup(false).await;
    assert_eq!(env.plugin.manifest().id.as_str(), plugins::MEMORY);
    assert_eq!(env.plugin.manifest().runtime, PluginRuntime::Builtin);

    let tools = env.plugin.tools_for(env.mem_ctx.clone());
    let mut reg = ToolRegistry::new();
    for t in tools {
        reg.register(t);
    }
    let tctx = ToolContext::new(
        kith_protocol::ids::SessionId::new("s1"),
        env._tmp.path().to_path_buf(),
        CancellationToken::new(),
    );

    // Default Q10 behavior: agent remember writes `pending_review`, not returned by search/recall.
    let remember = reg.get("memory.remember").unwrap();
    assert_eq!(remember.assess(&json!({"content": "偏好 Rust", "scope": "project"}), &tctx).unwrap().risk, Risk::Exec);
    assert_eq!(remember.assess(&json!({"content": "家里 Wi-Fi", "scope": "global"}), &tctx).unwrap().risk, Risk::Exec);

    let out =
        remember.call(json!({"content": "偏好 Rust 2024", "scope": "project", "tags": ["rust"]}), &tctx).await.unwrap();
    assert!(!out.is_error && out.content.contains("pending_review"), "{}", out.content);

    let search = reg.get("memory.search").unwrap();
    let res = search.call(json!({"query": "Rust"}), &tctx).await.unwrap();
    assert!(res.content.contains("no matching memories"), "{}", res.content);

    // Automatic adoption applies to both layers.
    let auto_env = setup(true).await;
    let provider = auto_env.plugin.provider();
    let prof_item = provider
        .remember(&auto_env.mem_ctx, MemoryScope::Project, "不吃香菜，喜欢辣".into(), vec!["food".into()])
        .await
        .unwrap();
    assert_eq!(prof_item.status, MemoryStatus::Active);

    let ws_item = provider
        .remember(&auto_env.mem_ctx, MemoryScope::Global, "快递放门口鞋柜".into(), vec!["home".into()])
        .await
        .unwrap();
    assert_eq!(ws_item.status, MemoryStatus::Active);

    // Short Chinese queries find the active project item.
    let found = provider.recall(&auto_env.mem_ctx, Some("香菜"), 10).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, prof_item.id);

    let all = provider.recall(&auto_env.mem_ctx, None, 10).await.unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].scope, MemoryScope::Project);
    assert_eq!(all[1].scope, MemoryScope::Global);
}

#[tokio::test]
async fn agent_injects_recalled_memories_and_syncs_manual_markdown_edits() {
    let env = setup(true).await;
    let provider = env.plugin.provider();

    // Seed one User memory and one Profile memory; both mirror to MEMORY.md.
    let user_item = provider
        .remember(&env.mem_ctx, MemoryScope::Global, "平时习惯简洁回复".into(), vec!["style".into()])
        .await
        .unwrap();
    let _prof_item = provider
        .remember(&env.mem_ctx, MemoryScope::Project, "项目用 just ci 检查".into(), vec!["dev".into()])
        .await
        .unwrap();

    let user_md_path = memory_markdown_path(&env.layout, env.mem_ctx.project.as_ref(), MemoryScope::Global).unwrap();
    assert!(std::fs::read_to_string(&user_md_path).unwrap().contains("平时习惯简洁回复"));

    let fake = Arc::new(FakeProvider::new(vec![FakeOutcome::text("first"), FakeOutcome::text("second")]));
    let mut agent = Agent::new(fake.clone(), ToolRegistry::new(), Arc::new(DenyAll), Arc::new(VecSink::default()));
    agent.memory = Some(provider);

    let mut session = SessionState::new("s-mem", env._tmp.path(), PermissionEngine::new(PermissionMode::Ask, vec![]));
    session.project_id = env.mem_ctx.project.clone();
    session.owner_config.memory.auto_adopt = true;

    agent.run_turn(&mut session, "hi".into(), CancellationToken::new()).await.unwrap();

    // User manually edits their own User MEMORY.md: changes existing entry and adds a new one.
    let manual_edit = format!(
        "# Kith Memory (User)\n\n## Active\n\n<!-- kith-memory: id={} tags=style -->\n平时习惯极简中文回复\n\n下周三去复诊\n",
        user_item.id
    );
    std::fs::write(&user_md_path, manual_edit).unwrap();

    agent.run_turn(&mut session, "again".into(), CancellationToken::new()).await.unwrap();

    let reqs = fake.requests();
    assert_eq!(reqs.len(), 2);
    assert!(reqs[0].system.contains("# Memory"));
    assert!(reqs[0].system.contains("项目用 just ci 检查"));
    assert!(reqs[0].system.contains("平时习惯简洁回复"));
    assert!(reqs[0].system.find("项目用 just ci 检查").unwrap() < reqs[0].system.find("平时习惯简洁回复").unwrap());

    // Turn 2 picks up the manual Markdown edits automatically.
    assert!(reqs[1].system.contains("平时习惯极简中文回复"));
    assert!(reqs[1].system.contains("下周三去复诊"));
    assert!(!reqs[1].system.contains("平时习惯简洁回复"));

    let updated = env.plugin.provider().update(&env.mem_ctx, &user_item.id, "new text".into(), None).await.unwrap();
    assert_eq!(updated.content, "new text");
    env.plugin.provider().forget(&env.mem_ctx, &user_item.id).await.unwrap();
    assert!(env.plugin.provider().recall(&env.mem_ctx, Some("new text"), 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn pre_compact_hook_writes_pending_candidates_dedups_and_tolerates_errors() {
    use kith_core::compaction::{CandidateMemory, MemoryExtractor};
    use kith_plugin_api::{HookDecision, HookEvent};
    use kith_protocol::ids::SessionId;
    use kith_protocol::memory::MemoryItem;
    use kith_protocol::message::Message;

    struct StaticExtractor(Result<Vec<CandidateMemory>, String>);

    #[async_trait::async_trait]
    impl MemoryExtractor for StaticExtractor {
        async fn extract(
            &self,
            _messages: &[Message],
            _existing: &[MemoryItem],
        ) -> Result<Vec<CandidateMemory>, String> {
            self.0.clone()
        }
    }

    // Without auto_adopt, extracted candidates remain pending with provenance.
    let env = setup(false).await;
    let provider = env.plugin.provider();
    provider.remember(&env.mem_ctx, MemoryScope::Project, "Already stored fact".into(), vec![]).await.unwrap();

    let hook = env.plugin.pre_compact_hook(
        env.mem_ctx.clone(),
        Arc::new(StaticExtractor(Ok(vec![
            CandidateMemory {
                scope: MemoryScope::Project,
                content: "  already   stored fact ".into(), // duplicate of existing pending item
                tags: vec!["dup".into()],
            },
            CandidateMemory {
                scope: MemoryScope::Project,
                content: "Repository uses Rust 1.100.1".into(),
                tags: vec!["rust".into()],
            },
            CandidateMemory {
                scope: MemoryScope::Project,
                content: "Repository uses Rust 1.100.1".into(), // duplicate within batch
                tags: vec!["rust".into()],
            },
            CandidateMemory {
                scope: MemoryScope::Global,
                content: "Router password is in the hallway drawer".into(),
                tags: vec!["home".into()],
            },
        ]))),
    );

    let sid = SessionId::new("s-precompact");
    let decision = hook
        .on_event(&HookEvent::PreCompact {
            session: sid.clone(),
            messages: vec![Message::user_text("Let's remember our Rust version and router note.")],
        })
        .await;
    assert_eq!(decision, HookDecision::Continue);

    let project = env.mem_ctx.project.clone();
    let records = env
        .handle
        .call(move |s| OwnerMemoryRepository::new(&s.conn).list_visible(project.as_ref(), None, true, 20))
        .await
        .unwrap();
    // 1 pre-seeded + 2 new unique candidates.
    assert_eq!(records.len(), 3);
    let rust_rec = records.iter().find(|r| r.content == "Repository uses Rust 1.100.1").unwrap();
    assert_eq!(rust_rec.status, MemoryStatus::PendingReview);
    assert_eq!(rust_rec.source, MemorySource::Agent);
    assert_eq!(rust_rec.source_session_id.as_ref(), Some(&sid));
    assert_eq!(rust_rec.source_note.as_deref(), Some("pre_compact"));

    let ws_rec = records.iter().find(|r| r.scope == MemoryScope::Global).unwrap();
    assert_eq!(ws_rec.status, MemoryStatus::PendingReview);

    // Mirrored to Profile MEMORY.md under Pending Review.
    let prof_md = std::fs::read_to_string(
        memory_markdown_path(&env.layout, env.mem_ctx.project.as_ref(), MemoryScope::Project).unwrap(),
    )
    .unwrap();
    assert!(prof_md.contains("## Pending Review"));
    assert!(prof_md.contains("Repository uses Rust 1.100.1"));

    // Extractor error never blocks compaction.
    let failing_hook =
        env.plugin.pre_compact_hook(env.mem_ctx.clone(), Arc::new(StaticExtractor(Err("transient error".into()))));
    let decision =
        failing_hook.on_event(&HookEvent::PreCompact { session: sid, messages: vec![Message::user_text("hi")] }).await;
    assert_eq!(decision, HookDecision::Continue);
}

#[tokio::test]
async fn project_memory_is_isolated_and_manual_global_confirmation_is_synced() {
    let env = setup(false).await;
    let provider = env.plugin.provider();
    let pending =
        provider.remember(&env.mem_ctx, MemoryScope::Global, "shared preference".into(), vec![]).await.unwrap();
    let project =
        provider.remember(&env.mem_ctx, MemoryScope::Project, "private project note".into(), vec![]).await.unwrap();
    assert_eq!(pending.status, MemoryStatus::PendingReview);
    let path = memory_markdown_path(&env.layout, env.mem_ctx.project.as_ref(), MemoryScope::Global).unwrap();
    let edited = std::fs::read_to_string(&path).unwrap().replace("## Pending Review", "## Active");
    std::fs::write(path, edited).unwrap();
    assert_eq!(provider.recall(&env.mem_ctx, Some("shared preference"), 10).await.unwrap()[0].id, pending.id);
    env.handle
        .call(|s| {
            s.conn.execute(
                "INSERT INTO projects(id,root_path,name,created_at,last_used_at) VALUES ('p2','/p2','P2',0,0)",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let other = MemoryContext::new(ProjectId::new("p2"), false);
    assert!(provider.update(&other, &project.id, "stolen".into(), None).await.is_err());
    assert!(provider.forget(&other, &project.id).await.is_err());
    assert!(provider.recall(&other, Some("private project note"), 10).await.unwrap().is_empty());
    assert_eq!(provider.recall(&other, Some("shared preference"), 10).await.unwrap()[0].id, pending.id);
    let project_path = memory_markdown_path(&env.layout, env.mem_ctx.project.as_ref(), MemoryScope::Project).unwrap();
    let edited = std::fs::read_to_string(&project_path)
        .unwrap()
        .replace("## Pending Review", "## Active")
        .replace("private project note", "updated project note");
    std::fs::write(project_path, edited).unwrap();
    assert_eq!(provider.recall(&env.mem_ctx, Some("updated project note"), 10).await.unwrap()[0].id, project.id);
    assert!(provider.recall(&other, Some("updated project note"), 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_disabled_layer_is_hidden_and_rejects_writes() {
    let env = setup(true).await;
    let provider = env.plugin.provider();
    provider.remember(&env.mem_ctx, MemoryScope::Project, "project fact".into(), vec![]).await.unwrap();
    provider.remember(&env.mem_ctx, MemoryScope::Global, "global fact".into(), vec![]).await.unwrap();
    let mut global_off = MemoryContext::new(env.mem_ctx.project.clone().unwrap(), true);
    global_off.layers.global = false;
    let recalled = provider.recall(&global_off, None, 20).await.unwrap();
    assert!(recalled.iter().all(|item| item.scope == MemoryScope::Project));
    assert!(provider.remember(&global_off, MemoryScope::Global, "nope".into(), vec![]).await.is_err());
    let mut both_off = global_off;
    both_off.layers.project = false;
    assert!(provider.recall(&both_off, None, 20).await.unwrap().is_empty());
    assert!(provider.list(&both_off, None, true, 20).await.unwrap().is_empty());
}
