#![allow(clippy::unwrap_used, clippy::expect_used)]

use async_trait::async_trait;
use futures::stream;
use kith_core::provider::{
    ChatRequest, FakeOutcome, FakeProvider, ModelInfo, Provider, ProviderError, ProviderEvent, ProviderStop,
    ProviderStream,
};
use kith_protocol::config::SaveConfigRequest;
use kith_protocol::event::{AgentEvent, EventEnvelope, ItemDelta, StopReason};
use kith_protocol::ids::{ProjectId, SessionId};
use kith_protocol::permission::{PermissionMode, PermissionReply};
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
    _tmp: tempfile::TempDir,
    work_dir: std::path::PathBuf,
}

impl TestEnv {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let work_dir = tmp.path().join("work");
        std::fs::create_dir_all(&work_dir).unwrap();

        let store = Store::open_in_memory().unwrap();
        let handle = StoreHandle::spawn(store).unwrap();
        Self { store: handle, _tmp: tmp, work_dir }
    }

    fn manager(&self, provider: Arc<dyn Provider>) -> SessionManager {
        let mut cfg = SessionManagerConfig::new(provider).without_model_titles();
        cfg.default_cwd = self.work_dir.clone();
        cfg.data_layout = Some(kith_store::layout::DataLayout::new(self._tmp.path()));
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
            capabilities: Default::default(),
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
async fn create_session_applies_config_defaults_and_registers_project() {
    let env = TestEnv::new();
    let mgr = env.manager(Arc::new(FakeProvider::new(vec![])));
    let meta = mgr
        .create_session(CreateSessionParams { cwd: Some(env.work_dir.clone()), ..Default::default() })
        .await
        .unwrap();
    assert_eq!(meta.status, SessionStatus::Idle);
    assert_eq!(meta.permission_mode, PermissionMode::Auto);
    assert_eq!(mgr.snapshot(&meta.id).await.unwrap().project_id, meta.project_id);
    assert!(matches!(
        mgr.snapshot(&SessionId::new("missing")).await,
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

    let meta = mgr.create_session(CreateSessionParams::default()).await.unwrap();
    let mut live = mgr.subscribe(&meta.id, None).await.unwrap();

    let disp = mgr.send_message(&meta.id, "greet me".into()).await.unwrap();
    assert_eq!(disp, SendDisposition::Started);

    let mut events = collect_until_turn_finished(&mut live).await;
    assert!(matches!(events.last().map(|e| &e.event), Some(AgentEvent::TurnFinished { reason: StopReason::EndTurn })));
    loop {
        let event = tokio::time::timeout(Duration::from_secs(5), live.recv())
            .await
            .expect("timed out waiting for turn file result")
            .expect("subscription failed");
        let ready = matches!(event.event, AgentEvent::TurnFilesReady { turn: 1 });
        events.push(event);
        if ready {
            break;
        }
    }
    mgr.wait_idle(&meta.id).await;

    // Live stream has strictly monotonic sequence numbers starting at 1, including ephemeral deltas.
    let seqs: Vec<u64> = events.iter().map(|e| e.seq).collect();
    let expected: Vec<u64> = (1..=events.len() as u64).collect();
    assert_eq!(seqs, expected);
    assert!(events.iter().any(|e| matches!(
        &e.event,
        AgentEvent::ItemDelta { delta: ItemDelta::Text { text }, .. } if text == "hel"
    )));
    assert!(matches!(events.last().map(|e| &e.event), Some(AgentEvent::TurnFilesReady { turn: 1 })));

    // Durable event log contains only durable events, with identical sequence numbers.
    let sid = meta.id.clone();
    let persisted = env.store.call(move |s| s.list_events_after(&sid, 0)).await.unwrap();
    let live_durable: Vec<&EventEnvelope> = events.iter().filter(|e| e.event.is_durable()).collect();
    assert_eq!(persisted.len(), live_durable.len());
    for (p, l) in persisted.iter().zip(live_durable.iter()) {
        assert_eq!(p.seq, l.seq);
        assert_eq!(p.event, l.event);
    }

    let snap = mgr.snapshot(&meta.id).await.unwrap();
    assert_eq!(snap.status, SessionStatus::Idle);
    assert_eq!(snap.messages.len(), 2);
    assert_eq!(snap.messages[0].text(), "greet me");
    assert_eq!(snap.messages[1].text(), "hello");
    assert_eq!(snap.last_event_seq, persisted.last().unwrap().seq);
}

#[tokio::test]
async fn context_splits_prompt_tools_and_messages_and_reports_cache_usage() {
    let env = TestEnv::new();
    let usage = kith_protocol::event::Usage {
        input_tokens: 200,
        output_tokens: 10,
        cache_read_tokens: 150,
        cache_write_tokens: 20,
        reasoning_tokens: 0,
    };
    let mgr = env.manager(Arc::new(FakeProvider::new(vec![FakeOutcome::text_with_usage("hello", usage.clone())])));
    // Default create is a no-project session, which does not load AGENTS.md.
    let meta = mgr
        .create_session(CreateSessionParams { cwd: Some(env.work_dir.clone()), ..Default::default() })
        .await
        .unwrap();
    std::fs::write(env.work_dir.join("AGENTS.md"), "project rule for the context view").unwrap();
    let before = mgr.context(&meta.id).await.unwrap();
    assert!(before.approx_tokens.prompt > 0);
    assert!(before.approx_tokens.rules > 0);
    assert_eq!(
        before.approx_tokens.system,
        before.approx_tokens.prompt
            + before.approx_tokens.rules
            + before.approx_tokens.skills
            + before.approx_tokens.memory
            + before.approx_tokens.plugins
    );
    assert_eq!(before.approx_tokens.tools, before.approx_tokens.tool_definitions + before.approx_tokens.mcp_tools);
    assert_eq!(before.last_turn_usage.input_tokens, 0);

    mgr.send_message(&meta.id, "greet me".into()).await.unwrap();
    mgr.wait_idle(&meta.id).await;
    let after = mgr.context(&meta.id).await.unwrap();
    assert!(after.approx_tokens.conversation > 0);
    assert_eq!(after.last_turn_usage.input_tokens, 200);
    assert_eq!(after.last_turn_usage.cache_read_tokens, 150);
    assert_eq!(after.session_usage.usage.cache_read_tokens, 150);
    // Occupancy is the last request input plus the assistant reply appended after that request.
    assert_eq!(after.used_tokens, 200 + kith_protocol::context::approx_tokens("hello"));
    assert!(after.context_window > 0);
}

#[tokio::test]
async fn client_disconnect_does_not_stop_turn_and_reconnect_replays_cleanly() {
    let env = TestEnv::new();
    let (provider, started, release) = GatedProvider::new();
    let mgr = env.manager(provider);

    let meta = mgr.create_session(CreateSessionParams::default()).await.unwrap();
    let mut sub = mgr.subscribe(&meta.id, None).await.unwrap();

    mgr.send_message(&meta.id, "keep going".into()).await.unwrap();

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
    let snap = mgr.snapshot(&meta.id).await.unwrap();
    assert_eq!(snap.status, SessionStatus::Idle);
    assert_eq!(snap.messages.len(), 2);
    assert_eq!(snap.messages[1].text(), "part-1 part-2");

    // Reconnecting with `Last-Event-ID = last_seen` replays all remaining durable events.
    let mut reconnected = mgr.subscribe(&meta.id, Some(last_seen)).await.unwrap();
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

    let mut cfg = SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![FakeOutcome::Stream(stream_events)])))
        .without_model_titles();
    cfg.default_cwd = env.work_dir.clone();
    cfg.event_channel_capacity = 2;
    let mgr = SessionManager::new(env.store.clone(), cfg);

    let meta = mgr.create_session(CreateSessionParams::default()).await.unwrap();
    let mut slow_sub = mgr.subscribe(&meta.id, None).await.unwrap();

    mgr.send_message(&meta.id, "spam".into()).await.unwrap();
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
        .create_session(CreateSessionParams { permission_mode: Some(PermissionMode::Ask), ..Default::default() })
        .await
        .unwrap();
    let mut sub = mgr.subscribe(&meta.id, None).await.unwrap();

    mgr.send_message(&meta.id, "write note".into()).await.unwrap();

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
            let snap = mgr.snapshot(&meta.id).await.unwrap();
            if snap.status == SessionStatus::WaitingPermission && snap.pending_permissions.len() == 1 {
                assert_eq!(snap.pending_permissions[0].id, perm_req.id);
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();

    mgr.resolve_permission(&meta.id, &perm_req.id, PermissionReply::AllowOnce).await.unwrap();

    let rest = collect_until_turn_finished(&mut sub).await;
    mgr.wait_idle(&meta.id).await;
    assert!(rest.iter().any(|e| matches!(
        &e.event,
        AgentEvent::PermissionResolved { request_id, allowed: true, .. } if *request_id == perm_req.id
    )));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "approved!");

    // The answered prompt comes back with the snapshot so clients can redraw its card.
    let snap = mgr.snapshot(&meta.id).await.unwrap();
    assert!(snap.pending_permissions.is_empty());
    assert!(matches!(
        snap.resolved_prompts.as_slice(),
        [kith_protocol::event::PromptRecord::Permission {
            request,
            allowed: true,
            reply: Some(PermissionReply::AllowOnce),
            ..
        }] if request.id == perm_req.id
    ));

    let sid = meta.id.clone();
    let calls = env
        .store
        .call(move |s| kith_store::audit_repo::AuditRepository::new(&s.conn).list_session(&sid, 10))
        .await
        .unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].tool, "write");
}

#[tokio::test]
async fn interrupt_cancels_pending_approval() {
    let env = TestEnv::new();
    let target = env.work_dir.join("blocked.txt");
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("tc-1", "write", json!({ "path": target.to_string_lossy(), "content": "nope" })),
        FakeOutcome::text("should not run"),
    ]));
    let mgr = env.manager(provider);

    let meta = mgr
        .create_session(CreateSessionParams { permission_mode: Some(PermissionMode::Ask), ..Default::default() })
        .await
        .unwrap();
    let mut sub = mgr.subscribe(&meta.id, None).await.unwrap();

    mgr.send_message(&meta.id, "write blocked".into()).await.unwrap();

    let perm_req = loop {
        let ev = tokio::time::timeout(Duration::from_secs(5), sub.recv()).await.unwrap().unwrap();
        if let AgentEvent::PermissionRequested { request } = ev.event {
            break request;
        }
    };

    // Wait until the approver has registered the pending request.
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let snap = mgr.snapshot(&meta.id).await.unwrap();
            if !snap.pending_permissions.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();

    // Interrupt cancels the pending approval cleanly.
    assert!(mgr.interrupt(&meta.id).await.unwrap());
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
    let snap = mgr.snapshot(&meta.id).await.unwrap();
    assert_eq!(snap.status, SessionStatus::Interrupted);
    assert!(snap.pending_permissions.is_empty());
}

#[tokio::test]
async fn follow_up_queues_behind_active_turn_and_runs_automatically() {
    let env = TestEnv::new();
    let (provider, started, release) = GatedProvider::new();
    let mgr = env.manager(provider);

    let meta = mgr.create_session(CreateSessionParams::default()).await.unwrap();
    let mut sub = mgr.subscribe(&meta.id, None).await.unwrap();

    assert_eq!(mgr.send_message(&meta.id, "first".into()).await.unwrap(), SendDisposition::Started);
    started.notified().await;

    assert_eq!(mgr.send_message(&meta.id, "second".into()).await.unwrap(), SendDisposition::Queued);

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

    let snap = mgr.snapshot(&meta.id).await.unwrap();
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

    let meta = mgr.create_session(CreateSessionParams::default()).await.unwrap();
    let mut sub = mgr.subscribe(&meta.id, None).await.unwrap();

    assert_eq!(mgr.send_message(&meta.id, "slow".into()).await.unwrap(), SendDisposition::Started);
    started.notified().await;

    assert_eq!(mgr.send_now(&meta.id, "urgent".into()).await.unwrap(), SendDisposition::Queued);

    let interrupted = collect_until_turn_finished(&mut sub).await;
    let urgent = collect_until_turn_finished(&mut sub).await;
    mgr.wait_idle(&meta.id).await;

    assert!(matches!(
        interrupted.last().map(|e| &e.event),
        Some(AgentEvent::TurnFinished { reason: StopReason::Interrupted })
    ));
    assert!(matches!(urgent.last().map(|e| &e.event), Some(AgentEvent::TurnFinished { reason: StopReason::EndTurn })));

    let snap = mgr.snapshot(&meta.id).await.unwrap();
    assert_eq!(snap.status, SessionStatus::Idle);
    assert_eq!(snap.messages.last().unwrap().text(), "turn-1-reply");
}

#[tokio::test]
async fn provider_error_emits_error_and_marks_session_error() {
    let env = TestEnv::new();
    let mgr = env.manager(Arc::new(FakeProvider::new(vec![FakeOutcome::auth()])));

    let meta = mgr.create_session(CreateSessionParams::default()).await.unwrap();
    let mut sub = mgr.subscribe(&meta.id, None).await.unwrap();

    mgr.send_message(&meta.id, "hi".into()).await.unwrap();
    let events = collect_until_turn_finished(&mut sub).await;
    mgr.wait_idle(&meta.id).await;

    assert!(events.iter().any(|e| matches!(&e.event, AgentEvent::Error { message } if message.contains("401"))));
    assert!(matches!(events.last().map(|e| &e.event), Some(AgentEvent::TurnFinished { reason: StopReason::Error })));

    let snap = mgr.snapshot(&meta.id).await.unwrap();
    assert_eq!(snap.status, SessionStatus::Error);
}

#[tokio::test]
async fn resumed_session_in_fresh_manager_continues_without_id_collision() {
    let env = TestEnv::new();
    let sid: SessionId;
    let first_last_seq: u64;
    {
        let mgr1 = env.manager(Arc::new(FakeProvider::new(vec![FakeOutcome::text("first reply")])));
        let meta = mgr1.create_session(CreateSessionParams::default()).await.unwrap();
        sid = meta.id.clone();
        mgr1.send_message(&sid, "hello 1".into()).await.unwrap();
        mgr1.wait_idle(&sid).await;
        first_last_seq = mgr1.snapshot(&sid).await.unwrap().last_event_seq;
        assert!(first_last_seq > 0);
    }

    // Fresh SessionManager over the same SQLite store simulates a daemon restart.
    let provider2 = Arc::new(FakeProvider::new(vec![FakeOutcome::text("second reply")]));
    let mgr2 = env.manager(Arc::clone(&provider2) as Arc<dyn Provider>);
    let mut sub = mgr2.subscribe(&sid, Some(first_last_seq)).await.unwrap();

    mgr2.send_message(&sid, "hello 2".into()).await.unwrap();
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

    let snap = mgr2.snapshot(&sid).await.unwrap();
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
        .create_session(CreateSessionParams { permission_mode: Some(PermissionMode::Ask), ..Default::default() })
        .await
        .unwrap();
    let mut sub = mgr.subscribe(&meta.id, None).await.unwrap();

    mgr.send_message(&meta.id, "do step 1".into()).await.unwrap();

    // Wait until step 1 pauses on approval, then steer before approving.
    let perm_req = loop {
        let ev = tokio::time::timeout(Duration::from_secs(5), sub.recv()).await.unwrap().unwrap();
        if let AgentEvent::PermissionRequested { request } = ev.event {
            break request;
        }
    };
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if !mgr.snapshot(&meta.id).await.unwrap().pending_permissions.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();

    assert_eq!(mgr.steer(&meta.id, "also mention Rust".into()).await.unwrap(), SendDisposition::Queued);
    mgr.resolve_permission(&meta.id, &perm_req.id, PermissionReply::AllowOnce).await.unwrap();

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
            let sid = sid.clone();
            move |store| {
                let project = ProjectId::new("project");
                kith_store::project_repo::ProjectRepository::new(&store.conn).create(
                    &project,
                    "/unconfigured",
                    "repo",
                    100,
                )?;
                kith_store::session_repo::SessionRepository::new(&store.conn).create(
                    kith_store::session_repo::NewSessionRecord {
                        id: &sid,
                        project_id: Some(&project),
                        parent_session_id: None,
                        subagent: None,
                        cwd: None,
                        model: Some("unconfigured/unconfigured"),
                        permission_mode: PermissionMode::Ask,
                        config: Default::default(),
                        created_at: 100,
                    },
                )
            }
        })
        .await
        .unwrap();

    let listed = mgr.list_sessions(None, 10).await.unwrap();
    let row = listed.iter().find(|session| session.id == sid).unwrap();
    assert_eq!(row.model.as_deref(), Some("fake/mock-1"));

    mgr.send_message(&sid, "hi".into()).await.unwrap();
    mgr.wait_idle(&sid).await;
    let reqs = provider.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].model, "mock-1");
}

#[tokio::test]
async fn memory_setting_controls_tools_and_prompt_injection() {
    use kith_plugin_api::memory::{MemoryContext, MemoryProvider};
    use kith_protocol::memory::MemoryScope;
    use kith_store::BuiltinMemoryPlugin;

    let env = TestEnv::new();
    let provider = Arc::new(FakeProvider::new(vec![FakeOutcome::text("on"), FakeOutcome::text("off")]));
    let mgr = env.manager(provider.clone());
    let on = mgr
        .create_session(CreateSessionParams { cwd: Some(env.work_dir.clone()), ..Default::default() })
        .await
        .unwrap();
    let plugin =
        BuiltinMemoryPlugin::new(env.store.clone(), Some(kith_store::layout::DataLayout::new(env._tmp.path())));
    plugin
        .provider()
        .remember(
            &MemoryContext::new(on.project_id.clone().unwrap()),
            MemoryScope::Global,
            "喜欢简洁回答".into(),
            vec![],
        )
        .await
        .unwrap();
    mgr.send_message(&on.id, "hi".into()).await.unwrap();
    mgr.wait_idle(&on.id).await;
    let project = on.project_id.clone().unwrap();
    env.store
        .call(move |s| kith_store::project_repo::ProjectRepository::new(&s.conn).set_memory_enabled(&project, false))
        .await
        .unwrap();
    std::fs::write(env._tmp.path().join("config.toml"), "[memory]\nglobal = false\n").unwrap();
    let off = mgr
        .create_session(CreateSessionParams { cwd: Some(env.work_dir.clone()), ..Default::default() })
        .await
        .unwrap();
    mgr.send_message(&off.id, "hi".into()).await.unwrap();
    mgr.wait_idle(&off.id).await;
    let requests = provider.requests();
    assert!(requests[0].system.contains("喜欢简洁回答"));
    assert!(requests[0].tools.iter().any(|t| t.name == "memory.search"));
    assert!(!requests[1].system.contains("喜欢简洁回答"));
    assert!(requests[1].tools.iter().all(|t| !t.name.starts_with("memory.")));
}

#[tokio::test]
async fn thinking_is_resolved_again_for_each_turn() {
    use kith_core::provider::{ProviderRegistry, ReasoningEffort, ThinkingMode};
    let env = TestEnv::new();
    let model = "vendor/model";
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::text("first"),
        FakeOutcome::text("second"),
        FakeOutcome::text("third"),
    ]));
    let mut config =
        SessionManagerConfig::with_providers(ProviderRegistry::single(provider.clone(), model)).without_model_titles();
    config.default_cwd = env.work_dir.clone();
    config.data_layout = Some(kith_store::layout::DataLayout::new(env._tmp.path()));
    let manager = SessionManager::new(env.store.clone(), config);
    let session = manager.create_session(Default::default()).await.unwrap();
    let path = env._tmp.path().join("config.toml");
    for (index, capability) in
        ["", r#"reasoning = { kind = "effort", levels = ["none","high"], default = "none" }"#, "reasoning = false"]
            .into_iter()
            .enumerate()
    {
        std::fs::write(
            &path,
            format!(
                r#"
            [model.thinking.fake]
            "vendor/model" = {{ effort = "high" }}
            [model.overrides.fake."vendor/model"]
            {capability}
        "#
            ),
        )
        .unwrap();
        manager.send_message(&session.id, "hello".into()).await.unwrap();
        manager.wait_idle(&session.id).await;
        let req = &provider.requests()[index];
        assert_eq!(req.model, model);
        assert_eq!(
            req.thinking,
            if index == 1 { ThinkingMode::Effort(ReasoningEffort::High) } else { ThinkingMode::ProviderDefault }
        );
    }
}

#[tokio::test]
async fn auto_classifier_uses_configured_provider_or_session_model() {
    use kith_core::provider::ProviderRegistry;

    for independent in [false, true] {
        let env = TestEnv::new();
        let config = if independent {
            "[model]\nclassifier_model = { provider = \"cheap\", model = \"reviewer\" }\n"
        } else {
            ""
        };
        std::fs::write(env._tmp.path().join("config.toml"), config).unwrap();
        let external = tempfile::tempdir().unwrap();
        let outside = external.path().join("result.txt");
        let mut main_script = vec![FakeOutcome::tool("c1", "write", json!({"path": outside, "content":"ok"}))];
        if !independent {
            main_script.push(FakeOutcome::text("ALLOW"));
        }
        main_script.push(FakeOutcome::text("done"));
        let main = Arc::new(FakeProvider::new(main_script));
        let cheap = Arc::new(FakeProvider::new(vec![FakeOutcome::text("ALLOW")]));
        let registry = ProviderRegistry::single(main.clone(), "main-model").with_provider("cheap", cheap.clone());
        let mut config = SessionManagerConfig::with_providers(registry).without_model_titles();
        config.default_cwd = env.work_dir.clone();
        config.data_layout = Some(kith_store::layout::DataLayout::new(env._tmp.path()));
        let manager = SessionManager::new(env.store.clone(), config);
        let session = manager
            .create_session(CreateSessionParams { permission_mode: Some(PermissionMode::Auto), ..Default::default() })
            .await
            .unwrap();
        manager.send_message(&session.id, "write result.txt".into()).await.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(10), manager.wait_idle(&session.id)).await.unwrap();
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "ok");
        if independent {
            assert_eq!(cheap.requests().len(), 1);
            assert_eq!(cheap.requests()[0].model, "reviewer");
            assert_eq!(main.requests().len(), 2);
        } else {
            assert!(cheap.requests().is_empty());
            assert_eq!(main.requests().len(), 3);
            assert_eq!(main.requests()[1].model, "main-model");
        }
    }
}

#[tokio::test]
async fn auto_classifier_tracks_settings_and_model_switches_in_one_session() {
    use kith_core::provider::ProviderRegistry;

    let env = TestEnv::new();
    let external = tempfile::tempdir().unwrap();
    let write = |id: &str| FakeOutcome::tool(id, "write", json!({"path": external.path().join(id), "content": "ok"}));
    let main = Arc::new(FakeProvider::new(vec![
        write("first"),
        FakeOutcome::text("done"),
        write("second"),
        FakeOutcome::text("done"),
        write("follow"),
        FakeOutcome::text("ALLOW"),
        FakeOutcome::text("done"),
    ]));
    let reviewer = Arc::new(FakeProvider::new(vec![FakeOutcome::text("ALLOW"), FakeOutcome::text("ALLOW")]));
    let other =
        Arc::new(FakeProvider::new(vec![write("switched"), FakeOutcome::text("ALLOW"), FakeOutcome::text("done")]));
    let registry = ProviderRegistry::single(main.clone(), "main-model")
        .with_provider("cheap", reviewer.clone())
        .with_provider("other", other.clone());
    let mut config = SessionManagerConfig::with_providers(registry).without_model_titles();
    config.default_cwd = env.work_dir.clone();
    config.data_layout = Some(kith_store::layout::DataLayout::new(env._tmp.path()));
    let manager = SessionManager::new(env.store.clone(), config);
    let mut prefs = manager.config().await.unwrap();
    prefs.permissions.mode = PermissionMode::Auto;
    prefs.model.classifier_model = Some("cheap/first".into());
    let previous = manager.config().await.unwrap();
    manager.save_config(SaveConfigRequest { previous, config: prefs.clone() }).await.unwrap();
    let session = manager.create_session(Default::default()).await.unwrap();

    let run = async |id: &str| {
        manager.send_message(&session.id, format!("write {id}")).await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), manager.wait_idle(&session.id)).await.unwrap();
        assert_eq!(std::fs::read_to_string(external.path().join(id)).unwrap(), "ok");
    };
    run("first").await;
    prefs.model.classifier_model = Some("cheap/vendor/second".into());
    let previous = manager.config().await.unwrap();
    manager.save_config(SaveConfigRequest { previous, config: prefs.clone() }).await.unwrap();
    run("second").await;
    prefs.model.classifier_model = None;
    let previous = manager.config().await.unwrap();
    manager.save_config(SaveConfigRequest { previous, config: prefs }).await.unwrap();
    run("follow").await;
    manager.select_model(&session.id, "other".into(), "new-model".into()).await.unwrap();
    run("switched").await;

    let reviews = reviewer.requests();
    assert_eq!(reviews.len(), 2);
    assert_eq!(reviews[0].model, "first");
    assert_eq!(reviews[1].model, "vendor/second");
    let review_models = |provider: &FakeProvider| {
        provider.requests().into_iter().filter(|r| r.tools.is_empty()).map(|r| r.model).collect::<Vec<_>>()
    };
    assert_eq!(review_models(&main), ["main-model"]);
    assert_eq!(review_models(&other), ["new-model"]);
}

#[tokio::test]
async fn auto_classifier_unavailable_on_resume_asks_for_the_whole_turn() {
    let env = TestEnv::new();
    let external = tempfile::tempdir().unwrap();
    let write = |id: &str| FakeOutcome::tool(id, "write", json!({"path": external.path().join(id), "content": "ok"}));
    let main = Arc::new(FakeProvider::new(vec![write("first"), write("second"), FakeOutcome::text("done")]));
    let manager = env.manager(main.clone());
    let session = manager
        .create_session(CreateSessionParams { permission_mode: Some(PermissionMode::Auto), ..Default::default() })
        .await
        .unwrap();
    drop(manager);

    let manager = env.manager(main.clone());
    let mut prefs = manager.config().await.unwrap();
    prefs.model.classifier_model = Some("missing/reviewer".into());
    let previous = manager.config().await.unwrap();
    manager.save_config(SaveConfigRequest { previous, config: prefs.clone() }).await.unwrap();
    manager.send_message(&session.id, "write both files".into()).await.unwrap();
    for id in ["first", "second"] {
        let request = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(request) = manager.snapshot(&session.id).await.unwrap().pending_permissions.pop() {
                    break request;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert!(!external.path().join(id).exists());
        if id == "first" {
            prefs.model.classifier_model = None;
            let previous = manager.config().await.unwrap();
            manager.save_config(SaveConfigRequest { previous, config: prefs.clone() }).await.unwrap();
        }
        manager.resolve_permission(&session.id, &request.id, PermissionReply::AllowOnce).await.unwrap();
    }
    tokio::time::timeout(Duration::from_secs(5), manager.wait_idle(&session.id)).await.unwrap();
    assert_eq!(main.stream_calls(), 3);
    assert!(external.path().join("first").exists());
    assert!(external.path().join("second").exists());
}

#[tokio::test]
async fn compaction_uses_config_compaction_model_and_precompact_writes_pending_memory() {
    use kith_core::compaction::CompactionPolicy;
    use kith_core::provider::ProviderRegistry;
    use kith_protocol::event::{ItemDone, ItemStart};
    use kith_protocol::memory::{MemoryScope, MemorySource, MemoryStatus};
    use kith_store::layout::DataLayout;
    use kith_store::memory_mirror::path as memory_mirror_path;

    let tmp = tempfile::tempdir().unwrap();
    let layout = DataLayout::new(tmp.path());
    kith_paths::ensure_parent(&layout.db_path()).unwrap();
    let raw_store = Store::open(layout.db_path()).unwrap();
    std::fs::write(
        tmp.path().join("config.toml"),
        "[model]\ncompaction_model = { provider = \"cheap\", model = \"mini-1\" }\n[limits]\ncompact_cap_tokens = 120\n[memory]\nwrite_mode = \"auto\"\n",
    )
    .unwrap();
    let store = StoreHandle::spawn(raw_store).unwrap();

    let main_provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::text("turn-1 answer"),
        FakeOutcome::text("turn-2 answer after compaction"),
        FakeOutcome::text("no-mem turn-1"),
        FakeOutcome::text("no-mem turn-2"),
    ]));
    // Cheap compaction provider receives turn-end extraction, PreCompact extraction, and summaries.
    // Session 2 has memory disabled, so it only summarizes.
    let cheap_provider = Arc::new(
        FakeProvider::new(vec![
            FakeOutcome::text(r#"{"changes":[]}"#),
            FakeOutcome::text(
                r#"{"memories":[{"scope":"project","content":"Always run just ci before pushing","tags":["ci"]}]}"#,
            ),
            FakeOutcome::text("## Goal\nShip K-073\n## Next step\nVerify tests"),
            FakeOutcome::text(r#"{"changes":[]}"#),
            FakeOutcome::text("## Goal\nNo-memory session summary"),
        ])
        .consume_memory_extraction(),
    );

    let registry =
        ProviderRegistry::single(main_provider.clone(), "main-1").with_provider("cheap", cheap_provider.clone());
    let mut cfg = SessionManagerConfig::with_providers(registry).without_model_titles();
    cfg.data_layout = Some(layout.clone());
    cfg.compaction_policy = CompactionPolicy { keep_recent_tokens: 20, ..CompactionPolicy::default() };
    let mgr = SessionManager::new(store.clone(), cfg);

    // Session 1: memory enabled + compaction_model = cheap/mini-1.
    let meta = mgr
        .create_session(CreateSessionParams { cwd: Some(tmp.path().to_path_buf()), ..Default::default() })
        .await
        .unwrap();
    let mut sub = mgr.subscribe(&meta.id, None).await.unwrap();
    mgr.send_message(&meta.id, "alpha ".repeat(140)).await.unwrap();
    let _ = collect_until_turn_finished(&mut sub).await;
    mgr.wait_idle(&meta.id).await;
    let started = std::time::Instant::now();
    while cheap_provider.requests().is_empty() && started.elapsed() < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    mgr.send_message(&meta.id, "short second turn".into()).await.unwrap();
    let events = collect_until_turn_finished(&mut sub).await;
    assert!(events.iter().any(|e| matches!(e.event, AgentEvent::ItemStarted { item: ItemStart::Compaction, .. })));
    assert!(
        events.iter().any(|e| matches!(e.event, AgentEvent::ItemCompleted { item: ItemDone::Compaction { .. }, .. }))
    );

    // Candidate memory written by PreCompact hook directly as active with session provenance.
    let project = meta.project_id.clone().unwrap();
    let memories = store
        .call(move |s| kith_store::memory_repo::MemoryRepository::new(&s.conn).list_visible(Some(&project), None, 20))
        .await
        .unwrap();
    assert_eq!(memories.len(), 1);
    assert_eq!(memories[0].scope, MemoryScope::Project);
    assert_eq!(memories[0].content, "Always run just ci before pushing");
    assert_eq!(memories[0].status, MemoryStatus::Active);
    assert_eq!(memories[0].source, MemorySource::Agent);
    assert_eq!(memories[0].source_session_id.as_ref(), Some(&meta.id));
    assert_eq!(memories[0].source_note.as_deref(), Some("pre_compact"));

    let md =
        std::fs::read_to_string(memory_mirror_path(&layout, meta.project_id.as_ref(), MemoryScope::Project).unwrap())
            .unwrap();
    assert!(md.contains("Always run just ci before pushing"));

    // Session 2: both memory layers off -> compaction still summarizes and skips extraction.
    let project = meta.project_id.clone().unwrap();
    store
        .call(move |s| kith_store::project_repo::ProjectRepository::new(&s.conn).set_memory_enabled(&project, false))
        .await
        .unwrap();
    std::fs::write(
        tmp.path().join("config.toml"),
        "[model]\ncompaction_model = { provider = \"cheap\", model = \"mini-1\" }\n[limits]\ncompact_cap_tokens = 120\n[memory]\nglobal = false\nwrite_mode = \"auto\"\n",
    )
    .unwrap();
    let meta2 = mgr
        .create_session(CreateSessionParams { cwd: Some(tmp.path().to_path_buf()), ..Default::default() })
        .await
        .unwrap();
    let mut sub2 = mgr.subscribe(&meta2.id, None).await.unwrap();
    mgr.send_message(&meta2.id, "beta ".repeat(140)).await.unwrap();
    let _ = collect_until_turn_finished(&mut sub2).await;
    mgr.wait_idle(&meta2.id).await;

    mgr.send_message(&meta2.id, "second turn no mem".into()).await.unwrap();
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
    assert!(cheap_reqs.len() >= 3);
    assert!(cheap_reqs.iter().all(|r| r.model == "mini-1" && r.tools.is_empty()));
}
