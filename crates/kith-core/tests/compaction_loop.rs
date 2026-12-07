//! Compaction loop tests (L8 / K-026):
//! - real `usage.input_tokens` + new-message estimate triggers compaction;
//! - mid-turn check compacts right after large tool results are appended;
//! - silent overflow (`usage.input_tokens > window`) triggers forced compaction and retries.

use async_trait::async_trait;
use kith_core::agent::{Agent, VecSink};
use kith_core::compaction::{CompactionPolicy, SUMMARY_PREFIX, SummarizeError, Summarizer};
use kith_core::permission::{DenyAll, PermissionEngine};
use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_core::session::SessionState;
use kith_protocol::event::{AgentEvent, ItemStart, StopReason, Usage};
use kith_protocol::message::{ContentBlock, Message};
use kith_protocol::permission::Risk;
use kith_tools::{ActionAssessment, Tool, ToolContext, ToolError, ToolOutput, ToolRegistry, ToolSpec};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio_util::sync::CancellationToken;

struct CountingSummarizer {
    calls: AtomicUsize,
}

impl Default for CountingSummarizer {
    fn default() -> Self {
        Self { calls: AtomicUsize::new(0) }
    }
}

#[async_trait]
impl Summarizer for CountingSummarizer {
    async fn summarize(&self, _head: &[Message], _prior: Option<&str>) -> Result<String, SummarizeError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok("compacted summary".into())
    }
}

struct BigOutputTool {
    bytes: usize,
}

#[async_trait]
impl Tool for BigOutputTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "big_read".into(),
            description: "returns a large text block".into(),
            input_schema: json!({"type": "object", "properties": {}}),
            read_only: true,
        }
    }

    fn assess(&self, _input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        Ok(ActionAssessment {
            action: "test.read".into(),
            resource: "*".into(),
            risk: Risk::ReadOnly,
            summary: "big read".into(),
        })
    }

    async fn call(&self, _input: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        Ok(ToolOutput::ok("z".repeat(self.bytes)))
    }
}

fn usage(input_tokens: u64) -> Usage {
    Usage { input_tokens, output_tokens: 10, cache_read_tokens: 0, reasoning_tokens: 0 }
}

#[tokio::test]
async fn real_usage_plus_new_messages_triggers_compaction_even_when_chars_are_small() {
    // Window = 10_000 -> threshold = 8_500. Turn 1 reports real input_tokens = 8_600 even though
    // raw text is tiny. Turn 2 must trigger compaction before calling the provider.
    let mut provider = FakeProvider::new(vec![
        FakeOutcome::text_with_usage("first answer", usage(8_600)),
        FakeOutcome::text("second answer"),
    ]);
    provider.window = 10_000;
    let provider = Arc::new(provider);
    let summarizer = Arc::new(CountingSummarizer::default());

    let mut agent = Agent::new(provider.clone(), ToolRegistry::new(), Arc::new(DenyAll), Arc::new(VecSink::default()));
    agent.summarizer = Some(summarizer.clone());
    agent.compaction = CompactionPolicy { keep_recent_tokens: 5, ..CompactionPolicy::default() };

    let mut s = SessionState::new("s-real-usage", std::env::temp_dir(), PermissionEngine::default());
    agent.run_turn(&mut s, "turn one".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(summarizer.calls.load(Ordering::SeqCst), 0);

    agent.run_turn(&mut s, "turn two".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(summarizer.calls.load(Ordering::SeqCst), 1);
    assert!(provider.requests()[1].messages[0].text().starts_with(SUMMARY_PREFIX));
}

#[tokio::test]
async fn mid_turn_compaction_runs_immediately_after_large_tool_result() {
    // Window = 10_000 -> threshold = 8_500.
    // Step 1 reports input_tokens = 8_000 (below threshold), then big_read appends ~2_500 tokens
    // (10_000 chars) -> total ~10_500 >= 8_500. Mid-turn compaction must fire right after tool results
    // and BEFORE the next step's model request.
    let mut provider = FakeProvider::new(vec![
        FakeOutcome::tool_with_usage("c1", "big_read", json!({}), usage(8_000)),
        FakeOutcome::text("done after mid-turn compact"),
    ]);
    provider.window = 10_000;
    let provider = Arc::new(provider);

    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(BigOutputTool { bytes: 10_000 }));
    let summarizer = Arc::new(CountingSummarizer::default());
    let sink = Arc::new(VecSink::default());

    let mut agent = Agent::new(provider.clone(), tools, Arc::new(DenyAll), sink.clone());
    agent.summarizer = Some(summarizer.clone());
    agent.compaction = CompactionPolicy { keep_recent_tokens: 3_000, ..CompactionPolicy::default() };

    let mut s = SessionState::new("s-mid-turn", std::env::temp_dir(), PermissionEngine::default());
    // Seed an earlier turn larger than keep_recent_tokens so split_point can summarize the head
    // while keeping the current turn's user message and tool pair intact.
    s.messages.push(Message::user_text("earlier question ".repeat(400)));
    s.messages.push(Message::assistant(vec![ContentBlock::Text { text: "earlier answer ".repeat(400) }]));

    let reason = agent.run_turn(&mut s, "read big".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(reason, StopReason::EndTurn);
    assert_eq!(summarizer.calls.load(Ordering::SeqCst), 1);
    assert!(provider.requests()[1].messages[0].text().starts_with(SUMMARY_PREFIX));

    // Verify CompactionStarted fired strictly AFTER ToolCall completed in the event stream.
    let events = sink.0.lock().unwrap();
    let tool_done_pos = events
        .iter()
        .position(|e| {
            matches!(e, AgentEvent::ItemCompleted { item: kith_protocol::event::ItemDone::ToolCall { .. }, .. })
        })
        .unwrap();
    let compact_start_pos =
        events.iter().position(|e| matches!(e, AgentEvent::ItemStarted { item: ItemStart::Compaction, .. })).unwrap();
    assert!(tool_done_pos < compact_start_pos);
}

#[tokio::test]
async fn silent_overflow_usage_above_window_forces_compaction_and_retries() {
    // Window = 10_000. First response silently overflows with input_tokens = 12_000 > 10_000.
    // Loop must discard the overflowed output, compact, and retry once cleanly.
    let mut provider = FakeProvider::new(vec![
        FakeOutcome::text_with_usage("garbled overflow reply", usage(12_000)),
        FakeOutcome::text_with_usage("clean retried answer", usage(4_000)),
    ]);
    provider.window = 10_000;
    let provider = Arc::new(provider);
    let summarizer = Arc::new(CountingSummarizer::default());

    let mut agent = Agent::new(provider.clone(), ToolRegistry::new(), Arc::new(DenyAll), Arc::new(VecSink::default()));
    agent.summarizer = Some(summarizer.clone());
    agent.compaction = CompactionPolicy { keep_recent_tokens: 20, ..CompactionPolicy::default() };

    let mut s = SessionState::new("s-silent", std::env::temp_dir(), PermissionEngine::default());
    s.messages.push(Message::user_text("old prompt ".repeat(40)));
    s.messages.push(Message::assistant(vec![ContentBlock::Text { text: "old reply ".repeat(40) }]));

    let reason = agent.run_turn(&mut s, "new prompt".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(reason, StopReason::EndTurn);
    assert_eq!(summarizer.calls.load(Ordering::SeqCst), 1);
    assert_eq!(provider.stream_calls(), 2);
    assert!(!s.messages.iter().any(|m| m.text().contains("garbled overflow reply")));
    assert_eq!(s.messages.last().unwrap().text(), "clean retried answer");
    assert!(provider.requests()[1].messages[0].text().starts_with(SUMMARY_PREFIX));
}
