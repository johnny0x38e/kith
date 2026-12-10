#![allow(clippy::unwrap_used, clippy::expect_used)]

use async_trait::async_trait;
use futures::stream;
use kith_core::provider::{
    ChatRequest, FakeOutcome, FakeProvider, ModelInfo, Provider, ProviderError, ProviderEvent, ProviderStop,
    ProviderStream,
};
use kith_protocol::event::{AgentEvent, EventEnvelope, ItemDelta, StopReason};
use kith_protocol::ids::{ProfileId, SessionId, UserId, WorkspaceId};
use kith_protocol::model::{Principal, Role, WorkspaceKind};
use kith_protocol::permission::{PermissionMode, PermissionReply, RuleScope};
use kith_protocol::profile::{TEMPLATE_CODING, TEMPLATE_DAILY, template_by_id};
use kith_store::{SessionStatus, Store, StoreHandle};
use kithd::session::{
    CreateSessionParams, EventSubscription, SendDisposition, SessionError, SessionManager, SessionManagerConfig,
    SubscriptionError,
};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Notify, mpsc};

struct TestEnv {
    store: StoreHandle,
    admin: Principal,
    member: Principal,
    _tmp: tempfile::TempDir,
    work_dir: std::path::PathBuf,
}

impl TestEnv {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let work_dir = tmp.path().join("work");
        std::fs::create_dir_all(&work_dir).unwrap();

        let store = Store::open_in_memory().unwrap();
        let ws = WorkspaceId::new("w1");
        let admin_uid = UserId::new("u-admin");
        let member_uid = UserId::new("u-member");
        let admin_pid = ProfileId::new("p-admin");
        let member_pid = ProfileId::new("p-member");

        store
            .create_workspace_with_admin(&ws, WorkspaceKind::Household, "Home", "en", &admin_uid, "Admin", 100)
            .unwrap();
        let boot = Principal {
            workspace_id: ws.clone(),
            user_id: admin_uid.clone(),
            profile_id: ProfileId::new("boot"),
            role: Role::Admin,
        };
        store
            .create_profile(&boot, &admin_uid, &admin_pid, "coding", &template_by_id(TEMPLATE_CODING).unwrap(), 100)
            .unwrap();
        store.conn.execute("INSERT INTO users(id, workspace_id, display_name, role, created_at) VALUES (?1, ?2, 'Member', 'member', 100)", [member_uid.as_str(), ws.as_str()]).unwrap();
        store
            .create_profile(&boot, &member_uid, &member_pid, "daily", &template_by_id(TEMPLATE_DAILY).unwrap(), 100)
            .unwrap();

        let admin = store.principal(&ws, &admin_uid, &admin_pid).unwrap();
        let member = store.principal(&ws, &member_uid, &member_pid).unwrap();
        let handle = StoreHandle::spawn(store).unwrap();
        Self { store: handle, admin, member, _tmp: tmp, work_dir }
    }

    fn manager(&self, provider: Arc<dyn Provider>) -> SessionManager {
        let mut cfg = SessionManagerConfig::new(provider);
        cfg.default_cwd = self.work_dir.clone();
        SessionManager::new(self.store.clone(), cfg)
    }
}

/// Provider whose first stream emits one delta, signals `started`, and waits on `release` before
/// finishing. Subsequent calls emit a simple text completion.
struct GatedProvider {
    started: Arc<Notify>,
    release: Arc<Notify>,
    calls: std::sync::atomic::AtomicUsize,
}

impl GatedProvider {
    fn new() -> (Arc<Self>, Arc<Notify>, Arc<Notify>) {
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let p = Arc::new(Self {
            started: Arc::clone(&started),
            release: Arc::clone(&release),
            calls: std::sync::atomic::AtomicUsize::new(0),
        });
        (p, started, release)
    }
}

#[async_trait]
impl Provider for GatedProvider {
    fn id(&self) -> &str {
        "gated"
    }

    fn models(&self) -> Vec<ModelInfo> {
        vec![ModelInfo {
            id: "mock-1".into(),
            context_window: 100_000,
            max_output: 4096,
            supports_tools: true,
            supports_images: false,
            supports_thinking: false,
        }]
    }

    async fn stream(&self, _req: ChatRequest) -> Result<ProviderStream, ProviderError> {
        let call = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (tx, rx) = mpsc::channel::<Result<ProviderEvent, ProviderError>>(8);
        if call == 0 {
            let started = Arc::clone(&self.started);
            let release = Arc::clone(&self.release);
            tokio::spawn(async move {
                let _ = tx.send(Ok(ProviderEvent::TextDelta("part-1 ".into()))).await;
                started.notify_one();
                release.notified().await;
                let _ = tx.send(Ok(ProviderEvent::TextDelta("part-2".into()))).await;
                let _ = tx.send(Ok(ProviderEvent::Done(ProviderStop::EndTurn))).await;
            });
        } else {
            tokio::spawn(async move {
                let _ = tx.send(Ok(ProviderEvent::TextDelta(format!("turn-{call}-reply")))).await;
                let _ = tx.send(Ok(ProviderEvent::Done(ProviderStop::EndTurn))).await;
            });
        }
        let s = stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|item| (item, rx)) });
        Ok(Box::pin(s))
    }
}

async fn collect_until_turn_finished(sub: &mut EventSubscription) -> Vec<EventEnvelope> {
    let mut out = Vec::new();
    loop {
        let env = tokio::time::timeout(Duration::from_secs(5), sub.recv())
            .await
            .expect("timed out waiting for event")
            .expect("subscription failed");
        let done = matches!(env.event, AgentEvent::TurnFinished { .. });
        out.push(env);
        if done {
            break;
        }
    }
    out
}

#[tokio::test]
async fn create_session_applies_profile_defaults_and_enforces_tenancy() {
    let env = TestEnv::new();
    let mgr = env.manager(Arc::new(FakeProvider::new(vec![])));

    let meta = mgr.create_session(&env.member, CreateSessionParams::default()).await.unwrap();
    assert_eq!(meta.user_id, env.member.user_id);
    assert_eq!(meta.profile_id, env.member.profile_id);
    assert_eq!(meta.status, SessionStatus::Idle);
    assert_eq!(meta.permission_mode, template_by_id(TEMPLATE_DAILY).unwrap().config.permissions.mode);

    // Sessions are private to their owner, even from workspace admins.
    assert!(matches!(
        mgr.snapshot(&env.admin, &meta.id).await,
        Err(SessionError::Store(kith_store::StoreError::NotFound(_)))
    ));
    assert!(matches!(
        mgr.send_message(&env.admin, &meta.id, "hi".into()).await,
        Err(SessionError::Store(kith_store::StoreError::NotFound(_)))
    ));
    assert!(matches!(
        mgr.subscribe(&env.admin, &meta.id, None).await,
        Err(SessionError::Store(kith_store::StoreError::NotFound(_)))
    ));
}

#[tokio::test]
async fn background_turn_persists_durable_events_and_broadcasts_all_in_order() {
    let env = TestEnv::new();
    let provider = Arc::new(FakeProvider::new(vec![FakeOutcome::Stream(vec![
        Ok(ProviderEvent::TextDelta("hel".into())),
        Ok(ProviderEvent::TextDelta("lo".into())),
        Ok(ProviderEvent::Done(ProviderStop::EndTurn)),
    ])]));
    let mgr = env.manager(provider);

    let meta = mgr.create_session(&env.admin, CreateSessionParams::default()).await.unwrap();
    let mut live = mgr.subscribe(&env.admin, &meta.id, None).await.unwrap();

    let disp = mgr.send_message(&env.admin, &meta.id, "greet me".into()).await.unwrap();
    assert_eq!(disp, SendDisposition::Started);

    let events = collect_until_turn_finished(&mut live).await;
    mgr.wait_idle(&meta.id).await;

    // Live stream has strictly monotonic sequence numbers starting at 1, including ephemeral deltas.
    let seqs: Vec<u64> = events.iter().map(|e| e.seq).collect();
    let expected: Vec<u64> = (1..=events.len() as u64).collect();
    assert_eq!(seqs, expected);
    assert!(events.iter().any(|e| matches!(
        &e.event,
        AgentEvent::ItemDelta { delta: ItemDelta::Text { text }, .. } if text == "hel"
    )));
    assert!(matches!(events.last().map(|e| &e.event), Some(AgentEvent::TurnFinished { reason: StopReason::EndTurn })));

    // Durable event log contains only durable events, with identical sequence numbers.
    let sid = meta.id.clone();
    let persisted = env.store.call(move |s| s.list_events_after(&sid, 0)).await.unwrap();
    let live_durable: Vec<&EventEnvelope> = events.iter().filter(|e| e.event.is_durable()).collect();
    assert_eq!(persisted.len(), live_durable.len());
    for (p, l) in persisted.iter().zip(live_durable.iter()) {
        assert_eq!(p.seq, l.seq);
        assert_eq!(p.event, l.event);
    }

    let snap = mgr.snapshot(&env.admin, &meta.id).await.unwrap();
    assert_eq!(snap.status, SessionStatus::Idle);
    assert_eq!(snap.messages.len(), 2);
    assert_eq!(snap.messages[0].text(), "greet me");
    assert_eq!(snap.messages[1].text(), "hello");
    assert_eq!(snap.last_event_seq, persisted.last().unwrap().seq);
}

#[tokio::test]
async fn client_disconnect_does_not_stop_turn_and_reconnect_replays_cleanly() {
    let env = TestEnv::new();
    let (provider, started, release) = GatedProvider::new();
    let mgr = env.manager(provider);

    let meta = mgr.create_session(&env.admin, CreateSessionParams::default()).await.unwrap();
    let mut sub = mgr.subscribe(&env.admin, &meta.id, None).await.unwrap();

    mgr.send_message(&env.admin, &meta.id, "keep going".into()).await.unwrap();

    // Wait until the first delta arrives, then disconnect (drop the subscriber).
    let last_seen = loop {
        let ev = tokio::time::timeout(Duration::from_secs(5), sub.recv()).await.unwrap().unwrap();
        if matches!(&ev.event, AgentEvent::ItemDelta { delta: ItemDelta::Text { text }, .. } if text == "part-1 ") {
            break ev.seq;
        }
    };
    started.notified().await;
    drop(sub);

    // Let the provider finish with zero attached subscribers.
    release.notify_one();
    mgr.wait_idle(&meta.id).await;

    // Session finished and persisted its full answer despite the client disconnect.
    let snap = mgr.snapshot(&env.admin, &meta.id).await.unwrap();
    assert_eq!(snap.status, SessionStatus::Idle);
    assert_eq!(snap.messages.len(), 2);
    assert_eq!(snap.messages[1].text(), "part-1 part-2");

    // Reconnecting with `Last-Event-ID = last_seen` replays all remaining durable events.
    let mut reconnected = mgr.subscribe(&env.admin, &meta.id, Some(last_seen)).await.unwrap();
    let tail = collect_until_turn_finished(&mut reconnected).await;
    assert!(!tail.is_empty());
    assert!(tail.iter().all(|e| e.seq > last_seen && e.event.is_durable()));
    assert!(matches!(tail.last().map(|e| &e.event), Some(AgentEvent::TurnFinished { reason: StopReason::EndTurn })));
}

#[tokio::test]
async fn slow_subscriber_receives_resync_required() {
    let env = TestEnv::new();
    let mut stream_events: Vec<Result<ProviderEvent, ProviderError>> =
        (0..20).map(|i| Ok(ProviderEvent::TextDelta(format!("chunk-{i} ")))).collect();
    stream_events.push(Ok(ProviderEvent::Done(ProviderStop::EndTurn)));

    let mut cfg = SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![FakeOutcome::Stream(stream_events)])));
    cfg.default_cwd = env.work_dir.clone();
    cfg.event_channel_capacity = 2;
    let mgr = SessionManager::new(env.store.clone(), cfg);

    let meta = mgr.create_session(&env.admin, CreateSessionParams::default()).await.unwrap();
    let mut slow_sub = mgr.subscribe(&env.admin, &meta.id, None).await.unwrap();

    mgr.send_message(&env.admin, &meta.id, "spam".into()).await.unwrap();
    mgr.wait_idle(&meta.id).await;

    let err = slow_sub.recv().await.unwrap_err();
    assert!(matches!(err, SubscriptionError::ResyncRequired { skipped } if skipped > 0));
}

#[tokio::test]
async fn interactive_approval_allows_tool_and_audits_call() {
    let env = TestEnv::new();
    let target = env.work_dir.join("note.txt");
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("tc-1", "write", json!({ "path": target.to_string_lossy(), "content": "approved!" })),
        FakeOutcome::text("wrote note"),
    ]));
    let mgr = env.manager(provider);

    let meta = mgr
        .create_session(
            &env.admin,
            CreateSessionParams { permission_mode: Some(PermissionMode::Manual), ..Default::default() },
        )
        .await
        .unwrap();
    let mut sub = mgr.subscribe(&env.admin, &meta.id, None).await.unwrap();

    mgr.send_message(&env.admin, &meta.id, "write note".into()).await.unwrap();

    // Wait for PermissionRequested.
    let perm_req = loop {
        let ev = tokio::time::timeout(Duration::from_secs(5), sub.recv()).await.unwrap().unwrap();
        if let AgentEvent::PermissionRequested { request } = ev.event {
            break request;
        }
    };

    // Snapshot reflects the pending prompt (poll briefly for status transition after sink emit).
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let snap = mgr.snapshot(&env.admin, &meta.id).await.unwrap();
            if snap.status == SessionStatus::WaitingPermission && snap.pending_permissions.len() == 1 {
                assert_eq!(snap.pending_permissions[0].id, perm_req.id);
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();

    mgr.resolve_permission(&env.admin, &meta.id, &perm_req.id, PermissionReply::AllowOnce).await.unwrap();

    let rest = collect_until_turn_finished(&mut sub).await;
    mgr.wait_idle(&meta.id).await;
    assert!(rest.iter().any(|e| matches!(
        &e.event,
        AgentEvent::PermissionResolved { request_id, allowed: true, .. } if *request_id == perm_req.id
    )));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "approved!");

    let p = env.admin.clone();
    let calls = env.store.call(move |s| s.list_tool_calls(&p, None, 10)).await.unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].tool, "write");
}

#[tokio::test]
async fn interrupt_cancels_pending_approval_and_member_cannot_grant_workspace_rule() {
    let env = TestEnv::new();
    let target = env.work_dir.join("blocked.txt");
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("tc-1", "write", json!({ "path": target.to_string_lossy(), "content": "nope" })),
        FakeOutcome::text("should not run"),
    ]));
    let mgr = env.manager(provider);

    let meta = mgr
        .create_session(
            &env.member,
            CreateSessionParams { permission_mode: Some(PermissionMode::Manual), ..Default::default() },
        )
        .await
        .unwrap();
    let mut sub = mgr.subscribe(&env.member, &meta.id, None).await.unwrap();

    mgr.send_message(&env.member, &meta.id, "write blocked".into()).await.unwrap();

    let perm_req = loop {
        let ev = tokio::time::timeout(Duration::from_secs(5), sub.recv()).await.unwrap().unwrap();
        if let AgentEvent::PermissionRequested { request } = ev.event {
            break request;
        }
    };

    // Wait until the approver has registered the pending request.
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let snap = mgr.snapshot(&env.member, &meta.id).await.unwrap();
            if !snap.pending_permissions.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();

    // Non-admin member cannot grant a workspace-wide AllowAlways rule.
    let err = mgr
        .resolve_permission(
            &env.member,
            &meta.id,
            &perm_req.id,
            PermissionReply::AllowAlways { rule_scope: RuleScope::Workspace, pattern: "*".into() },
        )
        .await
        .unwrap_err();
    assert!(matches!(err, SessionError::Forbidden(_)));

    // Interrupt cancels the pending approval cleanly.
    assert!(mgr.interrupt(&env.member, &meta.id).await.unwrap());
    let rest = collect_until_turn_finished(&mut sub).await;
    mgr.wait_idle(&meta.id).await;

    assert!(rest.iter().any(|e| matches!(
        &e.event,
        AgentEvent::PermissionResolved { request_id, allowed: false, .. } if *request_id == perm_req.id
    )));
    assert!(matches!(
        rest.last().map(|e| &e.event),
        Some(AgentEvent::TurnFinished { reason: StopReason::Interrupted })
    ));
    assert!(!target.exists());
    let snap = mgr.snapshot(&env.member, &meta.id).await.unwrap();
    assert_eq!(snap.status, SessionStatus::Interrupted);
    assert!(snap.pending_permissions.is_empty());
}

#[tokio::test]
async fn follow_up_queues_behind_active_turn_and_runs_automatically() {
    let env = TestEnv::new();
    let (provider, started, release) = GatedProvider::new();
    let mgr = env.manager(provider);

    let meta = mgr.create_session(&env.admin, CreateSessionParams::default()).await.unwrap();
    let mut sub = mgr.subscribe(&env.admin, &meta.id, None).await.unwrap();

    assert_eq!(mgr.send_message(&env.admin, &meta.id, "first".into()).await.unwrap(), SendDisposition::Started);
    started.notified().await;

    assert_eq!(mgr.send_message(&env.admin, &meta.id, "second".into()).await.unwrap(), SendDisposition::Queued);

    release.notify_one();
    let first_events = collect_until_turn_finished(&mut sub).await;
    let second_events = collect_until_turn_finished(&mut sub).await;
    mgr.wait_idle(&meta.id).await;

    assert!(matches!(
        first_events.last().map(|e| &e.event),
        Some(AgentEvent::TurnFinished { reason: StopReason::EndTurn })
    ));
    assert!(matches!(
        second_events.last().map(|e| &e.event),
        Some(AgentEvent::TurnFinished { reason: StopReason::EndTurn })
    ));

    let snap = mgr.snapshot(&env.admin, &meta.id).await.unwrap();
    assert_eq!(snap.messages.len(), 4);
    assert_eq!(snap.messages[0].text(), "first");
    assert_eq!(snap.messages[1].text(), "part-1 part-2");
    assert_eq!(snap.messages[2].text(), "second");
    assert_eq!(snap.messages[3].text(), "turn-1-reply");
}

#[tokio::test]
async fn send_now_interrupts_active_turn_and_delivers_urgent_prompt() {
    let env = TestEnv::new();
    let (provider, started, _release) = GatedProvider::new();
    let mgr = env.manager(provider);

    let meta = mgr.create_session(&env.admin, CreateSessionParams::default()).await.unwrap();
    let mut sub = mgr.subscribe(&env.admin, &meta.id, None).await.unwrap();

    assert_eq!(mgr.send_message(&env.admin, &meta.id, "slow".into()).await.unwrap(), SendDisposition::Started);
    started.notified().await;

    assert_eq!(mgr.send_now(&env.admin, &meta.id, "urgent".into()).await.unwrap(), SendDisposition::Queued);

    let interrupted = collect_until_turn_finished(&mut sub).await;
    let urgent = collect_until_turn_finished(&mut sub).await;
    mgr.wait_idle(&meta.id).await;

    assert!(matches!(
        interrupted.last().map(|e| &e.event),
        Some(AgentEvent::TurnFinished { reason: StopReason::Interrupted })
    ));
    assert!(matches!(urgent.last().map(|e| &e.event), Some(AgentEvent::TurnFinished { reason: StopReason::EndTurn })));

    let snap = mgr.snapshot(&env.admin, &meta.id).await.unwrap();
    assert_eq!(snap.status, SessionStatus::Idle);
    assert_eq!(snap.messages.last().unwrap().text(), "turn-1-reply");
}

#[tokio::test]
async fn provider_error_emits_error_and_marks_session_error() {
    let env = TestEnv::new();
    let mgr = env.manager(Arc::new(FakeProvider::new(vec![FakeOutcome::auth()])));

    let meta = mgr.create_session(&env.admin, CreateSessionParams::default()).await.unwrap();
    let mut sub = mgr.subscribe(&env.admin, &meta.id, None).await.unwrap();

    mgr.send_message(&env.admin, &meta.id, "hi".into()).await.unwrap();
    let events = collect_until_turn_finished(&mut sub).await;
    mgr.wait_idle(&meta.id).await;

    assert!(events.iter().any(|e| matches!(&e.event, AgentEvent::Error { message } if message.contains("401"))));
    assert!(matches!(events.last().map(|e| &e.event), Some(AgentEvent::TurnFinished { reason: StopReason::Error })));

    let snap = mgr.snapshot(&env.admin, &meta.id).await.unwrap();
    assert_eq!(snap.status, SessionStatus::Error);
}

#[tokio::test]
async fn resumed_session_in_fresh_manager_continues_without_id_collision() {
    let env = TestEnv::new();
    let sid: SessionId;
    let first_last_seq: u64;
    {
        let mgr1 = env.manager(Arc::new(FakeProvider::new(vec![FakeOutcome::text("first reply")])));
        let meta = mgr1.create_session(&env.admin, CreateSessionParams::default()).await.unwrap();
        sid = meta.id.clone();
        mgr1.send_message(&env.admin, &sid, "hello 1".into()).await.unwrap();
        mgr1.wait_idle(&sid).await;
        first_last_seq = mgr1.snapshot(&env.admin, &sid).await.unwrap().last_event_seq;
        assert!(first_last_seq > 0);
    }

    // Fresh SessionManager over the same SQLite store simulates a daemon restart.
    let provider2 = Arc::new(FakeProvider::new(vec![FakeOutcome::text("second reply")]));
    let mgr2 = env.manager(Arc::clone(&provider2) as Arc<dyn Provider>);
    let mut sub = mgr2.subscribe(&env.admin, &sid, Some(first_last_seq)).await.unwrap();

    mgr2.send_message(&env.admin, &sid, "hello 2".into()).await.unwrap();
    let events = collect_until_turn_finished(&mut sub).await;
    mgr2.wait_idle(&sid).await;

    assert!(events.first().unwrap().seq > first_last_seq);
    assert!(matches!(events.last().map(|e| &e.event), Some(AgentEvent::TurnFinished { reason: StopReason::EndTurn })));

    // Provider received the restored conversation history before the new user prompt.
    let reqs = provider2.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].messages.len(), 3);
    assert_eq!(reqs[0].messages[0].text(), "hello 1");
    assert_eq!(reqs[0].messages[1].text(), "first reply");
    assert_eq!(reqs[0].messages[2].text(), "hello 2");

    let snap = mgr2.snapshot(&env.admin, &sid).await.unwrap();
    assert_eq!(snap.messages.len(), 4);
    assert_eq!(snap.messages[3].text(), "second reply");
}

#[tokio::test]
async fn steer_injects_into_running_turn_at_next_step_boundary() {
    let env = TestEnv::new();
    let target = env.work_dir.join("steered.txt");
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("tc-1", "write", json!({ "path": target.to_string_lossy(), "content": "v1" })),
        FakeOutcome::text("acknowledged steer"),
    ]));
    let mgr = env.manager(Arc::clone(&provider) as Arc<dyn Provider>);

    let meta = mgr
        .create_session(
            &env.admin,
            CreateSessionParams { permission_mode: Some(PermissionMode::Manual), ..Default::default() },
        )
        .await
        .unwrap();
    let mut sub = mgr.subscribe(&env.admin, &meta.id, None).await.unwrap();

    mgr.send_message(&env.admin, &meta.id, "do step 1".into()).await.unwrap();

    // Wait until step 1 pauses on approval, then steer before approving.
    let perm_req = loop {
        let ev = tokio::time::timeout(Duration::from_secs(5), sub.recv()).await.unwrap().unwrap();
        if let AgentEvent::PermissionRequested { request } = ev.event {
            break request;
        }
    };
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if !mgr.snapshot(&env.admin, &meta.id).await.unwrap().pending_permissions.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();

    assert_eq!(mgr.steer(&env.admin, &meta.id, "also mention Rust".into()).await.unwrap(), SendDisposition::Queued);
    mgr.resolve_permission(&env.admin, &meta.id, &perm_req.id, PermissionReply::AllowOnce).await.unwrap();

    let rest = collect_until_turn_finished(&mut sub).await;
    mgr.wait_idle(&meta.id).await;
    assert!(matches!(rest.last().map(|e| &e.event), Some(AgentEvent::TurnFinished { reason: StopReason::EndTurn })));

    let reqs = provider.requests();
    assert_eq!(reqs.len(), 2);
    assert!(reqs[1].messages.iter().any(|m| m.text().contains("also mention Rust")));
}

#[tokio::test]
async fn session_pinned_to_unconfigured_adopts_the_current_provider() {
    let env = TestEnv::new();
    let provider = Arc::new(FakeProvider::new(vec![FakeOutcome::text("ok")]));
    let mgr = env.manager(Arc::clone(&provider) as Arc<dyn Provider>);
    let sid = SessionId::new("s-old");
    env.store
        .call({
            let principal = env.admin.clone();
            let sid = sid.clone();
            move |store| {
                store.create_session(
                    &principal,
                    &sid,
                    None,
                    Some("unconfigured/unconfigured"),
                    PermissionMode::Manual,
                    None,
                    None,
                    100,
                )
            }
        })
        .await
        .unwrap();

    let listed = mgr.list_sessions(&env.admin, None, 10).await.unwrap();
    let row = listed.iter().find(|session| session.id == sid).unwrap();
    assert_eq!(row.model.as_deref(), Some("fake/mock-1"));

    mgr.send_message(&env.admin, &sid, "hi".into()).await.unwrap();
    mgr.wait_idle(&sid).await;
    let reqs = provider.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].model, "mock-1");
}

#[tokio::test]
async fn memory_plugin_toggle_controls_tools_and_prompt_injection() {
    use kith_protocol::memory::{MemoryScope, MemorySource};
    use kith_protocol::plugins;

    let env = TestEnv::new();
    let admin = env.admin.clone();
    env.store
        .call(move |s| {
            s.add_memory(
                &admin,
                "m-toggle",
                MemoryScope::User,
                "喜欢简洁回答",
                &[],
                MemorySource::User,
                None,
                None,
                None,
                10,
            )
        })
        .await
        .unwrap();

    let no_mem_pid = ProfileId::new("p-no-mem");
    let admin_p = env.admin.clone();
    let no_mem_pid_clone = no_mem_pid.clone();
    env.store
        .call(move |s| {
            let mut tmpl = template_by_id(TEMPLATE_CODING).unwrap();
            tmpl.config.plugins.insert(plugins::MEMORY.into(), kith_protocol::profile::PluginSetting::off());
            s.create_profile(&admin_p, &admin_p.user_id, &no_mem_pid_clone, "no-memory", &tmpl, 10)
        })
        .await
        .unwrap();

    let provider = Arc::new(FakeProvider::new(vec![FakeOutcome::text("on"), FakeOutcome::text("off")]));
    let mgr = env.manager(Arc::clone(&provider) as Arc<dyn Provider>);

    let s_on = mgr.create_session(&env.admin, CreateSessionParams::default()).await.unwrap();
    mgr.send_message(&env.admin, &s_on.id, "hi".into()).await.unwrap();
    mgr.wait_idle(&s_on.id).await;

    let mut no_mem_principal = env.admin.clone();
    no_mem_principal.profile_id = no_mem_pid;
    let s_off = mgr.create_session(&no_mem_principal, CreateSessionParams::default()).await.unwrap();
    mgr.send_message(&no_mem_principal, &s_off.id, "hi".into()).await.unwrap();
    mgr.wait_idle(&s_off.id).await;

    let reqs = provider.requests();
    assert_eq!(reqs.len(), 2);
    assert!(reqs[0].system.contains("喜欢简洁回答"));
    assert!(reqs[0].tools.iter().any(|t| t.name == "memory.search"));
    assert!(reqs[0].tools.iter().any(|t| t.name == "memory.remember"));

    assert!(!reqs[1].system.contains("喜欢简洁回答"));
    assert!(reqs[1].tools.iter().all(|t| !t.name.starts_with("memory.")));
}

#[tokio::test]
async fn compaction_uses_profile_compaction_model_and_precompact_writes_pending_memory() {
    use kith_core::compaction::CompactionPolicy;
    use kith_core::provider::ProviderRegistry;
    use kith_protocol::event::{ItemDone, ItemStart};
    use kith_protocol::memory::{MemoryScope, MemorySource, MemoryStatus};
    use kith_protocol::profile::PluginSetting;
    use kith_store::layout::DataLayout;
    use kith_store::memory_markdown::memory_markdown_path;

    let tmp = tempfile::tempdir().unwrap();
    let layout = DataLayout::new(tmp.path());
    let raw_store = Store::open(layout.db_path()).unwrap();
    let ws = WorkspaceId::new("w1");
    let uid = UserId::new("u1");
    let pid = ProfileId::new("p1");
    raw_store.create_workspace_with_admin(&ws, WorkspaceKind::Personal, "Home", "en", &uid, "Johnny", 1).unwrap();
    let boot = Principal {
        workspace_id: ws.clone(),
        user_id: uid.clone(),
        profile_id: ProfileId::new("boot"),
        role: Role::Admin,
    };
    let mut tmpl = template_by_id(TEMPLATE_CODING).unwrap();
    tmpl.config.model.compaction_model = Some("cheap/mini-1".into());
    tmpl.config.limits.compact_cap_tokens = Some(120);
    tmpl.config.memory.auto_adopt = false;
    raw_store.create_profile(&boot, &uid, &pid, "coding", &tmpl, 1).unwrap();
    let principal = raw_store.principal(&ws, &uid, &pid).unwrap();

    // Second profile with compaction_model set, but memory plugin disabled.
    let pid_no_mem = ProfileId::new("p2");
    let mut tmpl_no_mem = tmpl.clone();
    tmpl_no_mem.config.plugins.insert(kith_protocol::plugins::MEMORY.into(), PluginSetting::off());
    raw_store.create_profile(&boot, &uid, &pid_no_mem, "no-mem", &tmpl_no_mem, 1).unwrap();
    let principal_no_mem = raw_store.principal(&ws, &uid, &pid_no_mem).unwrap();

    let store = StoreHandle::spawn(raw_store).unwrap();

    let main_provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::text("turn-1 answer"),
        FakeOutcome::text("turn-2 answer after compaction"),
        FakeOutcome::text("no-mem turn-1"),
        FakeOutcome::text("no-mem turn-2"),
    ]));
    // Cheap compaction provider receives:
    // 1. PreCompact memory extraction (session 1)
    // 2. Compaction summary (session 1)
    // 3. Compaction summary (session 2 — memory disabled, so no PreCompact extraction call)
    let cheap_provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::text(
            r#"{"memories":[{"scope":"profile","content":"Always run just ci before pushing","tags":["ci"]}]}"#,
        ),
        FakeOutcome::text("## Goal\nShip K-073\n## Next step\nVerify tests"),
        FakeOutcome::text("## Goal\nNo-memory session summary"),
    ]));

    let registry =
        ProviderRegistry::single(main_provider.clone(), "main-1").with_provider("cheap", cheap_provider.clone());
    let mut cfg = SessionManagerConfig::with_providers(registry);
    cfg.data_layout = Some(layout.clone());
    cfg.compaction_policy = CompactionPolicy { keep_recent_tokens: 20, ..CompactionPolicy::default() };
    let mgr = SessionManager::new(store.clone(), cfg);

    // Session 1: memory enabled + compaction_model = cheap/mini-1.
    let meta = mgr.create_session(&principal, CreateSessionParams::default()).await.unwrap();
    let mut sub = mgr.subscribe(&principal, &meta.id, None).await.unwrap();
    mgr.send_message(&principal, &meta.id, "alpha ".repeat(140)).await.unwrap();
    let _ = collect_until_turn_finished(&mut sub).await;

    mgr.send_message(&principal, &meta.id, "short second turn".into()).await.unwrap();
    let events = collect_until_turn_finished(&mut sub).await;
    assert!(events.iter().any(|e| matches!(e.event, AgentEvent::ItemStarted { item: ItemStart::Compaction, .. })));
    assert!(
        events.iter().any(|e| matches!(e.event, AgentEvent::ItemCompleted { item: ItemDone::Compaction { .. }, .. }))
    );

    // Candidate memory written by PreCompact hook as pending_review with session provenance.
    let p_check = principal.clone();
    let memories = store.call(move |s| s.list_memories(&p_check, None, true, 20)).await.unwrap();
    assert_eq!(memories.len(), 1);
    assert_eq!(memories[0].scope, MemoryScope::Profile);
    assert_eq!(memories[0].content, "Always run just ci before pushing");
    assert_eq!(memories[0].status, MemoryStatus::PendingReview);
    assert_eq!(memories[0].source, MemorySource::Agent);
    assert_eq!(memories[0].provenance.session_id.as_ref(), Some(&meta.id));
    assert_eq!(memories[0].provenance.note.as_deref(), Some("pre_compact"));

    let md = std::fs::read_to_string(memory_markdown_path(&layout, &principal, MemoryScope::Profile).unwrap()).unwrap();
    assert!(md.contains("Always run just ci before pushing"));

    // Session 2: memory disabled -> compaction still uses cheap/mini-1 to summarize, skips extraction.
    let meta2 = mgr.create_session(&principal_no_mem, CreateSessionParams::default()).await.unwrap();
    let mut sub2 = mgr.subscribe(&principal_no_mem, &meta2.id, None).await.unwrap();
    mgr.send_message(&principal_no_mem, &meta2.id, "beta ".repeat(140)).await.unwrap();
    let _ = collect_until_turn_finished(&mut sub2).await;

    mgr.send_message(&principal_no_mem, &meta2.id, "second turn no mem".into()).await.unwrap();
    let events2 = collect_until_turn_finished(&mut sub2).await;
    assert!(
        events2.iter().any(|e| matches!(e.event, AgentEvent::ItemCompleted { item: ItemDone::Compaction { .. }, .. }))
    );

    // Verify routing: main turns went to main_provider (main-1); extraction + summaries went to cheap_provider (mini-1).
    let main_reqs = main_provider.requests();
    assert_eq!(main_reqs.len(), 4);
    assert!(main_reqs.iter().all(|r| r.model == "main-1"));
    assert!(main_reqs[1].messages[0].text().contains("Ship K-073"));
    assert!(main_reqs[3].messages[0].text().contains("No-memory session summary"));

    let cheap_reqs = cheap_provider.requests();
    assert_eq!(cheap_reqs.len(), 3);
    assert!(cheap_reqs.iter().all(|r| r.model == "mini-1" && r.tools.is_empty()));
}
