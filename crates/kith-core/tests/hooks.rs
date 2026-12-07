//! Lifecycle hook integration tests (K-024):
//! - `UserPromptSubmit`, `PreCompact`, `PreStep`, `PreToolUse`, `PostToolUse`, `PostToolBatch`,
//!   and `Stop` are invoked by the loop;
//! - hooks can only tighten permissions, never bypass deny or ask;
//! - `Stop` hook returning `Block` keeps the loop running for another step (bounded by `max_steps`).

use async_trait::async_trait;
use kith_core::agent::{Agent, VecSink};
use kith_core::audit::MemoryAudit;
use kith_core::compaction::{CompactionPolicy, SummarizeError, Summarizer};
use kith_core::permission::{DenyAll, PermissionEngine, Rule};
use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_core::session::SessionState;
use kith_plugin_api::{Hook, HookDecision, HookEvent};
use kith_protocol::audit::{AuditDecision, ToolCallStatus};
use kith_protocol::event::StopReason;
use kith_protocol::ids::{ProfileId, UserId, WorkspaceId};
use kith_protocol::message::{ContentBlock, Message, Role};
use kith_protocol::model::{Principal, Role as UserRole};
use kith_protocol::permission::{Effect, PermissionMode, RuleScope};
use kith_tools::ToolRegistry;
use serde_json::json;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

struct RecordingHook {
    log: Mutex<Vec<String>>,
}

impl RecordingHook {
    fn new() -> Self {
        Self { log: Mutex::new(Vec::new()) }
    }

    fn events(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

#[async_trait]
impl Hook for RecordingHook {
    async fn on_event(&self, event: &HookEvent) -> HookDecision {
        let label = match event {
            HookEvent::SessionStart { .. } => "SessionStart".into(),
            HookEvent::UserPromptSubmit { text, .. } => format!("UserPromptSubmit:{text}"),
            HookEvent::PreStep { step, .. } => format!("PreStep:{step}"),
            HookEvent::PreToolUse { tool, .. } => format!("PreToolUse:{tool}"),
            HookEvent::PostToolUse { tool, is_error, .. } => format!("PostToolUse:{tool}:{is_error}"),
            HookEvent::PostToolBatch { count, error_count, .. } => format!("PostToolBatch:{count}:{error_count}"),
            HookEvent::PreCompact { .. } => "PreCompact".into(),
            HookEvent::Stop { step, .. } => format!("Stop:{step}"),
            HookEvent::SessionEnd { .. } => "SessionEnd".into(),
        };
        self.log.lock().unwrap().push(label);
        HookDecision::Continue
    }
}

struct ConstSummarizer;

#[async_trait]
impl Summarizer for ConstSummarizer {
    async fn summarize(&self, _head: &[Message], _prior: Option<&str>) -> Result<String, SummarizeError> {
        Ok("compact summary".into())
    }
}

#[tokio::test]
async fn all_loop_hooks_fire_in_order() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "hello").unwrap();

    let hook = Arc::new(RecordingHook::new());
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("c1", "read", json!({"path": "a.txt"})),
        FakeOutcome::text("done"),
    ]));
    let mut agent = Agent::new(provider, ToolRegistry::with_builtin(), Arc::new(DenyAll), Arc::new(VecSink::default()));
    agent.hooks.push(hook.clone());
    agent.summarizer = Some(Arc::new(ConstSummarizer));
    agent.compaction = CompactionPolicy { keep_recent_tokens: 10, ..CompactionPolicy::default() };

    let mut s = SessionState::new("s-hooks", dir.path(), PermissionEngine::default());
    // Seed large history so compaction fires on step 0.
    s.messages.push(Message::user_text("x".repeat(800_000)));
    s.messages.push(Message::assistant(vec![ContentBlock::Text { text: "old".into() }]));

    let reason = agent.run_turn(&mut s, "read a".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(reason, StopReason::EndTurn);

    assert_eq!(
        hook.events(),
        vec![
            "UserPromptSubmit:read a",
            "PreCompact",
            "PreStep:0",
            "PreToolUse:read",
            "PostToolUse:read:false",
            "PostToolBatch:1:0",
            "PreStep:1",
            "Stop:2",
        ]
    );
}

struct BlockPromptHook;

#[async_trait]
impl Hook for BlockPromptHook {
    async fn on_event(&self, event: &HookEvent) -> HookDecision {
        match event {
            HookEvent::UserPromptSubmit { text, .. } if text.contains("forbidden") => {
                HookDecision::Block { reason: "disallowed prompt".into() }
            }
            _ => HookDecision::Continue,
        }
    }
}

#[tokio::test]
async fn user_prompt_submit_block_stops_before_calling_provider() {
    let provider = Arc::new(FakeProvider::new(vec![FakeOutcome::text("never")]));
    let mut agent = Agent::new(provider.clone(), ToolRegistry::new(), Arc::new(DenyAll), Arc::new(VecSink::default()));
    agent.hooks.push(Arc::new(BlockPromptHook));

    let mut s = SessionState::new("s-prompt-block", std::env::temp_dir(), PermissionEngine::default());
    let reason = agent.run_turn(&mut s, "do something forbidden".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(reason, StopReason::Denied);
    assert_eq!(provider.stream_calls(), 0);
}

struct BlockReadHook;

#[async_trait]
impl Hook for BlockReadHook {
    async fn on_event(&self, event: &HookEvent) -> HookDecision {
        match event {
            HookEvent::PreToolUse { tool, .. } if tool == "read" => {
                HookDecision::Block { reason: "reads disabled by policy".into() }
            }
            _ => HookDecision::Continue,
        }
    }
}

#[tokio::test]
async fn pre_tool_use_can_tighten_but_never_loosen_permissions() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "secret").unwrap();

    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tools(vec![
            // R0 read would normally be allowed by mode, but BlockReadHook blocks it.
            ("c1".into(), "read".into(), json!({"path": "a.txt"})),
            // Hook returns Continue for write, yet PermissionEngine Deny rule still blocks it.
            ("c2".into(), "write".into(), json!({"path": "b.txt", "content": "nope"})),
        ]),
        FakeOutcome::text("both blocked"),
    ]));
    let audit = Arc::new(MemoryAudit::default());
    let mut agent = Agent::new(provider, ToolRegistry::with_builtin(), Arc::new(DenyAll), Arc::new(VecSink::default()));
    agent.hooks.push(Arc::new(BlockReadHook));
    agent.audit = Some(audit.clone());

    let perms = PermissionEngine::new(
        PermissionMode::AcceptEdits,
        vec![Rule::new(Effect::Deny, RuleScope::Workspace, "fs.write", "*")],
    );
    let mut s = SessionState::new("s-tighten", dir.path(), perms);
    s.identity = Some(Principal {
        workspace_id: WorkspaceId::new("w1"),
        user_id: UserId::new("u1"),
        profile_id: ProfileId::new("p1"),
        role: UserRole::Member,
    });

    let reason = agent.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(reason, StopReason::EndTurn);
    assert!(!dir.path().join("b.txt").exists());

    // Both tool results are errors with respective reasons.
    let blocks = &s.messages[2].content;
    assert_eq!(blocks.len(), 2);
    match &blocks[0] {
        ContentBlock::ToolResult { content, is_error, .. } => {
            assert!(*is_error && content.contains("reads disabled by policy"), "{content}");
        }
        other => panic!("unexpected {other:?}"),
    }
    match &blocks[1] {
        ContentBlock::ToolResult { content, is_error, .. } => {
            assert!(*is_error && content.contains("denied by Workspace-level rule"), "{content}");
        }
        other => panic!("unexpected {other:?}"),
    }

    let recs = audit.0.lock().unwrap().clone();
    assert_eq!(recs.len(), 2);
    assert!(recs.iter().all(|r| r.decision == AuditDecision::Deny && r.status == ToolCallStatus::Denied));
}

struct StopOnceHook {
    blocked: AtomicU32,
}

#[async_trait]
impl Hook for StopOnceHook {
    async fn on_event(&self, event: &HookEvent) -> HookDecision {
        if let HookEvent::Stop { .. } = event
            && self.blocked.fetch_add(1, Ordering::SeqCst) == 0
        {
            return HookDecision::Block { reason: "run tests before stopping".into() };
        }
        HookDecision::Continue
    }
}

#[tokio::test]
async fn stop_hook_can_prevent_end_turn_and_inject_feedback() {
    let provider =
        Arc::new(FakeProvider::new(vec![FakeOutcome::text("initial attempt"), FakeOutcome::text("verified and done")]));
    let mut agent = Agent::new(provider.clone(), ToolRegistry::new(), Arc::new(DenyAll), Arc::new(VecSink::default()));
    agent.hooks.push(Arc::new(StopOnceHook { blocked: AtomicU32::new(0) }));

    let mut s = SessionState::new("s-stop", std::env::temp_dir(), PermissionEngine::default());
    let reason = agent.run_turn(&mut s, "fix bug".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(reason, StopReason::EndTurn);
    assert_eq!(provider.stream_calls(), 2);
    assert_eq!(provider.requests()[1].messages.last().unwrap().text(), "run tests before stopping");
    assert_eq!(s.messages.last().unwrap().text(), "verified and done");
}

struct ContextHook;

#[async_trait]
impl Hook for ContextHook {
    async fn on_event(&self, event: &HookEvent) -> HookDecision {
        match event {
            HookEvent::PostToolUse { tool, .. } => HookDecision::AddContext(format!("post-tool-note:{tool}")),
            HookEvent::PostToolBatch { count, .. } => HookDecision::AddContext(format!("batch-note:{count}")),
            _ => HookDecision::Continue,
        }
    }
}

#[tokio::test]
async fn post_tool_add_context_preserves_tool_use_tool_result_adjacency() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("f.txt"), "data").unwrap();
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("c1", "read", json!({"path": "f.txt"})),
        FakeOutcome::text("ok"),
    ]));
    let mut agent =
        Agent::new(provider.clone(), ToolRegistry::with_builtin(), Arc::new(DenyAll), Arc::new(VecSink::default()));
    agent.hooks.push(Arc::new(ContextHook));

    let mut s = SessionState::new("s-ctx", dir.path(), PermissionEngine::default());
    agent.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();

    // Message 1 is Assistant(ToolUse), Message 2 MUST be User(ToolResult), followed by AddContext notes.
    let req2 = &provider.requests()[1];
    assert_eq!(req2.messages[1].role, Role::Assistant);
    assert!(matches!(&req2.messages[2].content[0], ContentBlock::ToolResult { .. }));
    assert_eq!(req2.messages[3].text(), "post-tool-note:read");
    assert_eq!(req2.messages[4].text(), "batch-note:1");
}
