#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Deny semantics tests (L3):
//! - `PermissionReply::Deny { reason: None }` stops the turn with `StopReason::Denied` and skips
//!   remaining tool calls in the same batch;
//! - `PermissionReply::Deny { reason: Some(..) }` returns the reason as an error `ToolResult` and
//!   continues the turn;
//! - rule-level `Effect::Deny` and classifier `Block` still return error tool results and continue.

use async_trait::async_trait;
use kith_core::agent::{Agent, VecSink};
use kith_core::audit::MemoryAudit;
use kith_core::permission::{Approver, AutoApprover, ClassifierVerdict, DenyAll, PermissionEngine, Rule};
use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_core::session::SessionState;
use kith_protocol::audit::{AuditDecision, ToolCallStatus};
use kith_protocol::event::{AgentEvent, StopReason};
use kith_protocol::message::{ContentBlock, Message, ToolResultStatus};
use kith_protocol::permission::{Effect, PermissionMode, PermissionReply, PermissionRequest, Risk, RuleScope};
use kith_tools::{ActionAssessment, Tool, ToolContext, ToolError, ToolOutput, ToolRegistry, ToolSpec};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

struct ScriptedApprover {
    asked: AtomicUsize,
    replies: Mutex<VecDeque<PermissionReply>>,
}

impl ScriptedApprover {
    fn new(replies: Vec<PermissionReply>) -> Self {
        Self { asked: AtomicUsize::new(0), replies: Mutex::new(replies.into()) }
    }
}

#[async_trait]
impl Approver for ScriptedApprover {
    async fn ask(&self, _request: PermissionRequest) -> PermissionReply {
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.replies.lock().unwrap().pop_front().unwrap_or(PermissionReply::Deny { reason: None })
    }
}

struct BlockingClassifier(&'static str);

#[async_trait]
impl AutoApprover for BlockingClassifier {
    async fn review(&self, _request: &PermissionRequest, _transcript: &[Message]) -> ClassifierVerdict {
        ClassifierVerdict::Block(self.0.into())
    }
}

struct CountingReadTool {
    calls: Arc<AtomicUsize>,
}

#[async_trait]
impl Tool for CountingReadTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "read_count".into(),
            description: "counts invocations".into(),
            input_schema: json!({"type": "object", "properties": {}}),
            read_only: true,
        }
    }

    fn assess(&self, _input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        Ok(ActionAssessment {
            action: "test.read".into(),
            resource: "*".into(),
            risk: Risk::ReadOnly,
            summary: "read".into(),
        })
    }

    async fn call(&self, _input: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(ToolOutput::ok("ok"))
    }
}

#[tokio::test]
async fn plain_user_deny_stops_turn_with_denied_and_skips_remaining_calls() {
    let dir = tempfile::tempdir().unwrap();
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tools(vec![
            ("w1".into(), "write".into(), json!({"path": "a.txt", "content": "1"})),
            ("w2".into(), "write".into(), json!({"path": "b.txt", "content": "2"})),
        ]),
        FakeOutcome::text("should not be called"),
    ]));
    let approver = Arc::new(ScriptedApprover::new(vec![PermissionReply::Deny { reason: None }]));
    let sink = Arc::new(VecSink::default());
    let agent = Agent::new(provider.clone(), ToolRegistry::with_builtin(), approver.clone(), sink.clone());
    let mut s = SessionState::new("s-deny", dir.path(), PermissionEngine::new(PermissionMode::Ask, vec![]));

    let reason = agent.run_turn(&mut s, "write two files".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(reason, StopReason::Denied);
    assert_eq!(approver.asked.load(Ordering::SeqCst), 1, "second call must not prompt after plain deny");
    assert_eq!(provider.stream_calls(), 1, "model must not be called again after plain deny");
    assert!(!dir.path().join("a.txt").exists());
    assert!(!dir.path().join("b.txt").exists());

    // Both tool_use ids still have paired error tool_results so history stays valid.
    assert_eq!(s.messages[2].content.len(), 2);
    assert!(
        s.messages[2]
            .content
            .iter()
            .all(|b| matches!(b, ContentBlock::ToolResult { is_error: true, status: ToolResultStatus::Denied, .. }))
    );

    // TurnFinished event carries StopReason::Denied.
    assert!(
        sink.0.lock().unwrap().iter().any(|e| matches!(e, AgentEvent::TurnFinished { reason: StopReason::Denied }))
    );
}

#[tokio::test]
async fn user_deny_with_reason_returns_feedback_and_continues_turn() {
    let dir = tempfile::tempdir().unwrap();
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("w1", "write", json!({"path": "a.txt", "content": "1"})),
        FakeOutcome::text("understood, I will not write a.txt"),
    ]));
    let approver =
        Arc::new(ScriptedApprover::new(vec![PermissionReply::Deny { reason: Some("edit b.txt instead".into()) }]));
    let agent = Agent::new(provider.clone(), ToolRegistry::with_builtin(), approver, Arc::new(VecSink::default()));
    let mut s = SessionState::new("s-reason", dir.path(), PermissionEngine::new(PermissionMode::Ask, vec![]));

    let reason = agent.run_turn(&mut s, "write a.txt".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(reason, StopReason::EndTurn);
    assert_eq!(provider.stream_calls(), 2);
    match &s.messages[2].content[0] {
        ContentBlock::ToolResult { content, is_error, status, .. } => {
            assert!(*is_error && content.contains("edit b.txt instead"), "{content}");
            assert_eq!(*status, ToolResultStatus::Denied);
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(s.messages.last().unwrap().text(), "understood, I will not write a.txt");
}

/// Approver whose answer never arrives, so the turn can only end by cancellation.
struct HangingApprover;

#[async_trait]
impl Approver for HangingApprover {
    async fn ask(&self, _request: PermissionRequest) -> PermissionReply {
        std::future::pending::<PermissionReply>().await
    }
}

#[tokio::test]
async fn cancelling_a_pending_approval_marks_the_call_interrupted_not_denied() {
    let dir = tempfile::tempdir().unwrap();
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("w1", "write", json!({"path": "a.txt", "content": "1"})),
        FakeOutcome::text("should not be called"),
    ]));
    let sink = Arc::new(VecSink::default());
    let agent = Agent::new(provider, ToolRegistry::with_builtin(), Arc::new(HangingApprover), sink.clone());
    let mut s = SessionState::new("s-interrupt", dir.path(), PermissionEngine::new(PermissionMode::Ask, vec![]));

    let cancel = CancellationToken::new();
    let cancel_driver = cancel.clone();
    tokio::spawn(async move {
        // Give the loop time to raise the permission prompt, then cancel while it waits.
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        cancel_driver.cancel();
    });

    let reason =
        tokio::time::timeout(std::time::Duration::from_secs(2), agent.run_turn(&mut s, "write a.txt".into(), cancel))
            .await
            .expect("turn did not stop on cancel")
            .unwrap();
    assert_eq!(reason, StopReason::Interrupted);
    assert!(!dir.path().join("a.txt").exists());

    match &s.messages[2].content[0] {
        ContentBlock::ToolResult { content, is_error, status, .. } => {
            assert!(*is_error, "{content}");
            assert_eq!(*status, ToolResultStatus::Interrupted, "{content}");
        }
        other => panic!("unexpected {other:?}"),
    }

    // The recorded prompt resolution keeps the interrupted reason instead of reporting a user denial.
    let events = sink.0.lock().unwrap().clone();
    let reply = events.iter().find_map(|e| match e {
        AgentEvent::PermissionResolved { reply, allowed: false, .. } => reply.clone(),
        _ => None,
    });
    assert_eq!(reply, Some(PermissionReply::Deny { reason: Some("interrupted".into()) }));
}

#[tokio::test]
async fn rule_deny_and_classifier_block_still_continue_turn() {
    // 1. Rule deny
    let dir = tempfile::tempdir().unwrap();
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("w1", "write", json!({"path": "secret.txt", "content": "x"})),
        FakeOutcome::text("handled rule deny"),
    ]));
    let agent =
        Agent::new(provider.clone(), ToolRegistry::with_builtin(), Arc::new(DenyAll), Arc::new(VecSink::default()));
    let perms = PermissionEngine::new(
        PermissionMode::Auto,
        vec![Rule::new(Effect::Deny, RuleScope::Global, "fs.write", "*secret*")],
    );
    let mut s = SessionState::new("s-rule", dir.path(), perms);
    let reason = agent.run_turn(&mut s, "write secret".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(reason, StopReason::EndTurn);
    assert_eq!(provider.stream_calls(), 2);
    assert_eq!(s.messages.last().unwrap().text(), "handled rule deny");

    // 2. Classifier block in Auto mode (unsandboxed shell command)
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("w1", "shell", json!({"command": "cargo test"})),
        FakeOutcome::text("handled classifier block"),
    ]));
    let mut agent =
        Agent::new(provider.clone(), ToolRegistry::with_builtin(), Arc::new(DenyAll), Arc::new(VecSink::default()));
    agent.auto = Some(Arc::new(BlockingClassifier("looks suspicious")));
    let mut s = SessionState::new("s-auto", dir.path(), PermissionEngine::new(PermissionMode::Auto, vec![]));
    let reason = agent.run_turn(&mut s, "run tests".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(reason, StopReason::EndTurn);
    assert_eq!(provider.stream_calls(), 2);
    match &s.messages[2].content[0] {
        ContentBlock::ToolResult { content, is_error, status, .. } => {
            assert!(*is_error && content.contains("looks suspicious"), "{content}");
            assert_eq!(*status, ToolResultStatus::Denied);
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn plain_deny_in_concurrent_batch_cancels_previously_authorized_calls_before_execution() {
    let calls = Arc::new(AtomicUsize::new(0));
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(CountingReadTool { calls: calls.clone() }));

    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tools(vec![
            ("r1".into(), "read_count".into(), json!({})),
            ("r2".into(), "read_count".into(), json!({})),
            ("r3".into(), "read_count".into(), json!({})),
        ]),
        FakeOutcome::text("should not run"),
    ]));
    let approver =
        Arc::new(ScriptedApprover::new(vec![PermissionReply::AllowOnce, PermissionReply::Deny { reason: None }]));
    let audit = Arc::new(MemoryAudit::default());
    let mut agent = Agent::new(provider.clone(), tools, approver.clone(), Arc::new(VecSink::default()));
    agent.audit = Some(audit.clone());

    let perms =
        PermissionEngine::new(PermissionMode::Ask, vec![Rule::new(Effect::Ask, RuleScope::Session, "test.read", "*")]);
    let mut s = SessionState::new("s-batch-deny", std::env::temp_dir(), perms);
    s.project_id = Some(kith_protocol::ids::ProjectId::new("project"));

    let reason = agent.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(reason, StopReason::Denied);
    assert_eq!(approver.asked.load(Ordering::SeqCst), 2, "r3 must not prompt after r2 plain deny");
    assert_eq!(calls.load(Ordering::SeqCst), 0, "r1 must not execute once r2 stops the batch");
    assert_eq!(s.messages[2].content.len(), 3);

    let recs = audit.0.lock().unwrap().clone();
    assert_eq!(recs.len(), 2);
    assert_eq!((recs[0].decision, recs[0].status), (AuditDecision::Allow, ToolCallStatus::Interrupted));
    assert_eq!((recs[1].decision, recs[1].status), (AuditDecision::Deny, ToolCallStatus::Denied));
}
