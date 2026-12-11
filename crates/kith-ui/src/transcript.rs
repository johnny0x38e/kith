//! Pure session view: snapshots replace history, live events append, a resync does not duplicate.
//!
//! The desktop window is the only caller, and it is behind the `gpui` feature. This module stays
//! in the default build so `just test` covers reconnect behavior.
#![cfg_attr(not(feature = "gpui"), allow(dead_code))]

use kith_client::{EntrySummary, SessionSnapshot};
use kith_protocol::event::{AgentEvent, EventEnvelope, ItemDelta, ItemDone, ItemStart, TodoItem, UserQuestion};
use kith_protocol::ids::ToolCallId;
use kith_protocol::message::{ContentBlock, Message, Role};
use kith_protocol::permission::PermissionRequest;

#[derive(Debug, Clone)]
pub(super) struct ToolLine {
    pub id: ToolCallId,
    pub name: String,
    pub detail: String,
    pub input: serde_json::Value,
    /// Original file content captured before a `write` call mutates disk, when readable locally.
    pub before: Option<String>,
    pub output: Option<String>,
    pub expanded: bool,
    pub error: bool,
}

#[derive(Debug, Default)]
pub(super) struct Transcript {
    pub messages: Vec<Message>,
    pub entries: Vec<EntrySummary>,
    pub draft: String,
    pub pending: Vec<PermissionRequest>,
    pub pending_questions: Vec<UserQuestion>,
    pub tools: Vec<ToolLine>,
    pub todos: Vec<TodoItem>,
    pub last_seq: u64,
    pub notice: String,
}

impl Transcript {
    pub(super) fn apply_snapshot(&mut self, snap: &SessionSnapshot) {
        self.messages = snap.messages.clone();
        self.entries = snap.entries.clone();
        self.pending = snap.pending_permissions.clone();
        self.pending_questions = snap.pending_questions.clone();
        self.last_seq = snap.last_event_seq;
        self.draft.clear();
        self.tools.clear();
        self.todos.clear();
        for message in &snap.messages {
            self.record_tools(message);
        }
        self.notice.clear();
    }

    pub(super) fn apply_event(&mut self, env: &EventEnvelope) {
        if env.seq > 0 {
            self.last_seq = self.last_seq.max(env.seq);
        }
        match &env.event {
            AgentEvent::ItemDelta { delta: ItemDelta::Text { text }, .. } => self.draft.push_str(text),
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
                self.push_message(message);
                if !self.entries.iter().any(|existing| &existing.id == entry) {
                    let kind = match message.role {
                        Role::User => "user",
                        Role::Assistant => "assistant",
                    };
                    let preview: String =
                        message.text().split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect();
                    self.entries.push(EntrySummary { id: entry.clone(), kind: kind.to_owned(), preview });
                }
            }
            AgentEvent::ItemCompleted { item: ItemDone::ToolCall { tool_call_id, is_error, summary }, .. } => {
                if let Some(line) = self.tools.iter_mut().rev().find(|line| &line.id == tool_call_id) {
                    line.error = *is_error;
                    line.output.get_or_insert_with(|| summary.clone());
                }
            }
            AgentEvent::PermissionRequested { request } if !self.pending.iter().any(|p| p.id == request.id) => {
                self.pending.push(request.clone())
            }
            AgentEvent::PermissionResolved { request_id, .. } => self.pending.retain(|p| &p.id != request_id),
            AgentEvent::UserQuestionAsked { question }
                if !self.pending_questions.iter().any(|q| q.id == question.id) =>
            {
                self.pending_questions.push(question.clone())
            }
            AgentEvent::UserQuestionAnswered { question_id, .. } => {
                self.pending_questions.retain(|q| &q.id != question_id)
            }
            AgentEvent::TodoUpdated { items } => self.todos = items.clone(),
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
        self.tools.push(ToolLine {
            id: id.clone(),
            name: name.to_owned(),
            detail: brief_input(input),
            input: input.clone(),
            before: None,
            output: None,
            expanded: false,
            error: false,
        });
    }

    fn record_tools(&mut self, message: &Message) {
        for block in &message.content {
            match block {
                ContentBlock::ToolUse { id, name, input } => {
                    self.start_tool(id, name, input);
                    if name == "todo"
                        && input.get("action").and_then(|v| v.as_str()) == Some("write")
                        && let Some(raw_items) = input.get("items")
                        && let Ok(items) = serde_json::from_value::<Vec<TodoItem>>(raw_items.clone())
                    {
                        self.todos = items;
                    }
                }
                ContentBlock::ToolResult { tool_use_id, content, is_error } => {
                    if let Some(line) = self.tools.iter_mut().rev().find(|line| &line.id == tool_use_id) {
                        line.output = Some(content.clone());
                        line.error = *is_error;
                    }
                }
                _ => {}
            }
        }
    }

    fn push_message(&mut self, message: &Message) {
        self.record_tools(message);
        self.messages.push(message.clone());
        if message.role == Role::Assistant {
            self.draft.clear();
        }
    }
}

/// The view shows a typed line immediately. Drop it when the server echoes that same user text.
pub(super) fn take_outgoing(outgoing: &mut Vec<String>, message: &Message) {
    if message.role == Role::User && outgoing.first().is_some_and(|text| text == &message.text()) {
        outgoing.remove(0);
    }
}

fn brief_input(input: &serde_json::Value) -> String {
    let raw = input
        .get("command")
        .and_then(|value| value.as_str())
        .or_else(|| input.get("path").and_then(|value| value.as_str()))
        .map(str::to_string)
        .unwrap_or_else(|| input.to_string());
    raw.chars().take(80).collect()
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
    fn tool_details_match_after_resync() {
        let id = ToolCallId::new("call");
        let input = serde_json::json!({"command": "x".repeat(100)});
        let call = Message::assistant(vec![ContentBlock::ToolUse {
            id: id.clone(),
            name: "bash".into(),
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
                item: ItemStart::ToolCall { tool_call_id: id.clone(), name: "bash".into(), input: input.clone() },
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
            project_id: ProjectId::new("p"),
            title: None,
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Manual,
            work_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 2,
            messages: vec![call, result],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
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
            AgentEvent::PermissionResolved { request_id: second.id, allowed: false, by: ResolvedBy::Human },
        ));
        assert_eq!(transcript.pending, [first]);
    }

    #[test]
    fn echoed_user_text_drops_only_the_matching_outgoing_line() {
        let mut outgoing = vec!["hi".into(), "hi".into()];
        take_outgoing(&mut outgoing, &Message::user_text("hi"));
        assert_eq!(outgoing, vec!["hi".to_string()]);
        take_outgoing(&mut outgoing, &assistant("hi"));
        assert_eq!(outgoing, vec!["hi".to_string()]);
    }

    #[test]
    fn snapshot_replaces_history_and_drops_a_stale_draft() {
        let mut transcript = Transcript {
            draft: "partial".into(),
            tools: vec![ToolLine {
                id: ToolCallId::new("t"),
                name: "bash".into(),
                detail: String::new(),
                input: serde_json::Value::Null,
                before: None,
                output: None,
                expanded: false,
                error: false,
            }],
            last_seq: 4,
            ..Transcript::default()
        };
        let snap = SessionSnapshot {
            id: SessionId::new("s"),
            project_id: ProjectId::new("p"),
            title: None,
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Manual,
            work_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 9,
            messages: vec![Message::user_text("hi"), assistant("there")],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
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
            project_id: ProjectId::new("p"),
            title: None,
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Manual,
            work_mode: Default::default(),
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
            project_id: ProjectId::new("p"),
            title: None,
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Manual,
            work_mode: Default::default(),
            status: "running".into(),
            leaf_entry_id: None,
            last_event_seq: 4,
            messages: vec![],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![q1.clone()],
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
            project_id: ProjectId::new("p"),
            title: None,
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Manual,
            work_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: Some(EntryId::new("e1")),
            last_event_seq: 1,
            messages: vec![Message::user_text("hi")],
            entries: vec![EntrySummary { id: EntryId::new("e1"), kind: "user".into(), preview: "hi".into() }],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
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
        assert_eq!(transcript.entries.len(), 2);
        assert_eq!(transcript.entries[1].id, EntryId::new("e2"));
        assert_eq!(transcript.entries[1].kind, "assistant");
        assert_eq!(transcript.entries[1].preview, "hello back");
    }
}
