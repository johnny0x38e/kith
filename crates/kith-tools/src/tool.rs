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
    /// Dotted action, e.g. `fs.read`, `fs.write`, `shell.exec`.
    pub action: String,
    /// Path / command / URL, used for rule matching.
    pub resource: String,
    /// Tool's own risk estimate; the permission engine may raise (never lower) it.
    pub risk: Risk,
    pub summary: String,
}

impl ActionAssessment {
    pub fn protected_write(&self, ctx: &ToolContext) -> bool {
        let protected = |target: &str| {
            let path = if let Some(relative) = target.strip_prefix("~/")
                && let Some(home) = home_dir()
            {
                canonicalize_nearest(&home.join(relative))
            } else {
                resolve_canonical(ctx, target)
            };
            protected_target(ctx, &path)
        };
        match self.action.as_str() {
            "fs.write" => protected(&self.resource),
            "shell.exec" => {
                // Only static targets are knowable before starting an unsandboxed process.
                let analysis = crate::builtin::analyze_shell_command(&self.resource);
                shell_protected_write(&analysis, protected)
            }
            _ => false,
        }
    }
}

/// Whether a static write found in `analysis` targets a protected path.
///
/// PowerShell write cmdlets report their static targets in `write_redirects`; bash commands are
/// matched by program name and arguments.
fn shell_protected_write(analysis: &crate::builtin::CommandAnalysis, protected: impl Fn(&str) -> bool) -> bool {
    if analysis.write_redirects.iter().any(|redirect| !redirect.is_dynamic && protected(&redirect.target)) {
        return true;
    }
    analysis.subcommands.iter().any(|cmd| {
        let Some(program) = cmd.program.as_deref() else {
            return false;
        };
        let base = program.rsplit(['/', '\\']).next().unwrap_or(program);
        match base {
            "tee" | "touch" | "mkdir" | "rm" | "mv" | "rmdir" | "chmod" | "chown" | "truncate" => {
                cmd.args.iter().any(|arg| !arg.starts_with('-') && protected(arg))
            }
            "cp" | "install" | "ln" => cmd.args.last().is_some_and(|arg| protected(arg)),
            _ => false,
        }
    })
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

    /// Forget that `path` was read (e.g. after rewinding its contents to a checkpoint).
    pub fn clear_path(&self, path: &Path) {
        if let Ok(mut guard) = self.paths.lock() {
            guard.remove(&Self::normalize(path));
        }
    }

    /// Forget all read-file records (e.g. after rewinding the session branch).
    pub fn clear(&self) {
        if let Ok(mut guard) = self.paths.lock() {
            guard.clear();
        }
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
    /// Canonical project root used to judge reads and writes outside the project.
    pub project_root: PathBuf,
    pub cancel: CancellationToken,
    /// Per-session record of files that have been read, enforcing read-before-write.
    pub read_tracker: ReadTracker,
    /// Per-session task checklist updated by `todo`.
    pub todo_list: TodoStore,
    /// Optional interactive user-question bridge for `ask_user`.
    pub question_broker: Option<Arc<dyn UserQuestionBroker>>,
    /// OS sandbox for process tools. Off unless the session turns it on.
    pub sandbox: kith_sandbox::SandboxRuntime,
    /// Per-session background shell jobs (K-179). Shared across turns of one session.
    pub jobs: crate::jobs::ShellJobs,
}

impl ToolContext {
    pub fn new(session_id: SessionId, cwd: PathBuf, cancel: CancellationToken) -> Self {
        let project_root = cwd.canonicalize().unwrap_or_else(|_| cwd.clone());
        Self {
            session_id,
            cwd,
            project_root,
            cancel,
            read_tracker: ReadTracker::new(),
            todo_list: TodoStore::new(),
            question_broker: None,
            sandbox: kith_sandbox::SandboxRuntime::off(),
            jobs: crate::jobs::ShellJobs::new(),
        }
    }

    pub fn with_sandbox(mut self, sandbox: kith_sandbox::SandboxRuntime) -> Self {
        self.sandbox = sandbox;
        self
    }

    pub fn with_project_root(mut self, root: PathBuf) -> Self {
        self.project_root = root.canonicalize().unwrap_or(root);
        self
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

    pub fn with_jobs(mut self, jobs: crate::jobs::ShellJobs) -> Self {
        self.jobs = jobs;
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

/// Resolve a path and follow existing symlinks, including symlinked parents of new files.
pub fn resolve_canonical(ctx: &ToolContext, p: &str) -> PathBuf {
    canonicalize_nearest(&resolve(ctx, p))
}

fn canonicalize_nearest(path: &Path) -> PathBuf {
    if let Ok(canonical) = path.canonicalize() {
        return normalize_lexical(&canonical);
    }
    let mut missing = Vec::new();
    let mut current = path.to_path_buf();
    while let Some(parent) = current.parent() {
        if let Some(name) = current.file_name() {
            missing.push(name.to_os_string());
        }
        if let Ok(canonical) = parent.canonicalize() {
            let mut out = canonical;
            for part in missing.iter().rev() {
                out.push(part);
            }
            return normalize_lexical(&out);
        }
        current = parent.to_path_buf();
    }
    normalize_lexical(path)
}

fn normalize_lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
            Component::RootDir => out.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(part) => out.push(part),
        }
    }
    out
}

fn home_dir() -> Option<PathBuf> {
    std::env::home_dir().and_then(|home| home.canonicalize().ok().or(Some(home)))
}

pub fn is_protected_path(path: &Path) -> bool {
    protected_location(path, false)
}

fn workspace_file(ctx: &ToolContext, path: &Path) -> bool {
    path.starts_with(&ctx.project_root)
        && ctx.sandbox.kith_home.as_deref().is_some_and(|home| kith_sandbox::is_workspace(home, &ctx.project_root))
}

fn instance_private(ctx: &ToolContext, path: &Path) -> bool {
    ctx.sandbox
        .kith_home
        .as_deref()
        .is_some_and(|home| path.starts_with(home) || path.starts_with(canonicalize_nearest(&kith_paths::data(home))))
}

/// A recursive search approved for a parent must not implicitly search credentials or app data.
pub(crate) fn search_exclusions(ctx: &ToolContext, root: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = &ctx.sandbox.kith_home {
        dirs.push(kith_paths::credentials(home));
        dirs.push(kith_paths::data(home));
    }
    if let Some(profile) = home_dir() {
        dirs.push(profile.join(".kith/credentials"));
    }
    dirs.push(kith_paths::default_data_home());
    dirs.into_iter()
        .map(|path| canonicalize_nearest(&path))
        .filter(|path| path != root && path.starts_with(root))
        .collect()
}

fn protected_target(ctx: &ToolContext, path: &Path) -> bool {
    let workspace = workspace_file(ctx, path);
    protected_location(path, workspace) || (!workspace && instance_private(ctx, path))
}

fn protected_location(path: &Path, workspace: bool) -> bool {
    if path.components().any(|component| component.as_os_str() == ".git") {
        return true;
    }
    if let Some(home) = home_dir() {
        if path.starts_with(home.join(".ssh")) || (!workspace && path.starts_with(home.join(".kith"))) {
            return true;
        }
        if !workspace && path.starts_with(canonicalize_nearest(&kith_paths::default_data_home())) {
            return true;
        }
        if path.starts_with(home.join(".config").join("fish"))
            && path.file_name().is_some_and(|name| name == "config.fish")
        {
            return true;
        }
    }
    path.file_name().and_then(|name| name.to_str()).is_some_and(|name| {
        matches!(name, ".bashrc" | ".bash_profile" | ".bash_login" | ".zshrc" | ".zprofile" | ".zshenv" | ".profile")
    })
}

/// Returns `true` when `path` looks like an environment or credential/key file whose contents may
/// hold secrets (K-143). Template files such as `.env.example` are excluded.
pub(crate) fn is_sensitive_secret_file(ctx: &ToolContext, path: &Path) -> bool {
    let workspace = workspace_file(ctx, path);
    if !workspace && instance_private(ctx, path) {
        return true;
    }
    if let Some(home) = home_dir()
        && (path.starts_with(home.join(".ssh")) || (!workspace && path.starts_with(home.join(".kith"))))
    {
        return true;
    }
    if !workspace && path.starts_with(canonicalize_nearest(&kith_paths::default_data_home())) {
        return true;
    }
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    if lower == ".env" || lower.starts_with(".env.") {
        return !matches!(lower.as_str(), ".env.example" | ".env.sample" | ".env.template" | ".env.dist");
    }
    if matches!(
        lower.as_str(),
        "id_rsa"
            | "id_ed25519"
            | "id_ecdsa"
            | "id_dsa"
            | "api-keys.toml"
            | ".netrc"
            | ".npmrc"
            | ".pypirc"
            | ".pgpass"
            | "credentials.json"
            | "secrets.json"
            | "secrets.toml"
            | "secrets.yaml"
            | "secrets.yml"
    ) {
        return true;
    }
    if lower.starts_with("service-account") && lower.ends_with(".json") {
        return true;
    }
    path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| {
        matches!(ext.to_ascii_lowercase().as_str(), "pem" | "key" | "p12" | "pfx" | "jks" | "keystore")
    })
}

/// Reads and writes inside the project are R0/R1; sensitive secret-file reads and outside reads
/// or writes are R2; protected writes are R3 so they still require the owner under the permissive
/// modes.
pub(crate) fn fs_risk(ctx: &ToolContext, path: &Path, write: bool) -> Risk {
    let path = canonicalize_nearest(path);
    if write && protected_target(ctx, &path) {
        Risk::Critical
    } else if !path.starts_with(&ctx.project_root) || (!write && is_sensitive_secret_file(ctx, &path)) {
        Risk::Exec
    } else if write {
        Risk::LocalWrite
    } else {
        Risk::ReadOnly
    }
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

#[cfg(test)]
mod path_tests {
    use super::*;
    use kith_protocol::ids::SessionId;

    fn ctx(root: &Path) -> ToolContext {
        ToolContext::new(SessionId::new("s"), root.to_path_buf(), CancellationToken::new())
            .with_project_root(root.to_path_buf())
    }

    #[test]
    fn project_paths_are_read_only_or_local_writes_and_outside_paths_are_exec() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("project");
        let outside = temp.path().join("outside");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&outside).unwrap();
        let ctx = ctx(&root);
        assert_eq!(fs_risk(&ctx, &root.join("src/main.rs"), false), Risk::ReadOnly);
        assert_eq!(fs_risk(&ctx, &root.join("src/main.rs"), true), Risk::LocalWrite);
        let escaped = resolve_canonical(&ctx, "../outside/new.txt");
        assert_eq!(escaped, outside.canonicalize().unwrap().join("new.txt"));
        assert_eq!(fs_risk(&ctx, &escaped, false), Risk::Exec);
        assert_eq!(fs_risk(&ctx, &escaped, true), Risk::Exec);
    }

    #[test]
    fn custom_credentials_are_sensitive_even_inside_a_project() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().canonicalize().unwrap();
        let home = project.join("instance");
        let mut ctx = ctx(&project);
        ctx.sandbox.kith_home = Some(home.clone());
        for path in [home.join("credentials/oauth/future.json"), home.join("data/database/kith.db")] {
            assert_eq!(fs_risk(&ctx, &path, false), Risk::Exec);
            assert_eq!(fs_risk(&ctx, &path, true), Risk::Critical);
            assert!(search_exclusions(&ctx, &project).iter().any(|dir| path.starts_with(dir)));
            assert!(search_exclusions(&ctx, &path).is_empty());
        }
    }

    #[test]
    fn default_data_directory_is_private_without_an_instance_home() {
        let Some(profile) = home_dir() else {
            return;
        };
        let data = canonicalize_nearest(&kith_paths::default_data_home());
        let temp = tempfile::tempdir().unwrap();
        let ctx = ctx(temp.path());
        assert!(ctx.sandbox.kith_home.is_none());
        assert_eq!(fs_risk(&ctx, &profile.join(".kith/config.toml"), true), Risk::Critical);
        assert_eq!(fs_risk(&ctx, &data.join("database/kith.db"), false), Risk::Exec);
        assert_eq!(fs_risk(&ctx, &data.join("database/kith.db"), true), Risk::Critical);
        let Some(parent) = data.parent() else {
            return;
        };
        assert!(search_exclusions(&ctx, parent).contains(&data));
    }

    #[test]
    fn workspace_writes_do_not_grant_access_to_other_data() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().canonicalize().unwrap();
        let cwd = home.join("workspace");
        std::fs::create_dir_all(&cwd).unwrap();
        let mut ctx = ctx(&cwd);
        ctx.sandbox.kith_home = Some(home.clone());
        assert_eq!(fs_risk(&ctx, &cwd.join("report"), true), Risk::LocalWrite);
        for path in [cwd.join(".git/config"), home.join(kith_paths::TOKEN), home.join("projects/report")] {
            assert_eq!(fs_risk(&ctx, &path, true), Risk::Critical);
        }
    }

    #[test]
    fn protected_shell_outputs_are_not_confused_with_reads() {
        use crate::builtin::ShellTool;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(dir.path());
        let protected =
            |cmd: &str| ShellTool.assess(&serde_json::json!({"command":cmd}), &ctx).unwrap().protected_write(&ctx);
        assert!(protected("echo x > .git/config"));
        assert!(protected("touch .git/hooks/pre-commit"));
        assert!(!protected("cat .git/config"));
        assert!(!protected("echo x > ordinary.txt"));
    }

    #[test]
    fn protected_shell_write_detects_powershell_write_cmdlets() {
        use crate::builtin::{PowerShellVersion, analyze_powershell_command};
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".git/hooks")).unwrap();
        let ctx = ctx(dir.path());
        let is_protected = |target: &str| {
            let path = if let Some(relative) = target.strip_prefix("~/")
                && let Some(home) = home_dir()
            {
                canonicalize_nearest(&home.join(relative))
            } else {
                resolve_canonical(&ctx, target)
            };
            protected_target(&ctx, &path)
        };
        for version in [PowerShellVersion::WindowsPowerShell51, PowerShellVersion::PowerShell7] {
            let protected = |cmd: &str| shell_protected_write(&analyze_powershell_command(cmd, version), is_protected);
            assert!(protected("Set-Content -Path .git/hooks/pre-commit -Value x"));
            assert!(protected("Set-Content .git/config x"));
            assert!(protected("Add-Content .git/config x"));
            assert!(protected("Out-File .git/config"));
            assert!(protected("Remove-Item .git/config"));
            assert!(protected("Copy-Item a.txt .git/config"));
            assert!(protected("Move-Item a.txt .git/config"));
            assert!(protected("New-Item -ItemType File -Path .git/config"));
            assert!(protected("echo x > .git/config"));
            assert!(protected("Set-Content ~/.ssh/authorized_keys x"));
            assert!(!protected("Set-Content ordinary.txt hi"));
            assert!(!protected("Get-Content .git/config"));
            assert!(!protected("Set-Content -Path $target -Value x"));
        }
    }

    #[test]
    fn protected_writes_are_critical() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = ctx(temp.path());
        assert_eq!(fs_risk(&ctx, &temp.path().join(".git/hooks/pre-commit"), true), Risk::Critical);
        assert_eq!(fs_risk(&ctx, &temp.path().join(".zshrc"), true), Risk::Critical);
        if let Some(home) = home_dir() {
            assert_eq!(fs_risk(&ctx, &home.join(".ssh/id_rsa"), true), Risk::Critical);
            assert_eq!(fs_risk(&ctx, &home.join(".kith/config.toml"), true), Risk::Critical);
        }
    }

    #[test]
    fn file_tools_apply_the_path_risk() {
        use crate::builtin::{GlobTool, ReadTool, WriteTool};
        use serde_json::json;

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("project");
        let outside = temp.path().join("outside");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "secret").unwrap();
        let ctx = ctx(&root);
        assert_eq!(ReadTool.assess(&json!({"path": "src/main.rs"}), &ctx).unwrap().risk, Risk::ReadOnly);
        assert_eq!(
            ReadTool.assess(&json!({"path": outside.join("secret.txt").display().to_string()}), &ctx).unwrap().risk,
            Risk::Exec
        );
        assert_eq!(
            WriteTool.assess(&json!({"path": ".git/hooks/pre-commit", "content": "x"}), &ctx).unwrap().risk,
            Risk::Critical
        );
        assert_eq!(
            GlobTool.assess(&json!({"pattern": "*", "path": outside.display().to_string()}), &ctx).unwrap().risk,
            Risk::Exec
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_parents_cannot_hide_paths_outside_the_project() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("project");
        let outside = temp.path().join("outside");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
        let ctx = ctx(&root);
        let escaped = resolve_canonical(&ctx, "link/new.txt");
        assert_eq!(escaped, outside.canonicalize().unwrap().join("new.txt"));
        assert_eq!(fs_risk(&ctx, &escaped, true), Risk::Exec);
    }

    #[test]
    fn reading_env_and_key_files_prompts_while_templates_stay_read_only() {
        use crate::builtin::ReadTool;
        use serde_json::json;

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("project");
        std::fs::create_dir(&root).unwrap();
        let ctx = ctx(&root);

        for sensitive in [".env", ".env.local", "server.key", "cert.pem", "id_rsa", "secrets.toml", "credentials.json"]
        {
            let assessment = ReadTool.assess(&json!({"path": sensitive}), &ctx).unwrap();
            assert_eq!(assessment.risk, Risk::Exec, "{sensitive} should require approval");
            assert!(
                assessment.summary.contains("sensitive file"),
                "expected sensitive warning for {sensitive}, got: {}",
                assessment.summary
            );
        }

        for safe in [".env.example", ".env.sample", ".env.template", "src/main.rs"] {
            let assessment = ReadTool.assess(&json!({"path": safe}), &ctx).unwrap();
            assert_eq!(assessment.risk, Risk::ReadOnly, "{safe} should remain read-only");
        }
    }
}
