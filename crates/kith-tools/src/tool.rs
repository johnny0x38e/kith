use async_trait::async_trait;
use kith_protocol::event::{TodoItem, UserQuestion};
use kith_protocol::ids::SessionId;
use kith_protocol::permission::Risk;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio_util::sync::CancellationToken;

/// Static description sent to the model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    /// `snake_case`, unique. Plugin tools are namespaced `plugin_id.tool` by the registry.
    pub name: String,
    pub description: String,
    /// JSON Schema for the input object.
    pub input_schema: Value,
    /// Tools that never mutate anything may run in parallel and in `plan` mode.
    pub read_only: bool,
}

/// What the permission engine needs to know about one concrete invocation.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionAssessment {
    /// Dotted action, e.g. `fs.read`, `fs.write`, `bash.exec`.
    pub action: String,
    /// Path / command / URL, used for rule matching.
    pub resource: String,
    /// Tool's own risk estimate; the permission engine may raise (never lower) it.
    pub risk: Risk,
    pub summary: String,
}

/// Tracks files read (or newly created) during a session to enforce read-before-write safety.
#[derive(Clone, Default)]
pub struct ReadTracker {
    paths: Arc<Mutex<HashSet<PathBuf>>>,
}

impl ReadTracker {
    pub fn new() -> Self {
        Self::default()
    }

    fn normalize(path: &Path) -> PathBuf {
        std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    }

    pub fn mark_read(&self, path: &Path) {
        if let Ok(mut guard) = self.paths.lock() {
            guard.insert(Self::normalize(path));
        }
    }

    pub fn has_read(&self, path: &Path) -> bool {
        self.paths.lock().map(|g| g.contains(&Self::normalize(path))).unwrap_or(false)
    }
}

/// Shared per-session task checklist maintained by [`crate::builtin::TodoTool`].
#[derive(Clone, Default)]
pub struct TodoStore {
    inner: Arc<Mutex<(u64, Vec<TodoItem>)>>,
}

impl TodoStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn version(&self) -> u64 {
        self.inner.lock().map(|g| g.0).unwrap_or(0)
    }

    pub fn snapshot(&self) -> Vec<TodoItem> {
        self.inner.lock().map(|g| g.1.clone()).unwrap_or_default()
    }

    pub fn replace(&self, items: Vec<TodoItem>) -> u64 {
        if let Ok(mut guard) = self.inner.lock() {
            guard.0 = guard.0.saturating_add(1);
            guard.1 = items;
            guard.0
        } else {
            0
        }
    }
}

/// Host bridge allowing [`crate::builtin::AskUserTool`] to pose an interactive question to the user
/// and wait for an answer (cancelable via `cancel`).
#[async_trait]
pub trait UserQuestionBroker: Send + Sync {
    async fn ask_user(&self, question: UserQuestion, cancel: &CancellationToken) -> Result<String, ToolError>;
}

#[derive(Clone)]
pub struct ToolContext {
    pub session_id: SessionId,
    /// Working directory of the session (tools resolve relative paths against it).
    pub cwd: PathBuf,
    pub cancel: CancellationToken,
    /// Per-session record of files that have been read, enforcing read-before-write.
    pub read_tracker: ReadTracker,
    /// Per-session task checklist updated by `todo`.
    pub todo_list: TodoStore,
    /// Optional interactive user-question bridge for `ask_user`.
    pub question_broker: Option<Arc<dyn UserQuestionBroker>>,
}

impl ToolContext {
    pub fn new(session_id: SessionId, cwd: PathBuf, cancel: CancellationToken) -> Self {
        Self {
            session_id,
            cwd,
            cancel,
            read_tracker: ReadTracker::new(),
            todo_list: TodoStore::new(),
            question_broker: None,
        }
    }

    pub fn with_read_tracker(mut self, tracker: ReadTracker) -> Self {
        self.read_tracker = tracker;
        self
    }

    pub fn with_todo_list(mut self, todo_list: TodoStore) -> Self {
        self.todo_list = todo_list;
        self
    }

    pub fn with_question_broker(mut self, broker: Arc<dyn UserQuestionBroker>) -> Self {
        self.question_broker = Some(broker);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    pub content: String,
    pub is_error: bool,
}

impl ToolOutput {
    pub fn ok(content: impl Into<String>) -> Self {
        Self { content: content.into(), is_error: false }
    }
    pub fn err(content: impl Into<String>) -> Self {
        Self { content: content.into(), is_error: true }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("cancelled")]
    Cancelled,
    #[error("not implemented: {0}")]
    NotImplemented(&'static str),
}

#[async_trait]
pub trait Tool: Send + Sync {
    fn spec(&self) -> ToolSpec;

    /// Pure, side-effect free classification of `input`; called *before* permission checks.
    fn assess(&self, input: &Value, ctx: &ToolContext) -> Result<ActionAssessment, ToolError>;

    /// Execute. Errors that the model can recover from should be `Ok(ToolOutput::err(..))`;
    /// `Err` is for infrastructure failures.
    async fn call(&self, input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError>;
}

pub(crate) fn str_field<'a>(input: &'a Value, key: &str) -> Result<&'a str, ToolError> {
    input
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::InvalidInput(format!("missing string field `{key}`")))
}

pub(crate) fn resolve(ctx: &ToolContext, p: &str) -> PathBuf {
    let p = PathBuf::from(p);
    if p.is_absolute() { p } else { ctx.cwd.join(p) }
}

static SPILL_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Persist full truncated tool output to a temp file and return its path.
pub(crate) fn spill_to_temp(prefix: &str, content: &str) -> std::io::Result<PathBuf> {
    let dir = std::env::temp_dir().join("kith-tool-output");
    std::fs::create_dir_all(&dir)?;
    let ts = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let seq = SPILL_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let path = dir.join(format!("{prefix}-{pid}-{ts}-{seq}.txt"));
    std::fs::write(&path, content)?;
    Ok(path)
}

/// Truncate `s` to at most `max_chars` Unicode scalar values, returning `(prefix, total_chars)`.
pub(crate) fn truncate_chars(s: &str, max_chars: usize) -> (&str, usize) {
    let mut total = 0usize;
    let mut cut_byte = None;
    for (idx, _) in s.char_indices() {
        if total == max_chars {
            cut_byte = Some(idx);
        }
        total += 1;
    }
    match cut_byte {
        Some(byte_idx) => (&s[..byte_idx], total),
        None => (s, total),
    }
}
