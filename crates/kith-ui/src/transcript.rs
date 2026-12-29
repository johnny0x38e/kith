//! Pure session view: snapshots replace history, live events append, a resync does not duplicate.
//!
//! The desktop window is the only caller, and it is behind the `gpui` feature. This module stays
//! in the default build so `just test` covers reconnect behavior.
#![cfg_attr(not(feature = "gpui"), allow(dead_code))]

use super::tasks::{ShellJobItem, SubagentRun, TaskStatus, parse_subagent_result};
use kith_client::{EntrySummary, SessionSnapshot};
use kith_protocol::event::{
    AgentEvent, EventEnvelope, ItemDelta, ItemDone, ItemStart, PromptRecord, ResolvedBy, StopReason, SubagentDetail,
    TodoItem, UserQuestion,
};
use kith_protocol::ids::ToolCallId;
pub(super) use kith_protocol::message::ToolResultStatus;
use kith_protocol::message::{ContentBlock, Message, Role};
use kith_protocol::permission::PermissionRequest;
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone)]
pub(super) struct ToolLine {
    pub id: ToolCallId,
    pub name: String,
    pub detail: String,
    pub input: serde_json::Value,
    /// Original content from the machine running the tool.
    pub before: Option<String>,
    pub new_file: bool,
    pub output: Option<String>,
    pub expanded: bool,
    /// How the call ended; `None` while it is still running in this client's view (K-261).
    pub status: Option<ToolResultStatus>,
    /// Auto-classifier verdict for this tool call (`Some(true)` = allowed, `Some(false)` = blocked).
    pub classifier: Option<bool>,
}

impl ToolLine {
    /// Whether the call ended in an error. Denials, stops and cancellations are not failures.
    pub(super) fn error(&self) -> bool {
        self.status == Some(ToolResultStatus::Error)
    }

    /// Non-failure outcomes that still deserve a short outcome label.
    pub(super) fn stopped(&self) -> bool {
        matches!(self.status, Some(ToolResultStatus::Interrupted | ToolResultStatus::Cancelled))
    }

    pub(super) fn edit_is_snippet(&self) -> bool {
        if self.name != "edit" {
            return false;
        }
        let Some(before) = self.before.as_deref() else { return true };
        let Some(old) = self.input.get("old_string").and_then(serde_json::Value::as_str) else { return true };
        if old.is_empty() {
            return true;
        }
        let count = before.matches(old).count();
        let replace_all = self.input.get("replace_all").and_then(serde_json::Value::as_bool).unwrap_or(false);
        count != 1 && !(replace_all && count > 1)
    }
}

/// One approval or question shown inline in the conversation (K-173), open or answered.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum PromptCard {
    Permission(PermissionRequest),
    Question(UserQuestion),
    Memory(kith_protocol::memory::MemoryProposal),
    Resolved(PromptRecord),
}

impl PromptCard {
    pub(super) fn key(&self) -> String {
        match self {
            PromptCard::Permission(request) | PromptCard::Resolved(PromptRecord::Permission { request, .. }) => {
                format!("p:{}", request.id)
            }
            PromptCard::Question(question) | PromptCard::Resolved(PromptRecord::Question { question, .. }) => {
                format!("q:{}", question.id)
            }
            PromptCard::Memory(proposal) | PromptCard::Resolved(PromptRecord::Memory { proposal, .. }) => {
                format!("m:{}", proposal.id)
            }
        }
    }

    pub(super) fn is_pending(&self) -> bool {
        !matches!(self, PromptCard::Resolved(_))
    }

    pub(super) fn is_question(&self) -> bool {
        matches!(self, PromptCard::Question(_) | PromptCard::Resolved(PromptRecord::Question { .. }))
    }

    pub(super) fn tool_call(&self) -> Option<&ToolCallId> {
        match self {
            PromptCard::Permission(request) | PromptCard::Resolved(PromptRecord::Permission { request, .. }) => {
                Some(&request.tool_call_id)
            }
            _ => None,
        }
    }

    pub(super) fn memory_proposal(&self) -> Option<&kith_protocol::memory::MemoryProposal> {
        match self {
            Self::Memory(proposal) | Self::Resolved(PromptRecord::Memory { proposal, .. }) => Some(proposal),
            _ => None,
        }
    }
}

/// Fluent key for an answered card, plus the text it quotes (deny reason or answer).
pub(super) fn outcome_key(record: &PromptRecord) -> (&'static str, Option<String>) {
    use kith_protocol::event::ResolvedBy;
    use kith_protocol::permission::{PermissionReply, RuleScope};
    match record {
        PromptRecord::Permission { allowed, by, reply, .. } => match (reply, by) {
            (Some(PermissionReply::AllowOnce), _) => ("prompt-allowed-once", None),
            (Some(PermissionReply::AllowAlways { rule_scope, .. }), _) => (
                match rule_scope {
                    RuleScope::Session => "prompt-allowed-always-session",
                    RuleScope::Project => "prompt-allowed-always-project",
                    RuleScope::Global => "prompt-allowed-always-global",
                },
                None,
            ),
            (Some(PermissionReply::Deny { reason }), _) => match reason.as_deref().map(str::trim) {
                // `ask_human` records a cancelled wait with this reason; show it as stopped, not denied.
                Some(reason) if reason == super::transcript::CANCELLED_APPROVAL_REASON => ("prompt-interrupted", None),
                Some(reason) if !reason.is_empty() => ("prompt-denied-reason", Some(reason.to_owned())),
                _ => ("prompt-denied", None),
            },
            (None, ResolvedBy::Human) => (if *allowed { "prompt-allowed" } else { "prompt-denied" }, None),
            (None, ResolvedBy::Rule) => (if *allowed { "prompt-allowed-rule" } else { "prompt-denied-rule" }, None),
            (None, ResolvedBy::Mode) => (if *allowed { "prompt-allowed-mode" } else { "prompt-denied-mode" }, None),
            (None, ResolvedBy::Classifier) => {
                (if *allowed { "prompt-allowed-classifier" } else { "prompt-denied-classifier" }, None)
            }
        },
        PromptRecord::Question { answer: Some(answer), .. } => ("prompt-answered", Some(answer.clone())),
        PromptRecord::Question { answer: None, .. } => ("prompt-cancelled", None),
        PromptRecord::Memory { accepted: true, .. } => ("memory-proposal-accepted", None),
        PromptRecord::Memory { accepted: false, .. } => ("memory-proposal-declined", None),
    }
}

/// Fluent key for the notice after a turn stopped on its own (K-261).
pub(super) fn stop_notice_key(reason: StopReason) -> Option<&'static str> {
    match reason {
        StopReason::MaxTokens => Some("run-stopped-max-tokens"),
        StopReason::MaxSteps => Some("run-stopped-max-steps"),
        StopReason::BudgetExceeded => Some("run-stopped-budget"),
        StopReason::Interrupted => Some("run-stopped-interrupted"),
        StopReason::EndTurn | StopReason::Denied | StopReason::Error => None,
    }
}

/// Fluent key for a tool call that did not produce a normal result (K-261).
pub(super) fn tool_outcome_key(status: Option<ToolResultStatus>) -> Option<&'static str> {
    match status {
        Some(ToolResultStatus::Error) => Some("tool-outcome-error"),
        Some(ToolResultStatus::Denied) => Some("tool-outcome-denied"),
        Some(ToolResultStatus::Interrupted) => Some("tool-outcome-interrupted"),
        Some(ToolResultStatus::Cancelled) => Some("tool-outcome-cancelled"),
        _ => None,
    }
}

/// `PermissionReply::Deny` reason `kith-core` records when a permission wait was cancelled (K-261).
/// Mirrors `kith_core::agent::CANCELLED_APPROVAL_REASON`; `kith-ui` does not depend on `kith-core`.
pub(super) const CANCELLED_APPROVAL_REASON: &str = "interrupted";

/// Tolerance for treating the conversation as scrolled to the bottom.
pub(super) const SCROLL_BOTTOM_SLACK: f32 = 24.;

/// Whether the conversation viewport is at (or within one small nudge of) the bottom.
/// `offset_y` is the scroll offset (zero or negative), `max_y` how far the content can scroll.
pub(super) fn near_bottom(offset_y: f32, max_y: f32) -> bool {
    max_y <= 0. || -offset_y >= max_y - SCROLL_BOTTOM_SLACK
}

/// Show the "N waiting" chip when cards are open and the conversation is scrolled away from its end.
/// `offset_y` is the scroll offset (zero or negative), `max_y` how far the content can scroll.
pub(super) fn pending_hint_visible(pending: usize, offset_y: f32, max_y: f32) -> bool {
    const SLACK: f32 = 24.;
    pending > 0 && max_y > SLACK && -offset_y < max_y - SLACK
}

/// Tool name whose calls raise a question card.
const ASK_TOOL: &str = "ask_user";

/// For each tool-related card, the message and content block containing its tool call.
/// Questions match the n-th `ask_user` call in order.
pub(super) fn prompt_anchors(
    messages: &[Message],
    prompts: &[PromptCard],
    skipped_questions: usize,
) -> Vec<Option<(usize, usize)>> {
    let mut ask_calls = Vec::new();
    let mut tool_anchors = std::collections::HashMap::new();
    for (index, message) in messages.iter().enumerate() {
        for (block_index, block) in message.content.iter().enumerate() {
            if let ContentBlock::ToolUse { id, name, .. } = block {
                tool_anchors.entry(id).or_insert((index, block_index));
                if name == ASK_TOOL {
                    ask_calls.push((index, block_index));
                }
            }
        }
    }
    let mut questions = 0usize;
    prompts
        .iter()
        .map(|card| {
            if let Some(call) = card.tool_call() {
                return tool_anchors.get(call).copied();
            }
            if card.is_question() {
                let anchor = questions.checked_sub(skipped_questions).and_then(|index| ask_calls.get(index)).copied();
                questions += 1;
                return anchor;
            }
            None
        })
        .collect()
}

#[derive(Debug, Default)]
pub(super) struct Transcript {
    pub messages: Vec<Message>,
    /// Unix millisecond timestamps aligned with `messages`.
    pub message_timestamps: Vec<i64>,
    pub history_cursor: Option<kith_protocol::history::HistoryCursor>,
    pub history_outline: Vec<kith_protocol::history::HistoryPrompt>,
    pub active_prompt: Option<kith_protocol::ids::EntryId>,
    pub(super) await_turn_prompt: bool,
    pub entries: Vec<EntrySummary>,
    pub draft: String,
    pub pending: Vec<PermissionRequest>,
    pub pending_questions: Vec<UserQuestion>,
    pub pending_memory_proposals: Vec<kith_protocol::memory::MemoryProposal>,
    pub tools: Vec<ToolLine>,
    pub todos: Vec<TodoItem>,
    /// Background shell jobs of the session (K-179), in creation order.
    pub shell_jobs: Vec<ShellJobItem>,
    /// Subagent tasks (`task` calls) tracked for the task panel (K-213).
    pub subagents: Vec<SubagentRun>,
    /// Process and result of subagent child sessions fetched for their detail view (K-213).
    pub subagent_details: HashMap<kith_protocol::ids::SessionId, SubagentDetail>,
    /// Auto-classifier verdicts keyed by tool call id, kept across out-of-order events and snapshots.
    pub classifier_decisions: BTreeMap<ToolCallId, bool>,
    /// Approvals and questions in the order they were raised, answered ones included.
    pub prompts: Vec<PromptCard>,
    /// Thinking text of the reply being written, cleared when that reply completes.
    pub thinking: String,
    pub process_timings: kith_protocol::event::timing::ProcessTimings,
    pub last_seq: u64,
    pub generation: Option<String>,
    pub notice: String,
    /// Stop reason from the most recent finished turn in this live stream.
    pub stop_reason: Option<StopReason>,
}

impl Transcript {
    fn last_visible_entry(&self) -> Option<kith_protocol::ids::EntryId> {
        self.entries
            .iter()
            .rev()
            .find(|entry| {
                entry.kind == "assistant"
                    || (entry.kind == "user" && (!entry.text.is_empty() || entry.preview == "[image]"))
            })
            .map(|entry| entry.id.clone())
    }

    pub(super) fn message_timestamp(&self, index: usize) -> Option<i64> {
        self.message_timestamps.get(index).copied().filter(|&ts| ts > 0)
    }

    pub(super) fn apply_snapshot(&mut self, snap: &SessionSnapshot) {
        self.messages = snap.messages.clone();
        self.message_timestamps = snap.message_timestamps.clone();
        self.message_timestamps.resize(self.messages.len(), 0);
        self.history_cursor.clone_from(&snap.history_cursor);
        self.history_outline.clone_from(&snap.history_outline);
        self.active_prompt = None;
        self.await_turn_prompt = false;
        self.entries = snap.entries.clone();
        self.pending = snap.pending_permissions.clone();
        self.pending_questions = snap.pending_questions.clone();
        self.pending_memory_proposals = snap.pending_memory_proposals.clone();
        self.last_seq = snap.last_event_seq;
        self.generation.clone_from(&snap.generation);
        self.prompts = snap.resolved_prompts.iter().cloned().map(PromptCard::Resolved).collect();
        self.prompts.extend(snap.pending_permissions.iter().cloned().map(PromptCard::Permission));
        self.prompts.extend(snap.pending_questions.iter().cloned().map(PromptCard::Question));
        let last_visible_entry = self.last_visible_entry();
        self.prompts.extend(snap.pending_memory_proposals.iter().cloned().map(|mut proposal| {
            if proposal.after_entry.is_none() {
                proposal.after_entry.clone_from(&last_visible_entry);
            }
            PromptCard::Memory(proposal)
        }));
        self.draft.clear();
        self.thinking.clear();
        self.tools.clear();
        self.todos.clear();
        self.shell_jobs = snap.shell_jobs.iter().cloned().map(ShellJobItem::from_view).collect();
        self.subagents.clear();
        self.subagent_details.clear();
        self.classifier_decisions = snap.classifier_decisions.clone();
        self.process_timings.clone_from(&snap.process_timings);
        for message in &snap.messages {
            self.record_tools(message);
        }
        if self.todos.is_empty()
            && let Some(items) = self
                .tools
                .iter()
                .rev()
                .filter(|line| !line.error() && line.output.is_none())
                .find_map(|line| parse_todo_write(&line.name, &line.input))
        {
            self.todos = items;
        }
        if let Some(items) = &snap.todo_items {
            self.todos.clone_from(items);
        }
        for line in self.tools.clone() {
            if line.name != "task" {
                continue;
            }
            apply_task_tool(&mut self.subagents, &line, 0);
        }
        self.notice.clear();
        self.stop_reason = None;
    }

    pub(super) fn apply_event(&mut self, env: &EventEnvelope) {
        if !env.event.is_durable() || env.seq == 0 || env.seq > self.last_seq {
            self.process_timings.apply(env);
        }
        if env.event.is_durable() && env.seq > 0 {
            self.last_seq = self.last_seq.max(env.seq);
        }
        match &env.event {
            AgentEvent::TurnStarted { .. } => {
                self.notice.clear();
                self.stop_reason = None;
                self.active_prompt = None;
                self.await_turn_prompt = true;
            }
            AgentEvent::ItemDelta { delta: ItemDelta::Text { text }, .. } => self.draft.push_str(text),
            AgentEvent::ItemDelta { delta: ItemDelta::Thinking { text }, .. } => self.thinking.push_str(text),
            AgentEvent::ItemStarted { item: ItemStart::ToolCall { tool_call_id, name, input }, .. } => {
                if self
                    .tools
                    .iter()
                    .rev()
                    .find(|line| &line.id == tool_call_id)
                    .is_none_or(|line| line.output.is_some())
                {
                    self.start_tool(tool_call_id, name, input);
                }
            }
            AgentEvent::ItemCompleted { item: ItemDone::Message { entry, message }, .. } => {
                if self.await_turn_prompt && message.role == Role::User {
                    self.active_prompt = Some(entry.clone());
                    self.await_turn_prompt = false;
                }
                if !self.entries.iter().any(|existing| &existing.id == entry) {
                    self.push_message(message, env.ts);
                    let kind = match message.role {
                        Role::User => "user",
                        Role::Assistant => "assistant",
                    };
                    let mut preview: String =
                        message.text().split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect();
                    if preview.is_empty() && message.has_images() {
                        preview = "[image]".into();
                    }
                    self.entries.push(EntrySummary {
                        id: entry.clone(),
                        kind: kind.to_owned(),
                        preview,
                        text: message.text(),
                        created_at: env.ts,
                    });
                }
            }
            AgentEvent::ItemCompleted { item: ItemDone::ToolCall { tool_call_id, status, summary, .. }, .. } => {
                if let Some(line) = self.tools.iter_mut().rev().find(|line| &line.id == tool_call_id) {
                    line.status = Some(*status);
                    line.output.get_or_insert_with(|| summary.clone());
                }
            }
            AgentEvent::PermissionRequested { request } => {
                if !self.pending.iter().any(|p| p.id == request.id) {
                    self.pending.push(request.clone());
                }
                let card = PromptCard::Permission(request.clone());
                if !self.prompts.iter().any(|p| p.key() == card.key()) {
                    self.prompts.push(card);
                }
            }
            AgentEvent::PermissionResolved { request_id, tool_call_id, allowed, by, reply } => {
                self.pending.retain(|p| &p.id != request_id);
                if *by == ResolvedBy::Classifier
                    && let Some(call_id) = tool_call_id
                {
                    self.classifier_decisions.insert(call_id.clone(), *allowed);
                    if let Some(line) = self.tools.iter_mut().rev().find(|line| &line.id == call_id) {
                        line.classifier = Some(*allowed);
                    }
                }
                let key = format!("p:{request_id}");
                if let Some(card) = self.prompts.iter_mut().find(|p| p.key() == key)
                    && let PromptCard::Permission(request) = card
                {
                    *card = PromptCard::Resolved(PromptRecord::Permission {
                        request: request.clone(),
                        allowed: *allowed,
                        by: *by,
                        reply: reply.clone(),
                    });
                }
            }
            AgentEvent::UserQuestionAsked { question } => {
                if !self.pending_questions.iter().any(|q| q.id == question.id) {
                    self.pending_questions.push(question.clone());
                }
                let card = PromptCard::Question(question.clone());
                if !self.prompts.iter().any(|p| p.key() == card.key()) {
                    self.prompts.push(card);
                }
            }
            AgentEvent::MemoryProposalAsked { proposal } => {
                if !self.pending_memory_proposals.iter().any(|item| item.id == proposal.id) {
                    self.pending_memory_proposals.push(proposal.clone());
                }
                let mut proposal = proposal.clone();
                if proposal.after_entry.is_none() {
                    proposal.after_entry = self.last_visible_entry();
                }
                let card = PromptCard::Memory(proposal);
                if !self.prompts.iter().any(|item| item.key() == card.key()) {
                    self.prompts.push(card);
                }
            }
            AgentEvent::MemoryProposalResolved { proposal_id, accepted } => {
                self.pending_memory_proposals.retain(|item| &item.id != proposal_id);
                let key = format!("m:{proposal_id}");
                if let Some(card) = self.prompts.iter_mut().find(|item| item.key() == key)
                    && let PromptCard::Memory(proposal) = card
                {
                    *card =
                        PromptCard::Resolved(PromptRecord::Memory { proposal: proposal.clone(), accepted: *accepted });
                }
            }
            AgentEvent::UserQuestionAnswered { question_id, answer } => {
                self.pending_questions.retain(|q| &q.id != question_id);
                let key = format!("q:{question_id}");
                if let Some(card) = self.prompts.iter_mut().find(|p| p.key() == key)
                    && let PromptCard::Question(question) = card
                {
                    *card = PromptCard::Resolved(PromptRecord::Question {
                        question: question.clone(),
                        answer: answer.clone(),
                    });
                }
            }
            AgentEvent::TodoUpdated { items } => self.todos = items.clone(),
            AgentEvent::ShellJobStarted { job } => {
                match self.shell_jobs.iter_mut().find(|item| item.job.id == job.id) {
                    Some(item) => item.job = job.clone(),
                    None => self.shell_jobs.push(ShellJobItem { job: job.clone(), output: String::new() }),
                }
            }
            AgentEvent::ShellJobOutput { job_id, chunk } => {
                if let Some(item) = self.shell_jobs.iter_mut().find(|item| &item.job.id == job_id) {
                    item.push_chunk(chunk);
                }
            }
            AgentEvent::ShellJobFinished { job } => {
                if let Some(item) = self.shell_jobs.iter_mut().find(|item| item.job.id == job.id) {
                    item.finish(job);
                }
            }
            AgentEvent::ItemStarted { item: ItemStart::Subagent { child, name, task, tool_call_id }, .. } => {
                self.upsert_running_subagent(child.clone(), tool_call_id.clone(), name.clone(), task.clone(), env.ts);
            }
            AgentEvent::ItemCompleted { item: ItemDone::Subagent { child, summary, stop_reason, .. }, .. } => {
                if let Some(run) = self.subagents.iter_mut().find(|run| &run.child == child) {
                    run.status = SubagentRun::finished_status(*stop_reason, run.status == TaskStatus::Failed);
                    run.summary = Some(summary.clone());
                }
            }
            AgentEvent::TurnFinished { reason } => self.stop_reason = Some(*reason),
            AgentEvent::Error { message } => self.notice = message.clone(),
            _ => {}
        }
    }

    pub(super) fn prepend_history(&mut self, page: kith_protocol::history::HistoryPage) {
        // Rebuild only the older tools, preserving the current turn and all live tool state.
        let mut older = Transcript { classifier_decisions: self.classifier_decisions.clone(), ..Default::default() };
        for message in &page.messages {
            older.record_tools(message);
        }
        older.tools.append(&mut self.tools);
        self.tools = older.tools;
        let mut messages = page.messages;
        let mut timestamps = page.message_timestamps;
        timestamps.resize(messages.len(), 0);
        messages.append(&mut self.messages);
        timestamps.append(&mut self.message_timestamps);
        self.messages = messages;
        self.message_timestamps = timestamps;
        self.history_cursor = page.history_cursor;
        let new_before = self.history_cursor.as_ref().map_or(0, |cursor| cursor.before);
        self.history_outline.retain(|entry| entry.message_index < new_before);
    }

    pub(super) fn tool_by_id(&self, id: &ToolCallId) -> Option<&ToolLine> {
        self.tools.iter().rev().find(|line| &line.id == id)
    }

    pub(super) fn set_tool_before(&mut self, id: &ToolCallId, before: String) {
        if let Some(line) = self.tools.iter_mut().rev().find(|line| &line.id == id)
            && line.before.is_none()
        {
            line.before = Some(before);
        }
    }

    fn start_tool(&mut self, id: &ToolCallId, name: &str, input: &serde_json::Value) {
        let classifier = self.classifier_decisions.get(id).copied();
        self.tools.push(ToolLine {
            id: id.clone(),
            name: name.to_owned(),
            detail: brief_input(input),
            input: input.clone(),
            before: None,
            new_file: false,
            output: None,
            expanded: false,
            status: None,
            classifier,
        });
        if name == "task" && !self.subagents.iter().any(|run| run.tool_call_id.as_ref() == Some(id)) {
            let agent_name = input.get("agent").and_then(serde_json::Value::as_str).unwrap_or("general");
            let prompt = input.get("prompt").and_then(serde_json::Value::as_str).unwrap_or_default();
            // Reuse a real running subagent that arrived without tool_call_id instead of adding a duplicate row.
            if let Some(existing) = self.subagents.iter_mut().find(|run| {
                !run.child.as_str().starts_with("pending:")
                    && run.status == TaskStatus::Running
                    && run.tool_call_id.is_none()
                    && run.task == prompt
                    && (run.name == agent_name || agent_name == "general")
            }) {
                existing.tool_call_id = Some(id.clone());
                if existing.name == "general" && !agent_name.is_empty() {
                    existing.name = agent_name.to_owned();
                }
            } else {
                self.subagents.push(SubagentRun {
                    child: kith_protocol::ids::SessionId::new(format!("pending:{id}")),
                    tool_call_id: Some(id.clone()),
                    name: agent_name.to_owned(),
                    task: prompt.to_owned(),
                    started_at: 0,
                    status: TaskStatus::Running,
                    summary: None,
                });
            }
        }
    }

    /// Insert or upgrade a running subagent row, replacing any matching `pending:` placeholder in place.
    pub(super) fn upsert_running_subagent(
        &mut self,
        child: kith_protocol::ids::SessionId,
        tool_call_id: Option<ToolCallId>,
        name: String,
        task: String,
        started_at: i64,
    ) {
        let matched = self
            .subagents
            .iter()
            .position(|run| run.child == child)
            .or_else(|| {
                let id = tool_call_id.as_ref()?;
                let placeholder = format!("pending:{id}");
                self.subagents
                    .iter()
                    .position(|run| run.tool_call_id.as_ref() == Some(id) || run.child.as_str() == placeholder)
            })
            .or_else(|| {
                if tool_call_id.is_some() {
                    return None;
                }
                self.subagents.iter().position(|run| {
                    run.child.as_str().starts_with("pending:")
                        && run.status == TaskStatus::Running
                        && run.task == task
                        && (run.name == name || run.name == "general")
                })
            });

        let Some(index) = matched else {
            self.subagents.push(SubagentRun {
                child,
                tool_call_id,
                name,
                task,
                started_at,
                status: TaskStatus::Running,
                summary: None,
            });
            return;
        };

        let run = &mut self.subagents[index];
        let was_pending = run.child.as_str().starts_with("pending:");
        let was_finished = run.status != TaskStatus::Running;
        run.child = child;
        if run.tool_call_id.is_none() && tool_call_id.is_some() {
            run.tool_call_id.clone_from(&tool_call_id);
        }
        if started_at > 0 && (was_pending || run.started_at == 0 || was_finished) {
            run.started_at = started_at;
        }
        if !name.is_empty() && (was_pending || run.name.is_empty() || run.name == "general") {
            run.name = name;
        }
        if !task.is_empty() && (was_pending || run.task.is_empty()) {
            run.task = task;
        }
        if was_pending || was_finished {
            run.status = TaskStatus::Running;
            run.summary = None;
        }

        if let Some(id) = tool_call_id {
            let placeholder = format!("pending:{id}");
            let mut cursor = 0usize;
            self.subagents.retain(|entry| {
                let keep = cursor == index
                    || !entry.child.as_str().starts_with("pending:")
                    || (entry.tool_call_id.as_ref() != Some(&id) && entry.child.as_str() != placeholder);
                cursor += 1;
                keep
            });
        }
    }

    fn record_tools(&mut self, message: &Message) {
        for block in &message.content {
            match block {
                ContentBlock::ToolUse { id, name, input } => {
                    self.start_tool(id, name, input);
                }
                ContentBlock::ToolResult { tool_use_id, content, is_error, status } => {
                    let mut finished_task = None;
                    if let Some(line) = self.tools.iter_mut().rev().find(|line| &line.id == tool_use_id) {
                        line.output = Some(content.clone());
                        // Snapshot and history messages predate the status field: fall back to the bit.
                        line.status =
                            Some(if status.is_ok() { ToolResultStatus::from_is_error(*is_error) } else { *status });
                        if !is_error && let Some(items) = parse_todo_write(&line.name, &line.input) {
                            self.todos = items;
                        }
                        if line.name == "task" {
                            finished_task = Some(line.clone());
                        }
                    }
                    if let Some(line) = finished_task {
                        apply_task_tool(&mut self.subagents, &line, 0);
                    }
                }
                _ => {}
            }
        }
    }

    fn push_message(&mut self, message: &Message, ts: i64) {
        // A live ToolCall start can arrive before its assistant message. Reuse
        // that row so its result and captured diff stay attached to the call.
        let mut unrecorded = message.clone();
        unrecorded.content.retain(|block| {
            let ContentBlock::ToolUse { id, .. } = block else { return true };
            let already_in_history = self.messages.iter().any(|previous| {
                previous
                    .content
                    .iter()
                    .any(|block| matches!(block, ContentBlock::ToolUse { id: previous_id, .. } if previous_id == id))
            });
            already_in_history || !self.tools.iter().any(|line| &line.id == id)
        });
        self.record_tools(&unrecorded);
        self.messages.push(message.clone());
        self.message_timestamps.push(ts);
        if message.role == Role::Assistant {
            self.draft.clear();
            self.thinking.clear();
        }
    }
}

/// Fold one `task` tool line into the subagent list: a running call shows as running, and a
/// result payload fills in its child session, summary, and final status (K-213).
fn apply_task_tool(subagents: &mut Vec<SubagentRun>, line: &ToolLine, started_at: i64) {
    if line.name != "task" {
        return;
    }
    let input = &line.input;
    let prompt = input.get("prompt").and_then(serde_json::Value::as_str).unwrap_or_default();
    let agent_name = input.get("agent").and_then(serde_json::Value::as_str).unwrap_or("general");
    let placeholder = kith_protocol::ids::SessionId::new(format!("pending:{}", line.id));
    // Match an event-fed run by tool call id, or by child id from the result, or else the
    // placeholder created when the tool started.
    let mut index = subagents.iter().position(|run| run.tool_call_id.as_ref().is_some_and(|id| id == &line.id));
    let payload = line.output.as_deref().and_then(parse_subagent_result);
    if index.is_none()
        && let Some(payload) = &payload
    {
        index = subagents.iter().position(|run| run.child == payload.child);
    }
    if index.is_none() {
        index = subagents.iter().position(|run| run.child == placeholder);
    }
    let Some(index) = index else {
        subagents.push(SubagentRun {
            child: payload.as_ref().map_or(placeholder, |p| p.child.clone()),
            tool_call_id: Some(line.id.clone()),
            name: agent_name.to_owned(),
            task: prompt.to_owned(),
            started_at,
            status: TaskStatus::Running,
            summary: None,
        });
        return;
    };
    let run = &mut subagents[index];
    if run.task.is_empty() && !prompt.is_empty() {
        run.task = prompt.to_owned();
    }
    if run.name == "general" && !agent_name.is_empty() {
        run.name = agent_name.to_owned();
    }
    if run.tool_call_id.is_none() {
        run.tool_call_id = Some(line.id.clone());
    }
    match &payload {
        Some(payload) => {
            run.child = payload.child.clone();
            run.summary = Some(payload.summary.clone());
            run.status =
                SubagentRun::finished_status(Some(payload.stop_reason), line.status == Some(ToolResultStatus::Error));
        }
        None if line.output.is_some() => {
            run.status = if line.error() {
                TaskStatus::Failed
            } else if line.stopped() {
                TaskStatus::Stopped
            } else {
                TaskStatus::Completed
            };
            run.summary = line.output.clone();
        }
        None => {}
    }
}

fn parse_todo_write(name: &str, input: &serde_json::Value) -> Option<Vec<TodoItem>> {
    if name != "todo" || input.get("action").and_then(serde_json::Value::as_str) != Some("write") {
        return None;
    }
    serde_json::from_value::<Vec<TodoItem>>(input.get("items")?.clone()).ok()
}

const BRIEF_INPUT_KEYS: &[&str] = &[
    "command",
    "path",
    "file_path",
    "filepath",
    "file",
    "pattern",
    "query",
    "symbol",
    "url",
    "prompt",
    "libraryName",
    "library_id",
    "topic",
    "name",
    "title",
    "table",
    "sql",
];

fn brief_input(input: &serde_json::Value) -> String {
    let raw = BRIEF_INPUT_KEYS
        .iter()
        .find_map(|key| input.get(*key).and_then(serde_json::Value::as_str).filter(|value| !value.trim().is_empty()))
        .or_else(|| input.as_object()?.values().find_map(|value| value.as_str().filter(|text| !text.trim().is_empty())))
        .map(str::to_string)
        .unwrap_or_else(|| input.to_string());
    raw.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect()
}

pub(super) fn is_consult_tool(name: &str) -> bool {
    matches!(name, "read" | "glob" | "grep")
}

pub(super) fn is_file_tool(name: &str) -> bool {
    matches!(name, "edit" | "write")
}

pub(super) fn tool_running_key(name: &str) -> &'static str {
    match name {
        "read" => "tool-running-read",
        "edit" => "tool-running-edit",
        "write" => "tool-running-write",
        "grep" => "tool-running-find",
        "web_search" => "tool-running-search",
        "glob" => "tool-running-list",
        "shell" => "tool-running-run",
        "web_fetch" => "tool-running-fetch",
        "task" => "tool-running-hand-off",
        "todo" => "tool-running-note",
        "plugin_load" => "tool-running-load",
        "ask_user" => "tool-running-ask",
        _ => "tool-running-call",
    }
}

pub(super) fn tool_object(name: &str, input: &serde_json::Value, fallback: &str) -> String {
    let raw = match name {
        "shell" => input.get("command").and_then(serde_json::Value::as_str),
        "read" | "edit" | "write" => input.get("path").and_then(serde_json::Value::as_str),
        "grep" | "glob" => input.get("pattern").and_then(serde_json::Value::as_str),
        "web_fetch" => input.get("url").and_then(serde_json::Value::as_str),
        "web_search" => input.get("query").and_then(serde_json::Value::as_str),
        "task" => input.get("prompt").and_then(serde_json::Value::as_str),
        "plugin_load" => input.get("name").and_then(serde_json::Value::as_str),
        "todo" => Some(""),
        _ => None,
    }
    .unwrap_or(fallback);
    display_object(name, raw)
}

fn display_object(name: &str, raw: &str) -> String {
    let compact = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let shown = if matches!(name, "web_fetch") {
        compact.strip_prefix("https://").or_else(|| compact.strip_prefix("http://")).unwrap_or(&compact).to_owned()
    } else if matches!(name, "read" | "edit" | "write") {
        compact.rsplit(['/', '\\']).next().unwrap_or(&compact).to_owned()
    } else {
        compact
    };
    shown.chars().take(80).collect()
}

pub(super) fn shell_exit_code(output: &str) -> Option<i32> {
    output.lines().rev().find_map(|line| {
        let trimmed = line.trim();
        trimmed.strip_prefix("[exit ")?.strip_suffix(']')?.parse().ok()
    })
}

pub(super) fn grep_match_count(output: &str) -> usize {
    if output.trim() == "(no matches)" {
        return 0;
    }
    output.lines().filter(|line| !line.starts_with("...") && line.contains(':')).count()
}

pub(super) fn glob_item_count(output: &str) -> usize {
    output.lines().filter(|line| !line.is_empty() && !line.starts_with("...")).count()
}

pub(super) fn shell_output_body(output: &str) -> String {
    let mut lines: Vec<&str> = output.lines().collect();
    if lines.last().is_some_and(|line| line.trim().starts_with("[exit ")) {
        lines.pop();
    }
    lines.join("\n")
}

pub(super) fn quote_message(draft: &str, message: &str) -> String {
    let quote = message.lines().map(|line| format!("> {line}")).collect::<Vec<_>>().join("\n");
    if draft.is_empty() { format!("{quote}\n\n") } else { format!("{draft}\n\n{quote}\n\n") }
}

pub(super) fn prompt_indices(
    messages: &[Message],
    entries: &[EntrySummary],
) -> BTreeMap<kith_protocol::ids::EntryId, usize> {
    let mut indices = BTreeMap::new();
    let mut end = entries.len();
    for (index, message) in messages.iter().enumerate().rev() {
        if message.role != Role::User {
            continue;
        }
        let text = message.text();
        if text.is_empty() && !message.has_images() {
            continue;
        }
        if let Some(found) = entries[..end].iter().rposition(|entry| {
            entry.kind == "user" && entry.text == text && (!text.is_empty() || entry.preview == "[image]")
        }) {
            indices.insert(entries[found].id.clone(), index);
            end = found;
        }
    }
    indices
}

pub(super) fn turn_action_indices(
    messages: &[Message],
    turns: &[(usize, u32)],
    live_prompt: Option<usize>,
) -> BTreeMap<u32, usize> {
    let mut boundaries: Vec<usize> = turns.iter().map(|(index, _)| *index).collect();
    boundaries.extend(live_prompt);
    boundaries.sort_unstable();
    boundaries.dedup();
    turns
        .iter()
        .filter_map(|&(start, turn)| {
            let end = boundaries.iter().copied().find(|&index| index > start).unwrap_or(messages.len());
            let message = messages.get(start.saturating_add(1)..end)?.iter().rposition(|message| {
                message.role == Role::Assistant
                    && message
                        .content
                        .iter()
                        .any(|block| matches!(block, ContentBlock::Text { text } if !text.is_empty()))
            })?;
            Some((turn, start + 1 + message))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::ids::{EntryId, ItemId, ProjectId, SessionId};
    use kith_protocol::message::ContentBlock;
    use kith_protocol::permission::PermissionMode;

    fn env(seq: u64, event: AgentEvent) -> EventEnvelope {
        EventEnvelope { session_id: SessionId::new("s"), seq, ts: 0, event }
    }

    fn assistant(text: &str) -> Message {
        Message::assistant(vec![ContentBlock::Text { text: text.into() }])
    }

    #[test]
    fn tool_input_summary_keeps_multiline_commands_on_one_line() {
        let input = serde_json::json!({"command": "python3 <<'EOF'\nimport pathlib\r\n\tprint('hello')\nEOF"});
        assert_eq!(brief_input(&input), "python3 <<'EOF' import pathlib print('hello') EOF");
        assert_eq!(input["command"], "python3 <<'EOF'\nimport pathlib\r\n\tprint('hello')\nEOF");
        assert_eq!(brief_input(&serde_json::json!({"command": "界".repeat(81)})).chars().count(), 80);
    }

    #[test]
    fn brief_input_extracts_common_mcp_fields_before_json_fallback() {
        assert_eq!(
            brief_input(&serde_json::json!({"file_path": "internal/gpu/metal/metal.go", "limit": 70})),
            "internal/gpu/metal/metal.go"
        );
        assert_eq!(brief_input(&serde_json::json!({"repo": "kith", "limit": 5})), "kith");
        assert_eq!(brief_input(&serde_json::json!({"limit": 5})), r#"{"limit":5}"#);
    }

    #[test]
    fn quoting_a_message_preserves_the_existing_draft() {
        assert_eq!(quote_message("draft", "first\n\nthird"), "draft\n\n> first\n> \n> third\n\n");
        assert_eq!(quote_message("", "hello"), "> hello\n\n");
    }

    #[test]
    fn prompt_indices_distinguish_repeated_user_messages() {
        let messages = vec![Message::user_text("same"), assistant("reply"), Message::user_text("same")];
        let entries = vec![
            EntrySummary {
                id: EntryId::new("one"),
                kind: "user".into(),
                preview: "same".into(),
                text: "same".into(),
                created_at: 0,
            },
            EntrySummary {
                id: EntryId::new("reply"),
                kind: "assistant".into(),
                preview: "reply".into(),
                text: "reply".into(),
                created_at: 0,
            },
            EntrySummary {
                id: EntryId::new("two"),
                kind: "user".into(),
                preview: "same".into(),
                text: "same".into(),
                created_at: 0,
            },
        ];
        let indices = prompt_indices(&messages, &entries);
        assert_eq!(indices.get(&EntryId::new("one")), Some(&0));
        assert_eq!(indices.get(&EntryId::new("two")), Some(&2));
    }

    #[test]
    fn turn_actions_use_last_assistant_message_before_next_prompt() {
        let messages = vec![
            Message::user_text("first"),
            assistant("progress"),
            assistant("final"),
            Message::user_text("second"),
            assistant("second reply"),
            Message::user_text("still running"),
            assistant("draft"),
        ];
        let indices = turn_action_indices(&messages, &[(3, 2), (0, 1)], Some(5));
        assert_eq!(indices.get(&1), Some(&2));
        assert_eq!(indices.get(&2), Some(&4));
        assert_eq!(turn_action_indices(&messages, &[(0, 1), (1, 2)], Some(3)).get(&1), None);
    }

    #[test]
    fn deltas_then_completion_keep_one_assistant_message() {
        let mut transcript = Transcript::default();
        let item = ItemId::new("i");
        transcript.apply_event(&env(
            1,
            AgentEvent::ItemDelta { item_id: item.clone(), delta: ItemDelta::Text { text: "hel".into() } },
        ));
        transcript.apply_event(&env(
            2,
            AgentEvent::ItemDelta { item_id: item.clone(), delta: ItemDelta::Text { text: "lo".into() } },
        ));
        assert_eq!(transcript.draft, "hello");
        transcript.apply_event(&env(
            3,
            AgentEvent::ItemCompleted {
                item_id: item,
                item: ItemDone::Message { entry: EntryId::new("e"), message: assistant("hello") },
            },
        ));
        assert!(transcript.draft.is_empty());
        assert_eq!(transcript.messages.len(), 1);
        assert_eq!(transcript.messages[0].text(), "hello");
        assert_eq!(transcript.last_seq, 3);
    }

    #[test]
    fn live_tool_start_before_message_preserves_row_and_result() {
        let mut transcript = Transcript::default();
        let id = ToolCallId::new("call");
        let item_id = ItemId::new("tool-item");
        let input = serde_json::json!({"path": "file.txt", "content": "new"});
        transcript.apply_event(&env(
            1,
            AgentEvent::ItemStarted {
                item_id: item_id.clone(),
                item: ItemStart::ToolCall { tool_call_id: id.clone(), name: "write".into(), input: input.clone() },
            },
        ));
        transcript.set_tool_before(&id, "original".into());
        transcript.tools[0].expanded = true;
        let call = Message::assistant(vec![ContentBlock::ToolUse {
            id: id.clone(),
            name: "write".into(),
            input: input.clone(),
        }]);
        transcript.apply_event(&env(
            2,
            AgentEvent::ItemCompleted {
                item_id: ItemId::new("message-item"),
                item: ItemDone::Message { entry: EntryId::new("call-entry"), message: call },
            },
        ));
        assert_eq!(transcript.tools.len(), 1);
        assert_eq!(transcript.tools[0].before.as_deref(), Some("original"));
        assert!(transcript.tools[0].expanded);

        let result = Message {
            role: Role::User,
            content: vec![ContentBlock::tool_result(id.clone(), "full error", ToolResultStatus::Error)],
        };
        transcript.apply_event(&env(
            3,
            AgentEvent::ItemCompleted {
                item_id: ItemId::new("result-item"),
                item: ItemDone::Message { entry: EntryId::new("result-entry"), message: result },
            },
        ));
        transcript.apply_event(&env(
            4,
            AgentEvent::ItemCompleted {
                item_id,
                item: ItemDone::ToolCall {
                    tool_call_id: id.clone(),
                    is_error: true,
                    status: ToolResultStatus::Error,
                    summary: "error".into(),
                },
            },
        ));
        assert_eq!(transcript.tools.len(), 1);
        let line = &transcript.tools[0];
        assert_eq!(line.id, id);
        assert_eq!(line.input, input);
        assert_eq!(line.before.as_deref(), Some("original"));
        assert!(line.expanded);
        assert_eq!(line.output.as_deref(), Some("full error"));
        assert!(line.error());
        assert_eq!(transcript.messages.len(), 2);
    }

    #[test]
    fn tool_details_match_after_resync() {
        let id = ToolCallId::new("call");
        let input = serde_json::json!({"command": "x".repeat(100)});
        let call = Message::assistant(vec![ContentBlock::ToolUse {
            id: id.clone(),
            name: "shell".into(),
            input: input.clone(),
        }]);
        let result = Message {
            role: Role::User,
            content: vec![ContentBlock::tool_result(id.clone(), "full error", ToolResultStatus::Error)],
        };
        let mut transcript = Transcript::default();
        transcript.push_message(&call, 0);
        let item_id = ItemId::new("i");
        transcript.apply_event(&env(
            1,
            AgentEvent::ItemStarted {
                item_id: item_id.clone(),
                item: ItemStart::ToolCall { tool_call_id: id.clone(), name: "shell".into(), input: input.clone() },
            },
        ));
        assert_eq!(transcript.tools.len(), 1);
        assert!(transcript.tools[0].output.is_none());
        transcript.push_message(&result, 0);
        transcript.apply_event(&env(
            2,
            AgentEvent::ItemCompleted {
                item_id,
                item: ItemDone::ToolCall {
                    tool_call_id: id,
                    is_error: true,
                    status: ToolResultStatus::Error,
                    summary: "err".into(),
                },
            },
        ));
        let snap = SessionSnapshot {
            id: SessionId::new("s"),
            project_id: Some(ProjectId::new("p")),
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Ask,
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 2,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![call, result],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        for resync in [false, true] {
            if resync {
                transcript.apply_snapshot(&snap);
            }
            assert_eq!(transcript.tools.len(), 1);
            let line = &transcript.tools[0];
            assert_eq!(line.detail.len(), 80);
            assert_eq!(line.input, input);
            assert_eq!(line.output.as_deref(), Some("full error"));
            assert!(line.error());
        }
    }

    #[test]
    fn tool_status_is_restored_from_snapshots_and_old_messages_fall_back_to_is_error() {
        let id = ToolCallId::new("call");
        let call = Message::assistant(vec![ContentBlock::ToolUse {
            id: id.clone(),
            name: "write".into(),
            input: serde_json::json!({"path": "a.txt", "content": "x"}),
        }]);

        // A stopped call: snapshot carries `interrupted`, not an error.
        let stopped = Message {
            role: Role::User,
            content: vec![ContentBlock::tool_result(id.clone(), "interrupted", ToolResultStatus::Interrupted)],
        };
        let mut transcript = Transcript::default();
        let snap = |messages: Vec<Message>| SessionSnapshot {
            id: SessionId::new("s"),
            project_id: None,
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Ask,
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 1,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages,
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        transcript.apply_snapshot(&snap(vec![call.clone(), stopped.clone()]));
        assert_eq!(transcript.tools[0].status, Some(ToolResultStatus::Interrupted));
        assert!(!transcript.tools[0].error());
        assert!(transcript.tools[0].stopped());

        // Older entries only have `is_error`; an error still becomes `Error`.
        let legacy = Message {
            role: Role::User,
            content: vec![
                serde_json::from_str::<ContentBlock>(
                    r#"{"type":"tool_result","tool_use_id":"call","content":"boom","is_error":true}"#,
                )
                .unwrap(),
            ],
        };
        transcript.apply_snapshot(&snap(vec![call, legacy]));
        assert_eq!(transcript.tools[0].status, Some(ToolResultStatus::Error));
        assert!(transcript.tools[0].error());
    }

    #[test]
    fn stop_and_outcome_keys_name_the_reason() {
        use kith_protocol::event::StopReason;
        assert_eq!(stop_notice_key(StopReason::MaxTokens), Some("run-stopped-max-tokens"));
        assert_eq!(stop_notice_key(StopReason::MaxSteps), Some("run-stopped-max-steps"));
        assert_eq!(stop_notice_key(StopReason::BudgetExceeded), Some("run-stopped-budget"));
        assert_eq!(stop_notice_key(StopReason::Interrupted), Some("run-stopped-interrupted"));
        assert_eq!(stop_notice_key(StopReason::EndTurn), None);
        assert_eq!(stop_notice_key(StopReason::Denied), None);
        assert_eq!(stop_notice_key(StopReason::Error), None);

        assert_eq!(tool_outcome_key(Some(ToolResultStatus::Ok)), None);
        assert_eq!(tool_outcome_key(None), None);
        assert_eq!(tool_outcome_key(Some(ToolResultStatus::Error)), Some("tool-outcome-error"));
        assert_eq!(tool_outcome_key(Some(ToolResultStatus::Denied)), Some("tool-outcome-denied"));
        assert_eq!(tool_outcome_key(Some(ToolResultStatus::Interrupted)), Some("tool-outcome-interrupted"));
        assert_eq!(tool_outcome_key(Some(ToolResultStatus::Cancelled)), Some("tool-outcome-cancelled"));
    }

    #[test]
    fn cancelled_approval_reason_shows_stopped_not_denied() {
        use kith_protocol::event::ResolvedBy;
        use kith_protocol::permission::PermissionReply;
        let record = PromptRecord::Permission {
            request: permission("p", "c"),
            allowed: false,
            by: ResolvedBy::Human,
            reply: Some(PermissionReply::Deny { reason: Some(CANCELLED_APPROVAL_REASON.into()) }),
        };
        assert_eq!(outcome_key(&record), ("prompt-interrupted", None));
    }

    #[test]
    fn sibling_approvals_keep_their_owner_and_resolve_independently() {
        use kith_protocol::event::ResolvedBy;
        use kith_protocol::ids::PermissionRequestId;
        use kith_protocol::permission::Risk;
        let request = |child: &str| PermissionRequest {
            id: PermissionRequestId::new(format!("{child}-approval")),
            session_id: SessionId::new(child),
            tool_call_id: ToolCallId::new("call"),
            tool: "write".into(),
            action: "fs.write".into(),
            resource: "note.txt".into(),
            risk: Risk::LocalWrite,
            protected: false,
            summary: "Write a note".into(),
            subagent: Some(child.into()),
        };
        let first = request("first");
        let second = request("second");
        let mut transcript = Transcript::default();
        for req in [&first, &second, &first] {
            transcript.apply_event(&env(0, AgentEvent::PermissionRequested { request: req.clone() }));
        }
        assert_eq!(transcript.pending, [first.clone(), second.clone()]);
        transcript.apply_event(&env(
            0,
            AgentEvent::PermissionResolved {
                request_id: second.id,
                tool_call_id: None,
                allowed: false,
                by: ResolvedBy::Human,
                reply: None,
            },
        ));
        assert_eq!(transcript.pending, [first]);
    }

    #[test]
    fn repeated_text_with_distinct_entries_is_preserved() {
        let mut transcript = Transcript::default();
        for (seq, id) in [(1, "a"), (2, "b"), (3, "a")] {
            transcript.apply_event(&env(
                seq,
                AgentEvent::ItemCompleted {
                    item_id: ItemId::new(id),
                    item: ItemDone::Message { entry: EntryId::new(id), message: Message::user_text("same") },
                },
            ));
        }
        assert_eq!(transcript.messages.len(), 2);
    }

    #[test]
    fn snapshot_replaces_history_and_drops_a_stale_draft() {
        let mut transcript = Transcript {
            draft: "partial".into(),
            tools: vec![ToolLine {
                id: ToolCallId::new("t"),
                name: "shell".into(),
                detail: String::new(),
                input: serde_json::Value::Null,
                before: None,
                new_file: false,
                output: None,
                expanded: false,
                status: None,
                classifier: None,
            }],
            last_seq: 4,
            ..Transcript::default()
        };
        let snap = SessionSnapshot {
            id: SessionId::new("s"),
            project_id: Some(ProjectId::new("p")),
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Ask,
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 9,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![Message::user_text("hi"), assistant("there")],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        transcript.apply_snapshot(&snap);
        assert!(transcript.draft.is_empty());
        assert!(transcript.tools.is_empty());
        assert_eq!(transcript.messages.len(), 2);
        assert_eq!(transcript.last_seq, 9);
    }

    #[test]
    fn todo_events_and_snapshot_replay_keep_checklist_in_sync() {
        use kith_protocol::event::TodoStatus;

        let mut transcript = Transcript::default();
        let items = vec![
            TodoItem { id: "1".into(), content: "Read code".into(), status: TodoStatus::Completed },
            TodoItem { id: "2".into(), content: "Write tests".into(), status: TodoStatus::InProgress },
        ];
        transcript.apply_event(&env(1, AgentEvent::TodoUpdated { items: items.clone() }));
        assert_eq!(transcript.todos, items);

        let snap = SessionSnapshot {
            id: SessionId::new("s"),
            project_id: Some(ProjectId::new("p")),
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Ask,
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 2,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![Message::assistant(vec![ContentBlock::ToolUse {
                id: ToolCallId::new("t-todo"),
                name: "todo".into(),
                input: serde_json::json!({
                    "action": "write",
                    "items": [
                        {"id": "1", "content": "Read code", "status": "completed"},
                        {"id": "2", "content": "Write tests", "status": "completed"}
                    ]
                }),
            }])],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        transcript.apply_snapshot(&snap);
        assert_eq!(transcript.todos.len(), 2);
        assert_eq!(transcript.todos[1].status, TodoStatus::Completed);
    }

    #[test]
    fn user_questions_deduplicate_restore_from_snapshot_and_clear_on_answer_or_cancel() {
        use kith_protocol::ids::QuestionId;

        let question = |id: &str, text: &str| UserQuestion {
            id: QuestionId::new(id),
            session_id: SessionId::new("s"),
            question: text.into(),
            options: vec!["Rust".into(), "Go".into()],
            allow_free_text: true,
        };
        let q1 = question("q1", "Which language?");
        let q2 = question("q2", "Proceed?");

        let mut transcript = Transcript::default();
        for q in [&q1, &q2, &q1] {
            transcript.apply_event(&env(1, AgentEvent::UserQuestionAsked { question: q.clone() }));
        }
        assert_eq!(transcript.pending_questions, [q1.clone(), q2.clone()]);

        transcript.apply_event(&env(
            2,
            AgentEvent::UserQuestionAnswered { question_id: q1.id.clone(), answer: Some("Rust".into()) },
        ));
        assert_eq!(transcript.pending_questions, std::slice::from_ref(&q2));

        transcript.apply_event(&env(3, AgentEvent::UserQuestionAnswered { question_id: q2.id.clone(), answer: None }));
        assert!(transcript.pending_questions.is_empty());

        let snap = SessionSnapshot {
            id: SessionId::new("s"),
            project_id: Some(ProjectId::new("p")),
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Ask,
            status: "running".into(),
            leaf_entry_id: None,
            last_event_seq: 4,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![q1.clone()],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        transcript.apply_snapshot(&snap);
        assert_eq!(transcript.pending_questions, [q1]);

        let cleared = SessionSnapshot { pending_questions: vec![], pending_memory_proposals: vec![], ..snap };
        transcript.apply_snapshot(&cleared);
        assert!(transcript.pending_questions.is_empty());
    }

    #[test]
    fn entries_sync_from_snapshot_and_live_messages() {
        let mut transcript = Transcript::default();
        let snap = SessionSnapshot {
            id: SessionId::new("s"),
            project_id: Some(ProjectId::new("p")),
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Ask,
            status: "idle".into(),
            leaf_entry_id: Some(EntryId::new("e1")),
            last_event_seq: 1,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![Message::user_text("hi")],
            entries: vec![EntrySummary {
                id: EntryId::new("e1"),
                kind: "user".into(),
                preview: "hi".into(),
                text: "hi".into(),
                created_at: 0,
            }],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        transcript.apply_snapshot(&snap);
        assert_eq!(transcript.entries.len(), 1);
        assert_eq!(transcript.entries[0].id, EntryId::new("e1"));

        // Duplicate entry id is ignored; new entry appends.
        transcript.apply_event(&env(
            2,
            AgentEvent::ItemCompleted {
                item_id: ItemId::new("i1"),
                item: ItemDone::Message { entry: EntryId::new("e1"), message: Message::user_text("hi") },
            },
        ));
        transcript.apply_event(&env(
            3,
            AgentEvent::ItemCompleted {
                item_id: ItemId::new("i2"),
                item: ItemDone::Message { entry: EntryId::new("e2"), message: assistant("hello back") },
            },
        ));
        assert_eq!(transcript.messages.len(), 2);
        assert_eq!(transcript.entries.len(), 2);
        assert_eq!(transcript.entries[1].id, EntryId::new("e2"));
        assert_eq!(transcript.entries[1].kind, "assistant");
        assert_eq!(transcript.entries[1].preview, "hello back");
    }

    fn ask(id: &str) -> UserQuestion {
        UserQuestion {
            id: kith_protocol::ids::QuestionId::new(id),
            session_id: SessionId::new("s"),
            question: "which?".into(),
            options: vec![],
            allow_free_text: true,
        }
    }

    fn permission(id: &str, call: &str) -> PermissionRequest {
        PermissionRequest {
            id: kith_protocol::ids::PermissionRequestId::new(id),
            session_id: SessionId::new("s"),
            tool_call_id: ToolCallId::new(call),
            tool: "shell".into(),
            action: "shell.exec".into(),
            resource: "ls".into(),
            risk: kith_protocol::permission::Risk::LocalWrite,
            protected: false,
            summary: "run ls".into(),
            subagent: None,
        }
    }

    #[test]
    fn prompt_cards_stay_in_place_after_resolving() {
        let mut transcript = Transcript::default();
        let first = permission("p1", "c1");
        transcript.apply_event(&env(1, AgentEvent::PermissionRequested { request: first.clone() }));
        transcript.apply_event(&env(2, AgentEvent::UserQuestionAsked { question: ask("q1") }));
        transcript.apply_event(&env(3, AgentEvent::PermissionRequested { request: first.clone() }));
        assert_eq!(transcript.prompts.len(), 2);
        assert!(transcript.prompts.iter().all(PromptCard::is_pending));
        let reply = kith_protocol::permission::PermissionReply::Deny { reason: Some("no".into()) };
        transcript.apply_event(&env(
            4,
            AgentEvent::PermissionResolved {
                request_id: first.id.clone(),
                tool_call_id: Some(first.tool_call_id.clone()),
                allowed: false,
                by: kith_protocol::event::ResolvedBy::Human,
                reply: Some(reply.clone()),
            },
        ));
        transcript.apply_event(&env(
            5,
            AgentEvent::UserQuestionAnswered {
                question_id: kith_protocol::ids::QuestionId::new("q1"),
                answer: Some("left".into()),
            },
        ));
        assert!(transcript.pending.is_empty() && transcript.pending_questions.is_empty());
        assert!(matches!(
            &transcript.prompts[0],
            PromptCard::Resolved(PromptRecord::Permission { allowed: false, reply: Some(r), .. }) if r == &reply
        ));
        assert!(matches!(
            &transcript.prompts[1],
            PromptCard::Resolved(PromptRecord::Question { answer: Some(a), .. }) if a == "left"
        ));
    }

    #[test]
    fn snapshot_restores_answered_and_open_cards() {
        let snap = SessionSnapshot {
            id: SessionId::new("s"),
            project_id: Some(ProjectId::new("p")),
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Ask,
            status: "waiting_permission".into(),
            leaf_entry_id: None,
            last_event_seq: 9,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![permission("p2", "c2")],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![PromptRecord::Question { question: ask("q1"), answer: None }],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        let mut transcript = Transcript::default();
        transcript.thinking.push_str("stale");
        transcript.apply_snapshot(&snap);
        assert_eq!(transcript.prompts.len(), 2);
        assert!(!transcript.prompts[0].is_pending());
        assert!(transcript.prompts[1].is_pending());
        assert!(transcript.thinking.is_empty());
    }

    #[test]
    fn near_bottom_respects_offset_and_slack() {
        assert!(super::near_bottom(0., 0.));
        assert!(!super::near_bottom(0., 500.));
        assert!(super::near_bottom(-480., 500.));
        assert!(!super::near_bottom(-300., 500.));
        assert!(!super::near_bottom(-475., 500.));
    }

    #[test]
    fn pending_hint_needs_open_cards_and_a_scrolled_view() {
        assert!(!pending_hint_visible(0, 0., 500.));
        assert!(pending_hint_visible(2, 0., 500.));
        assert!(pending_hint_visible(1, -300., 500.));
        assert!(!pending_hint_visible(1, -490., 500.));
        assert!(!pending_hint_visible(1, 0., 10.));
    }

    #[test]
    fn outcomes_name_the_choice() {
        use kith_protocol::event::ResolvedBy;
        use kith_protocol::permission::{PermissionReply, RuleScope};
        let record =
            |allowed, by, reply| PromptRecord::Permission { request: permission("p", "c"), allowed, by, reply };
        assert_eq!(
            outcome_key(&record(true, ResolvedBy::Human, Some(PermissionReply::AllowOnce))),
            ("prompt-allowed-once", None)
        );
        let always = PermissionReply::AllowAlways { rule_scope: RuleScope::Global, pattern: "ls".into() };
        assert_eq!(outcome_key(&record(true, ResolvedBy::Human, Some(always))).0, "prompt-allowed-always-global");
        let deny = PermissionReply::Deny { reason: Some("too wide".into()) };
        assert_eq!(
            outcome_key(&record(false, ResolvedBy::Human, Some(deny))),
            ("prompt-denied-reason", Some("too wide".into()))
        );
        assert_eq!(outcome_key(&record(true, ResolvedBy::Classifier, None)).0, "prompt-allowed-classifier");
        assert_eq!(outcome_key(&record(false, ResolvedBy::Rule, None)).0, "prompt-denied-rule");
        let cancelled = PromptRecord::Question { question: ask("q"), answer: None };
        assert_eq!(outcome_key(&cancelled), ("prompt-cancelled", None));
    }

    #[test]
    fn cards_anchor_after_their_tool_call() {
        let messages = vec![
            Message::assistant(vec![ContentBlock::ToolUse {
                id: ToolCallId::new("a"),
                name: ASK_TOOL.into(),
                input: serde_json::json!({}),
            }]),
            assistant("between"),
            Message::assistant(vec![
                ContentBlock::ToolUse { id: ToolCallId::new("c1"), name: "shell".into(), input: serde_json::json!({}) },
                ContentBlock::ToolUse { id: ToolCallId::new("b"), name: ASK_TOOL.into(), input: serde_json::json!({}) },
                ContentBlock::ToolUse { id: ToolCallId::new("c2"), name: "shell".into(), input: serde_json::json!({}) },
            ]),
        ];
        let prompts = vec![
            PromptCard::Permission(permission("p1", "c1")),
            PromptCard::Question(ask("q1")),
            PromptCard::Question(ask("q2")),
            PromptCard::Permission(permission("p2", "c2")),
            PromptCard::Question(ask("q3")),
            PromptCard::Permission(permission("p9", "missing")),
        ];
        assert_eq!(
            prompt_anchors(&messages, &prompts, 0),
            vec![Some((2, 0)), Some((0, 0)), Some((2, 1)), Some((2, 2)), None, None]
        );
        assert_eq!(
            prompt_anchors(&messages[2..], &prompts, 1),
            vec![Some((0, 0)), None, Some((0, 1)), Some((0, 2)), None, None]
        );
    }

    #[test]
    fn thinking_deltas_collect_until_the_reply_completes() {
        let mut transcript = Transcript::default();
        let item = ItemId::new("i");
        for text in ["plan", " more"] {
            transcript.apply_event(&env(
                0,
                AgentEvent::ItemDelta { item_id: item.clone(), delta: ItemDelta::Thinking { text: text.into() } },
            ));
        }
        assert_eq!(transcript.thinking, "plan more");
        transcript.apply_event(&env(
            1,
            AgentEvent::ItemCompleted {
                item_id: item,
                item: ItemDone::Message { entry: EntryId::new("e"), message: assistant("done") },
            },
        ));
        assert!(transcript.thinking.is_empty());
    }

    #[test]
    fn failed_todo_write_does_not_overwrite_checklist() {
        use kith_protocol::event::TodoStatus;

        let ok_call = Message::assistant(vec![ContentBlock::ToolUse {
            id: ToolCallId::new("t-ok"),
            name: "todo".into(),
            input: serde_json::json!({
                "action": "write",
                "items": [{"id": "1", "content": "Keep me", "status": "in_progress"}]
            }),
        }]);
        let ok_res = Message {
            role: Role::User,
            content: vec![ContentBlock::tool_result(ToolCallId::new("t-ok"), "[~] (1) Keep me", ToolResultStatus::Ok)],
        };
        let err_call = Message::assistant(vec![ContentBlock::ToolUse {
            id: ToolCallId::new("t-err"),
            name: "todo".into(),
            input: serde_json::json!({
                "action": "write",
                "items": [{"id": "1", "content": "Bad write", "status": "completed"}]
            }),
        }]);
        let err_res = Message {
            role: Role::User,
            content: vec![ContentBlock::tool_result(
                ToolCallId::new("t-err"),
                "duplicate todo item id",
                ToolResultStatus::Error,
            )],
        };

        let mut transcript = Transcript::default();
        for msg in [&ok_call, &ok_res, &err_call, &err_res] {
            transcript.push_message(msg, 0);
        }
        assert_eq!(transcript.todos.len(), 1);
        assert_eq!(transcript.todos[0].content, "Keep me");
        assert_eq!(transcript.todos[0].status, TodoStatus::InProgress);

        let snap = SessionSnapshot {
            id: SessionId::new("s"),
            project_id: Some(ProjectId::new("p")),
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Ask,
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 4,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![ok_call, ok_res, err_call, err_res],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        transcript.apply_snapshot(&snap);
        assert_eq!(transcript.todos.len(), 1);
        assert_eq!(transcript.todos[0].content, "Keep me");
    }

    #[test]
    fn classifier_decisions_attach_to_tool_lines_live_and_from_snapshot() {
        use kith_protocol::ids::PermissionRequestId;

        let mut transcript = Transcript::default();
        let c1 = ToolCallId::new("c1");
        let c2 = ToolCallId::new("c2");
        transcript.apply_event(&env(
            1,
            AgentEvent::ItemStarted {
                item_id: ItemId::new("i1"),
                item: ItemStart::ToolCall {
                    tool_call_id: c1.clone(),
                    name: "web_fetch".into(),
                    input: serde_json::json!({"url": "https://example.com"}),
                },
            },
        ));
        transcript.apply_event(&env(
            2,
            AgentEvent::PermissionResolved {
                request_id: PermissionRequestId::new("p1"),
                tool_call_id: Some(c1.clone()),
                allowed: true,
                by: ResolvedBy::Classifier,
                reply: None,
            },
        ));
        assert_eq!(transcript.tool_by_id(&c1).and_then(|line| line.classifier), Some(true));

        // Resolution arriving before ItemStarted still binds when the tool starts.
        transcript.apply_event(&env(
            3,
            AgentEvent::PermissionResolved {
                request_id: PermissionRequestId::new("p2"),
                tool_call_id: Some(c2.clone()),
                allowed: false,
                by: ResolvedBy::Classifier,
                reply: None,
            },
        ));
        transcript.apply_event(&env(
            4,
            AgentEvent::ItemStarted {
                item_id: ItemId::new("i2"),
                item: ItemStart::ToolCall {
                    tool_call_id: c2.clone(),
                    name: "shell".into(),
                    input: serde_json::json!({"command": "rm -rf /"}),
                },
            },
        ));
        assert_eq!(transcript.tool_by_id(&c2).and_then(|line| line.classifier), Some(false));

        let snap = SessionSnapshot {
            id: SessionId::new("s"),
            project_id: Some(ProjectId::new("p")),
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Auto,
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 4,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![Message::assistant(vec![ContentBlock::ToolUse {
                id: c1.clone(),
                name: "web_fetch".into(),
                input: serde_json::json!({"url": "https://example.com"}),
            }])],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: BTreeMap::from([(c1.clone(), true)]),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        transcript.apply_snapshot(&snap);
        assert_eq!(transcript.tool_by_id(&c1).and_then(|line| line.classifier), Some(true));
    }

    #[test]
    fn turn_finished_records_stop_reason_and_next_turn_clears_notices() {
        let mut transcript = Transcript::default();
        transcript.apply_event(&env(1, AgentEvent::TurnFinished { reason: StopReason::MaxTokens }));
        assert_eq!(transcript.stop_reason, Some(StopReason::MaxTokens));
        transcript.apply_event(&env(2, AgentEvent::Error { message: "boom".into() }));
        assert_eq!(transcript.notice, "boom");
        transcript.apply_event(&env(3, AgentEvent::TurnStarted { turn: 2 }));
        assert!(transcript.notice.is_empty());
        assert_eq!(transcript.stop_reason, None);
    }

    #[test]
    fn tool_labels_prefer_action_objects_and_parse_result_counts() {
        assert_eq!(tool_running_key("read"), "tool-running-read");
        assert_eq!(tool_running_key("grep"), "tool-running-find");
        assert_eq!(tool_running_key("glob"), "tool-running-list");
        assert_eq!(tool_running_key("web_search"), "tool-running-search");
        assert_eq!(tool_running_key("web_fetch"), "tool-running-fetch");
        assert_eq!(
            tool_object("todo", &serde_json::json!({"action": "write", "items": [{"content": "a"}]}), "fallback"),
            ""
        );
        assert_eq!(tool_object("read", &serde_json::json!({"path": "crates/kith-ui/src/chat.rs"}), ""), "chat.rs");
        assert_eq!(tool_object("grep", &serde_json::json!({"pattern": "brief_input"}), ""), "brief_input");
        assert_eq!(tool_object("web_fetch", &serde_json::json!({"url": "https://docs.rs/tokio"}), ""), "docs.rs/tokio");
        assert_eq!(shell_exit_code("ok\n[exit 0]"), Some(0));
        assert_eq!(shell_exit_code("failed\n[exit 9]"), Some(9));
        assert_eq!(grep_match_count("src/a.rs:1:hit\nsrc/b.rs:2:hit\n... (truncated at 2 matches)"), 2);
        assert_eq!(grep_match_count("(no matches)"), 0);
        assert_eq!(glob_item_count("a.rs\nb.rs\n... (showing 2 of 9 matching files)"), 2);
        assert_eq!(shell_output_body("hello\n[exit 0]"), "hello");
        assert!(is_consult_tool("read") && is_consult_tool("grep") && !is_consult_tool("shell"));
    }

    #[test]
    fn subagent_item_started_upgrades_pending_placeholder_in_place() {
        let mut transcript = Transcript::default();
        let tc = ToolCallId::new("tc-1");
        let child = kith_protocol::ids::SessionId::new("sub-1");
        transcript.start_tool(
            &tc,
            "task",
            &serde_json::json!({"agent": "explore", "prompt": "Find onboarding wizard"}),
        );
        assert_eq!(transcript.subagents.len(), 1);
        assert!(transcript.subagents[0].child.as_str().starts_with("pending:"));

        let mut started = env(
            1,
            AgentEvent::ItemStarted {
                item_id: ItemId::new("item-1"),
                item: ItemStart::Subagent {
                    child: child.clone(),
                    name: "explore".into(),
                    task: "Find onboarding wizard".into(),
                    tool_call_id: Some(tc.clone()),
                },
            },
        );
        started.ts = 1_700_000_000_000;
        transcript.apply_event(&started);
        assert_eq!(transcript.subagents.len(), 1);
        assert_eq!(transcript.subagents[0].child, child);
        assert_eq!(transcript.subagents[0].tool_call_id.as_ref(), Some(&tc));
        assert_eq!(transcript.subagents[0].started_at, 1_700_000_000_000);
        assert_eq!(transcript.subagents[0].status, TaskStatus::Running);
    }

    #[test]
    fn snapshot_placeholder_merges_with_server_subagents_with_or_without_tool_call_id() {
        let tc = ToolCallId::new("tc-2");
        let child = kith_protocol::ids::SessionId::new("sub-2");
        let snap = SessionSnapshot {
            id: kith_protocol::ids::SessionId::new("parent"),
            project_id: None,
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Auto,
            status: "running".into(),
            leaf_entry_id: None,
            last_event_seq: 1,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![Message::assistant(vec![ContentBlock::ToolUse {
                id: tc.clone(),
                name: "task".into(),
                input: serde_json::json!({"agent": "explore", "prompt": "Check routes"}),
            }])],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: BTreeMap::new(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };

        let mut with_id = Transcript::default();
        with_id.apply_snapshot(&snap);
        with_id.upsert_running_subagent(child.clone(), Some(tc.clone()), "explore".into(), "Check routes".into(), 5000);
        assert_eq!(with_id.subagents.len(), 1);
        assert_eq!(with_id.subagents[0].child, child);
        assert_eq!(with_id.subagents[0].tool_call_id.as_ref(), Some(&tc));
        assert_eq!(with_id.subagents[0].started_at, 5000);

        let mut without_id = Transcript::default();
        without_id.apply_snapshot(&snap);
        without_id.upsert_running_subagent(child.clone(), None, "explore".into(), "Check routes".into(), 6000);
        assert_eq!(without_id.subagents.len(), 1);
        assert_eq!(without_id.subagents[0].child, child);
        assert_eq!(without_id.subagents[0].tool_call_id.as_ref(), Some(&tc));
        assert_eq!(without_id.subagents[0].started_at, 6000);
    }

    #[test]
    fn start_tool_binds_existing_running_subagent_missing_tool_call_id() {
        let mut transcript = Transcript::default();
        let child = kith_protocol::ids::SessionId::new("sub-3");
        let tc = ToolCallId::new("tc-3");
        transcript.upsert_running_subagent(child.clone(), None, "explore".into(), "Scan repo".into(), 7000);
        transcript.start_tool(&tc, "task", &serde_json::json!({"agent": "explore", "prompt": "Scan repo"}));
        assert_eq!(transcript.subagents.len(), 1);
        assert_eq!(transcript.subagents[0].child, child);
        assert_eq!(transcript.subagents[0].tool_call_id.as_ref(), Some(&tc));
        assert_eq!(transcript.subagents[0].started_at, 7000);
    }
}
