//! The main agent loop (docs §4). One call to [`Agent::run_turn`] =
//!
//! ```text
//! user msg -> [compaction check] -> model stream -> (text | tool calls)
//!           -> for each tool call: assess -> permission verdict -> (ask human / classifier) -> execute
//!           -> append tool results -> loop until the model stops calling tools / max_steps / interrupt
//! ```

use crate::audit::{ToolAudit, now_ms};
use crate::compaction::{CompactionPolicy, SummarizeError, Summarizer, compact, estimate_tokens};
use crate::permission::{Approver, AutoApprover, ClassifierVerdict, Rule, Verdict};
use crate::provider::{ChatRequest, Provider, ProviderError, ProviderEvent, ProviderStop};
use crate::session::SessionState;
use crate::subagent::{MAX_SUBAGENT_DEPTH, SubagentSpec, TASK_TOOL, task_tool_spec, tighten};
use futures::StreamExt;
use futures::future::BoxFuture;
use kith_protocol::audit::{AuditDecision, ToolCallRecord, ToolCallStatus};
use kith_protocol::event::{AgentEvent, ResolvedBy, StopReason};
use kith_protocol::ids::{EntryId, PermissionRequestId, ToolCallId};
use kith_protocol::message::{ContentBlock, Message, Role};
use kith_protocol::permission::{Effect, PermissionReply, PermissionRequest};
use kith_tools::{ToolContext, ToolRegistry};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

/// Where the loop publishes events. kithd implements it by wrapping events in an envelope with a
/// per-session `seq`, persisting, and fanning out to SSE subscribers.
pub trait EventSink: Send + Sync {
    fn emit(&self, event: AgentEvent);
}

impl EventSink for tokio::sync::mpsc::UnboundedSender<AgentEvent> {
    fn emit(&self, event: AgentEvent) {
        let _ = self.send(event);
    }
}

/// Collects events in memory (tests).
#[derive(Default)]
pub struct VecSink(pub Mutex<Vec<AgentEvent>>);

impl EventSink for VecSink {
    fn emit(&self, event: AgentEvent) {
        if let Ok(mut v) = self.0.lock() {
            v.push(event);
        }
    }
}

/// Forwards only the events a parent UI must see from a subagent (approval prompts, errors).
struct ChildSink {
    parent: Arc<dyn EventSink>,
}

impl EventSink for ChildSink {
    fn emit(&self, event: AgentEvent) {
        if matches!(
            event,
            AgentEvent::PermissionRequested { .. } | AgentEvent::PermissionResolved { .. } | AgentEvent::Error { .. }
        ) {
            self.parent.emit(event);
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    #[error(transparent)]
    Provider(#[from] ProviderError),
    #[error(transparent)]
    Summarize(#[from] SummarizeError),
}

#[derive(Debug, Clone)]
pub struct AgentConfig {
    pub model: String,
    pub system_prompt: String,
    pub max_steps: u32,
    pub max_tokens: u32,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            model: "mock-1".into(),
            system_prompt: "You are Kith, a capable assistant.".into(),
            max_steps: 50,
            max_tokens: 8192,
        }
    }
}

#[derive(Clone)]
pub struct Agent {
    pub provider: Arc<dyn Provider>,
    pub tools: ToolRegistry,
    pub approver: Arc<dyn Approver>,
    pub auto: Option<Arc<dyn AutoApprover>>,
    pub summarizer: Option<Arc<dyn Summarizer>>,
    pub sink: Arc<dyn EventSink>,
    /// Receives one record per tool call when the session has an `identity`.
    pub audit: Option<Arc<dyn ToolAudit>>,
    pub compaction: CompactionPolicy,
    pub config: AgentConfig,
    /// Extra (user-defined) subagent specs, in addition to the built-in `explore` / `general`.
    pub subagents: Vec<SubagentSpec>,
}

impl Agent {
    pub fn new(
        provider: Arc<dyn Provider>,
        tools: ToolRegistry,
        approver: Arc<dyn Approver>,
        sink: Arc<dyn EventSink>,
    ) -> Self {
        Self {
            provider,
            tools,
            approver,
            auto: None,
            summarizer: None,
            sink,
            audit: None,
            compaction: CompactionPolicy::default(),
            config: AgentConfig::default(),
            subagents: Vec::new(),
        }
    }

    fn window(&self) -> u64 {
        self.provider
            .models()
            .iter()
            .find(|m| m.id == self.config.model)
            .map(|m| m.context_window as u64)
            .unwrap_or(200_000)
    }

    fn commit(&self, session: &mut SessionState, message: Message) {
        let entry = EntryId::new(session.fresh_id("e"));
        session.messages.push(message.clone());
        self.sink.emit(AgentEvent::MessageCommitted { entry, message });
    }

    /// Run one user turn to completion. Cancel-safe at step boundaries and while streaming.
    pub async fn run_turn(
        &self,
        session: &mut SessionState,
        user_text: String,
        cancel: CancellationToken,
    ) -> Result<StopReason, AgentError> {
        session.turn += 1;
        self.sink.emit(AgentEvent::TurnStarted { turn: session.turn });
        self.commit(session, Message::user_text(user_text));

        let mut overflow_retried = false;
        let mut step = 0u32;
        let reason = loop {
            if cancel.is_cancelled() {
                break StopReason::Interrupted;
            }
            if step >= self.config.max_steps {
                break StopReason::MaxSteps;
            }
            self.maybe_compact(session, false).await?;

            let mut tools = self.tools.specs();
            if session.depth < MAX_SUBAGENT_DEPTH {
                tools.push(task_tool_spec());
            }
            let req = ChatRequest {
                model: self.config.model.clone(),
                system: self.config.system_prompt.clone(),
                messages: session.messages.clone(),
                tools,
                max_tokens: self.config.max_tokens,
                temperature: None,
                thinking: Default::default(),
                end_user: None,
            };
            let mut stream = match self.provider.stream(req).await {
                Ok(s) => s,
                Err(ProviderError::ContextOverflow) if !overflow_retried => {
                    overflow_retried = true;
                    self.maybe_compact(session, true).await?;
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            step += 1;

            let mut text = String::new();
            let mut thinking = String::new();
            let mut calls: Vec<(String, String, Value)> = Vec::new();
            let mut interrupted = false;
            let mut stop = ProviderStop::EndTurn;
            loop {
                tokio::select! {
                    _ = cancel.cancelled() => { interrupted = true; break; }
                    ev = stream.next() => match ev {
                        None => break,
                        Some(Err(e)) => return Err(e.into()),
                        Some(Ok(ProviderEvent::TextDelta(t))) => {
                            self.sink.emit(AgentEvent::TextDelta { text: t.clone() });
                            text.push_str(&t);
                        }
                        Some(Ok(ProviderEvent::ThinkingDelta(t))) => {
                            self.sink.emit(AgentEvent::ThinkingDelta { text: t.clone() });
                            thinking.push_str(&t);
                        }
                        Some(Ok(ProviderEvent::ToolCall { id, name, input })) => calls.push((id, name, input)),
                        Some(Ok(ProviderEvent::Usage(u))) => self.sink.emit(AgentEvent::UsageUpdated { usage: u }),
                        Some(Ok(ProviderEvent::Done(s))) => { stop = s; break; }
                    }
                }
            }

            let mut blocks = Vec::new();
            // Keep the reasoning in history: DeepSeek (thinking + tools) 400s if it is not sent back.
            // Adapters drop it again when the target provider does not want it.
            if !thinking.is_empty() {
                blocks.push(ContentBlock::Thinking { text: thinking });
            }
            if !text.is_empty() {
                blocks.push(ContentBlock::Text { text });
            }
            for (id, name, input) in &calls {
                blocks.push(ContentBlock::ToolUse {
                    id: ToolCallId::new(id.clone()),
                    name: name.clone(),
                    input: input.clone(),
                });
            }
            if !blocks.is_empty() {
                self.commit(session, Message::assistant(blocks));
            }
            if interrupted {
                // Keep history valid: every tool_use must have a tool_result.
                if !calls.is_empty() {
                    let results = calls
                        .iter()
                        .map(|(id, _, _)| ContentBlock::ToolResult {
                            tool_use_id: ToolCallId::new(id.clone()),
                            content: "interrupted by user".into(),
                            is_error: true,
                        })
                        .collect();
                    self.commit(session, Message { role: Role::User, content: results });
                }
                break StopReason::Interrupted;
            }
            if calls.is_empty() {
                break if stop == ProviderStop::MaxTokens { StopReason::MaxSteps } else { StopReason::EndTurn };
            }

            // TODO(M1): run consecutive read-only calls concurrently; keep mutating calls sequential.
            let mut results = Vec::new();
            for (id, name, input) in calls {
                let id = ToolCallId::new(id);
                let (content, is_error) = self.run_tool_call(session, &id, &name, &input, &cancel).await;
                results.push(ContentBlock::ToolResult { tool_use_id: id, content, is_error });
            }
            self.commit(session, Message { role: Role::User, content: results });
        };
        self.sink.emit(AgentEvent::TurnFinished { reason });
        Ok(reason)
    }

    async fn maybe_compact(&self, session: &mut SessionState, force: bool) -> Result<(), AgentError> {
        let window = self.window();
        if !force && !self.compaction.should_compact(estimate_tokens(&session.messages), window) {
            return Ok(());
        }
        self.compaction.microcompact(&mut session.messages);
        if !force && !self.compaction.should_compact(estimate_tokens(&session.messages), window) {
            return Ok(());
        }
        if let Some(s) = &self.summarizer {
            self.sink.emit(AgentEvent::CompactionStarted);
            if let Some((msgs, before, after)) = compact(&self.compaction, &session.messages, s.as_ref()).await? {
                session.messages = msgs;
                self.sink.emit(AgentEvent::CompactionFinished { tokens_before: before, tokens_after: after });
            }
        }
        Ok(())
    }

    /// Returns `(content_for_model, is_error)`.
    async fn run_tool_call(
        &self,
        session: &mut SessionState,
        id: &ToolCallId,
        name: &str,
        input: &Value,
        cancel: &CancellationToken,
    ) -> (String, bool) {
        self.sink.emit(AgentEvent::ToolCallStarted { id: id.clone(), name: name.to_string(), input: input.clone() });
        let (content, is_error) = self.execute(session, id, name, input, cancel).await;
        let summary: String = content.chars().take(200).collect();
        self.sink.emit(AgentEvent::ToolCallFinished { id: id.clone(), is_error, summary });
        (content, is_error)
    }

    async fn execute(
        &self,
        session: &mut SessionState,
        id: &ToolCallId,
        name: &str,
        input: &Value,
        cancel: &CancellationToken,
    ) -> (String, bool) {
        if name == TASK_TOOL {
            if session.depth >= MAX_SUBAGENT_DEPTH {
                return ("subagents cannot spawn subagents".into(), true);
            }
            return match self.run_subagent(session, input, cancel).await {
                Ok(summary) => (summary, false),
                Err(e) => (e, true),
            };
        }
        let Some(tool) = self.tools.get(name) else {
            return (format!("unknown tool `{name}`"), true);
        };
        let ctx = ToolContext { session_id: session.id.clone(), cwd: session.cwd.clone(), cancel: cancel.clone() };
        let assessment = match tool.assess(input, &ctx) {
            Ok(a) => a,
            Err(e) => return (format!("invalid tool call: {e}"), true),
        };
        let req = PermissionRequest {
            id: PermissionRequestId::new(session.fresh_id("perm")),
            session_id: session.id.clone(),
            tool_call_id: id.clone(),
            tool: name.to_string(),
            action: assessment.action,
            resource: assessment.resource,
            risk: assessment.risk,
            summary: assessment.summary,
            subagent: session.subagent.clone(),
        };
        let record = self.audit_record(session, &req);
        let by = match self.authorize(session, req, cancel).await {
            Ok(by) => by,
            Err((reason, by)) => {
                let msg = format!("permission denied: {reason}");
                self.audit_denied(record, by, &msg);
                return (msg, true);
            }
        };
        let audit_id = self.audit_begin(record, AuditDecision::Allow, by);
        let (content, is_error, status) = match tool.call(input.clone(), &ctx).await {
            Ok(out) => {
                let status = if out.is_error { ToolCallStatus::Error } else { ToolCallStatus::Ok };
                (out.content, out.is_error, status)
            }
            Err(kith_tools::ToolError::Cancelled) => {
                ("tool error: cancelled".to_string(), true, ToolCallStatus::Interrupted)
            }
            Err(e) => (format!("tool error: {e}"), true, ToolCallStatus::Error),
        };
        if let (Some(audit), Some(aid)) = (&self.audit, audit_id) {
            audit.finish(&aid, status, content.chars().take(500).collect());
        }
        (content, is_error)
    }

    fn audit_record(&self, session: &SessionState, req: &PermissionRequest) -> Option<ToolCallRecord> {
        let (_, who) = (self.audit.as_ref()?, session.identity.as_ref()?);
        Some(ToolCallRecord {
            id: format!("tc-{}-{}", session.id, req.id),
            workspace_id: who.workspace_id.clone(),
            user_id: who.user_id.clone(),
            profile_id: who.profile_id.clone(),
            session_id: session.id.clone(),
            subagent: session.subagent.clone(),
            tool_call_id: req.tool_call_id.clone(),
            tool: req.tool.clone(),
            action: req.action.clone(),
            resource: req.resource.clone(),
            risk: req.risk,
            summary: req.summary.clone(),
            decision: AuditDecision::Allow,
            decided_by: ResolvedBy::Rule,
            started_at: now_ms(),
            status: ToolCallStatus::Started,
            finished_at: None,
            output_summary: None,
        })
    }

    /// Insert the `started` row; returns its id when auditing is active.
    fn audit_begin(&self, record: Option<ToolCallRecord>, decision: AuditDecision, by: ResolvedBy) -> Option<String> {
        let mut rec = record?;
        rec.decision = decision;
        rec.decided_by = by;
        let id = rec.id.clone();
        self.audit.as_ref()?.begin(rec);
        Some(id)
    }

    fn audit_denied(&self, record: Option<ToolCallRecord>, by: ResolvedBy, message: &str) {
        if let (Some(aid), Some(audit)) = (self.audit_begin(record, AuditDecision::Deny, by), &self.audit) {
            audit.finish(&aid, ToolCallStatus::Denied, message.chars().take(500).collect());
        }
    }

    async fn authorize(
        &self,
        session: &mut SessionState,
        req: PermissionRequest,
        cancel: &CancellationToken,
    ) -> Result<ResolvedBy, (String, ResolvedBy)> {
        match session.permissions.evaluate(&req) {
            Verdict::Allow(by) => Ok(by),
            Verdict::Deny(reason) => Err((reason, ResolvedBy::Rule)),
            Verdict::Ask => self.ask_human(session, req, cancel).await,
            Verdict::Classify => match &self.auto {
                None => self.ask_human(session, req, cancel).await,
                Some(auto) => match auto.review(&req, &session.messages).await {
                    ClassifierVerdict::Allow => {
                        self.sink.emit(AgentEvent::PermissionResolved {
                            request_id: req.id,
                            allowed: true,
                            by: ResolvedBy::Classifier,
                        });
                        Ok(ResolvedBy::Classifier)
                    }
                    ClassifierVerdict::Block(reason) => {
                        self.sink.emit(AgentEvent::PermissionResolved {
                            request_id: req.id,
                            allowed: false,
                            by: ResolvedBy::Classifier,
                        });
                        Err((format!("blocked by auto-review: {reason}"), ResolvedBy::Classifier))
                    }
                    // TODO(M2): after N consecutive blocks/unsure, escalate to the human.
                    ClassifierVerdict::Unsure => self.ask_human(session, req, cancel).await,
                },
            },
        }
    }

    async fn ask_human(
        &self,
        session: &mut SessionState,
        req: PermissionRequest,
        cancel: &CancellationToken,
    ) -> Result<ResolvedBy, (String, ResolvedBy)> {
        self.sink.emit(AgentEvent::PermissionRequested { request: req.clone() });
        let reply = tokio::select! {
            _ = cancel.cancelled() => PermissionReply::Deny { reason: Some("interrupted".into()) },
            r = self.approver.ask(req.clone()) => r,
        };
        let (allowed, result) = match reply {
            PermissionReply::AllowOnce => (true, Ok(ResolvedBy::Human)),
            PermissionReply::AllowAlways { rule_scope, pattern } => {
                // kithd must authorise `rule_scope` (e.g. Workspace needs Admin) before forwarding the reply.
                session.permissions.add_rule(Rule::new(Effect::Allow, rule_scope, &req.action, &pattern));
                (true, Ok(ResolvedBy::Human))
            }
            PermissionReply::Deny { reason } => {
                (false, Err((reason.unwrap_or_else(|| "denied by user".into()), ResolvedBy::Human)))
            }
        };
        self.sink.emit(AgentEvent::PermissionResolved { request_id: req.id, allowed, by: ResolvedBy::Human });
        result
    }

    /// Spawn a child session, run it to completion, return its final assistant text.
    fn run_subagent<'a>(
        &'a self,
        parent: &'a mut SessionState,
        input: &'a Value,
        cancel: &'a CancellationToken,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            let prompt = input.get("prompt").and_then(Value::as_str).ok_or("task: missing `prompt`")?.to_string();
            let wanted = input.get("agent").and_then(Value::as_str).unwrap_or("general");
            let spec = [SubagentSpec::explore(), SubagentSpec::general()]
                .into_iter()
                .chain(self.subagents.iter().cloned())
                .rev() // user-defined specs override built-ins of the same name
                .find(|s| s.name == wanted)
                .ok_or_else(|| format!("unknown subagent `{wanted}`"))?;

            let mut tools = ToolRegistry::new();
            for spec_tool in self.tools.specs() {
                if spec.tools.as_ref().is_none_or(|allow| allow.contains(&spec_tool.name)) {
                    if let Some(t) = self.tools.get(&spec_tool.name) {
                        tools.register(t);
                    }
                }
            }
            let mut child = self.clone();
            child.tools = tools;
            child.sink = Arc::new(ChildSink { parent: self.sink.clone() });
            child.config.system_prompt = spec.system_prompt.clone();
            child.config.max_steps = spec.max_steps;
            if let Some(m) = &spec.model {
                child.config.model = m.clone();
            }

            let id = parent.fresh_id("sub");
            let mut cs = SessionState::new(
                id,
                parent.cwd.clone(),
                parent.permissions.child(tighten(parent.permissions.mode, spec.mode)),
            );
            cs.parent = Some(parent.id.clone());
            cs.depth = parent.depth + 1;
            cs.subagent = Some(spec.name.clone());
            cs.identity = parent.identity.clone();

            self.sink.emit(AgentEvent::SubagentStarted {
                child: cs.id.clone(),
                name: spec.name.clone(),
                task: prompt.clone(),
            });
            let result = child.run_turn(&mut cs, prompt, cancel.clone()).await;
            let summary = cs
                .messages
                .iter()
                .rev()
                .find(|m| m.role == Role::Assistant && !m.text().is_empty())
                .map(|m| m.text())
                .unwrap_or_else(|| "(subagent produced no final message)".into());
            self.sink.emit(AgentEvent::SubagentFinished { child: cs.id.clone(), summary: summary.clone() });
            result.map_err(|e| e.to_string())?;
            Ok(summary)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permission::{DenyAll, PermissionEngine};
    use crate::provider::{MockProvider, ProviderStop};
    use kith_protocol::permission::PermissionMode;
    use serde_json::json;

    fn tool_call(id: &str, name: &str, input: Value) -> Vec<ProviderEvent> {
        vec![
            ProviderEvent::ToolCall { id: id.into(), name: name.into(), input },
            ProviderEvent::Done(ProviderStop::ToolUse),
        ]
    }

    fn text(t: &str) -> Vec<ProviderEvent> {
        vec![ProviderEvent::TextDelta(t.into()), ProviderEvent::Done(ProviderStop::EndTurn)]
    }

    fn agent(script: Vec<Vec<ProviderEvent>>) -> (Agent, Arc<VecSink>) {
        let sink = Arc::new(VecSink::default());
        let a = Agent::new(
            Arc::new(MockProvider::new(script)),
            ToolRegistry::with_builtin(),
            Arc::new(DenyAll),
            sink.clone(),
        );
        (a, sink)
    }

    #[tokio::test]
    async fn plain_answer() {
        let (a, sink) = agent(vec![text("hello")]);
        let mut s = SessionState::new("s1", std::env::temp_dir(), PermissionEngine::default());
        let r = a.run_turn(&mut s, "hi".into(), CancellationToken::new()).await.unwrap();
        assert_eq!(r, StopReason::EndTurn);
        assert_eq!(s.messages.len(), 2);
        assert!(sink.0.lock().unwrap().iter().any(|e| matches!(e, AgentEvent::TextDelta { .. })));
    }

    #[tokio::test]
    async fn read_only_tool_runs_without_prompt_then_answers() {
        let dir = std::env::temp_dir().join("kith-core-test-read");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "line1\nline2").unwrap();
        let (a, _) = agent(vec![tool_call("c1", "read", json!({"path": "a.txt"})), text("done")]);
        let mut s = SessionState::new("s2", &dir, PermissionEngine::default());
        assert_eq!(a.run_turn(&mut s, "read it".into(), CancellationToken::new()).await.unwrap(), StopReason::EndTurn);
        // user, assistant(tool_use), user(tool_result), assistant(text)
        assert_eq!(s.messages.len(), 4);
        match &s.messages[2].content[0] {
            ContentBlock::ToolResult { content, is_error, .. } => assert!(content.contains("line2") && !is_error),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[tokio::test]
    async fn mutating_tool_is_denied_without_approver() {
        let dir = std::env::temp_dir().join("kith-core-test-deny");
        std::fs::create_dir_all(&dir).unwrap();
        let (a, _) = agent(vec![tool_call("c1", "write", json!({"path": "x.txt", "content": "z"})), text("ok")]);
        let mut s = SessionState::new("s3", &dir, PermissionEngine::new(PermissionMode::Manual, vec![]));
        a.run_turn(&mut s, "write".into(), CancellationToken::new()).await.unwrap();
        assert!(!dir.join("x.txt").exists());
        assert!(matches!(&s.messages[2].content[0], ContentBlock::ToolResult { is_error: true, .. }));
    }

    #[tokio::test]
    async fn every_tool_call_is_audited_with_identity_decision_and_outcome() {
        use crate::audit::MemoryAudit;
        use kith_protocol::ids::{ProfileId, UserId, WorkspaceId};
        use kith_protocol::model::Role as UserRole;
        let dir = std::env::temp_dir().join("kith-core-test-audit");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "hi").unwrap();
        let (mut a, _) = agent(vec![
            vec![
                ProviderEvent::ToolCall { id: "c1".into(), name: "read".into(), input: json!({"path": "a.txt"}) },
                ProviderEvent::ToolCall {
                    id: "c2".into(),
                    name: "write".into(),
                    input: json!({"path": "x.txt", "content": "z"}),
                },
                ProviderEvent::Done(ProviderStop::ToolUse),
            ],
            text("done"),
        ]);
        let audit = Arc::new(MemoryAudit::default());
        a.audit = Some(audit.clone());
        let mut s = SessionState::new("s-audit", &dir, PermissionEngine::new(PermissionMode::Manual, vec![]));
        s.identity = Some(kith_protocol::model::Principal {
            workspace_id: WorkspaceId::new("w1"),
            user_id: UserId::new("mom"),
            profile_id: ProfileId::new("mom-daily"),
            role: UserRole::Member,
        });
        a.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();

        let recs = audit.0.lock().unwrap().clone();
        assert_eq!(recs.len(), 2);
        let read = &recs[0];
        assert_eq!(
            (read.user_id.as_str(), read.profile_id.as_str(), read.tool.as_str(), read.session_id.as_str()),
            ("mom", "mom-daily", "read", "s-audit")
        );
        assert_eq!(
            (read.decision, read.decided_by, read.status),
            (AuditDecision::Allow, ResolvedBy::Mode, ToolCallStatus::Ok)
        );
        assert!(read.resource.ends_with("a.txt") && read.finished_at.is_some());
        let write = &recs[1];
        assert_eq!(
            (write.tool.as_str(), write.decision, write.status),
            ("write", AuditDecision::Deny, ToolCallStatus::Denied)
        );
        assert!(write.output_summary.as_deref().unwrap().contains("permission denied"));
        assert!(!dir.join("x.txt").exists());
    }

    #[tokio::test]
    async fn no_identity_means_no_audit_records() {
        use crate::audit::MemoryAudit;
        let dir = std::env::temp_dir().join("kith-core-test-audit2");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "hi").unwrap();
        let (mut a, _) = agent(vec![tool_call("c1", "read", json!({"path": "a.txt"})), text("ok")]);
        let audit = Arc::new(MemoryAudit::default());
        a.audit = Some(audit.clone());
        let mut s = SessionState::new("s", &dir, PermissionEngine::default());
        a.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();
        assert!(audit.0.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn subagent_returns_only_summary() {
        // parent calls task -> child answers "found it" -> parent answers "final"
        let (a, _) = agent(vec![
            tool_call("c1", TASK_TOOL, json!({"agent": "explore", "prompt": "look"})),
            text("found it"),
            text("final"),
        ]);
        let mut s = SessionState::new("s4", std::env::temp_dir(), PermissionEngine::default());
        a.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();
        match &s.messages[2].content[0] {
            ContentBlock::ToolResult { content, is_error, .. } => {
                assert!(content == "found it" && !is_error, "{content}")
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(s.messages.len(), 4);
    }
}
