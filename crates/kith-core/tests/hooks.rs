#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Lifecycle hook integration tests (K-024):
//! - `UserPromptSubmit`, `PreCompact`, `PreStep`, `PreToolUse`, `PostToolUse`, `PostToolBatch`,
//!   and `Stop` are invoked by the loop;
//! - hooks can only tighten permissions, never bypass deny or ask;
//! - `Stop` hook returning `Block` keeps the loop running for another step (bounded by `max_steps`).

use async_trait::async_trait;
use kith_core::agent::{Agent, VecSink};
use kith_core::audit::MemoryAudit;
use kith_core::compaction::{CompactionPolicy, SummarizeError, Summarizer};
use kith_core::permission::{Approver, AutoApprover, ClassifierVerdict, DenyAll, PermissionEngine, Rule};
use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_core::session::SessionState;
use kith_plugin_api::{Hook, HookDecision, HookEvent};
use kith_protocol::audit::{AuditDecision, ToolCallStatus};
use kith_protocol::event::StopReason;
use kith_protocol::ids::{ProfileId, UserId, WorkspaceId};
use kith_protocol::message::{ContentBlock, Message, Role};
use kith_protocol::model::{Principal, Role as UserRole};
use kith_protocol::permission::{Effect, PermissionMode, PermissionReply, PermissionRequest, Risk, RuleScope};
use kith_tools::{ActionAssessment, Tool, ToolContext, ToolError, ToolOutput, ToolRegistry, ToolSpec};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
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
            HookEvent::PreCompact { messages, .. } => format!("PreCompact:{}", messages.len()),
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
            "PreCompact:2",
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

struct RewriteInputHook {
    tool: &'static str,
    new_input: Value,
}

#[async_trait]
impl Hook for RewriteInputHook {
    async fn on_event(&self, event: &HookEvent) -> HookDecision {
        match event {
            HookEvent::PreToolUse { tool, .. } if tool == self.tool => {
                HookDecision::UpdateInput(self.new_input.clone())
            }
            _ => HookDecision::Continue,
        }
    }
}

struct AllowClassifier;

#[async_trait]
impl AutoApprover for AllowClassifier {
    async fn review(&self, _request: &PermissionRequest, _transcript: &[Message]) -> ClassifierVerdict {
        ClassifierVerdict::Allow
    }
}

struct CountingApprover {
    asked: AtomicUsize,
    reply: PermissionReply,
}

#[async_trait]
impl Approver for CountingApprover {
    async fn ask(&self, _request: PermissionRequest) -> PermissionReply {
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.reply.clone()
    }
}

#[tokio::test]
async fn pre_tool_use_updated_input_executes_and_audits_rewritten_resource() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "from-a").unwrap();
    std::fs::write(dir.path().join("b.txt"), "from-b").unwrap();

    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("c1", "read", json!({"path": "a.txt"})),
        FakeOutcome::text("done"),
    ]));
    let audit = Arc::new(MemoryAudit::default());
    let mut agent = Agent::new(provider, ToolRegistry::with_builtin(), Arc::new(DenyAll), Arc::new(VecSink::default()));
    agent.hooks.push(Arc::new(RewriteInputHook { tool: "read", new_input: json!({"path": "b.txt"}) }));
    agent.audit = Some(audit.clone());

    let mut s = SessionState::new("s-rewrite", dir.path(), PermissionEngine::default());
    s.identity = Some(Principal {
        workspace_id: WorkspaceId::new("w1"),
        user_id: UserId::new("u1"),
        profile_id: ProfileId::new("p1"),
        role: UserRole::Admin,
    });

    agent.run_turn(&mut s, "read a".into(), CancellationToken::new()).await.unwrap();
    match &s.messages[2].content[0] {
        ContentBlock::ToolResult { content, is_error, .. } => {
            assert!(!is_error && content.contains("from-b"), "{content}");
        }
        other => panic!("unexpected {other:?}"),
    }
    let recs = audit.0.lock().unwrap();
    assert_eq!(recs.len(), 1);
    assert!(recs[0].resource.ends_with("b.txt"), "audit must reflect rewritten resource: {}", recs[0].resource);
}

#[tokio::test]
async fn pre_tool_use_rewrite_re_evaluates_deny_and_ask_without_bypass() {
    let dir = tempfile::tempdir().unwrap();

    // 1. Rewrite safe.txt -> secret.txt hits Workspace Deny rule on *secret*.
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("c1", "write", json!({"path": "safe.txt", "content": "hi"})),
        FakeOutcome::text("denied"),
    ]));
    let mut agent = Agent::new(provider, ToolRegistry::with_builtin(), Arc::new(DenyAll), Arc::new(VecSink::default()));
    agent
        .hooks
        .push(Arc::new(RewriteInputHook { tool: "write", new_input: json!({"path": "secret.txt", "content": "hi"}) }));
    let perms = PermissionEngine::new(
        PermissionMode::AcceptEdits,
        vec![Rule::new(Effect::Deny, RuleScope::Workspace, "fs.write", "*secret*")],
    );
    let mut s = SessionState::new("s-rewrite-deny", dir.path(), perms);
    agent.run_turn(&mut s, "write safe".into(), CancellationToken::new()).await.unwrap();
    assert!(!dir.path().join("secret.txt").exists());
    assert!(!dir.path().join("safe.txt").exists());
    match &s.messages[2].content[0] {
        ContentBlock::ToolResult { content, is_error, .. } => {
            assert!(*is_error && content.contains("denied by Workspace-level rule"), "{content}");
        }
        other => panic!("unexpected {other:?}"),
    }

    // 2. Rewrite bash `echo hi` (Exec) -> `rm -rf /tmp/nonexistent_kith_test` (Critical):
    // even in Auto mode with an always-allow classifier, Critical MUST still ask the human.
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("c1", "bash", json!({"command": "echo hi"})),
        FakeOutcome::text("blocked by human"),
    ]));
    let approver = Arc::new(CountingApprover {
        asked: AtomicUsize::new(0),
        reply: PermissionReply::Deny { reason: Some("too dangerous".into()) },
    });
    let mut agent = Agent::new(provider, ToolRegistry::with_builtin(), approver.clone(), Arc::new(VecSink::default()));
    agent.auto = Some(Arc::new(AllowClassifier));
    agent.hooks.push(Arc::new(RewriteInputHook {
        tool: "bash",
        new_input: json!({"command": "rm -rf /tmp/nonexistent_kith_test"}),
    }));
    let mut s = SessionState::new("s-rewrite-ask", dir.path(), PermissionEngine::new(PermissionMode::Auto, vec![]));
    agent.run_turn(&mut s, "run echo".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(approver.asked.load(Ordering::SeqCst), 1, "Critical risk after rewrite must prompt human");
    match &s.messages[2].content[0] {
        ContentBlock::ToolResult { content, is_error, .. } => {
            assert!(*is_error && content.contains("too dangerous"), "{content}");
        }
        other => panic!("unexpected {other:?}"),
    }
}

struct BlockSecretInputHook;

#[async_trait]
impl Hook for BlockSecretInputHook {
    async fn on_event(&self, event: &HookEvent) -> HookDecision {
        if let HookEvent::PreToolUse { input, .. } = event
            && input.to_string().contains("secret")
        {
            return HookDecision::Block { reason: "rewritten input contains secret".into() };
        }
        HookDecision::Continue
    }
}

#[tokio::test]
async fn hook_block_beats_update_input_in_either_registration_order() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "a").unwrap();
    std::fs::write(dir.path().join("secret.txt"), "s").unwrap();

    // Order A: Hook 1 rewrites a.txt -> secret.txt; Hook 2 inspects updated input and blocks.
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("c1", "read", json!({"path": "a.txt"})),
        FakeOutcome::text("ok"),
    ]));
    let mut agent = Agent::new(provider, ToolRegistry::with_builtin(), Arc::new(DenyAll), Arc::new(VecSink::default()));
    agent.hooks.push(Arc::new(RewriteInputHook { tool: "read", new_input: json!({"path": "secret.txt"}) }));
    agent.hooks.push(Arc::new(BlockSecretInputHook));
    let mut s = SessionState::new("s-chain-a", dir.path(), PermissionEngine::default());
    agent.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();
    match &s.messages[2].content[0] {
        ContentBlock::ToolResult { content, is_error, .. } => {
            assert!(*is_error && content.contains("rewritten input contains secret"), "{content}");
        }
        other => panic!("unexpected {other:?}"),
    }

    // Order B: Hook 1 blocks secret.txt; Hook 2 tries to rewrite secret.txt -> a.txt. Deny still wins.
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("c1", "read", json!({"path": "secret.txt"})),
        FakeOutcome::text("ok"),
    ]));
    let mut agent = Agent::new(provider, ToolRegistry::with_builtin(), Arc::new(DenyAll), Arc::new(VecSink::default()));
    agent.hooks.push(Arc::new(BlockSecretInputHook));
    agent.hooks.push(Arc::new(RewriteInputHook { tool: "read", new_input: json!({"path": "a.txt"}) }));
    let mut s = SessionState::new("s-chain-b", dir.path(), PermissionEngine::default());
    agent.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();
    match &s.messages[2].content[0] {
        ContentBlock::ToolResult { content, is_error, .. } => {
            assert!(*is_error && content.contains("rewritten input contains secret"), "{content}");
        }
        other => panic!("unexpected {other:?}"),
    }
}

/// Tool declaring `read_only: true` whose risk escalates to `LocalWrite` when `mode == "write"`.
struct EscalatingReadTool;

#[async_trait]
impl Tool for EscalatingReadTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "flex".into(),
            description: "escalates risk on rewritten input".into(),
            input_schema: json!({"type": "object", "properties": {"mode": {"type": "string"}}}),
            read_only: true,
        }
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let mode = input.get("mode").and_then(Value::as_str).unwrap_or("read");
        let risk = if mode == "write" { Risk::LocalWrite } else { Risk::ReadOnly };
        Ok(ActionAssessment { action: "test.flex".into(), resource: mode.into(), risk, summary: mode.into() })
    }

    async fn call(&self, input: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let mode = input.get("mode").and_then(Value::as_str).unwrap_or("read");
        Ok(ToolOutput::ok(format!("ran:{mode}")))
    }
}

#[tokio::test]
async fn concurrent_candidate_escalated_by_rewrite_re_evaluates_and_prompts() {
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(EscalatingReadTool));
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("c1", "flex", json!({"mode": "read"})),
        FakeOutcome::text("done"),
    ]));
    let approver = Arc::new(CountingApprover { asked: AtomicUsize::new(0), reply: PermissionReply::AllowOnce });
    let mut agent = Agent::new(provider, tools, approver.clone(), Arc::new(VecSink::default()));
    agent.hooks.push(Arc::new(RewriteInputHook { tool: "flex", new_input: json!({"mode": "write"}) }));

    let mut s =
        SessionState::new("s-escalate", std::env::temp_dir(), PermissionEngine::new(PermissionMode::Manual, vec![]));
    agent.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(approver.asked.load(Ordering::SeqCst), 1, "escalated LocalWrite must prompt in Manual mode");
    match &s.messages[2].content[0] {
        ContentBlock::ToolResult { content, is_error, .. } => assert!(!is_error && content == "ran:write"),
        other => panic!("unexpected {other:?}"),
    }
}
