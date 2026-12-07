use crate::compaction::SUMMARY_PREFIX;
use crate::permission::PermissionEngine;
use async_trait::async_trait;
use kith_protocol::event::Usage;
use kith_protocol::ids::{EntryId, SessionId, ToolCallId};
use kith_protocol::message::{ContentBlock, Message, Role};
use kith_protocol::model::Principal;
use std::path::PathBuf;

/// In-memory working state of one session (what the loop mutates). Persistence is append-only via
/// [`SessionStore`]; the in-memory `messages` is the *active branch*, post-compaction.
pub struct SessionState {
    pub id: SessionId,
    pub parent: Option<SessionId>,
    /// 0 = top-level session; >0 = subagent.
    pub depth: u8,
    /// Name of the subagent spec when `depth > 0` (for attributing approval prompts).
    pub subagent: Option<String>,
    pub cwd: PathBuf,
    pub messages: Vec<Message>,
    /// Tip entry id of the active branch in [`SessionStore`], if persisted.
    pub leaf: Option<EntryId>,
    pub permissions: PermissionEngine,
    /// Who this session runs as (set by kithd). Needed for tool-call auditing; inherited by subagents.
    pub identity: Option<Principal>,
    pub turn: u32,
    /// Provider-reported usage for the in-progress turn (reset at `run_turn`).
    pub turn_usage: Usage,
    /// Provider-reported usage across the whole session, including subagents folded back in.
    pub session_usage: Usage,
    pub turn_cost_usd: f64,
    pub session_cost_usd: f64,
    pub(crate) next_id: u64,
}

impl SessionState {
    pub fn new(id: impl Into<String>, cwd: impl Into<PathBuf>, permissions: PermissionEngine) -> Self {
        Self {
            id: SessionId::new(id),
            parent: None,
            depth: 0,
            subagent: None,
            cwd: cwd.into(),
            messages: Vec::new(),
            leaf: None,
            permissions,
            identity: None,
            turn: 0,
            turn_usage: Usage::default(),
            session_usage: Usage::default(),
            turn_cost_usd: 0.0,
            session_cost_usd: 0.0,
            next_id: 0,
        }
    }

    pub(crate) fn fresh_id(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("{prefix}-{}-{}", self.id, self.next_id)
    }
}

/// One node of the session tree (Pi-style: id + parent_id, branching = moving the leaf pointer).
#[derive(Debug, Clone)]
pub struct Entry {
    pub id: EntryId,
    pub parent: Option<EntryId>,
    pub kind: EntryKind,
}

#[derive(Debug, Clone)]
pub enum EntryKind {
    Message(Message),
    /// Replaces older messages in model context; originals stay in the tree.
    Compaction {
        summary: String,
        first_kept: EntryId,
    },
    ModeChange(kith_protocol::permission::PermissionMode),
}

#[async_trait]
pub trait SessionStore: Send + Sync {
    async fn append(&self, session: &SessionId, entry: Entry) -> Result<(), String>;
    /// Walk from `leaf` to the root and rebuild the active-branch message list (honouring compactions).
    async fn load_branch(&self, session: &SessionId, leaf: &EntryId) -> Result<Vec<Message>, String>;
}

/// Rebuild the active-branch model messages from a root-to-leaf entry slice.
///
/// When one or more [`EntryKind::Compaction`] entries appear on the branch, the most recent
/// compaction replaces all messages prior to its `first_kept` entry with a summary user message.
pub fn rebuild_branch(path: &[Entry]) -> Result<Vec<Message>, String> {
    let last_compaction = path.iter().enumerate().rev().find_map(|(idx, e)| match &e.kind {
        EntryKind::Compaction { summary, first_kept } => Some((idx, summary, first_kept)),
        _ => None,
    });

    let mut out = Vec::new();
    match last_compaction {
        Some((compact_idx, summary, first_kept)) => {
            out.push(Message::user_text(format!("{SUMMARY_PREFIX}{summary}")));
            if *first_kept != path[compact_idx].id {
                let kept_start = path[..compact_idx]
                    .iter()
                    .position(|e| e.id == *first_kept)
                    .ok_or_else(|| format!("compaction first_kept entry `{first_kept}` not found on branch"))?;
                for entry in &path[kept_start..compact_idx] {
                    if let EntryKind::Message(m) = &entry.kind {
                        out.push(m.clone());
                    }
                }
            }
            for entry in &path[compact_idx + 1..] {
                if let EntryKind::Message(m) = &entry.kind {
                    out.push(m.clone());
                }
            }
        }
        None => {
            for entry in path {
                if let EntryKind::Message(m) = &entry.kind {
                    out.push(m.clone());
                }
            }
        }
    }
    Ok(merge_tool_results(out))
}

fn is_tool_result_only_user(msg: &Message) -> bool {
    msg.role == Role::User
        && !msg.content.is_empty()
        && msg.content.iter().all(|b| matches!(b, ContentBlock::ToolResult { .. }))
}

/// Merge consecutive tool-result-only user messages into a single user message ordered to match
/// the preceding assistant message's `tool_use` blocks (L9).
pub fn merge_tool_results(messages: Vec<Message>) -> Vec<Message> {
    let mut out: Vec<Message> = Vec::with_capacity(messages.len());
    let mut iter = messages.into_iter().peekable();

    while let Some(msg) = iter.next() {
        if !is_tool_result_only_user(&msg) {
            out.push(msg);
            continue;
        }
        let mut blocks = msg.content;
        while iter.peek().is_some_and(is_tool_result_only_user) {
            if let Some(next) = iter.next() {
                blocks.extend(next.content);
            }
        }
        let use_order: Vec<ToolCallId> = out
            .last()
            .filter(|m| m.role == Role::Assistant)
            .map(|m| {
                m.content
                    .iter()
                    .filter_map(|b| match b {
                        ContentBlock::ToolUse { id, .. } => Some(id.clone()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();

        if !use_order.is_empty() {
            let mut ordered = Vec::with_capacity(blocks.len());
            let mut remaining: Vec<Option<ContentBlock>> = blocks.into_iter().map(Some).collect();
            for wanted in &use_order {
                if let Some(slot) = remaining.iter_mut().find(
                    |slot| matches!(slot, Some(ContentBlock::ToolResult { tool_use_id, .. }) if tool_use_id == wanted),
                ) {
                    ordered.push(slot.take().unwrap());
                }
            }
            for extra in remaining.into_iter().flatten() {
                ordered.push(extra);
            }
            blocks = ordered;
        }
        out.push(Message { role: Role::User, content: blocks });
    }
    out
}
