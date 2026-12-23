#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Read-only tool concurrency tests (L2):
//! - `read_only && Risk::ReadOnly` calls execute concurrently;
//! - non-read-only or non-R0 calls execute exclusively;
//! - approvals run serially in model order;
//! - results are committed in model order regardless of completion order;
//! - cancelling aborts all in-flight concurrent tools cleanly.

use async_trait::async_trait;
use kith_core::agent::{Agent, VecSink};
use kith_core::audit::MemoryAudit;
use kith_core::permission::{Approver, DenyAll, PermissionEngine, Rule};
use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_core::session::SessionState;
use kith_protocol::audit::ToolCallStatus;
use kith_protocol::event::StopReason;
use kith_protocol::message::{ContentBlock, ToolResultStatus};
use kith_protocol::permission::{Effect, PermissionMode, PermissionReply, PermissionRequest, Risk, RuleScope};
use kith_tools::{ActionAssessment, Tool, ToolContext, ToolError, ToolOutput, ToolRegistry, ToolSpec};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{Barrier, Notify};
use tokio_util::sync::CancellationToken;

/// Tracks active concurrency and records start/end events.
#[derive(Default)]
struct Trace {
    active: AtomicUsize,
    max_active: AtomicUsize,
    events: Mutex<Vec<String>>,
}

impl Trace {
    fn enter(&self, tag: &str) -> usize {
        let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_active.fetch_max(now, Ordering::SeqCst);
        self.events.lock().unwrap().push(format!("start:{tag}"));
        now
    }

    fn leave(&self, tag: &str) {
        self.active.fetch_sub(1, Ordering::SeqCst);
        self.events.lock().unwrap().push(format!("end:{tag}"));
    }

    fn max_active(&self) -> usize {
        self.max_active.load(Ordering::SeqCst)
    }

    fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }
}

/// Read-only R0 tool that synchronizes on a barrier to prove true concurrent execution.
struct BarrierReadTool {
    name: &'static str,
    barrier: Arc<Barrier>,
    trace: Arc<Trace>,
}

#[async_trait]
impl Tool for BarrierReadTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.name.into(),
            description: "read-only tool synced on a barrier".into(),
            input_schema: json!({"type": "object", "properties": {"tag": {"type": "string"}}}),
            read_only: true,
        }
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let tag = input.get("tag").and_then(Value::as_str).unwrap_or("x");
        Ok(ActionAssessment {
            action: "test.read".into(),
            resource: tag.into(),
            risk: Risk::ReadOnly,
            summary: format!("read {tag}"),
        })
    }

    async fn call(&self, input: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let tag = input.get("tag").and_then(Value::as_str).unwrap_or("x").to_string();
        self.trace.enter(&tag);
        // Only succeeds if all barrier participants are executing concurrently.
        tokio::time::timeout(Duration::from_secs(2), self.barrier.wait())
            .await
            .expect("barrier timed out: read-only tools did not run concurrently");
        self.trace.leave(&tag);
        Ok(ToolOutput::ok(format!("read:{tag}")))
    }
}

/// Configurable tool to test risk/read_only mismatch and exclusive serialization.
struct ConfigurableTool {
    name: &'static str,
    read_only: bool,
    risk: Risk,
    trace: Arc<Trace>,
}

#[async_trait]
impl Tool for ConfigurableTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.name.into(),
            description: "configurable test tool".into(),
            input_schema: json!({"type": "object", "properties": {"tag": {"type": "string"}}}),
            read_only: self.read_only,
        }
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let tag = input.get("tag").and_then(Value::as_str).unwrap_or("x");
        Ok(ActionAssessment {
            action: format!("test.{}", self.name),
            resource: tag.into(),
            risk: self.risk,
            summary: format!("{} {tag}", self.name),
        })
    }

    async fn call(&self, input: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let tag = input.get("tag").and_then(Value::as_str).unwrap_or("x").to_string();
        let active = self.trace.enter(&tag);
        // Exclusive calls must never overlap with any other tool.
        assert_eq!(active, 1, "exclusive tool `{tag}` overlapped with another call");
        tokio::task::yield_now().await;
        self.trace.leave(&tag);
        Ok(ToolOutput::ok(format!("{}:{tag}", self.name)))
    }
}

/// Read-only tool where `first` waits for `second` to finish, proving results stay in model order.
struct OutOfOrderReadTool {
    second_done: Arc<Notify>,
}

#[async_trait]
impl Tool for OutOfOrderReadTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "ordered_read".into(),
            description: "read tool with controlled completion order".into(),
            input_schema: json!({"type": "object", "properties": {"role": {"type": "string"}}}),
            read_only: true,
        }
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let role = input.get("role").and_then(Value::as_str).unwrap_or("x");
        Ok(ActionAssessment {
            action: "test.read".into(),
            resource: role.into(),
            risk: Risk::ReadOnly,
            summary: format!("read {role}"),
        })
    }

    async fn call(&self, input: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let role = input.get("role").and_then(Value::as_str).unwrap_or("x");
        if role == "slow" {
            tokio::time::timeout(Duration::from_secs(2), self.second_done.notified())
                .await
                .expect("fast call never completed concurrently");
        } else {
            self.second_done.notify_one();
        }
        Ok(ToolOutput::ok(format!("result:{role}")))
    }
}

/// Read-only tool that waits until cancelled, notifying once started.
struct HangingReadTool {
    started: Arc<Barrier>,
    aborted_count: Arc<AtomicUsize>,
}

struct AbortGuard(Arc<AtomicUsize>);

impl Drop for AbortGuard {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[async_trait]
impl Tool for HangingReadTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "hang_read".into(),
            description: "blocks until cancelled".into(),
            input_schema: json!({"type": "object", "properties": {}}),
            read_only: true,
        }
    }

    fn assess(&self, _input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        Ok(ActionAssessment {
            action: "test.hang".into(),
            resource: "*".into(),
            risk: Risk::ReadOnly,
            summary: "hang".into(),
        })
    }

    async fn call(&self, _input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let _guard = AbortGuard(self.aborted_count.clone());
        self.started.wait().await;
        ctx.cancel.cancelled().await;
        Err(ToolError::Cancelled)
    }
}

/// Scripted approver that asserts serial invocation and records request order.
struct RecordingApprover {
    in_flight: AtomicUsize,
    max_in_flight: AtomicUsize,
    asked_ids: Mutex<Vec<String>>,
    replies: Mutex<VecDeque<PermissionReply>>,
}

impl RecordingApprover {
    fn new(replies: Vec<PermissionReply>) -> Self {
        Self {
            in_flight: AtomicUsize::new(0),
            max_in_flight: AtomicUsize::new(0),
            asked_ids: Mutex::new(Vec::new()),
            replies: Mutex::new(replies.into()),
        }
    }

    fn asked(&self) -> Vec<String> {
        self.asked_ids.lock().unwrap().clone()
    }
}

#[async_trait]
impl Approver for RecordingApprover {
    async fn ask(&self, request: PermissionRequest) -> PermissionReply {
        let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_in_flight.fetch_max(now, Ordering::SeqCst);
        self.asked_ids.lock().unwrap().push(request.tool_call_id.as_str().to_string());
        tokio::task::yield_now().await;
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
        self.replies.lock().unwrap().pop_front().unwrap_or(PermissionReply::AllowOnce)
    }
}

fn tool_results(session: &SessionState) -> Vec<(String, String, bool)> {
    session
        .messages
        .iter()
        .find(|m| m.content.iter().any(|b| matches!(b, ContentBlock::ToolResult { .. })))
        .expect("expected tool result message")
        .content
        .iter()
        .map(|b| match b {
            ContentBlock::ToolResult { tool_use_id, content, is_error, .. } => {
                (tool_use_id.as_str().to_string(), content.clone(), *is_error)
            }
            other => panic!("unexpected block {other:?}"),
        })
        .collect()
}

fn tool_statuses(session: &SessionState) -> Vec<ToolResultStatus> {
    session
        .messages
        .iter()
        .flat_map(|m| m.content.iter())
        .filter_map(|b| match b {
            ContentBlock::ToolResult { status, .. } => Some(*status),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn read_only_tools_run_concurrently_and_commit_in_model_order() {
    let second_done = Arc::new(Notify::new());
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(OutOfOrderReadTool { second_done }));

    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tools(vec![
            ("c1".into(), "ordered_read".into(), json!({"role": "slow"})),
            ("c2".into(), "ordered_read".into(), json!({"role": "fast"})),
        ]),
        FakeOutcome::text("done"),
    ]));
    let agent = Agent::new(provider, tools, Arc::new(DenyAll), Arc::new(VecSink::default()));
    let mut s = SessionState::new("s1", std::env::temp_dir(), PermissionEngine::default());

    let r = agent.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(r, StopReason::EndTurn);
    assert_eq!(
        tool_results(&s),
        vec![("c1".into(), "result:slow".into(), false), ("c2".into(), "result:fast".into(), false)]
    );
    assert_eq!(tool_statuses(&s), vec![ToolResultStatus::Ok, ToolResultStatus::Ok]);
}

#[tokio::test]
async fn mixed_batch_runs_read_segments_in_parallel_and_writes_exclusively() {
    let trace = Arc::new(Trace::default());
    let barrier_before = Arc::new(Barrier::new(2));
    let barrier_after = Arc::new(Barrier::new(2));

    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(BarrierReadTool { name: "read_before", barrier: barrier_before, trace: trace.clone() }));
    tools.register(Arc::new(BarrierReadTool { name: "read_after", barrier: barrier_after, trace: trace.clone() }));
    tools.register(Arc::new(ConfigurableTool {
        name: "mutate",
        read_only: false,
        risk: Risk::LocalWrite,
        trace: trace.clone(),
    }));

    let approver = Arc::new(RecordingApprover::new(vec![PermissionReply::AllowOnce]));
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tools(vec![
            ("r1".into(), "read_before".into(), json!({"tag": "r1"})),
            ("r2".into(), "read_before".into(), json!({"tag": "r2"})),
            ("w1".into(), "mutate".into(), json!({"tag": "w1"})),
            ("r3".into(), "read_after".into(), json!({"tag": "r3"})),
            ("r4".into(), "read_after".into(), json!({"tag": "r4"})),
        ]),
        FakeOutcome::text("done"),
    ]));

    let agent = Agent::new(provider, tools, approver.clone(), Arc::new(VecSink::default()));
    let mut s = SessionState::new("s-mix", std::env::temp_dir(), PermissionEngine::new(PermissionMode::Ask, vec![]));

    let r = agent.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(r, StopReason::EndTurn);
    assert_eq!(trace.max_active(), 2);

    // Ordering invariant: r1 & r2 both finish before w1 starts; w1 finishes before r3 & r4 start.
    let events = trace.events();
    let pos = |needle: &str| events.iter().position(|e| e == needle).unwrap();
    assert!(pos("end:r1") < pos("start:w1"), "{events:?}");
    assert!(pos("end:r2") < pos("start:w1"), "{events:?}");
    assert!(pos("end:w1") < pos("start:r3"), "{events:?}");
    assert!(pos("end:w1") < pos("start:r4"), "{events:?}");

    assert_eq!(
        tool_results(&s),
        vec![
            ("r1".into(), "read:r1".into(), false),
            ("r2".into(), "read:r2".into(), false),
            ("w1".into(), "mutate:w1".into(), false),
            ("r3".into(), "read:r3".into(), false),
            ("r4".into(), "read:r4".into(), false),
        ]
    );
}

#[tokio::test]
async fn requires_both_read_only_spec_and_r0_risk_for_concurrency() {
    let trace = Arc::new(Trace::default());
    let mut tools = ToolRegistry::new();
    // read_only=true but assess returns LocalWrite -> must stay exclusive.
    tools.register(Arc::new(ConfigurableTool {
        name: "ro_high_risk",
        read_only: true,
        risk: Risk::LocalWrite,
        trace: trace.clone(),
    }));
    // read_only=false even though assess returns ReadOnly -> must stay exclusive.
    tools.register(Arc::new(ConfigurableTool {
        name: "mut_low_risk",
        read_only: false,
        risk: Risk::ReadOnly,
        trace: trace.clone(),
    }));

    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tools(vec![
            ("a".into(), "ro_high_risk".into(), json!({"tag": "a"})),
            ("b".into(), "ro_high_risk".into(), json!({"tag": "b"})),
            ("c".into(), "mut_low_risk".into(), json!({"tag": "c"})),
            ("d".into(), "mut_low_risk".into(), json!({"tag": "d"})),
        ]),
        FakeOutcome::text("done"),
    ]));

    let agent = Agent::new(
        provider,
        tools,
        Arc::new(RecordingApprover::new(vec![PermissionReply::AllowOnce, PermissionReply::AllowOnce])),
        Arc::new(VecSink::default()),
    );
    let mut s = SessionState::new("s-excl", std::env::temp_dir(), PermissionEngine::new(PermissionMode::Auto, vec![]));

    agent.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(trace.max_active(), 1);
}

#[tokio::test]
async fn approvals_run_serially_in_model_order_and_allow_always_applies_to_following_calls() {
    let trace = Arc::new(Trace::default());
    let barrier = Arc::new(Barrier::new(2));
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(BarrierReadTool { name: "r", barrier, trace: trace.clone() }));

    // Force Ask on test.read so even R0 read-only tools go through the approver.
    let perms =
        PermissionEngine::new(PermissionMode::Ask, vec![Rule::new(Effect::Ask, RuleScope::Session, "test.read", "*")]);

    // c1 gets AllowAlways for `a*` (matching c1 and c2), c3 is denied.
    let approver = Arc::new(RecordingApprover::new(vec![
        PermissionReply::AllowAlways { rule_scope: RuleScope::Session, pattern: "a*".into() },
        PermissionReply::Deny { reason: Some("no b".into()) },
    ]));

    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tools(vec![
            ("c1".into(), "r".into(), json!({"tag": "a1"})),
            ("c2".into(), "r".into(), json!({"tag": "a2"})),
            ("c3".into(), "r".into(), json!({"tag": "b1"})),
        ]),
        FakeOutcome::text("done"),
    ]));

    let agent = Agent::new(provider, tools, approver.clone(), Arc::new(VecSink::default()));
    let mut s = SessionState::new("s-appr", std::env::temp_dir(), perms);

    agent.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();
    // c2 matched the AllowAlways rule added while authorizing c1, so only c1 and c3 prompted.
    assert_eq!(approver.asked(), vec!["c1", "c3"]);
    assert_eq!(approver.max_in_flight.load(Ordering::SeqCst), 1);
    // c1 and c2 still ran concurrently (passed the 2-party barrier).
    assert_eq!(trace.max_active(), 2);

    let res = tool_results(&s);
    assert_eq!(res[0], ("c1".into(), "read:a1".into(), false));
    assert_eq!(res[1], ("c2".into(), "read:a2".into(), false));
    assert_eq!(res[2].0, "c3");
    assert!(res[2].2 && res[2].1.contains("no b"));
}

#[tokio::test]
async fn cancellation_aborts_all_concurrent_tools_and_audits_interrupted() {
    // 2 tools + 1 driver task wait on the barrier so we cancel only once both tools are in flight.
    let started = Arc::new(Barrier::new(3));
    let aborted_count = Arc::new(AtomicUsize::new(0));
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(HangingReadTool { started: started.clone(), aborted_count: aborted_count.clone() }));

    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tools(vec![
            ("h1".into(), "hang_read".into(), json!({})),
            ("h2".into(), "hang_read".into(), json!({})),
        ]),
        FakeOutcome::text("should not run"),
    ]));
    let audit = Arc::new(MemoryAudit::default());
    let mut agent = Agent::new(provider.clone(), tools, Arc::new(DenyAll), Arc::new(VecSink::default()));
    agent.audit = Some(audit.clone());

    let mut s = SessionState::new("s-cancel", std::env::temp_dir(), PermissionEngine::default());
    s.project_id = Some(kith_protocol::ids::ProjectId::new("project"));

    let cancel = CancellationToken::new();
    let cancel_driver = cancel.clone();
    let driver = tokio::spawn(async move {
        started.wait().await;
        cancel_driver.cancel();
    });

    let reason = tokio::time::timeout(Duration::from_secs(2), agent.run_turn(&mut s, "go".into(), cancel))
        .await
        .expect("turn did not stop on cancel")
        .unwrap();
    driver.await.unwrap();

    assert_eq!(reason, StopReason::Interrupted);
    assert_eq!(aborted_count.load(Ordering::SeqCst), 2);
    assert_eq!(provider.remaining(), 1);
    let res = tool_results(&s);
    assert_eq!(res.len(), 2);
    assert_eq!(res[0].0, "h1");
    assert_eq!(res[1].0, "h2");
    assert!(res[0].2 && res[0].1.contains("cancelled"));
    assert!(res[1].2 && res[1].1.contains("cancelled"));
    assert_eq!(tool_statuses(&s), vec![ToolResultStatus::Cancelled, ToolResultStatus::Cancelled]);

    let recs = audit.0.lock().unwrap().clone();
    assert_eq!(recs.len(), 2);
    assert!(recs.iter().all(|r| r.status == ToolCallStatus::Interrupted && r.finished_at.is_some()));
}
