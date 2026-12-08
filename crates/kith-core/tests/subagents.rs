#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Subagent concurrency, structured return, budgets, and depth limit tests (L10 / K-028).

use async_trait::async_trait;
use kith_core::agent::{Agent, VecSink};
use kith_core::permission::{Approver, AutoApprover, ClassifierVerdict, DenyAll, PermissionEngine};
use kith_core::provider::{
    ChatRequest, FakeOutcome, FakeProvider, ModelInfo, Provider, ProviderError, ProviderEvent, ProviderStop,
    ProviderStream,
};
use kith_core::session::SessionState;
use kith_core::subagent::{MAX_CONCURRENT_SUBAGENTS, SubagentResult, SubagentSpec, TASK_TOOL};
use kith_protocol::event::{StopReason, Usage};
use kith_protocol::message::{ContentBlock, Message};
use kith_protocol::permission::{PermissionMode, PermissionReply, PermissionRequest, Risk};
use kith_tools::{ActionAssessment, Tool, ToolContext, ToolError, ToolOutput, ToolRegistry, ToolSpec};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::sync::Barrier;
use tokio_util::sync::CancellationToken;

/// Provider that dispatches parent vs child turns and tracks simultaneous child executions.
struct ParallelSubagentProvider {
    parent_step: AtomicUsize,
    active_children: AtomicUsize,
    max_active_children: AtomicUsize,
    first_wave: Arc<Barrier>,
    wave_entered: AtomicUsize,
}

#[async_trait]
impl Provider for ParallelSubagentProvider {
    fn id(&self) -> &str {
        "parallel-test"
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

    async fn stream(&self, req: ChatRequest) -> Result<ProviderStream, ProviderError> {
        // Parent requests include the `task` tool; child requests do not.
        let is_parent = req.tools.iter().any(|t| t.name == TASK_TOOL);
        if is_parent {
            let step = self.parent_step.fetch_add(1, Ordering::SeqCst);
            if step == 0 {
                let mut evs: Vec<Result<ProviderEvent, ProviderError>> = (1..=6)
                    .map(|i| {
                        Ok(ProviderEvent::ToolCall {
                            id: format!("t{i}"),
                            name: TASK_TOOL.into(),
                            input: json!({"agent": "explore", "prompt": format!("job-{i}")}),
                        })
                    })
                    .collect();
                evs.push(Ok(ProviderEvent::Done(ProviderStop::ToolUse)));
                return Ok(Box::pin(futures::stream::iter(evs)));
            }
            return Ok(Box::pin(futures::stream::iter(vec![
                Ok(ProviderEvent::TextDelta("all 6 done".into())),
                Ok(ProviderEvent::Done(ProviderStop::EndTurn)),
            ])));
        }

        let prompt = req.messages.first().map(|m| m.text()).unwrap_or_default();
        let now = self.active_children.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_active_children.fetch_max(now, Ordering::SeqCst);
        // The first 4 children synchronize on the barrier to prove all 4 run concurrently,
        // while the semaphore prevents a 5th child from entering simultaneously.
        if self.wave_entered.fetch_add(1, Ordering::SeqCst) < MAX_CONCURRENT_SUBAGENTS {
            tokio::time::timeout(Duration::from_secs(2), self.first_wave.wait())
                .await
                .expect("4 subagents did not execute concurrently");
        } else {
            tokio::task::yield_now().await;
        }
        self.active_children.fetch_sub(1, Ordering::SeqCst);

        Ok(Box::pin(futures::stream::iter(vec![
            Ok(ProviderEvent::TextDelta(format!("done:{prompt}"))),
            Ok(ProviderEvent::Usage(Usage {
                input_tokens: 10,
                output_tokens: 5,
                cache_read_tokens: 0,
                reasoning_tokens: 0,
            })),
            Ok(ProviderEvent::Done(ProviderStop::EndTurn)),
        ])))
    }
}

#[tokio::test]
async fn parallel_subagents_cap_at_four_and_return_structured_results_in_order() {
    let provider = Arc::new(ParallelSubagentProvider {
        parent_step: AtomicUsize::new(0),
        active_children: AtomicUsize::new(0),
        max_active_children: AtomicUsize::new(0),
        first_wave: Arc::new(Barrier::new(MAX_CONCURRENT_SUBAGENTS)),
        wave_entered: AtomicUsize::new(0),
    });
    let agent = Agent::new(provider.clone(), ToolRegistry::new(), Arc::new(DenyAll), Arc::new(VecSink::default()));
    let mut s = SessionState::new("s-par-sub", std::env::temp_dir(), PermissionEngine::default());

    let reason = agent.run_turn(&mut s, "fan out".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(reason, StopReason::EndTurn);
    assert_eq!(provider.max_active_children.load(Ordering::SeqCst), MAX_CONCURRENT_SUBAGENTS);

    // 6 children * 15 tokens each = 90 tokens folded back into parent.
    assert_eq!(s.turn_usage.total_tokens(), 90);
    assert_eq!(s.session_usage.total_tokens(), 90);

    // Tool results are in exact model order t1..=t6 and each parses as SubagentResult.
    assert_eq!(s.messages[2].content.len(), 6);
    for (idx, block) in s.messages[2].content.iter().enumerate() {
        let n = idx + 1;
        match block {
            ContentBlock::ToolResult { tool_use_id, content, is_error } => {
                assert_eq!(tool_use_id.as_str(), format!("t{n}"));
                assert!(!is_error, "{content}");
                let res: SubagentResult = serde_json::from_str(content).expect("valid SubagentResult JSON");
                assert_eq!(res.summary, format!("done:job-{n}"));
                assert_eq!(res.steps, 1);
                assert_eq!(res.tokens.total_tokens(), 15);
                assert_eq!(res.stop_reason, StopReason::EndTurn);
                assert!(res.child_session_id.as_str().starts_with("sub-"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}

struct SlowReadTool {
    delay: Duration,
}

#[async_trait]
impl Tool for SlowReadTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "slow_read".into(),
            description: "sleeps for a duration".into(),
            input_schema: json!({"type": "object", "properties": {}}),
            read_only: true,
        }
    }

    fn assess(&self, _input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        Ok(ActionAssessment {
            action: "test.slow".into(),
            resource: "*".into(),
            risk: Risk::ReadOnly,
            summary: "slow".into(),
        })
    }

    async fn call(&self, _input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        tokio::select! {
            _ = ctx.cancel.cancelled() => Err(ToolError::Cancelled),
            _ = tokio::time::sleep(self.delay) => Ok(ToolOutput::ok("slept")),
        }
    }
}

#[tokio::test]
async fn subagent_token_budget_truncates_with_summary_and_reports_budget_exceeded() {
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(SlowReadTool { delay: Duration::ZERO }));

    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("t1", TASK_TOOL, json!({"agent": "tight", "prompt": "work"})),
        FakeOutcome::tool_with_usage(
            "c1",
            "slow_read",
            json!({}),
            Usage { input_tokens: 120, output_tokens: 0, cache_read_tokens: 0, reasoning_tokens: 0 },
        ),
        FakeOutcome::text("partial child summary"),
        FakeOutcome::text("parent done"),
    ]));
    let mut agent = Agent::new(provider.clone(), tools, Arc::new(DenyAll), Arc::new(VecSink::default()));
    let mut spec = SubagentSpec::general();
    spec.name = "tight".into();
    spec.max_tokens = Some(100);
    agent.subagents.push(spec);

    let mut s = SessionState::new("s-sub-tok", std::env::temp_dir(), PermissionEngine::default());
    agent.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();

    match &s.messages[2].content[0] {
        ContentBlock::ToolResult { content, is_error, .. } => {
            assert!(!is_error, "{content}");
            let res: SubagentResult = serde_json::from_str(content).unwrap();
            assert_eq!(res.stop_reason, StopReason::BudgetExceeded);
            assert_eq!(res.summary, "partial child summary");
            assert_eq!(res.steps, 1);
            assert_eq!(res.tokens.total_tokens(), 120);
        }
        other => panic!("unexpected {other:?}"),
    }
    // The child's summary request had tools disabled.
    assert!(provider.requests()[2].tools.is_empty());
}

#[tokio::test(start_paused = true)]
async fn subagent_wall_clock_budget_truncates_with_summary_and_reports_budget_exceeded() {
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(SlowReadTool { delay: Duration::from_secs(30) }));

    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("t1", TASK_TOOL, json!({"agent": "timed", "prompt": "work"})),
        FakeOutcome::tool("c1", "slow_read", json!({})),
        FakeOutcome::text("wall time summary"),
        FakeOutcome::text("parent done"),
    ]));
    let mut agent = Agent::new(provider.clone(), tools, Arc::new(DenyAll), Arc::new(VecSink::default()));
    let mut spec = SubagentSpec::general();
    spec.name = "timed".into();
    spec.max_wall_time = Some(Duration::from_secs(5));
    agent.subagents.push(spec);

    let mut s = SessionState::new("s-sub-wall", std::env::temp_dir(), PermissionEngine::default());
    agent.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();

    match &s.messages[2].content[0] {
        ContentBlock::ToolResult { content, is_error, .. } => {
            assert!(!is_error, "{content}");
            let res: SubagentResult = serde_json::from_str(content).unwrap();
            assert_eq!(res.stop_reason, StopReason::BudgetExceeded);
            assert_eq!(res.summary, "wall time summary");
        }
        other => panic!("unexpected {other:?}"),
    }
    assert!(provider.requests()[2].tools.is_empty());
}

#[tokio::test]
async fn subagent_cannot_spawn_nested_subagent_depth_stays_one() {
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("t1", TASK_TOOL, json!({"agent": "general", "prompt": "outer"})),
        // Child attempts to call `task` despite it not being in its tool specs.
        FakeOutcome::tool("t2", TASK_TOOL, json!({"agent": "explore", "prompt": "nested"})),
        FakeOutcome::text("nested rejected"),
        FakeOutcome::text("parent done"),
    ]));
    let agent = Agent::new(provider.clone(), ToolRegistry::new(), Arc::new(DenyAll), Arc::new(VecSink::default()));
    let mut s = SessionState::new("s-depth", std::env::temp_dir(), PermissionEngine::default());
    agent.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();

    // Child's follow-up request saw the error tool_result rejecting nested subagents.
    let child_req2 = &provider.requests()[2];
    let err_msg = child_req2
        .messages
        .iter()
        .flat_map(|m| m.content.iter())
        .find_map(|b| match b {
            ContentBlock::ToolResult { content, is_error: true, .. } => Some(content.as_str()),
            _ => None,
        })
        .expect("expected nested subagent rejection error");
    assert!(err_msg.contains("cannot spawn subagents"), "{err_msg}");
}

struct ProbeWrite {
    calls: Arc<AtomicUsize>,
}

#[async_trait]
impl Tool for ProbeWrite {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "probe_write".into(),
            description: "counts writes".into(),
            input_schema: json!({"type": "object", "properties": {}}),
            read_only: false,
        }
    }

    fn assess(&self, _input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        Ok(ActionAssessment {
            action: "fs.write".into(),
            resource: "probe".into(),
            risk: Risk::LocalWrite,
            summary: "probe write".into(),
        })
    }

    async fn call(&self, _input: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(ToolOutput::ok("wrote probe"))
    }
}

struct CountingApprover {
    asked: AtomicUsize,
}

#[async_trait]
impl Approver for CountingApprover {
    async fn ask(&self, _request: PermissionRequest) -> PermissionReply {
        self.asked.fetch_add(1, Ordering::SeqCst);
        PermissionReply::Deny { reason: Some("nope".into()) }
    }
}

struct AllowClassifier {
    calls: AtomicUsize,
}

#[async_trait]
impl AutoApprover for AllowClassifier {
    async fn review(&self, _request: &PermissionRequest, _transcript: &[Message]) -> ClassifierVerdict {
        self.calls.fetch_add(1, Ordering::SeqCst);
        ClassifierVerdict::Allow
    }
}

fn writer_spec(mode: PermissionMode) -> SubagentSpec {
    let mut spec = SubagentSpec::general();
    spec.name = "writer".into();
    spec.tools = Some(vec!["probe_write".into()]);
    spec.mode = Some(mode);
    spec
}

fn child_tool_result(provider: &FakeProvider) -> String {
    provider.requests()[2]
        .messages
        .iter()
        .flat_map(|m| m.content.iter())
        .find_map(|b| match b {
            ContentBlock::ToolResult { content, .. } => Some(content.clone()),
            _ => None,
        })
        .expect("child follow-up should include the tool result")
}

async fn run_child_write(
    parent_mode: PermissionMode,
    child_mode: PermissionMode,
    with_classifier: bool,
) -> (usize, usize, usize, String) {
    let calls = Arc::new(AtomicUsize::new(0));
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(ProbeWrite { calls: Arc::clone(&calls) }));
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("t1", TASK_TOOL, json!({"agent": "writer", "prompt": "write"})),
        FakeOutcome::tool("c1", "probe_write", json!({})),
        FakeOutcome::text("child-done"),
        FakeOutcome::text("parent-done"),
    ]));
    let approver = Arc::new(CountingApprover { asked: AtomicUsize::new(0) });
    let classifier = Arc::new(AllowClassifier { calls: AtomicUsize::new(0) });
    let mut agent = Agent::new(provider.clone(), tools, approver.clone(), Arc::new(VecSink::default()));
    if with_classifier {
        agent.auto = Some(classifier.clone());
    }
    agent.subagents.push(writer_spec(child_mode));
    let mut session =
        SessionState::new("s-child-mode", std::env::temp_dir(), PermissionEngine::new(parent_mode, vec![]));
    agent.run_turn(&mut session, "go".into(), CancellationToken::new()).await.unwrap();
    (
        calls.load(Ordering::SeqCst),
        approver.asked.load(Ordering::SeqCst),
        classifier.calls.load(Ordering::SeqCst),
        child_tool_result(&provider),
    )
}

#[tokio::test]
async fn child_requesting_a_looser_mode_keeps_parent_accept_edits() {
    let (writes, asked, classified, result) =
        run_child_write(PermissionMode::AcceptEdits, PermissionMode::Auto, false).await;
    assert_eq!(writes, 1, "AcceptEdits allows an R1 write without asking");
    assert_eq!(asked, 0);
    assert_eq!(classified, 0);
    assert!(result.contains("wrote probe"), "{result}");
}

#[tokio::test]
async fn child_can_tighten_to_plan_and_then_writes_are_denied() {
    let (writes, asked, classified, result) =
        run_child_write(PermissionMode::AcceptEdits, PermissionMode::Plan, false).await;
    assert_eq!(writes, 0);
    assert_eq!(asked, 0);
    assert_eq!(classified, 0);
    assert!(result.contains("plan mode is read-only"), "{result}");
}

#[tokio::test]
async fn child_cannot_loosen_manual_parent_into_auto() {
    let (writes, asked, classified, result) = run_child_write(PermissionMode::Manual, PermissionMode::Auto, true).await;
    assert_eq!(writes, 0);
    assert_eq!(asked, 1, "Manual still asks a human");
    assert_eq!(classified, 0, "Auto classifier must not run when the child was tightened to Manual");
    assert!(result.contains("nope"), "{result}");
}
