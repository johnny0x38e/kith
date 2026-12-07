#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Steering and persistent SQLite queue tests (L4):
//! - `Steer` drains all queued steer messages at once at the next step boundary of the same turn;
//! - `SendMessage` while busy queues `FollowUp` messages delivered one-at-a-time (one per turn);
//! - interrupting a turn immediately proceeds to queued messages;
//! - `send_now` ("立即发送") interrupts the active turn and runs ahead of older follow-ups;
//! - queued messages live in SQLite and survive closing and reopening the database.

use async_trait::async_trait;
use kith_core::agent::{Agent, VecSink};
use kith_core::permission::{DenyAll, PermissionEngine};
use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_core::session::{MessageQueue, SessionState};
use kith_protocol::command::QueuedKind;
use kith_protocol::event::StopReason;
use kith_protocol::ids::{ProfileId, SessionId, UserId, WorkspaceId};
use kith_protocol::model::{Principal, Role as UserRole, WorkspaceKind};
use kith_protocol::permission::{PermissionMode, Risk};
use kith_protocol::profile::{TEMPLATE_DAILY, template_by_id};
use kith_store::{Store, StoreHandle};
use kith_tools::{ActionAssessment, Tool, ToolContext, ToolError, ToolOutput, ToolRegistry, ToolSpec};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

const T: i64 = 1_000;

fn seed_store(store: &Store) -> (Principal, SessionId) {
    let ws = WorkspaceId::new("ws1");
    let uid = UserId::new("u1");
    let pid = ProfileId::new("p1");
    store.create_workspace_with_admin(&ws, WorkspaceKind::Personal, "Me", "en", &uid, "Me", T).unwrap();
    let boot = Principal {
        workspace_id: ws.clone(),
        user_id: uid.clone(),
        profile_id: ProfileId::new("boot"),
        role: UserRole::Admin,
    };
    store.create_profile(&boot, &uid, &pid, "daily", &template_by_id(TEMPLATE_DAILY).unwrap(), T).unwrap();
    let p = store.principal(&ws, &uid, &pid).unwrap();
    let sid = SessionId::new("s1");
    store.create_session(&p, &sid, Some("/tmp"), Some("mock-1"), PermissionMode::Manual, None, None, T).unwrap();
    (p, sid)
}

fn setup_memory() -> (StoreHandle, SessionId) {
    let store = Store::open_in_memory().unwrap();
    let (_p, sid) = seed_store(&store);
    (StoreHandle::spawn(store).unwrap(), sid)
}

fn setup_file(db_path: &Path) -> SessionId {
    let store = Store::open(db_path).unwrap();
    let (_p, sid) = seed_store(&store);
    sid
}

/// Read-only tool that pauses until released (or cancelled), notifying the test once entered.
struct GatedTool {
    entered: Arc<Notify>,
    release: Arc<Notify>,
}

#[async_trait]
impl Tool for GatedTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "wait_gate".into(),
            description: "waits on a gate".into(),
            input_schema: json!({"type": "object", "properties": {}}),
            read_only: true,
        }
    }

    fn assess(&self, _input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        Ok(ActionAssessment {
            action: "test.gate".into(),
            resource: "*".into(),
            risk: Risk::ReadOnly,
            summary: "wait".into(),
        })
    }

    async fn call(&self, _input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        self.entered.notify_one();
        tokio::select! {
            _ = ctx.cancel.cancelled() => Err(ToolError::Cancelled),
            _ = self.release.notified() => Ok(ToolOutput::ok("gate-open")),
        }
    }
}

#[tokio::test]
async fn steer_drains_all_messages_at_once_inside_the_same_turn() {
    let (handle, sid) = setup_memory();
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());

    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(GatedTool { entered: entered.clone(), release: release.clone() }));

    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("c1", "wait_gate", json!({})),
        FakeOutcome::text("incorporated both steers"),
    ]));
    let mut agent = Agent::new(provider.clone(), tools, Arc::new(DenyAll), Arc::new(VecSink::default()));
    agent.store = Some(Arc::new(handle.clone()));
    agent.queue = Some(Arc::new(handle.clone()));

    let mut state = SessionState::new(sid.as_str(), std::env::temp_dir(), PermissionEngine::default());
    let h_driver = handle.clone();
    let sid_driver = sid.clone();
    let driver = tokio::spawn(async move {
        entered.notified().await;
        h_driver.enqueue(&sid_driver, QueuedKind::Steer, "also check edge cases".into()).await.unwrap();
        h_driver.enqueue(&sid_driver, QueuedKind::Steer, "keep output brief".into()).await.unwrap();
        release.notify_one();
    });

    let reason = tokio::time::timeout(
        Duration::from_secs(2),
        agent.run_turn(&mut state, "start".into(), CancellationToken::new()),
    )
    .await
    .expect("turn timed out")
    .unwrap();
    driver.await.unwrap();

    assert_eq!(reason, StopReason::EndTurn);
    assert_eq!(state.turn, 1, "steer must stay in the same turn");

    // Second model request includes both steer messages in FIFO order right after the tool result.
    let req2 = &provider.requests()[1];
    let tail_texts: Vec<String> = req2.messages.iter().rev().take(2).rev().map(|m| m.text()).collect();
    assert_eq!(tail_texts, vec!["also check edge cases", "keep output brief"]);
    assert!(handle.list_queued(&sid).await.unwrap().is_empty());
}

#[tokio::test]
async fn follow_up_messages_run_one_at_a_time_each_in_its_own_turn() {
    let (handle, sid) = setup_memory();
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());

    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(GatedTool { entered: entered.clone(), release: release.clone() }));

    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("c1", "wait_gate", json!({})),
        FakeOutcome::text("turn 1 done"),
        FakeOutcome::text("turn 2 done"),
        FakeOutcome::text("turn 3 done"),
    ]));
    let mut agent = Agent::new(provider.clone(), tools, Arc::new(DenyAll), Arc::new(VecSink::default()));
    agent.store = Some(Arc::new(handle.clone()));
    agent.queue = Some(Arc::new(handle.clone()));

    let mut state = SessionState::new(sid.as_str(), std::env::temp_dir(), PermissionEngine::default());
    let h_driver = handle.clone();
    let sid_driver = sid.clone();
    let driver = tokio::spawn(async move {
        entered.notified().await;
        h_driver.enqueue(&sid_driver, QueuedKind::FollowUp, "second task".into()).await.unwrap();
        h_driver.enqueue(&sid_driver, QueuedKind::FollowUp, "third task".into()).await.unwrap();
        release.notify_one();
    });

    let reasons = tokio::time::timeout(
        Duration::from_secs(2),
        agent.run_turn_with_queue(&mut state, "first task".into(), CancellationToken::new),
    )
    .await
    .expect("turns timed out")
    .unwrap();
    driver.await.unwrap();

    assert_eq!(reasons, vec![StopReason::EndTurn, StopReason::EndTurn, StopReason::EndTurn]);
    assert_eq!(state.turn, 3);

    // Turn 2 saw "second task" but NOT "third task" yet; Turn 3 saw "third task".
    let reqs = provider.requests();
    assert_eq!(reqs.len(), 4);
    assert!(reqs[2].messages.iter().any(|m| m.text() == "second task"));
    assert!(!reqs[2].messages.iter().any(|m| m.text() == "third task"));
    assert_eq!(reqs[3].messages.last().unwrap().text(), "third task");
}

#[tokio::test]
async fn interrupted_turn_immediately_runs_queued_follow_up() {
    let (handle, sid) = setup_memory();
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());

    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(GatedTool { entered: entered.clone(), release }));

    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("c1", "wait_gate", json!({})),
        FakeOutcome::text("ran queued message right after interrupt"),
    ]));
    let mut agent = Agent::new(provider.clone(), tools, Arc::new(DenyAll), Arc::new(VecSink::default()));
    agent.store = Some(Arc::new(handle.clone()));
    agent.queue = Some(Arc::new(handle.clone()));

    let first_cancel = CancellationToken::new();
    let cancel_driver = first_cancel.clone();
    let h_driver = handle.clone();
    let sid_driver = sid.clone();
    let driver = tokio::spawn(async move {
        entered.notified().await;
        h_driver.enqueue(&sid_driver, QueuedKind::FollowUp, "after interrupt".into()).await.unwrap();
        cancel_driver.cancel();
    });

    let mut state = SessionState::new(sid.as_str(), std::env::temp_dir(), PermissionEngine::default());
    let tokens = Mutex::new(vec![first_cancel, CancellationToken::new()].into_iter());
    let reasons = tokio::time::timeout(
        Duration::from_secs(2),
        agent.run_turn_with_queue(&mut state, "long task".into(), || tokens.lock().unwrap().next().unwrap_or_default()),
    )
    .await
    .expect("turns timed out")
    .unwrap();
    driver.await.unwrap();

    assert_eq!(reasons, vec![StopReason::Interrupted, StopReason::EndTurn]);
    assert_eq!(state.turn, 2);
    assert_eq!(provider.requests()[1].messages.last().unwrap().text(), "after interrupt");
    assert_eq!(state.messages.last().unwrap().text(), "ran queued message right after interrupt");
}

#[tokio::test]
async fn send_now_interrupts_active_turn_and_runs_ahead_of_older_follow_ups() {
    let (handle, sid) = setup_memory();
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());

    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(GatedTool { entered: entered.clone(), release }));

    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("c1", "wait_gate", json!({})),
        FakeOutcome::text("handled urgent"),
        FakeOutcome::text("handled older follow-up"),
    ]));
    let mut agent = Agent::new(provider.clone(), tools, Arc::new(DenyAll), Arc::new(VecSink::default()));
    agent.store = Some(Arc::new(handle.clone()));
    agent.queue = Some(Arc::new(handle.clone()));

    let first_cancel = CancellationToken::new();
    let cancel_driver = first_cancel.clone();
    let agent_driver = agent.clone();
    let h_driver = handle.clone();
    let sid_driver = sid.clone();
    let driver = tokio::spawn(async move {
        entered.notified().await;
        // Older follow-up queued first, then user clicks "send now".
        h_driver.enqueue(&sid_driver, QueuedKind::FollowUp, "older follow-up".into()).await.unwrap();
        agent_driver.send_now(&sid_driver, "urgent override".into(), &cancel_driver).await.unwrap();
    });

    let mut state = SessionState::new(sid.as_str(), std::env::temp_dir(), PermissionEngine::default());
    let tokens = Mutex::new(vec![first_cancel, CancellationToken::new(), CancellationToken::new()].into_iter());
    let reasons = tokio::time::timeout(
        Duration::from_secs(2),
        agent.run_turn_with_queue(&mut state, "initial".into(), || tokens.lock().unwrap().next().unwrap_or_default()),
    )
    .await
    .expect("turns timed out")
    .unwrap();
    driver.await.unwrap();

    assert_eq!(reasons, vec![StopReason::Interrupted, StopReason::EndTurn, StopReason::EndTurn]);
    let reqs = provider.requests();
    assert_eq!(reqs.len(), 3);
    assert_eq!(reqs[1].messages.last().unwrap().text(), "urgent override");
    assert_eq!(reqs[2].messages.last().unwrap().text(), "older follow-up");
}

#[tokio::test]
async fn sqlite_queue_survives_restart_and_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("kith.db");
    let sid = setup_file(&db_path);

    // Process 1 enqueues steer + follow-up messages and shuts down (drops handle).
    {
        let h1 = StoreHandle::open(&db_path).unwrap();
        h1.enqueue(&sid, QueuedKind::Steer, "surviving steer".into()).await.unwrap();
        h1.enqueue(&sid, QueuedKind::FollowUp, "surviving follow-up".into()).await.unwrap();
        assert_eq!(h1.list_queued(&sid).await.unwrap().len(), 2);
    }

    // Process 2 reopens the same SQLite DB and drains the persisted queue.
    let h2 = StoreHandle::open(&db_path).unwrap();
    let pending = h2.list_queued(&sid).await.unwrap();
    assert_eq!(pending.len(), 2);
    assert_eq!(pending[0].kind, QueuedKind::Steer);
    assert_eq!(pending[1].kind, QueuedKind::FollowUp);

    let provider = Arc::new(FakeProvider::new(vec![FakeOutcome::text("answer 1"), FakeOutcome::text("answer 2")]));
    let mut agent = Agent::new(provider.clone(), ToolRegistry::new(), Arc::new(DenyAll), Arc::new(VecSink::default()));
    agent.store = Some(Arc::new(h2.clone()));
    agent.queue = Some(Arc::new(h2.clone()));

    let mut state = SessionState::new(sid.as_str(), dir.path(), PermissionEngine::default());
    let reasons = agent.drain_queued_turns(&mut state, CancellationToken::new).await.unwrap();
    assert_eq!(reasons, vec![StopReason::EndTurn, StopReason::EndTurn]);
    assert_eq!(provider.requests()[0].messages.last().unwrap().text(), "surviving steer");
    assert_eq!(provider.requests()[1].messages.last().unwrap().text(), "surviving follow-up");
    assert!(h2.list_queued(&sid).await.unwrap().is_empty());
}
