#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith_core::agent::{Agent, VecSink};
use kith_core::permission::{DenyAll, PermissionEngine};
use kith_core::provider::fake::{FakeOutcome, FakeProvider};
use kith_core::session::SessionState;
use kith_plugin_api::memory::{MemoryContext, MemoryProvider};
use kith_plugin_api::{Plugin, PluginRuntime};
use kith_protocol::ids::{ProfileId, UserId, WorkspaceId};
use kith_protocol::memory::{MemoryScope, MemorySource, MemoryStatus};
use kith_protocol::model::{Principal, Role, WorkspaceKind};
use kith_protocol::permission::{PermissionMode, Risk};
use kith_protocol::plugins;
use kith_protocol::profile::{TEMPLATE_CODING, template_by_id};
use kith_store::layout::DataLayout;
use kith_store::memory_markdown::memory_markdown_path;
use kith_store::{BuiltinMemoryPlugin, Store, StoreHandle};
use kith_tools::{ToolContext, ToolRegistry};
use serde_json::json;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

struct TestEnv {
    _tmp: tempfile::TempDir,
    layout: DataLayout,
    handle: StoreHandle,
    principal: Principal,
    mem_ctx: MemoryContext,
    plugin: BuiltinMemoryPlugin,
}

async fn setup(auto_adopt: bool) -> TestEnv {
    let tmp = tempfile::tempdir().unwrap();
    let layout = DataLayout::new(tmp.path());
    let store = Store::open(layout.db_path()).unwrap();
    let ws = WorkspaceId::new("w1");
    let uid = UserId::new("u1");
    let pid = ProfileId::new("p1");
    store.create_workspace_with_admin(&ws, WorkspaceKind::Personal, "Home", "zh-CN", &uid, "Johnny", 1).unwrap();
    let boot = Principal {
        workspace_id: ws.clone(),
        user_id: uid.clone(),
        profile_id: ProfileId::new("boot"),
        role: Role::Admin,
    };
    let mut tmpl = template_by_id(TEMPLATE_CODING).unwrap();
    tmpl.config.memory.auto_adopt = auto_adopt;
    store.create_profile(&boot, &uid, &pid, "coding", &tmpl, 1).unwrap();
    let principal = store.principal(&ws, &uid, &pid).unwrap();

    let handle = StoreHandle::spawn(store).unwrap();
    let plugin = BuiltinMemoryPlugin::new(handle.clone(), Some(layout.clone()));
    let mem_ctx = MemoryContext { workspace: ws, user: uid, profile: pid };
    TestEnv { _tmp: tmp, layout, handle, principal, mem_ctx, plugin }
}

#[tokio::test]
async fn memory_plugin_defaults_to_pending_and_respects_auto_adopt_and_workspace_review() {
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
    assert_eq!(
        remember.assess(&json!({"content": "偏好 Rust", "scope": "profile"}), &tctx).unwrap().risk,
        Risk::LocalWrite
    );
    assert_eq!(
        remember.assess(&json!({"content": "家里 Wi-Fi", "scope": "workspace"}), &tctx).unwrap().risk,
        Risk::Exec
    );

    let out =
        remember.call(json!({"content": "偏好 Rust 2024", "scope": "profile", "tags": ["rust"]}), &tctx).await.unwrap();
    assert!(!out.is_error && out.content.contains("pending_review"), "{}", out.content);

    let search = reg.get("memory.search").unwrap();
    let res = search.call(json!({"query": "Rust"}), &tctx).await.unwrap();
    assert!(res.content.contains("no matching memories"), "{}", res.content);

    // With auto_adopt enabled on profile: private writes activate immediately, workspace still stays pending.
    let auto_env = setup(true).await;
    let provider = auto_env.plugin.provider();
    let prof_item = provider
        .remember(&auto_env.mem_ctx, MemoryScope::Profile, "不吃香菜，喜欢辣".into(), vec!["food".into()])
        .await
        .unwrap();
    assert_eq!(prof_item.status, MemoryStatus::Active);

    let ws_item = provider
        .remember(&auto_env.mem_ctx, MemoryScope::Workspace, "快递放门口鞋柜".into(), vec!["home".into()])
        .await
        .unwrap();
    assert_eq!(ws_item.status, MemoryStatus::PendingReview);

    // Short Chinese query (<3 chars) falls back to LIKE and finds the active profile item.
    let found = provider.recall(&auto_env.mem_ctx, Some("香菜"), 10).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, prof_item.id);

    // Confirm workspace memory; recall returns Profile > Workspace order.
    let p_clone = auto_env.principal.clone();
    let ws_id = ws_item.id.clone();
    auto_env.handle.call(move |s| s.confirm_memory(&p_clone, &ws_id, 100)).await.unwrap();

    let all = provider.recall(&auto_env.mem_ctx, None, 10).await.unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].scope, MemoryScope::Profile);
    assert_eq!(all[1].scope, MemoryScope::Workspace);
}

#[tokio::test]
async fn agent_injects_recalled_memories_and_syncs_manual_markdown_edits() {
    let env = setup(true).await;
    let provider = env.plugin.provider();

    // Seed one User memory and one Profile memory; both mirror to MEMORY.md.
    let user_item = provider
        .remember(&env.mem_ctx, MemoryScope::User, "平时习惯简洁回复".into(), vec!["style".into()])
        .await
        .unwrap();
    let _prof_item = provider
        .remember(&env.mem_ctx, MemoryScope::Profile, "项目用 just ci 检查".into(), vec!["dev".into()])
        .await
        .unwrap();

    let user_md_path = memory_markdown_path(&env.layout, &env.principal, MemoryScope::User).unwrap();
    assert!(std::fs::read_to_string(&user_md_path).unwrap().contains("平时习惯简洁回复"));

    let fake = Arc::new(FakeProvider::new(vec![FakeOutcome::text("first"), FakeOutcome::text("second")]));
    let mut agent = Agent::new(fake.clone(), ToolRegistry::new(), Arc::new(DenyAll), Arc::new(VecSink::default()));
    agent.memory = Some(provider);

    let mut session =
        SessionState::new("s-mem", env._tmp.path(), PermissionEngine::new(PermissionMode::Manual, vec![]));
    session.identity = Some(env.principal.clone());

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

    // Confirm User memory was updated directly and can be archived via update/forget tools too.
    let p_clone = env.principal.clone();
    let direct_add = env
        .handle
        .call(move |s| {
            s.add_memory(&p_clone, "m-extra", MemoryScope::User, "temp", &[], MemorySource::User, None, None, None, 200)
        })
        .await
        .unwrap();
    assert_eq!(direct_add.status, MemoryStatus::Active);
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

    // Default profile (auto_adopt = false): extracted candidates land as pending_review with provenance.
    let env = setup(false).await;
    let provider = env.plugin.provider();
    provider.remember(&env.mem_ctx, MemoryScope::Profile, "Already stored fact".into(), vec![]).await.unwrap();

    let hook = env.plugin.pre_compact_hook(
        env.mem_ctx.clone(),
        Arc::new(StaticExtractor(Ok(vec![
            CandidateMemory {
                scope: MemoryScope::Profile,
                content: "  already   stored fact ".into(), // duplicate of existing pending item
                tags: vec!["dup".into()],
            },
            CandidateMemory {
                scope: MemoryScope::Profile,
                content: "Repository uses Rust 1.100.1".into(),
                tags: vec!["rust".into()],
            },
            CandidateMemory {
                scope: MemoryScope::Profile,
                content: "Repository uses Rust 1.100.1".into(), // duplicate within batch
                tags: vec!["rust".into()],
            },
            CandidateMemory {
                scope: MemoryScope::Workspace,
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

    let p_clone = env.principal.clone();
    let records = env.handle.call(move |s| s.list_memories(&p_clone, None, true, 20)).await.unwrap();
    // 1 pre-seeded + 2 new unique candidates.
    assert_eq!(records.len(), 3);
    let rust_rec = records.iter().find(|r| r.content == "Repository uses Rust 1.100.1").unwrap();
    assert_eq!(rust_rec.status, MemoryStatus::PendingReview);
    assert_eq!(rust_rec.source, MemorySource::Agent);
    assert_eq!(rust_rec.provenance.session_id.as_ref(), Some(&sid));
    assert_eq!(rust_rec.provenance.note.as_deref(), Some("pre_compact"));

    let ws_rec = records.iter().find(|r| r.scope == MemoryScope::Workspace).unwrap();
    assert_eq!(ws_rec.status, MemoryStatus::PendingReview);

    // Mirrored to Profile MEMORY.md under Pending Review.
    let prof_md =
        std::fs::read_to_string(memory_markdown_path(&env.layout, &env.principal, MemoryScope::Profile).unwrap())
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
