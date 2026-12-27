use crate::checkpoint::TurnCheckpointRecorder;
use crate::compaction::{SUMMARY_PREFIX, estimate_tokens};
use crate::extensions::ExtensionRegistry;
use crate::instructions::{InstructionCache, InstructionRefresh};
use crate::permission::PermissionEngine;
use async_trait::async_trait;
use kith_protocol::command::QueuedKind;
use kith_protocol::config::Config;
use kith_protocol::event::{TodoItem, Usage};
use kith_protocol::ids::{EntryId, ProjectId, SessionId, ToolCallId};
use kith_protocol::message::{ContentBlock, Message, Role, ToolResultStatus};
use kith_tools::{ReadTracker, ShellJobs, TodoStore};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

/// In-memory working state of one session (what the loop mutates). Persistence is append-only via
/// [`SessionStore`]; the in-memory `messages` is the *active branch*, post-compaction.
pub struct SessionState {
    pub id: SessionId,
    /// Project associated with this session, when persisted by the owner service.
    pub project_id: Option<ProjectId>,
    /// Owner settings captured when the session was created.
    pub config: Config,
    pub parent: Option<SessionId>,
    /// 0 = top-level session; >0 = subagent.
    pub depth: u8,
    /// Name of the subagent spec when `depth > 0` (for attributing approval prompts).
    pub subagent: Option<String>,
    pub cwd: PathBuf,
    /// Canonical project root used by file tools for path boundaries.
    pub project_root: Option<PathBuf>,
    /// Optional `$KITH_HOME` directory used to discover global skills, agents, and commands (K-141).
    pub kith_home: Option<PathBuf>,
    /// User home directory whose compat skill dirs (`~/.claude/skills`, `~/.agents/skills`) are scanned.
    pub user_home: Option<PathBuf>,
    /// Skills directories contributed by the active plugin snapshot for the next turn.
    pub plugin_skill_dirs: Vec<(PathBuf, String)>,
    /// Global and project skill toggle overrides loaded by the daemon before each turn.
    pub skill_global_overrides: std::collections::BTreeMap<String, bool>,
    pub skill_project_overrides: std::collections::BTreeMap<String, bool>,
    /// Session that owns usage records for this run (a subagent bills its parent).
    pub usage_session_id: Option<SessionId>,
    /// Project instruction files (`AGENTS.md` / `CLAUDE.md`) cached by content hash (K-072).
    pub instructions: InstructionCache,
    /// Discovered skills, custom subagents, and slash commands for this session (K-141).
    pub extensions: Arc<RwLock<ExtensionRegistry>>,
    /// Rendered `# Available Skills` index injected into the system prompt (metadata only).
    pub skills_block: String,
    /// Rendered memory block recalled from the active memory plugin for the system prompt (K-067).
    pub memory_block: String,
    /// Tracks files read (or created) in this session to enforce read-before-write.
    pub read_tracker: ReadTracker,
    /// In-session task checklist updated by `todo` (K-065).
    pub todo_list: TodoStore,
    /// Background shell jobs of this session (K-179). Shared across turns; dropped (stopping
    /// still-running jobs) when the last handle goes away.
    pub shell_jobs: ShellJobs,
    /// Output file that receives shell job output evicted from the in-memory window.
    pub shell_output_file: Option<PathBuf>,
    pub messages: Vec<Message>,
    /// Tip entry id of the active branch in [`SessionStore`], if persisted.
    pub leaf: Option<EntryId>,
    pub permissions: PermissionEngine,
    pub(crate) classifier_rejections: u8,
    pub turn: u32,
    /// Number of model steps completed during the most recent turn.
    pub last_turn_steps: u32,
    /// Provider-reported usage for the in-progress turn (reset at `run_turn`).
    pub turn_usage: Usage,
    pub turn_model_ms: u64,
    pub turn_output_tokens: Option<u64>,
    pub turn_model_calls: u32,
    pub turn_prompt_entry: Option<EntryId>,
    /// Provider-reported usage across the whole session, including subagents folded back in.
    pub session_usage: Usage,
    /// `(input_tokens, covered_messages)` from the most recent provider response (L8).
    pub last_input_tokens: Option<(u64, usize)>,
    pub turn_cost_usd: f64,
    pub session_cost_usd: f64,
    /// In-progress per-turn file checkpoint recorder (shared with subagents spawned during the turn).
    pub(crate) active_checkpoint: Option<Arc<Mutex<TurnCheckpointRecorder>>>,
    pub(crate) next_id: u64,
}

impl SessionState {
    pub fn new(id: impl Into<String>, cwd: impl Into<PathBuf>, permissions: PermissionEngine) -> Self {
        Self {
            id: SessionId::new(id),
            project_id: None,
            config: Config::default(),
            parent: None,
            depth: 0,
            subagent: None,
            cwd: cwd.into(),
            project_root: None,
            kith_home: None,
            user_home: None,
            plugin_skill_dirs: Vec::new(),
            skill_global_overrides: std::collections::BTreeMap::new(),
            skill_project_overrides: std::collections::BTreeMap::new(),
            usage_session_id: None,
            instructions: InstructionCache::default(),
            extensions: Arc::new(RwLock::new(ExtensionRegistry::default())),
            skills_block: String::new(),
            memory_block: String::new(),
            read_tracker: ReadTracker::new(),
            todo_list: TodoStore::new(),
            shell_jobs: ShellJobs::new(),
            shell_output_file: None,
            messages: Vec::new(),
            leaf: None,
            permissions,
            classifier_rejections: 0,
            turn: 0,
            last_turn_steps: 0,
            turn_usage: Usage::default(),
            turn_model_ms: 0,
            turn_output_tokens: Some(0),
            turn_model_calls: 0,
            turn_prompt_entry: None,
            session_usage: Usage::default(),
            last_input_tokens: None,
            turn_cost_usd: 0.0,
            session_cost_usd: 0.0,
            active_checkpoint: None,
            next_id: 0,
        }
    }

    pub(crate) fn fresh_id(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("{prefix}-{}-{}", self.id, self.next_id)
    }

    /// Raise the internal id counter to at least `min_next` so a resumed session does not reuse
    /// previously persisted entry, item, or permission request ids.
    pub fn advance_id_counter(&mut self, min_next: u64) {
        if self.next_id < min_next {
            self.next_id = min_next;
        }
    }

    pub fn refresh_instructions(&mut self) -> InstructionRefresh {
        if self.project_id.is_none() && self.kith_home.is_some() {
            self.instructions = Default::default();
            return Default::default();
        }
        self.instructions.refresh(&self.cwd)
    }

    /// Re-discover skills, custom subagents, and slash commands from `kith_home` and the project
    /// root, updating the compact system-prompt skills index (K-141).
    pub fn refresh_extensions(&mut self) {
        let project_root =
            self.project_root.as_deref().or_else(|| self.kith_home.is_none().then_some(self.cwd.as_path()));
        let reg = ExtensionRegistry::discover_with_plugin_skills(
            self.kith_home.as_deref(),
            self.user_home.as_deref(),
            project_root,
            &self.plugin_skill_dirs,
        );
        let mut reg = reg;
        reg.retain_skills(|name| {
            self.skill_project_overrides
                .get(name)
                .copied()
                .or_else(|| self.skill_global_overrides.get(name).copied())
                .unwrap_or(true)
        });
        self.skills_block = reg.render_skills_block();
        *self.extensions.write().unwrap_or_else(std::sync::PoisonError::into_inner) = reg;
    }

    /// Current context size in tokens: last provider-reported `input_tokens` plus an estimate of
    /// messages appended since that request, falling back to full-history estimation when no
    /// provider usage is anchored (L8).
    pub fn estimated_context_tokens(&self) -> u64 {
        match self.last_input_tokens {
            Some((base, covered)) if covered <= self.messages.len() => {
                base.saturating_add(estimate_tokens(&self.messages[covered..]))
            }
            _ => estimate_tokens(&self.messages),
        }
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

/// Metadata required to persist a subagent child session row before writing its entries.
#[derive(Debug, Clone)]
pub struct ChildSessionMeta<'a> {
    pub child_id: &'a SessionId,
    pub parent_id: &'a SessionId,
    pub project_id: Option<&'a ProjectId>,
    pub subagent: &'a str,
    pub cwd: &'a std::path::Path,
    pub model: &'a str,
    pub mode: kith_protocol::permission::PermissionMode,
}

/// Persisted state of a subagent child session, loaded to resume it (K-090).
#[derive(Debug, Clone)]
pub struct StoredChildSession {
    pub id: SessionId,
    pub parent_id: SessionId,
    pub project_id: Option<ProjectId>,
    pub subagent: String,
    pub cwd: std::path::PathBuf,
    pub model: Option<String>,
    pub mode: kith_protocol::permission::PermissionMode,
    /// Active-branch messages rebuilt from the child's leaf entry.
    pub messages: Vec<Message>,
    pub leaf: Option<EntryId>,
    /// Last allocated id counter floor derived from the persisted event seq.
    pub id_floor: u64,
}

#[async_trait]
pub trait SessionStore: Send + Sync {
    /// Stores without a rule repository leave in-memory rules untouched.
    async fn permission_rules(
        &self,
        _project: Option<&ProjectId>,
        _parent: &SessionId,
        _session: &SessionId,
    ) -> Result<Option<Vec<crate::permission::Rule>>, String> {
        Ok(None)
    }

    async fn append(&self, session: &SessionId, entry: Entry) -> Result<(), String>;
    /// Walk from `leaf` to the root and rebuild the active-branch message list (honouring compactions).
    async fn load_branch(&self, session: &SessionId, leaf: &EntryId) -> Result<Vec<Message>, String>;
    /// Append one model response to the usage ledger.
    async fn record_usage(
        &self,
        project: Option<&ProjectId>,
        session: &SessionId,
        model: &str,
        usage: &Usage,
        cost_usd: f64,
        now: i64,
    ) -> Result<(), String>;
    /// Ensure a subagent child session row exists before appending child entries (docs §5).
    async fn ensure_child_session(&self, _meta: ChildSessionMeta<'_>) -> Result<(), String> {
        Ok(())
    }

    /// Load a persisted subagent child session and its active-branch messages so a later `task`
    /// call can resume it (K-090). Returns `Ok(None)` when no such child session exists.
    async fn load_child_session(&self, _child: &SessionId) -> Result<Option<StoredChildSession>, String> {
        Ok(None)
    }
}

pub use kith_protocol::command::QueuedMessage;

/// Persistent per-session input queues for `steer` (drain all) and `follow_up` (one per turn) (L4).
#[async_trait]
pub trait MessageQueue: Send + Sync {
    async fn enqueue_with_images(
        &self,
        session: &SessionId,
        kind: QueuedKind,
        text: String,
        images: Vec<kith_protocol::message::ImageAttachment>,
    ) -> Result<i64, String>;

    async fn enqueue(&self, session: &SessionId, kind: QueuedKind, text: String) -> Result<i64, String> {
        self.enqueue_with_images(session, kind, text, Vec::new()).await
    }

    /// Atomically pop all queued `steer` messages in FIFO order.
    async fn drain_steer(&self, session: &SessionId) -> Result<Vec<QueuedMessage>, String>;
    /// Atomically pop the oldest queued `follow_up` message.
    async fn pop_follow_up(&self, session: &SessionId) -> Result<Option<QueuedMessage>, String>;
    /// Inspect pending messages without consuming them.
    async fn list_queued(&self, session: &SessionId) -> Result<Vec<QueuedMessage>, String>;
}

/// In-memory [`MessageQueue`] for unit tests.
#[derive(Default)]
pub struct MemoryMessageQueue {
    inner: Mutex<MemoryQueueInner>,
}

#[derive(Default)]
struct MemoryQueueInner {
    next_id: i64,
    by_session: HashMap<SessionId, VecDeque<QueuedMessage>>,
}

#[async_trait]
impl MessageQueue for MemoryMessageQueue {
    async fn enqueue_with_images(
        &self,
        session: &SessionId,
        kind: QueuedKind,
        text: String,
        images: Vec<kith_protocol::message::ImageAttachment>,
    ) -> Result<i64, String> {
        let mut g = self.inner.lock().map_err(|_| "queue lock poisoned".to_string())?;
        g.next_id += 1;
        let id = g.next_id;
        g.by_session.entry(session.clone()).or_default().push_back(QueuedMessage { id, kind, text, images });
        Ok(id)
    }

    async fn drain_steer(&self, session: &SessionId) -> Result<Vec<QueuedMessage>, String> {
        let mut g = self.inner.lock().map_err(|_| "queue lock poisoned".to_string())?;
        let Some(q) = g.by_session.get_mut(session) else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        let mut keep = VecDeque::with_capacity(q.len());
        while let Some(item) = q.pop_front() {
            if item.kind == QueuedKind::Steer {
                out.push(item);
            } else {
                keep.push_back(item);
            }
        }
        *q = keep;
        Ok(out)
    }

    async fn pop_follow_up(&self, session: &SessionId) -> Result<Option<QueuedMessage>, String> {
        let mut g = self.inner.lock().map_err(|_| "queue lock poisoned".to_string())?;
        let Some(q) = g.by_session.get_mut(session) else {
            return Ok(None);
        };
        if let Some(pos) = q.iter().position(|m| m.kind == QueuedKind::FollowUp) {
            return Ok(q.remove(pos));
        }
        Ok(None)
    }

    async fn list_queued(&self, session: &SessionId) -> Result<Vec<QueuedMessage>, String> {
        let g = self.inner.lock().map_err(|_| "queue lock poisoned".to_string())?;
        Ok(g.by_session.get(session).map(|q| q.iter().cloned().collect()).unwrap_or_default())
    }
}

/// Rebuild the active-branch model messages from a root-to-leaf entry slice.
///
/// When one or more [`EntryKind::Compaction`] entries appear on the branch, the most recent
/// compaction replaces all messages prior to its `first_kept` entry with a summary user message.
pub fn rebuild_branch(path: &[Entry]) -> Result<Vec<Message>, String> {
    let timed: Vec<(Entry, i64)> = path.iter().map(|entry| (entry.clone(), 0)).collect();
    rebuild_branch_timed(&timed).map(|(messages, _)| messages)
}

/// Rebuild the active-branch model messages alongside their entry timestamps (Unix milliseconds).
///
/// The returned vectors always have the same length: compaction summaries keep the compaction
/// entry timestamp, merged consecutive tool-result messages keep the first merged timestamp, and
/// synthetic interrupted tool-result messages inherit their preceding assistant message timestamp.
pub fn rebuild_branch_timed(path: &[(Entry, i64)]) -> Result<(Vec<Message>, Vec<i64>), String> {
    let last_compaction = path.iter().enumerate().rev().find_map(|(idx, (e, _))| match &e.kind {
        EntryKind::Compaction { summary, first_kept } => Some((idx, summary, first_kept)),
        _ => None,
    });

    let mut out = Vec::new();
    let mut timestamps = Vec::new();
    match last_compaction {
        Some((compact_idx, summary, first_kept)) => {
            out.push(Message::user_text(format!("{SUMMARY_PREFIX}{summary}")));
            timestamps.push(path[compact_idx].1);
            if *first_kept != path[compact_idx].0.id {
                let kept_start = path[..compact_idx]
                    .iter()
                    .position(|(e, _)| e.id == *first_kept)
                    .ok_or_else(|| format!("compaction first_kept entry `{first_kept}` not found on branch"))?;
                for (entry, ts) in &path[kept_start..compact_idx] {
                    if let EntryKind::Message(m) = &entry.kind {
                        out.push(m.clone());
                        timestamps.push(*ts);
                    }
                }
            }
            for (entry, ts) in &path[compact_idx + 1..] {
                if let EntryKind::Message(m) = &entry.kind {
                    out.push(m.clone());
                    timestamps.push(*ts);
                }
            }
        }
        None => {
            for (entry, ts) in path {
                if let EntryKind::Message(m) = &entry.kind {
                    out.push(m.clone());
                    timestamps.push(*ts);
                }
            }
        }
    }
    let (mut messages, mut timestamps) = merge_tool_results_timed(out, timestamps);
    repair_dangling_tool_uses_timed(&mut messages, &mut timestamps);
    Ok((messages, timestamps))
}

/// Synthetic tool result content inserted when a turn ended or crashed before a `tool_use`
/// received a matching `tool_result` (L9).
pub const INTERRUPTED_TOOL_RESULT: &str = "interrupted";

/// Ensure every assistant `ToolUse` block in `messages` has a matching `ToolResult` block in the
/// immediately following user message, ordered to match the assistant's `ToolUse` order.
///
/// Missing results are filled with an error `ToolResult` whose content is
/// [`INTERRUPTED_TOOL_RESULT`]. Returns the number of synthetic results inserted.
pub fn repair_dangling_tool_uses(messages: &mut Vec<Message>) -> usize {
    let mut timestamps = vec![0; messages.len()];
    repair_dangling_tool_uses_timed(messages, &mut timestamps)
}

fn repair_dangling_tool_uses_timed(messages: &mut Vec<Message>, timestamps: &mut Vec<i64>) -> usize {
    let mut repaired = 0usize;
    let mut i = 0usize;
    while i < messages.len() {
        let use_ids: Vec<ToolCallId> = if messages[i].role == Role::Assistant {
            messages[i]
                .content
                .iter()
                .filter_map(|b| match b {
                    ContentBlock::ToolUse { id, .. } => Some(id.clone()),
                    _ => None,
                })
                .collect()
        } else {
            Vec::new()
        };
        if use_ids.is_empty() {
            i += 1;
            continue;
        }

        let next_is_tool_results = messages.get(i + 1).is_some_and(|m| {
            m.role == Role::User && m.content.iter().any(|b| matches!(b, ContentBlock::ToolResult { .. }))
        });

        if next_is_tool_results {
            let next = &mut messages[i + 1];
            let mut remaining: Vec<Option<ContentBlock>> =
                std::mem::take(&mut next.content).into_iter().map(Some).collect();
            let mut ordered = Vec::with_capacity(use_ids.len().max(remaining.len()));
            for wanted in &use_ids {
                if let Some(block) = remaining
                    .iter_mut()
                    .find(|slot| {
                        matches!(slot, Some(ContentBlock::ToolResult { tool_use_id, .. }) if tool_use_id == wanted)
                    })
                    .and_then(Option::take)
                {
                    ordered.push(block);
                } else {
                    repaired += 1;
                    ordered.push(ContentBlock::tool_result(
                        wanted.clone(),
                        INTERRUPTED_TOOL_RESULT,
                        ToolResultStatus::Interrupted,
                    ));
                }
            }
            for extra in remaining.into_iter().flatten() {
                ordered.push(extra);
            }
            next.content = ordered;
        } else {
            let content = use_ids
                .into_iter()
                .map(|tool_use_id| {
                    repaired += 1;
                    ContentBlock::tool_result(tool_use_id, INTERRUPTED_TOOL_RESULT, ToolResultStatus::Interrupted)
                })
                .collect();
            let ts = timestamps.get(i).copied().unwrap_or(0);
            messages.insert(i + 1, Message { role: Role::User, content });
            timestamps.insert((i + 1).min(timestamps.len()), ts);
        }
        i += 2;
    }
    repaired
}

fn is_tool_result_only_user(msg: &Message) -> bool {
    msg.role == Role::User
        && !msg.content.is_empty()
        && msg.content.iter().all(|b| matches!(b, ContentBlock::ToolResult { .. }))
}

/// Merge consecutive tool-result-only user messages into a single user message ordered to match
/// the preceding assistant message's `tool_use` blocks (L9).
pub fn merge_tool_results(messages: Vec<Message>) -> Vec<Message> {
    let timestamps = vec![0; messages.len()];
    merge_tool_results_timed(messages, timestamps).0
}

fn merge_tool_results_timed(messages: Vec<Message>, timestamps: Vec<i64>) -> (Vec<Message>, Vec<i64>) {
    let mut out: Vec<Message> = Vec::with_capacity(messages.len());
    let mut out_ts: Vec<i64> = Vec::with_capacity(timestamps.len());
    let mut ts_iter = timestamps.into_iter();
    let mut iter = messages.into_iter().map(|msg| (msg, ts_iter.next().unwrap_or(0))).peekable();

    while let Some((msg, msg_ts)) = iter.next() {
        if !is_tool_result_only_user(&msg) {
            out.push(msg);
            out_ts.push(msg_ts);
            continue;
        }
        let mut blocks = msg.content;
        while iter.peek().is_some_and(|(next, _)| is_tool_result_only_user(next)) {
            if let Some((next, _)) = iter.next() {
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
                if let Some(block) = remaining
                    .iter_mut()
                    .find(|slot| {
                        matches!(slot, Some(ContentBlock::ToolResult { tool_use_id, .. }) if tool_use_id == wanted)
                    })
                    .and_then(Option::take)
                {
                    ordered.push(block);
                }
            }
            for extra in remaining.into_iter().flatten() {
                ordered.push(extra);
            }
            blocks = ordered;
        }
        out.push(Message { role: Role::User, content: blocks });
        out_ts.push(msg_ts);
    }
    (out, out_ts)
}

/// Rebuild the latest valid todo checklist from committed session messages.
///
/// Only successful `todo` calls with `action: "write"` take effect; errored or unfinished writes
/// are ignored so a resumed session sees the same list `TodoTool` last accepted.
pub fn restore_todo_list(messages: &[Message]) -> Vec<TodoItem> {
    let mut pending: HashMap<ToolCallId, Vec<TodoItem>> = HashMap::new();
    let mut latest = Vec::new();
    for message in messages {
        for block in &message.content {
            match block {
                ContentBlock::ToolUse { id, name, input }
                    if name == "todo" && input.get("action").and_then(serde_json::Value::as_str) == Some("write") =>
                {
                    if let Some(raw_items) = input.get("items")
                        && let Ok(items) = serde_json::from_value::<Vec<TodoItem>>(raw_items.clone())
                    {
                        let cleaned = items
                            .into_iter()
                            .map(|item| TodoItem {
                                id: item.id.trim().to_owned(),
                                content: item.content.trim().to_owned(),
                                status: item.status,
                            })
                            .collect();
                        pending.insert(id.clone(), cleaned);
                    }
                }
                ContentBlock::ToolResult { tool_use_id, is_error, .. } => {
                    if let Some(items) = pending.remove(tool_use_id)
                        && !is_error
                    {
                        latest = items;
                    }
                }
                _ => {}
            }
        }
    }
    latest
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool_use(id: &str) -> ContentBlock {
        ContentBlock::ToolUse { id: ToolCallId::new(id), name: "read".into(), input: json!({"path": id}) }
    }

    fn tool_res(id: &str, content: &str, is_error: bool) -> ContentBlock {
        ContentBlock::tool_result(
            ToolCallId::new(id),
            content,
            if is_error { ToolResultStatus::Error } else { ToolResultStatus::Ok },
        )
    }

    fn interrupted_res(id: &str) -> ContentBlock {
        ContentBlock::tool_result(ToolCallId::new(id), INTERRUPTED_TOOL_RESULT, ToolResultStatus::Interrupted)
    }

    #[test]
    fn repair_inserts_interrupted_results_when_none_present() {
        let mut msgs = vec![Message::user_text("go"), Message::assistant(vec![tool_use("c1"), tool_use("c2")])];
        assert_eq!(repair_dangling_tool_uses(&mut msgs), 2);
        assert_eq!(msgs.len(), 3);
        assert_eq!(msgs[2], Message { role: Role::User, content: vec![interrupted_res("c1"), interrupted_res("c2")] });
        for block in &msgs[2].content {
            assert!(matches!(
                block,
                ContentBlock::ToolResult { status: ToolResultStatus::Interrupted, is_error: true, .. }
            ));
        }
    }

    #[test]
    fn repair_patches_partial_results_and_preserves_tool_use_order() {
        let mut msgs = vec![
            Message::user_text("go"),
            Message::assistant(vec![tool_use("c1"), tool_use("c2"), tool_use("c3")]),
            Message { role: Role::User, content: vec![tool_res("c2", "ok-2", false)] },
        ];
        assert_eq!(repair_dangling_tool_uses(&mut msgs), 2);
        assert_eq!(msgs.len(), 3);
        assert_eq!(msgs[2].content, vec![interrupted_res("c1"), tool_res("c2", "ok-2", false), interrupted_res("c3")]);
    }

    #[test]
    fn repair_inserts_before_subsequent_user_text_and_is_idempotent() {
        let mut msgs = vec![
            Message::user_text("first"),
            Message::assistant(vec![tool_use("c1")]),
            Message::user_text("next prompt"),
        ];
        assert_eq!(repair_dangling_tool_uses(&mut msgs), 1);
        assert_eq!(msgs.len(), 4);
        assert_eq!(msgs[2].content, vec![interrupted_res("c1")]);
        assert_eq!(msgs[3].text(), "next prompt");
        assert_eq!(repair_dangling_tool_uses(&mut msgs), 0);
    }

    #[test]
    fn restore_todo_list_takes_latest_successful_write_and_ignores_errors() {
        use kith_protocol::event::TodoStatus;

        let write_call = |id: &str, items: serde_json::Value| ContentBlock::ToolUse {
            id: ToolCallId::new(id),
            name: "todo".into(),
            input: json!({"action": "write", "items": items}),
        };
        let msgs = vec![
            Message::assistant(vec![write_call(
                "c1",
                json!([{"id": "1", "content": "Read", "status": "in_progress"}]),
            )]),
            Message { role: Role::User, content: vec![tool_res("c1", "[~] (1) Read", false)] },
            Message::assistant(vec![write_call(
                "c2",
                json!([
                    {"id": "1", "content": "Read", "status": "completed"},
                    {"id": "2", "content": "Patch", "status": "in_progress"}
                ]),
            )]),
            Message { role: Role::User, content: vec![tool_res("c2", "ok", false)] },
            Message::assistant(vec![write_call("c3", json!([{"id": "1", "content": "Dup", "status": "pending"}]))]),
            Message { role: Role::User, content: vec![tool_res("c3", "duplicate todo item id", true)] },
            Message::assistant(vec![ContentBlock::ToolUse {
                id: ToolCallId::new("c4"),
                name: "todo".into(),
                input: json!({"action": "read"}),
            }]),
            Message { role: Role::User, content: vec![tool_res("c4", "ok", false)] },
        ];

        let restored = restore_todo_list(&msgs);
        assert_eq!(restored.len(), 2);
        assert_eq!(restored[0], TodoItem { id: "1".into(), content: "Read".into(), status: TodoStatus::Completed });
        assert_eq!(restored[1], TodoItem { id: "2".into(), content: "Patch".into(), status: TodoStatus::InProgress });
    }

    #[test]
    fn rebuild_branch_timed_preserves_timestamps_across_compaction_merge_and_repair() {
        let path = vec![
            (Entry { id: EntryId::new("e1"), parent: None, kind: EntryKind::Message(Message::user_text("old")) }, 10),
            (
                Entry {
                    id: EntryId::new("e2"),
                    parent: Some(EntryId::new("e1")),
                    kind: EntryKind::Message(Message::assistant(vec![tool_use("c1"), tool_use("c2")])),
                },
                20,
            ),
            (
                Entry {
                    id: EntryId::new("e3"),
                    parent: Some(EntryId::new("e2")),
                    kind: EntryKind::Message(Message { role: Role::User, content: vec![tool_res("c2", "r2", false)] }),
                },
                30,
            ),
            (
                Entry {
                    id: EntryId::new("e4"),
                    parent: Some(EntryId::new("e3")),
                    kind: EntryKind::Message(Message { role: Role::User, content: vec![tool_res("c1", "r1", false)] }),
                },
                40,
            ),
            (
                Entry {
                    id: EntryId::new("e5"),
                    parent: Some(EntryId::new("e4")),
                    kind: EntryKind::Compaction { summary: "sum".into(), first_kept: EntryId::new("e2") },
                },
                50,
            ),
            (
                Entry {
                    id: EntryId::new("e6"),
                    parent: Some(EntryId::new("e5")),
                    kind: EntryKind::Message(Message::assistant(vec![tool_use("d1")])),
                },
                60,
            ),
            (
                Entry {
                    id: EntryId::new("e7"),
                    parent: Some(EntryId::new("e6")),
                    kind: EntryKind::Message(Message::user_text("next")),
                },
                70,
            ),
        ];

        let (messages, timestamps) = rebuild_branch_timed(&path).unwrap();
        assert_eq!(messages.len(), timestamps.len());
        // [compaction summary(50), assistant c1/c2(20), merged tool results(30), assistant d1(60), synthetic interrupted(60), user next(70)]
        assert_eq!(timestamps, vec![50, 20, 30, 60, 60, 70]);
        assert!(messages[0].text().starts_with(SUMMARY_PREFIX));
        assert_eq!(messages[2].content.len(), 2);
        assert_eq!(messages[4].content, vec![interrupted_res("d1")]);
        assert_eq!(messages[5].text(), "next");
    }
}
