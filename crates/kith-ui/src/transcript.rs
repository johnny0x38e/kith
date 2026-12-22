//! Pure session view: snapshots replace history, live events append, a resync does not duplicate.
//!
//! The desktop window is the only caller, and it is behind the `gpui` feature. This module stays
//! in the default build so `just test` covers reconnect behavior.
#![cfg_attr(not(feature = "gpui"), allow(dead_code))]

use kith_client::{EntrySummary, SessionSnapshot};
use kith_protocol::event::{
    AgentEvent, EventEnvelope, ItemDelta, ItemDone, ItemStart, PromptRecord, ResolvedBy, StopReason, TodoItem,
    UserQuestion,
};
use kith_protocol::ids::ToolCallId;
use kith_protocol::message::{ContentBlock, Message, Role};
use kith_protocol::permission::PermissionRequest;
use std::collections::BTreeMap;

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
    pub error: bool,
    /// Auto-classifier verdict for this tool call (`Some(true)` = allowed, `Some(false)` = blocked).
    pub classifier: Option<bool>,
}

/// One approval or question shown inline in the conversation (K-173), open or answered.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum PromptCard {
    Permission(PermissionRequest),
    Question(UserQuestion),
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
    }
}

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

/// For each card, the message and content block containing its tool call. Questions match the
/// n-th `ask_user` call in order; unmatched pending cards are shown at the end of the conversation.
pub(super) fn prompt_anchors(messages: &[Message], prompts: &[PromptCard]) -> Vec<Option<(usize, usize)>> {
    let mut ask_calls = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        for (block_index, block) in message.content.iter().enumerate() {
            if let ContentBlock::ToolUse { name, .. } = block
                && name == ASK_TOOL
            {
                ask_calls.push((index, block_index));
            }
        }
    }
    let mut questions = 0;
    prompts
        .iter()
        .map(|card| {
            if let Some(call) = card.tool_call() {
                return messages.iter().enumerate().find_map(|(index, message)| {
                    message
                        .content
                        .iter()
                        .position(|block| matches!(block, ContentBlock::ToolUse { id, .. } if id == call))
                        .map(|block_index| (index, block_index))
                });
            }
            if card.is_question() {
                questions += 1;
                return ask_calls.get(questions - 1).copied();
            }
            None
        })
        .collect()
}

#[derive(Debug, Default)]
pub(super) struct Transcript {
    pub messages: Vec<Message>,
    pub active_prompt: Option<kith_protocol::ids::EntryId>,
    await_turn_prompt: bool,
    pub entries: Vec<EntrySummary>,
    pub draft: String,
    pub pending: Vec<PermissionRequest>,
    pub pending_questions: Vec<UserQuestion>,
    pub tools: Vec<ToolLine>,
    pub todos: Vec<TodoItem>,
    /// Auto-classifier verdicts keyed by tool call id, kept across out-of-order events and snapshots.
    pub classifier_decisions: BTreeMap<ToolCallId, bool>,
    /// Approvals and questions in the order they were raised, answered ones included.
    pub prompts: Vec<PromptCard>,
    /// Thinking text of the reply being written, cleared when that reply completes.
    pub thinking: String,
    pub last_seq: u64,
    pub notice: String,
    /// Stop reason from the most recent finished turn in this live stream.
    pub stop_reason: Option<StopReason>,
}

impl Transcript {
    pub(super) fn apply_snapshot(&mut self, snap: &SessionSnapshot) {
        self.messages = snap.messages.clone();
        self.active_prompt = None;
        self.await_turn_prompt = false;
        self.entries = snap.entries.clone();
        self.pending = snap.pending_permissions.clone();
        self.pending_questions = snap.pending_questions.clone();
        self.last_seq = snap.last_event_seq;
        self.prompts = snap.resolved_prompts.iter().cloned().map(PromptCard::Resolved).collect();
        self.prompts.extend(snap.pending_permissions.iter().cloned().map(PromptCard::Permission));
        self.prompts.extend(snap.pending_questions.iter().cloned().map(PromptCard::Question));
        self.draft.clear();
        self.thinking.clear();
        self.tools.clear();
        self.todos.clear();
        self.classifier_decisions = snap.classifier_decisions.clone();
        for message in &snap.messages {
            self.record_tools(message);
        }
        if self.todos.is_empty()
            && let Some(items) = self
                .tools
                .iter()
                .rev()
                .filter(|line| !line.error && line.output.is_none())
                .find_map(|line| parse_todo_write(&line.name, &line.input))
        {
            self.todos = items;
        }
        self.notice.clear();
        self.stop_reason = None;
    }

    pub(super) fn apply_event(&mut self, env: &EventEnvelope) {
        if env.seq > 0 {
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
                    self.push_message(message);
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
                    });
                }
            }
            AgentEvent::ItemCompleted { item: ItemDone::ToolCall { tool_call_id, is_error, summary }, .. } => {
                if let Some(line) = self.tools.iter_mut().rev().find(|line| &line.id == tool_call_id) {
                    line.error = *is_error;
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
            AgentEvent::TurnFinished { reason } => self.stop_reason = Some(*reason),
            AgentEvent::Error { message } => self.notice = message.clone(),
            _ => {}
        }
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
            error: false,
            classifier,
        });
    }

    fn record_tools(&mut self, message: &Message) {
        for block in &message.content {
            match block {
                ContentBlock::ToolUse { id, name, input } => {
                    self.start_tool(id, name, input);
                }
                ContentBlock::ToolResult { tool_use_id, content, is_error } => {
                    if let Some(line) = self.tools.iter_mut().rev().find(|line| &line.id == tool_use_id) {
                        line.output = Some(content.clone());
                        line.error = *is_error;
                        if !is_error && let Some(items) = parse_todo_write(&line.name, &line.input) {
                            self.todos = items;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn push_message(&mut self, message: &Message) {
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
        if message.role == Role::Assistant {
            self.draft.clear();
            self.thinking.clear();
        }
    }
}

fn parse_todo_write(name: &str, input: &serde_json::Value) -> Option<Vec<TodoItem>> {
    if name != "todo" || input.get("action").and_then(serde_json::Value::as_str) != Some("write") {
        return None;
    }
    serde_json::from_value::<Vec<TodoItem>>(input.get("items")?.clone()).ok()
}

fn brief_input(input: &serde_json::Value) -> String {
    let raw = input
        .get("command")
        .and_then(|value| value.as_str())
        .or_else(|| input.get("path").and_then(|value| value.as_str()))
        .or_else(|| input.get("query").and_then(|value| value.as_str()))
        .or_else(|| input.get("url").and_then(|value| value.as_str()))
        .map(str::to_string)
        .unwrap_or_else(|| input.to_string());
    raw.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect()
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
        if message.role != Role::User || (message.text().is_empty() && !message.has_images()) {
            continue;
        }
        let text = message.text();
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
            let message = messages
                .get(start.saturating_add(1)..end)?
                .iter()
                .rposition(|message| message.role == Role::Assistant && !message.text().is_empty())?;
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
    fn quoting_a_message_preserves_the_existing_draft() {
        assert_eq!(quote_message("draft", "first\n\nthird"), "draft\n\n> first\n> \n> third\n\n");
        assert_eq!(quote_message("", "hello"), "> hello\n\n");
    }

    #[test]
    fn prompt_indices_distinguish_repeated_user_messages() {
        let messages = vec![Message::user_text("same"), assistant("reply"), Message::user_text("same")];
        let entries = vec![
            EntrySummary { id: EntryId::new("one"), kind: "user".into(), preview: "same".into(), text: "same".into() },
            EntrySummary {
                id: EntryId::new("reply"),
                kind: "assistant".into(),
                preview: "reply".into(),
                text: "reply".into(),
            },
            EntrySummary { id: EntryId::new("two"), kind: "user".into(), preview: "same".into(), text: "same".into() },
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
            content: vec![ContentBlock::ToolResult {
                tool_use_id: id.clone(),
                content: "full error".into(),
                is_error: true,
            }],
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
                item: ItemDone::ToolCall { tool_call_id: id.clone(), is_error: true, summary: "error".into() },
            },
        ));
        assert_eq!(transcript.tools.len(), 1);
        let line = &transcript.tools[0];
        assert_eq!(line.id, id);
        assert_eq!(line.input, input);
        assert_eq!(line.before.as_deref(), Some("original"));
        assert!(line.expanded);
        assert_eq!(line.output.as_deref(), Some("full error"));
        assert!(line.error);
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
            content: vec![ContentBlock::ToolResult {
                tool_use_id: id.clone(),
                content: "full error".into(),
                is_error: true,
            }],
        };
        let mut transcript = Transcript::default();
        transcript.push_message(&call);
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
        transcript.push_message(&result);
        transcript.apply_event(&env(
            2,
            AgentEvent::ItemCompleted {
                item_id,
                item: ItemDone::ToolCall { tool_call_id: id, is_error: true, summary: "err".into() },
            },
        ));
        let snap = SessionSnapshot {
            id: SessionId::new("s"),
            project_id: Some(ProjectId::new("p")),
            title: None,
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Ask,
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 2,
            messages: vec![call, result],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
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
            assert!(line.error);
        }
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
                error: false,
                classifier: None,
            }],
            last_seq: 4,
            ..Transcript::default()
        };
        let snap = SessionSnapshot {
            id: SessionId::new("s"),
            project_id: Some(ProjectId::new("p")),
            title: None,
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Ask,
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 9,
            messages: vec![Message::user_text("hi"), assistant("there")],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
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
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Ask,
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 2,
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
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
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
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Ask,
            status: "running".into(),
            leaf_entry_id: None,
            last_event_seq: 4,
            messages: vec![],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![q1.clone()],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
        };
        transcript.apply_snapshot(&snap);
        assert_eq!(transcript.pending_questions, [q1]);

        let cleared = SessionSnapshot { pending_questions: vec![], ..snap };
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
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Ask,
            status: "idle".into(),
            leaf_entry_id: Some(EntryId::new("e1")),
            last_event_seq: 1,
            messages: vec![Message::user_text("hi")],
            entries: vec![EntrySummary {
                id: EntryId::new("e1"),
                kind: "user".into(),
                preview: "hi".into(),
                text: "hi".into(),
            }],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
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
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Ask,
            status: "waiting_permission".into(),
            leaf_entry_id: None,
            last_event_seq: 9,
            messages: vec![],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![permission("p2", "c2")],
            pending_questions: vec![],
            resolved_prompts: vec![PromptRecord::Question { question: ask("q1"), answer: None }],
            classifier_decisions: Default::default(),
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
            prompt_anchors(&messages, &prompts),
            vec![Some((2, 0)), Some((0, 0)), Some((2, 1)), Some((2, 2)), None, None]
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
            content: vec![ContentBlock::ToolResult {
                tool_use_id: ToolCallId::new("t-ok"),
                content: "[~] (1) Keep me".into(),
                is_error: false,
            }],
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
            content: vec![ContentBlock::ToolResult {
                tool_use_id: ToolCallId::new("t-err"),
                content: "duplicate todo item id".into(),
                is_error: true,
            }],
        };

        let mut transcript = Transcript::default();
        for msg in [&ok_call, &ok_res, &err_call, &err_res] {
            transcript.push_message(msg);
        }
        assert_eq!(transcript.todos.len(), 1);
        assert_eq!(transcript.todos[0].content, "Keep me");
        assert_eq!(transcript.todos[0].status, TodoStatus::InProgress);

        let snap = SessionSnapshot {
            id: SessionId::new("s"),
            project_id: Some(ProjectId::new("p")),
            title: None,
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Ask,
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 4,
            messages: vec![ok_call, ok_res, err_call, err_res],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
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
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Auto,
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 4,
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
            resolved_prompts: vec![],
            classifier_decisions: BTreeMap::from([(c1.clone(), true)]),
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
}
