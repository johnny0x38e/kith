#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Retry policy, no-replay-after-tool-start, step cap, and budget stops.
//! Uses [`FakeProvider`] only: no network, no API keys. Backoff tests pause tokio time.

use async_trait::async_trait;
use kith_core::agent::{Agent, AgentConfig, TokenPricing, VecSink};
use kith_core::permission::{DenyAll, PermissionEngine};
use kith_core::provider::{FakeOutcome, FakeProvider, RetryPolicy};
use kith_core::session::SessionState;
use kith_protocol::event::{AgentEvent, StopReason, Usage};
use kith_protocol::message::{ContentBlock, Role};
use kith_protocol::permission::Risk;
use kith_tools::{ActionAssessment, Tool, ToolContext, ToolError, ToolOutput, ToolRegistry, ToolSpec};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

struct CountingTool {
    calls: AtomicU32,
}

impl Default for CountingTool {
    fn default() -> Self {
        Self { calls: AtomicU32::new(0) }
    }
}

#[async_trait]
impl Tool for CountingTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "count".into(),
            description: "increments a counter".into(),
            input_schema: json!({"type": "object", "properties": {}}),
            read_only: true,
        }
    }

    fn assess(&self, _input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        Ok(ActionAssessment {
            action: "test.count".into(),
            resource: "*".into(),
            risk: Risk::ReadOnly,
            summary: "count".into(),
        })
    }

    async fn call(&self, _input: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(ToolOutput::ok(format!("calls={n}")))
    }
}

fn usage(tokens: u64) -> Usage {
    Usage { input_tokens: tokens, ..Usage::default() }
}

#[tokio::test]
async fn turn_output_rate_requires_usage_for_every_model_response() {
    let output = Usage { output_tokens: 12, ..Usage::default() };
    let (agent, _, _, _) = setup(vec![FakeOutcome::text_with_usage("done", output)]);
    let mut state = session();
    agent.run_turn(&mut state, "go".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(state.turn_model_calls, 1);
    assert_eq!(state.turn_output_tokens, Some(12));

    let (agent, _, _, _) = setup(vec![FakeOutcome::text("no usage")]);
    let mut state = session();
    agent.run_turn(&mut state, "go".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(state.turn_model_calls, 1);
    assert_eq!(state.turn_output_tokens, None);
}

fn session() -> SessionState {
    SessionState::new("s", std::env::temp_dir(), PermissionEngine::default())
}

fn retries(sink: &VecSink) -> Vec<(u32, u32, u64)> {
    sink.0
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            AgentEvent::RetryScheduled { attempt, max_attempts, delay_ms } => {
                Some((*attempt, *max_attempts, *delay_ms))
            }
            _ => None,
        })
        .collect()
}

fn setup(outcomes: Vec<FakeOutcome>) -> (Agent, Arc<FakeProvider>, Arc<VecSink>, Arc<CountingTool>) {
    let provider = Arc::new(FakeProvider::new(outcomes));
    let sink = Arc::new(VecSink::default());
    let counter = Arc::new(CountingTool::default());
    let mut tools = ToolRegistry::new();
    tools.register(counter.clone());
    let mut a = Agent::new(provider.clone(), tools, Arc::new(DenyAll), sink.clone());
    a.config.retry = RetryPolicy::deterministic();
    (a, provider, sink, counter)
}

#[tokio::test(start_paused = true)]
async fn retries_429_with_exponential_backoff() {
    let (a, fake, sink, _) =
        setup(vec![FakeOutcome::rate_limited(None), FakeOutcome::rate_limited(None), FakeOutcome::text("recovered")]);
    let mut s = session();
    let r = a.run_turn(&mut s, "hi".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(r, StopReason::EndTurn);
    assert_eq!(s.messages.last().unwrap().text(), "recovered");
    assert_eq!(fake.stream_calls(), 3);
    assert_eq!(retries(&sink), vec![(2, 5, 1_000), (3, 5, 2_000)]);
}

#[tokio::test(start_paused = true)]
async fn honors_retry_after_seconds() {
    let (a, fake, sink, _) = setup(vec![FakeOutcome::rate_limited(Some(5)), FakeOutcome::text("ok")]);
    let mut s = session();
    a.run_turn(&mut s, "hi".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(fake.stream_calls(), 2);
    assert_eq!(retries(&sink), vec![(2, 5, 5_000)]);
}

#[tokio::test]
async fn retry_after_longer_than_five_minutes_fails() {
    let (a, fake, sink, _) = setup(vec![FakeOutcome::rate_limited(Some(301)), FakeOutcome::text("ok")]);
    let mut s = session();
    let err = a.run_turn(&mut s, "hi".into(), CancellationToken::new()).await.unwrap_err();
    assert!(err.to_string().contains("rate limited"), "{err}");
    assert_eq!(fake.stream_calls(), 1);
    assert_eq!(fake.remaining(), 1);
    assert!(retries(&sink).is_empty());
}

#[tokio::test(start_paused = true)]
async fn retries_500_and_overloaded_then_gives_up_after_five() {
    let (a, fake, sink, _) = setup(vec![
        FakeOutcome::server_error(),
        FakeOutcome::overloaded(),
        FakeOutcome::server_error(),
        FakeOutcome::server_error(),
        FakeOutcome::server_error(),
        FakeOutcome::text("should not run"),
    ]);
    let mut s = session();
    let err = a.run_turn(&mut s, "hi".into(), CancellationToken::new()).await.unwrap_err();
    assert!(err.to_string().contains("HTTP 500") || err.to_string().contains("overloaded"), "{err}");
    assert_eq!(fake.stream_calls(), 5);
    assert_eq!(fake.remaining(), 1);
    assert_eq!(retries(&sink).len(), 4);
    assert_eq!(retries(&sink)[0], (2, 5, 1_000));
    assert_eq!(retries(&sink)[3], (5, 5, 8_000));
}

#[tokio::test]
async fn does_not_retry_auth_or_validation_4xx() {
    for outcome in [FakeOutcome::auth(), FakeOutcome::validation()] {
        let (a, fake, sink, _) = setup(vec![outcome, FakeOutcome::text("ok")]);
        let mut s = session();
        assert!(a.run_turn(&mut s, "hi".into(), CancellationToken::new()).await.is_err());
        assert_eq!(fake.stream_calls(), 1);
        assert_eq!(fake.remaining(), 1);
        assert!(retries(&sink).is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn retries_mid_stream_disconnect_and_discards_partial_output() {
    let (a, fake, sink, _) = setup(vec![FakeOutcome::disconnect_after_text("par"), FakeOutcome::text("hello")]);
    let mut s = session();
    a.run_turn(&mut s, "hi".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(s.messages.last().unwrap().text(), "hello");
    assert!(!s.messages.iter().any(|m| m.text() == "par"), "partial output must not be committed");
    assert_eq!(fake.stream_calls(), 2);
    assert_eq!(retries(&sink), vec![(2, 5, 1_000)]);
}

#[tokio::test(start_paused = true)]
async fn mid_stream_tool_call_is_not_executed_when_stream_drops() {
    let (a, fake, sink, counter) =
        setup(vec![FakeOutcome::disconnect_after_tool("c1", "count", json!({})), FakeOutcome::text("recovered")]);
    let mut s = session();
    a.run_turn(&mut s, "hi".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(counter.calls.load(Ordering::SeqCst), 0);
    assert!(
        !sink.0.lock().unwrap().iter().any(|e| matches!(
            e,
            AgentEvent::ItemStarted { item: kith_protocol::event::ItemStart::ToolCall { .. }, .. }
        ))
    );
    assert_eq!(s.messages.last().unwrap().text(), "recovered");
    assert_eq!(fake.stream_calls(), 2);
    for req in fake.requests() {
        assert!(
            req.messages.iter().all(
                |m| m.role != Role::User || m.content.iter().all(|b| !matches!(b, ContentBlock::ToolResult { .. }))
            ),
            "retry must replay the step before any tool result"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn does_not_replay_a_step_after_its_tool_has_started() {
    let (a, fake, _, counter) = setup(vec![
        FakeOutcome::tool("c1", "count", json!({})),
        FakeOutcome::rate_limited(None),
        FakeOutcome::text("done"),
    ]);
    let mut s = session();
    a.run_turn(&mut s, "hi".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(counter.calls.load(Ordering::SeqCst), 1, "the first step's tool must run exactly once");
    assert_eq!(fake.stream_calls(), 3);
    let reqs = fake.requests();
    assert!(reqs[0].tools.iter().any(|t| t.name == "count"));
    assert!(
        reqs[1].messages.iter().any(|m| m.content.iter().any(|b| matches!(b, ContentBlock::ToolResult { .. }))),
        "after tools ran, the next request (including retries) must include the tool result — not replay step 1"
    );
    assert!(reqs[2].messages.iter().any(|m| m.content.iter().any(|b| matches!(b, ContentBlock::ToolResult { .. }))));
}

#[tokio::test(start_paused = true)]
async fn cancel_during_backoff_is_honoured() {
    let (a, fake, _, _) = setup(vec![FakeOutcome::rate_limited(Some(30)), FakeOutcome::text("ok")]);
    let mut s = session();
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1)).await;
        c2.cancel();
    });
    let r = a.run_turn(&mut s, "hi".into(), cancel).await.unwrap();
    assert_eq!(r, StopReason::Interrupted);
    assert_eq!(fake.remaining(), 1);
}

#[tokio::test]
async fn max_steps_runs_a_tool_free_summary_then_stops() {
    let (mut a, fake, _, counter) = setup(vec![
        FakeOutcome::tool("c1", "count", json!({})),
        FakeOutcome::tool("c2", "count", json!({})),
        FakeOutcome::text("done so far; still need tests"),
        FakeOutcome::text("should not run"),
    ]);
    a.config.max_steps = 2;
    let mut s = session();
    let r = a.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(r, StopReason::MaxSteps);
    assert_eq!(counter.calls.load(Ordering::SeqCst), 2);
    assert_eq!(fake.stream_calls(), 3);
    assert!(fake.requests()[2].tools.is_empty(), "summary request must disable tools");
    assert!(s.messages.iter().any(|m| m.text().contains("maximum steps or budget")));
    assert_eq!(s.messages.last().unwrap().text(), "done so far; still need tests");
    assert_eq!(fake.remaining(), 1);
}

#[tokio::test]
async fn subagent_uses_its_own_lower_step_cap() {
    let (mut a, fake, _, _) = setup(vec![
        FakeOutcome::tool("t1", "task", json!({"agent": "general", "prompt": "look"})),
        FakeOutcome::tool("c1", "count", json!({})),
        FakeOutcome::text("child summary"),
        FakeOutcome::text("parent final"),
    ]);
    a.config.subagent_max_steps = Some(1);
    a.tools = {
        let mut t = ToolRegistry::new();
        t.register(Arc::new(CountingTool::default()));
        t
    };
    let mut s = session();
    let r = a.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(r, StopReason::EndTurn);
    assert_eq!(s.messages.last().unwrap().text(), "parent final");
    let reqs = fake.requests();
    assert_eq!(reqs.len(), 4);
    assert!(reqs[2].tools.is_empty(), "child summary must disable tools");
}

#[tokio::test]
async fn token_budget_stop_summarizes() {
    let (mut a, fake, _, counter) = setup(vec![
        FakeOutcome::tool_with_usage("c1", "count", json!({}), usage(100)),
        FakeOutcome::tool_with_usage("c2", "count", json!({}), usage(100)),
        FakeOutcome::text("budget summary"),
        FakeOutcome::text("should not run"),
    ]);
    a.config.max_turn_tokens = Some(150);
    let mut s = session();
    let r = a.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(r, StopReason::BudgetExceeded);
    assert_eq!(counter.calls.load(Ordering::SeqCst), 2);
    assert_eq!(s.turn_usage.total_tokens(), 200);
    assert!(fake.requests().last().unwrap().tools.is_empty());
    assert_eq!(s.messages.last().unwrap().text(), "budget summary");
    assert_eq!(fake.remaining(), 1);
}

#[tokio::test]
async fn cost_budget_stop_summarizes() {
    let (mut a, fake, _, _) = setup(vec![
        FakeOutcome::tool_with_usage("c1", "count", json!({}), usage(1)),
        FakeOutcome::tool_with_usage("c2", "count", json!({}), usage(1)),
        FakeOutcome::text("cost summary"),
    ]);
    a.config.pricing = TokenPricing { input_per_million_usd: 1_000_000.0, ..TokenPricing::default() };
    a.config.max_turn_cost_usd = Some(1.5);
    let mut s = session();
    let r = a.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(r, StopReason::BudgetExceeded);
    assert!((s.turn_cost_usd - 2.0).abs() < 1e-9, "cost={}", s.turn_cost_usd);
    assert!(fake.requests().last().unwrap().tools.is_empty());
    assert_eq!(s.messages.last().unwrap().text(), "cost summary");
}

#[tokio::test]
async fn session_token_budget_covers_the_whole_session() {
    let (mut a, fake, _, _) = setup(vec![
        FakeOutcome::text_with_usage("first", usage(80)),
        FakeOutcome::tool_with_usage("c1", "count", json!({}), usage(80)),
        FakeOutcome::text("session summary"),
    ]);
    a.config.max_session_tokens = Some(100);
    let mut s = session();
    assert_eq!(a.run_turn(&mut s, "one".into(), CancellationToken::new()).await.unwrap(), StopReason::EndTurn);
    let r = a.run_turn(&mut s, "two".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(r, StopReason::BudgetExceeded);
    assert!(fake.requests().last().unwrap().tools.is_empty());
    assert_eq!(s.messages.last().unwrap().text(), "session summary");
}

#[tokio::test]
async fn max_tokens_without_tools_is_its_own_stop_reason() {
    let (a, _, _, _) = setup(vec![FakeOutcome::max_tokens_text("cut off")]);
    let mut s = session();
    let r = a.run_turn(&mut s, "hi".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(r, StopReason::MaxTokens);
    assert_eq!(s.messages.last().unwrap().text(), "cut off");
}

#[tokio::test]
async fn max_tokens_with_tools_does_not_execute_them() {
    let (a, _, _, counter) =
        setup(vec![FakeOutcome::max_tokens_tool("c1", "count", json!({})), FakeOutcome::text("ok")]);
    let mut s = session();
    let r = a.run_turn(&mut s, "hi".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(r, StopReason::EndTurn);
    assert_eq!(counter.calls.load(Ordering::SeqCst), 0);
    match &s.messages[2].content[0] {
        ContentBlock::ToolResult { is_error, content, .. } => {
            assert!(*is_error && content.contains("truncated"));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn default_config_and_profile_limits() {
    assert_eq!(AgentConfig::default().max_steps, 200);
    let c: kith_protocol::config::Config = serde_json::from_str("{}").unwrap();
    assert_eq!(c.limits, kith_protocol::config::RunLimits::default());
}
