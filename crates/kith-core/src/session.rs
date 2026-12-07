use crate::permission::PermissionEngine;
use async_trait::async_trait;
use kith_protocol::event::Usage;
use kith_protocol::ids::{EntryId, SessionId};
use kith_protocol::message::Message;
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
