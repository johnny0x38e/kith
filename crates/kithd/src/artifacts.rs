//! Artifact collection and safe content reading for sessions (K-212).
//!
//! An artifact is a file newly created in this session that the owner would
//! view or take away: an image, audio/video file, PDF, Office document,
//! CSV/TSV table, archive, Markdown document, or HTML page created by `write`,
//! `shell`, or a plugin. Project code, config/data files (JSON, YAML, TOML),
//! plain `.txt`, unknown/extensionless files, and modifications to pre-existing
//! files stay in Changes and Files. If an already-collected artifact of this
//! session is regenerated or modified, its existing record is updated.

use ignore::WalkBuilder;
use kith_protocol::artifact::{Artifact, ArtifactKind, ArtifactSource};
use kith_protocol::event::{AgentEvent, ItemDone, ItemStart, ShellJob, ShellJobStatus};
use kith_protocol::ids::{ArtifactId, EntryId, ProjectId, SessionId, ToolCallId};
use kith_store::StoreHandle;
use kith_store::artifact_repo::{ArtifactRepository, NewArtifact};
use std::collections::{BTreeMap, HashMap};
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant, UNIX_EPOCH};

const MAX_WALK_ENTRIES: usize = 2_000;
/// Upper bound on directory entries visited by one workspace snapshot, so a large
/// ignored or untracked tree with few deliverables is not walked fully every time.
const MAX_WALK_VISITS: usize = 20_000;
const MAX_IGNORED_DIR_DEPTH: usize = 4;
const MAX_GIT_BYTES: usize = 4 * 1024 * 1024;
const MAX_GIT_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_ARTIFACTS_PER_TOOL: usize = 8;
pub const MAX_ARTIFACT_CONTENT_BYTES: u64 = 25 * 1024 * 1024;

const IGNORED_DIRS: &[&str] = &[
    ".git",
    ".kith",
    "target",
    "node_modules",
    ".next",
    ".nuxt",
    "__pycache__",
    ".cache",
    ".venv",
    "venv",
    "vendor",
    "build",
    "dist",
    "out",
    "coverage",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceStamp {
    pub size_bytes: u64,
    pub mtime_ms: u64,
    pub absolute_path: PathBuf,
    /// True when Git reports this file as an already-tracked file (e.g. modified
    /// or renamed) rather than an untracked, newly added, or ignored file.
    pub tracked_existing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactCandidate {
    pub kind: ArtifactKind,
    pub source: ArtifactSource,
    pub target: String,
    pub title: String,
    pub absolute_path: Option<String>,
    pub tool_call_id: Option<ToolCallId>,
    pub entry_id: Option<EntryId>,
    pub size_bytes: Option<u64>,
}

#[derive(Debug)]
enum PendingTool {
    Write { path: String, existed_before: bool },
    Diff { source: ArtifactSource, before: BTreeMap<String, WorkspaceStamp> },
}

pub struct ArtifactContext {
    pub cwd: PathBuf,
    pub project_root: Option<PathBuf>,
    pub home: Option<PathBuf>,
    pub project_id: Option<ProjectId>,
    pending: Mutex<HashMap<ToolCallId, PendingTool>>,
    pending_jobs: Mutex<HashMap<String, BTreeMap<String, WorkspaceStamp>>>,
    /// Canonical paths of artifacts already collected in this session, paired
    /// with the last recorded `(size_bytes, mtime_ms)` when known in memory.
    known_artifacts: Mutex<HashMap<PathBuf, Option<(u64, u64)>>>,
    /// `shell` calls that have started and not yet completed.
    active_shell_calls: Mutex<Vec<ToolCallId>>,
    /// Background job id to the `shell` call that started or promoted it.
    job_calls: Mutex<HashMap<String, ToolCallId>>,
}

impl ArtifactContext {
    pub fn new(
        cwd: PathBuf,
        project_root: Option<PathBuf>,
        home: Option<PathBuf>,
        project_id: Option<ProjectId>,
    ) -> Self {
        Self {
            cwd,
            project_root,
            home,
            project_id,
            pending: Mutex::new(HashMap::new()),
            pending_jobs: Mutex::new(HashMap::new()),
            known_artifacts: Mutex::new(HashMap::new()),
            active_shell_calls: Mutex::new(Vec::new()),
            job_calls: Mutex::new(HashMap::new()),
        }
    }

    /// Seed the context with artifact paths already stored for a resumed session
    /// so regenerating or modifying them updates their existing records.
    pub fn with_known_paths(self, paths: impl IntoIterator<Item = PathBuf>) -> Self {
        {
            let mut known = self.known_artifacts.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for path in paths {
                known.entry(canonical_or_original(&path)).or_insert(None);
            }
        }
        self
    }

    fn is_known_artifact(&self, canonical: &Path) -> bool {
        self.known_artifacts.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(canonical)
    }

    fn is_known_with_same_stamp(&self, canonical: &Path, stamp: &WorkspaceStamp) -> bool {
        self.known_artifacts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(canonical)
            .and_then(|s| *s)
            .is_some_and(|(size, mtime)| size == stamp.size_bytes && mtime == stamp.mtime_ms)
    }

    fn record_known(&self, canonical: PathBuf, stamp: Option<(u64, u64)>) {
        self.known_artifacts.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(canonical, stamp);
    }

    pub fn observe_started(&self, tool_call_id: &ToolCallId, name: &str, input: &serde_json::Value) {
        if name == "shell" {
            self.active_shell_calls
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(tool_call_id.clone());
        }
        let pending = if name == "write" || name == "edit" {
            input.get("path").and_then(serde_json::Value::as_str).map(|p| {
                let joined = if Path::new(p).is_absolute() { PathBuf::from(p) } else { self.cwd.join(p) };
                PendingTool::Write { path: p.to_owned(), existed_before: joined.exists() }
            })
        } else if name == "shell" {
            Some(PendingTool::Diff { source: ArtifactSource::Shell, before: snapshot_workspace(&self.cwd) })
        } else if !is_builtin_tool(name) {
            Some(PendingTool::Diff { source: ArtifactSource::Plugin, before: snapshot_workspace(&self.cwd) })
        } else {
            None
        };
        if let Some(entry) = pending {
            self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(tool_call_id.clone(), entry);
        }
    }

    pub fn observe_tool_completed(
        &self,
        tool_call_id: &ToolCallId,
        is_error: bool,
        _summary: &str,
    ) -> Vec<ArtifactCandidate> {
        self.active_shell_calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|id| id != tool_call_id);
        let Some(pending) = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(tool_call_id)
        else {
            return Vec::new();
        };
        if is_error {
            return Vec::new();
        }
        match pending {
            PendingTool::Write { path, existed_before } => {
                if !is_deliverable(Path::new(&path)) {
                    return Vec::new();
                }
                let Some((mut candidate, canonical, stamp)) = resolve_written_file_with_meta(
                    &self.cwd,
                    self.project_root.as_deref(),
                    self.home.as_deref(),
                    &path,
                    ArtifactSource::Write,
                ) else {
                    return Vec::new();
                };
                // Only newly created files become artifacts; overwriting or
                // editing a pre-existing file stays a routine change unless it
                // was already collected as an artifact in this session.
                if existed_before && !self.is_known_artifact(&canonical) {
                    return Vec::new();
                }
                self.record_known(canonical, Some((stamp.size_bytes, stamp.mtime_ms)));
                candidate.tool_call_id = Some(tool_call_id.clone());
                vec![candidate]
            }
            PendingTool::Diff { source, before } => self.collect_diff(&before, source, Some(tool_call_id)),
        }
    }

    pub fn observe_job_started(&self, job_id: &str) {
        // A job is registered while its `shell` call is still running, and shell
        // calls run exclusively, so the single active shell call owns the job.
        let owner = {
            let active = self.active_shell_calls.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if active.len() == 1 { active.first().cloned() } else { None }
        };
        if let Some(call) = owner {
            self.job_calls.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(job_id.to_owned(), call);
        }
        let before = snapshot_workspace(&self.cwd);
        self.pending_jobs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(job_id.to_owned(), before);
    }

    pub fn observe_job_finished(&self, job: &ShellJob) -> Vec<ArtifactCandidate> {
        let before = self.pending_jobs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&job.id);
        let call = self.job_calls.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&job.id);
        let Some(before) = before else {
            return Vec::new();
        };
        if job.status != ShellJobStatus::Completed {
            return Vec::new();
        }
        // Attribute the deliverables to the originating shell call so the
        // conversation result card can list them; without a known owner they
        // still appear in the Artifacts panels.
        self.collect_diff(&before, ArtifactSource::Shell, call.as_ref())
    }

    fn collect_diff(
        &self,
        before: &BTreeMap<String, WorkspaceStamp>,
        source: ArtifactSource,
        tool_call_id: Option<&ToolCallId>,
    ) -> Vec<ArtifactCandidate> {
        let after = snapshot_workspace(&self.cwd);
        let mut eligible: Vec<(String, WorkspaceStamp, ArtifactCandidate, PathBuf)> = Vec::new();
        for (rel, stamp) in &after {
            let changed = match before.get(rel) {
                None => true,
                Some(prev) => stamp.size_bytes != prev.size_bytes || stamp.mtime_ms != prev.mtime_ms,
            };
            if !changed || !is_deliverable(Path::new(rel)) {
                continue;
            }
            let Some((candidate, canonical)) = build_file_candidate_with_path(
                &self.cwd,
                self.project_root.as_deref(),
                self.home.as_deref(),
                &stamp.absolute_path,
                Some(rel.clone()),
                source,
            ) else {
                continue;
            };
            if self.is_known_artifact(&canonical) {
                // Skip if another tool already recorded this exact version
                // (e.g. a foreground write while a background job was running).
                if self.is_known_with_same_stamp(&canonical, stamp) {
                    continue;
                }
            } else if before.contains_key(rel) || stamp.tracked_existing {
                // Pre-existing file (either already present in `before` or a
                // previously clean Git-tracked file that became dirty).
                continue;
            }
            eligible.push((rel.clone(), stamp.clone(), candidate, canonical));
        }

        // Filter to eligible deliverables before sorting and capping so
        // non-deliverable changes never push real deliverables out of the cap.
        eligible.sort_by(|(rel_a, stamp_a, cand_a, _), (rel_b, stamp_b, cand_b, _)| {
            artifact_priority(cand_a.kind)
                .cmp(&artifact_priority(cand_b.kind))
                .then_with(|| stamp_b.mtime_ms.cmp(&stamp_a.mtime_ms))
                .then_with(|| rel_a.cmp(rel_b))
        });
        eligible.truncate(MAX_ARTIFACTS_PER_TOOL);

        let mut out = Vec::with_capacity(eligible.len());
        for (_, stamp, mut candidate, canonical) in eligible {
            self.record_known(canonical, Some((stamp.size_bytes, stamp.mtime_ms)));
            candidate.tool_call_id = tool_call_id.cloned();
            out.push(candidate);
        }
        out
    }

    pub fn observe_event(&self, event: &AgentEvent) -> Vec<ArtifactCandidate> {
        match event {
            AgentEvent::ItemStarted { item: ItemStart::ToolCall { tool_call_id, name, input }, .. } => {
                self.observe_started(tool_call_id, name, input);
                Vec::new()
            }
            AgentEvent::ItemCompleted { item: ItemDone::ToolCall { tool_call_id, status, summary, .. }, .. } => {
                self.observe_tool_completed(tool_call_id, status.is_error(), summary)
            }
            AgentEvent::ShellJobStarted { job } => {
                self.observe_job_started(&job.id);
                Vec::new()
            }
            AgentEvent::ShellJobFinished { job } => self.observe_job_finished(job),
            _ => Vec::new(),
        }
    }
}

pub fn is_builtin_tool(name: &str) -> bool {
    matches!(
        name,
        "read"
            | "write"
            | "edit"
            | "glob"
            | "grep"
            | "shell"
            | "shell_job"
            | "web_fetch"
            | "web_search"
            | "todo"
            | "ask_user"
            | "task"
            | "skill"
            | "plugin_load"
            | "memory.search"
            | "memory.list"
            | "memory.remember"
            | "memory.update"
            | "memory.forget"
    )
}

/// Upsert collected artifact candidates into SQLite and return the stored records.
pub async fn persist_candidates(
    store: &StoreHandle,
    session_id: &SessionId,
    project_id: Option<&ProjectId>,
    candidates: Vec<ArtifactCandidate>,
) -> Result<Vec<Artifact>, kith_store::StoreError> {
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    let sid = session_id.clone();
    let pid = project_id.cloned();
    let now = kith_core::audit::now_ms();
    store
        .call(move |s| {
            let repo = ArtifactRepository::new(&s.conn);
            let mut stored = Vec::with_capacity(candidates.len());
            for (idx, candidate) in candidates.into_iter().enumerate() {
                let ts = now.saturating_add(idx as i64);
                let item = NewArtifact {
                    id: ArtifactId::new(format!("art_{}", uuid::Uuid::new_v4().simple())),
                    session_id: sid.clone(),
                    project_id: pid.clone(),
                    kind: candidate.kind,
                    source: candidate.source,
                    target: candidate.target,
                    title: candidate.title,
                    absolute_path: candidate.absolute_path,
                    tool_call_id: candidate.tool_call_id,
                    entry_id: candidate.entry_id,
                    size_bytes: candidate.size_bytes,
                    created_at: ts,
                    updated_at: ts,
                };
                stored.push(repo.upsert(&item)?);
            }
            Ok(stored)
        })
        .await
}

/// Snapshot deliverable files in a Git repository (including gitignored output
/// directories while skipping build/cache and hidden directories), or walk a
/// non-Git workspace with the same exclusions.
pub fn snapshot_workspace(cwd: &Path) -> BTreeMap<String, WorkspaceStamp> {
    if !cwd.is_dir() {
        return BTreeMap::new();
    }
    if has_git_ancestor(cwd)
        && let Some(map) = snapshot_git_workspace(cwd)
    {
        return map;
    }
    snapshot_walk_workspace(cwd)
}

fn has_git_ancestor(cwd: &Path) -> bool {
    cwd.ancestors().any(|dir| dir.join(".git").exists())
}

fn snapshot_git_workspace(cwd: &Path) -> Option<BTreeMap<String, WorkspaceStamp>> {
    let prefix = run_git_raw(cwd, &["rev-parse", "--show-prefix"])
        .map(|bytes| String::from_utf8_lossy(&bytes).trim().replace('\\', "/"))
        .unwrap_or_default();
    let prefix = if prefix.is_empty() || prefix.ends_with('/') { prefix } else { format!("{prefix}/") };
    // `--untracked-files=normal --ignored=traditional` collapses untracked and
    // ignored directories to a single `dir/` entry, so build/cache trees like
    // `target/` and `node_modules/` are skipped without descending into them,
    // while non-ignored output directories (e.g. `reports/`) can be walked.
    let stdout = run_git_raw(
        cwd,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=normal",
            "--ignored=traditional",
            "--ignore-submodules=dirty",
            "--",
            ".",
        ],
    )?;
    let mut out = BTreeMap::new();
    let mut visits = 0usize;
    let prefix_dir = prefix.trim_end_matches('/');
    let mut parts = stdout.split(|&b| b == 0);
    while let Some(raw) = parts.next() {
        if out.len() >= MAX_WALK_ENTRIES {
            break;
        }
        if raw.len() < 4 || raw[2] != b' ' {
            continue;
        }
        let x = raw[0];
        let y = raw[1];
        if x == b'R' || x == b'C' || y == b'R' || y == b'C' {
            // Porcelain `-z` emits a second NUL-terminated source path for renames/copies.
            // Git only reports renames and copies in the index column (`X`), but check
            // the worktree column too so such an entry could never shift parsing.
            let _ = parts.next();
        }
        if x == b'D' || y == b'D' {
            continue;
        }
        let path_str = String::from_utf8_lossy(&raw[3..]).replace('\\', "/");
        // When cwd itself lies inside an untracked or ignored directory, Git
        // collapses that directory and reports cwd or one of its ancestors
        // (for example `?? newdir/sub/` or `!! ign/`), which does not sit below
        // the cwd prefix. Walk cwd itself in that case.
        if let Some(dir_rel) = path_str.strip_suffix('/')
            && !prefix.is_empty()
            && (dir_rel == prefix_dir || prefix.starts_with(&format!("{dir_rel}/")))
        {
            let below = prefix_dir.strip_prefix(dir_rel).unwrap_or_default().trim_start_matches('/');
            let reported_name = dir_rel.rsplit('/').next().unwrap_or(dir_rel);
            if reported_name.starts_with('.')
                || IGNORED_DIRS.contains(&reported_name)
                || (!below.is_empty() && path_has_hidden_or_ignored_segment(Path::new(below)))
            {
                continue;
            }
            walk_deliverables_into(cwd, cwd, MAX_IGNORED_DIR_DEPTH, &mut out, &mut visits);
            continue;
        }
        let rel = if !prefix.is_empty()
            && let Some(stripped) = path_str.strip_prefix(&prefix)
        {
            stripped.to_owned()
        } else if !prefix.is_empty() {
            continue;
        } else {
            path_str
        };
        if rel.is_empty() {
            continue;
        }
        if let Some(dir_rel) = rel.strip_suffix('/') {
            if dir_rel.is_empty() || path_has_hidden_or_ignored_segment(Path::new(dir_rel)) {
                continue;
            }
            walk_deliverables_into(cwd, &cwd.join(dir_rel), MAX_IGNORED_DIR_DEPTH, &mut out, &mut visits);
            continue;
        }
        if path_has_hidden_or_ignored_segment(Path::new(&rel)) || !is_deliverable(Path::new(&rel)) {
            continue;
        }
        let tracked_existing = !matches!((x, y), (b'?', b'?') | (b'!', b'!') | (b'A', _) | (b'C', _));
        let abs = cwd.join(&rel);
        if let Some(stamp) = file_stamp(&abs, tracked_existing) {
            out.insert(rel, stamp);
        }
    }
    Some(out)
}

fn walk_deliverables_into(
    cwd: &Path,
    dir: &Path,
    max_depth: usize,
    out: &mut BTreeMap<String, WorkspaceStamp>,
    visits: &mut usize,
) {
    let walker = WalkBuilder::new(dir)
        .max_depth(Some(max_depth))
        .standard_filters(false)
        .hidden(true)
        .filter_entry(|entry| {
            if entry.depth() == 0 {
                return true;
            }
            let name = entry.file_name().to_string_lossy();
            !name.starts_with('.') && !IGNORED_DIRS.contains(&name.as_ref())
        })
        .build();
    for entry in walker.flatten() {
        if out.len() >= MAX_WALK_ENTRIES || *visits >= MAX_WALK_VISITS {
            break;
        }
        *visits += 1;
        if !entry.file_type().is_some_and(|ft| ft.is_file()) {
            continue;
        }
        let path = entry.path();
        let Ok(rel) = path.strip_prefix(cwd) else { continue };
        if path_has_hidden_or_ignored_segment(rel) || !is_deliverable(path) {
            continue;
        }
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if rel_str.is_empty() {
            continue;
        }
        if let Some(stamp) = file_stamp(path, false) {
            out.insert(rel_str, stamp);
        }
    }
}

fn run_git_raw(cwd: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let mut command = Command::new("git");
    kith_paths::hide_console(&mut command);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            command.env_remove(key);
        }
    }
    let mut child = command
        .current_dir(kith_paths::strip_verbatim_prefix(cwd))
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args(["-c", "core.fsmonitor=false", "-c", "core.untrackedCache=false"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return None;
                }
                let mut buf = Vec::new();
                if let Some(mut stdout) = child.stdout.take() {
                    let _ = std::io::Read::take(&mut stdout, MAX_GIT_BYTES as u64).read_to_end(&mut buf);
                }
                return Some(buf);
            }
            Ok(None) if start.elapsed() > MAX_GIT_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(_) => return None,
        }
    }
}

fn snapshot_walk_workspace(cwd: &Path) -> BTreeMap<String, WorkspaceStamp> {
    let mut out = BTreeMap::new();
    let mut visits = 0usize;
    walk_deliverables_into(cwd, cwd, 8, &mut out, &mut visits);
    out
}

/// Whether a file qualifies as a deliverable artifact under the extension allowlist.
fn is_deliverable(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_ascii_lowercase();
    if name.is_empty()
        || name.starts_with('.')
        || name.ends_with('~')
        || name.ends_with(".log")
        || name.ends_with(".log.gz")
        || name == "thumbs.db"
    {
        return false;
    }
    ArtifactKind::deliverable_from_path(path).is_some()
}

fn artifact_priority(kind: ArtifactKind) -> u8 {
    match kind {
        ArtifactKind::Image => 0,
        ArtifactKind::Document => 1,
        ArtifactKind::Media => 2,
        ArtifactKind::Other => 3,
        ArtifactKind::Code => 4,
        ArtifactKind::Link => 5,
    }
}

fn file_stamp(path: &Path, tracked_existing: bool) -> Option<WorkspaceStamp> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mtime_ms =
        meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
    Some(WorkspaceStamp { size_bytes: meta.len(), mtime_ms, absolute_path: path.to_path_buf(), tracked_existing })
}

pub fn resolve_written_file(
    cwd: &Path,
    project_root: Option<&Path>,
    home: Option<&Path>,
    raw_path: &str,
    source: ArtifactSource,
) -> Option<ArtifactCandidate> {
    resolve_written_file_with_meta(cwd, project_root, home, raw_path, source).map(|(candidate, _, _)| candidate)
}

fn resolve_written_file_with_meta(
    cwd: &Path,
    project_root: Option<&Path>,
    home: Option<&Path>,
    raw_path: &str,
    source: ArtifactSource,
) -> Option<(ArtifactCandidate, PathBuf, WorkspaceStamp)> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate_path = Path::new(trimmed);
    let joined = if candidate_path.is_absolute() { candidate_path.to_path_buf() } else { cwd.join(candidate_path) };
    let (candidate, canonical) = build_file_candidate_with_path(cwd, project_root, home, &joined, None, source)?;
    let stamp = file_stamp(&canonical, false)?;
    Some((candidate, canonical, stamp))
}

fn build_file_candidate_with_path(
    cwd: &Path,
    project_root: Option<&Path>,
    home: Option<&Path>,
    path: &Path,
    rel_hint: Option<String>,
    source: ArtifactSource,
) -> Option<(ArtifactCandidate, PathBuf)> {
    let canonical = path.canonicalize().ok()?;
    let meta = std::fs::metadata(&canonical).ok()?;
    if !meta.is_file() {
        return None;
    }
    let kind = ArtifactKind::deliverable_from_path(&canonical)?;
    if !is_deliverable(&canonical)
        || is_kith_home_internal(&canonical, cwd, home)
        || is_sensitive_artifact_path(&canonical, home)
        || path_contains_git_dir(&canonical)
    {
        return None;
    }
    let workspace_rel = workspace_relative_path(cwd, project_root, &canonical)?;
    if path_has_hidden_or_ignored_segment(&workspace_rel) {
        return None;
    }
    let target = rel_hint.unwrap_or_else(|| workspace_rel.to_string_lossy().replace('\\', "/"));
    let title = canonical.file_name().and_then(|s| s.to_str()).filter(|s| !s.is_empty()).unwrap_or(&target).to_owned();
    let candidate = ArtifactCandidate {
        kind,
        source,
        target,
        title,
        absolute_path: Some(canonical.to_string_lossy().into_owned()),
        tool_call_id: None,
        entry_id: None,
        size_bytes: Some(meta.len()),
    };
    Some((candidate, canonical))
}

fn workspace_relative_path(cwd: &Path, project_root: Option<&Path>, canonical: &Path) -> Option<PathBuf> {
    if let Some(rel) = relative_under(canonical, cwd) {
        return Some(rel);
    }
    project_root.and_then(|root| relative_under(canonical, root))
}

fn path_has_hidden_or_ignored_segment(rel: &Path) -> bool {
    rel.components().any(|c| match c {
        Component::Normal(seg) => {
            let name = seg.to_string_lossy();
            name.starts_with('.') || IGNORED_DIRS.contains(&name.as_ref())
        }
        _ => false,
    })
}

/// Whether a file is a Kith internal file under `KITH_HOME` (or the data
/// directory). Sessions without a project use `<KITH_HOME>/workspace` as their
/// cwd, so files inside the session workspace are allowed even when that
/// workspace lives inside `KITH_HOME`; internals outside the workspace stay
/// excluded. A workspace equal to `KITH_HOME` itself does not unlock internals.
fn is_kith_home_internal(canonical: &Path, cwd: &Path, home: Option<&Path>) -> bool {
    let Some(home) = home else {
        return false;
    };
    let data = kith_paths::data(home);
    let strictly_under =
        |path: &Path, root: &Path| relative_under(path, root).is_some_and(|rel| !rel.as_os_str().is_empty());
    let in_home = relative_under(canonical, home).is_some() || relative_under(canonical, &data).is_some();
    if !in_home {
        return false;
    }
    let workspace_in_home = strictly_under(cwd, home) || strictly_under(cwd, &data);
    !(workspace_in_home && relative_under(canonical, cwd).is_some())
}

fn path_contains_git_dir(path: &Path) -> bool {
    path.components().any(|c| matches!(c, Component::Normal(name) if name == ".git"))
}

fn canonical_or_original(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn relative_under(path: &Path, root: &Path) -> Option<PathBuf> {
    canonical_or_original(path).strip_prefix(canonical_or_original(root)).ok().map(Path::to_path_buf)
}

fn first_normal_component(rel: &Path) -> Option<&str> {
    rel.components().next().and_then(|c| match c {
        Component::Normal(name) => name.to_str(),
        _ => None,
    })
}

pub fn is_sensitive_artifact_path(path: &Path, home: Option<&Path>) -> bool {
    let canonical = canonical_or_original(path);
    if let Some(home) = home {
        if let Some(rel) = relative_under(&canonical, home)
            && matches!(first_normal_component(&rel), Some("credentials" | "tls" | "database"))
        {
            return true;
        }
        let data = kith_paths::data(home);
        if let Some(rel) = relative_under(&canonical, &data)
            && matches!(first_normal_component(&rel), Some("database"))
        {
            return true;
        }
    }
    let lower_name = canonical.file_name().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
    lower_name == ".env"
        || lower_name.starts_with(".env.")
        || lower_name.ends_with(".pem")
        || lower_name.ends_with(".key")
        || lower_name.starts_with("id_rsa")
        || lower_name.starts_with("id_ed25519")
}

pub fn media_type_for_path(path: &Path) -> &'static str {
    match path.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        "tif" | "tiff" => "image/tiff",
        "heic" | "heif" => "image/heic",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "m4a" | "aac" => "audio/mp4",
        "opus" => "audio/opus",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "tar" => "application/x-tar",
        "gz" | "tgz" => "application/gzip",
        "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar",
        "json" => "application/json; charset=utf-8",
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "csv" => "text/csv; charset=utf-8",
        "tsv" => "text/tab-separated-values; charset=utf-8",
        "md" | "markdown" => "text/markdown; charset=utf-8",
        "txt" | "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "java" | "c" | "cpp" | "h" | "hpp" | "sh"
        | "toml" | "yaml" | "yml" | "xml" | "sql" | "ini" | "cfg" | "log" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn init_git_repo(cwd: &Path) -> bool {
        Command::new("git").current_dir(cwd).arg("init").output().is_ok_and(|o| o.status.success())
    }

    fn git_commit_all(cwd: &Path) -> bool {
        Command::new("git").current_dir(cwd).args(["add", "-A"]).output().is_ok_and(|o| o.status.success())
            && Command::new("git")
                .current_dir(cwd)
                .args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-m", "init"])
                .output()
                .is_ok_and(|o| o.status.success())
    }

    #[test]
    fn only_new_deliverables_become_artifacts_from_workspace_diff() {
        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path();
        fs::create_dir_all(cwd.join("target/debug")).unwrap();
        fs::write(cwd.join("existing.md"), b"before").unwrap();
        fs::write(cwd.join("target/debug/out.o"), b"old").unwrap();

        let ctx = ArtifactContext::new(cwd.to_path_buf(), None, None, None);
        let call = ToolCallId::new("call-1");
        ctx.observe_started(&call, "shell", &serde_json::json!({ "command": "gen" }));

        // New deliverables qualify; modified existing files, config/plain text,
        // extensionless files, build outputs, and logs do not.
        fs::write(cwd.join("report.md"), b"# Hello\n").unwrap();
        fs::write(cwd.join("chart.png"), b"\x89PNG").unwrap();
        fs::write(cwd.join("bundle.zip"), b"PK\x03\x04").unwrap();
        fs::write(cwd.join("existing.md"), b"after").unwrap();
        fs::write(cwd.join("Cargo.toml"), b"[package]\n").unwrap();
        fs::write(cwd.join("package.json"), b"{}\n").unwrap();
        fs::write(cwd.join("config.yaml"), b"a: 1\n").unwrap();
        fs::write(cwd.join("notes.txt"), b"plain\n").unwrap();
        fs::write(cwd.join("Makefile"), b"all:\n").unwrap();
        fs::write(cwd.join("debug.log"), b"noise").unwrap();
        fs::write(cwd.join("target/debug/out.o"), b"new build output").unwrap();
        fs::write(cwd.join("target/debug/noise.pdf"), b"%PDF").unwrap();

        let candidates = ctx.observe_tool_completed(&call, false, "done");
        let targets: Vec<&str> = candidates.iter().map(|c| c.target.as_str()).collect();
        assert_eq!(
            targets,
            vec!["chart.png", "report.md", "bundle.zip"],
            "only new allowlisted deliverables become artifacts: {candidates:?}"
        );
    }

    #[test]
    fn git_repo_ignores_modified_clean_tracked_files_and_collects_gitignored_outputs() {
        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path();
        if !init_git_repo(cwd) {
            return;
        }
        fs::write(cwd.join(".gitignore"), b"target/\nreports/\n").unwrap();
        fs::write(cwd.join("README.md"), b"# Old\n").unwrap();
        if !git_commit_all(cwd) {
            return;
        }
        fs::create_dir_all(cwd.join("target")).unwrap();
        fs::create_dir_all(cwd.join("reports")).unwrap();

        let ctx = ArtifactContext::new(cwd.to_path_buf(), None, None, None);
        let call = ToolCallId::new("call-git");
        ctx.observe_started(&call, "shell", &serde_json::json!({ "command": "gen" }));

        // Modifying a previously clean tracked file must not look like a new artifact.
        fs::write(cwd.join("README.md"), b"# Modified\n").unwrap();
        // Ignored build output must be skipped, while ignored report output is collected.
        fs::write(cwd.join("target/ignored.pdf"), b"%PDF").unwrap();
        fs::write(cwd.join("reports/q4.pdf"), b"%PDF-1.7").unwrap();
        fs::write(cwd.join("chart.png"), b"\x89PNG\r\n\x1a\n").unwrap();
        fs::write(cwd.join("notes.txt"), b"hi\n").unwrap();
        fs::write(cwd.join("main.rs"), b"fn main() {}\n").unwrap();

        let candidates = ctx.observe_tool_completed(&call, false, "done");
        let targets: Vec<&str> = candidates.iter().map(|c| c.target.as_str()).collect();
        assert_eq!(
            targets,
            vec!["chart.png", "reports/q4.pdf"],
            "tracked edits and target/ noise must be excluded while reports/ deliverables are kept: {candidates:?}"
        );
    }

    #[test]
    fn write_requires_new_file_and_updates_already_collected_session_artifacts() {
        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path();
        fs::write(cwd.join("existing.md"), b"# Existing\n").unwrap();
        let ctx = ArtifactContext::new(cwd.to_path_buf(), None, None, None);

        // Overwriting a pre-existing deliverable is a change, not a new artifact.
        let overwrite_call = ToolCallId::new("call-overwrite");
        ctx.observe_started(&overwrite_call, "write", &serde_json::json!({ "path": "existing.md" }));
        fs::write(cwd.join("existing.md"), b"# Overwritten\n").unwrap();
        assert!(ctx.observe_tool_completed(&overwrite_call, false, "ok").is_empty());

        // Editing a pre-existing deliverable is also a change, not a new artifact.
        let edit_existing = ToolCallId::new("call-edit-existing");
        ctx.observe_started(&edit_existing, "edit", &serde_json::json!({ "path": "existing.md" }));
        fs::write(cwd.join("existing.md"), b"# Edited\n").unwrap();
        assert!(ctx.observe_tool_completed(&edit_existing, false, "ok").is_empty());

        // Non-deliverables via write are ignored.
        let code_call = ToolCallId::new("call-code");
        ctx.observe_started(&code_call, "write", &serde_json::json!({ "path": "src/main.rs" }));
        fs::create_dir_all(cwd.join("src")).unwrap();
        fs::write(cwd.join("src/main.rs"), b"fn main() {}\n").unwrap();
        assert!(ctx.observe_tool_completed(&code_call, false, "ok").is_empty());

        let json_call = ToolCallId::new("call-json");
        ctx.observe_started(&json_call, "write", &serde_json::json!({ "path": "config.json" }));
        fs::write(cwd.join("config.json"), b"{}\n").unwrap();
        assert!(ctx.observe_tool_completed(&json_call, false, "ok").is_empty());

        // New deliverable via write is collected.
        let doc_call = ToolCallId::new("call-doc");
        ctx.observe_started(&doc_call, "write", &serde_json::json!({ "path": "docs/report.md" }));
        fs::create_dir_all(cwd.join("docs")).unwrap();
        fs::write(cwd.join("docs/report.md"), b"# Report\n").unwrap();
        let got = ctx.observe_tool_completed(&doc_call, false, "ok");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].target, "docs/report.md");

        // Regenerating an already-collected artifact via write updates its record.
        let regen_write = ToolCallId::new("call-regen-write");
        ctx.observe_started(&regen_write, "write", &serde_json::json!({ "path": "docs/report.md" }));
        fs::write(cwd.join("docs/report.md"), b"# Report v2 (longer)\n").unwrap();
        let updated = ctx.observe_tool_completed(&regen_write, false, "ok");
        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0].target, "docs/report.md");
        assert_eq!(updated[0].size_bytes, Some(21));

        // Regenerating an already-collected artifact via shell also updates its record.
        let regen_shell = ToolCallId::new("call-regen-shell");
        ctx.observe_started(&regen_shell, "shell", &serde_json::json!({ "command": "regen" }));
        fs::write(cwd.join("docs/report.md"), b"# Report v3 (regenerated by shell)\n").unwrap();
        let shell_updated = ctx.observe_tool_completed(&regen_shell, false, "ok");
        assert_eq!(shell_updated.len(), 1);
        assert_eq!(shell_updated[0].target, "docs/report.md");
        assert_eq!(shell_updated[0].source, ArtifactSource::Shell);
    }

    #[test]
    fn shell_spill_file_is_not_collected_and_per_tool_cap_filters_before_truncating() {
        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path();
        let spill = cwd.join("spill.txt");
        fs::write(&spill, b"long shell output\n").unwrap();

        let ctx = ArtifactContext::new(cwd.to_path_buf(), None, None, None);
        let call = ToolCallId::new("call-cap");
        ctx.observe_started(&call, "shell", &serde_json::json!({ "command": "gen" }));

        // Create many non-deliverables plus more deliverables than MAX_ARTIFACTS_PER_TOOL.
        for i in 0..20 {
            fs::write(cwd.join(format!("mod_{i}.rs")), b"pub fn f() {}\n").unwrap();
        }
        for i in 0..12 {
            fs::write(cwd.join(format!("doc_{i:02}.md")), b"# doc\n").unwrap();
        }
        fs::write(cwd.join("hero.png"), b"\x89PNG").unwrap();

        let summary = format!("[output truncated; full output saved to {}]", spill.display());
        let candidates = ctx.observe_tool_completed(&call, false, &summary);
        assert_eq!(candidates.len(), MAX_ARTIFACTS_PER_TOOL);
        assert_eq!(candidates[0].target, "hero.png");
        assert!(candidates.iter().all(|c| c.target != "spill.txt"));
    }

    #[test]
    fn collects_deliverables_created_by_background_shell_job() {
        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path();
        let ctx = ArtifactContext::new(cwd.to_path_buf(), None, None, None);

        ctx.observe_job_started("job-1");
        fs::write(cwd.join("async_report.html"), b"<html><body>done</body></html>").unwrap();

        let finished = ShellJob {
            id: "job-1".into(),
            command: "build-report".into(),
            status: ShellJobStatus::Completed,
            exit_code: Some(0),
            started_at: 100,
            finished_at: Some(200),
            backgrounded: false,
        };
        let candidates = ctx.observe_job_finished(&finished);
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].target, "async_report.html");
        assert_eq!(candidates[0].source, ArtifactSource::Shell);
    }

    #[test]
    fn builtin_tools_include_shell_job_and_memory_tools() {
        assert!(is_builtin_tool("shell"));
        assert!(is_builtin_tool("shell_job"));
        assert!(is_builtin_tool("memory.search"));
        assert!(is_builtin_tool("memory.remember"));
        assert!(!is_builtin_tool("mcp.my_plugin"));
    }

    #[test]
    fn blocks_outside_workspace_hidden_kith_and_sensitive_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path().join("workspace");
        let outside = tmp.path().join("outside");
        let home = tmp.path().join("home");
        let data = kith_paths::data(&home);
        fs::create_dir_all(&cwd).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(cwd.join(".kith")).unwrap();
        fs::create_dir_all(home.join("credentials")).unwrap();
        fs::create_dir_all(home.join("tls")).unwrap();
        fs::create_dir_all(home.join("memory")).unwrap();
        fs::create_dir_all(data.join("database")).unwrap();

        fs::write(home.join("credentials/token"), b"secret").unwrap();
        fs::write(home.join("tls/key.pem"), b"secret").unwrap();
        fs::write(home.join("memory/global.md"), b"# memory").unwrap();
        fs::write(data.join("database/kith.db"), b"secret").unwrap();
        fs::write(cwd.join(".env"), b"SECRET=1").unwrap();
        fs::write(cwd.join(".kith/notes.md"), b"# internal").unwrap();
        fs::write(outside.join("scratch.md"), b"# outside").unwrap();
        fs::write(cwd.join("report.md"), b"# ok").unwrap();

        assert!(is_sensitive_artifact_path(&home.join("credentials/token"), Some(&home)));
        assert!(is_sensitive_artifact_path(&home.join("tls/key.pem"), Some(&home)));
        assert!(is_sensitive_artifact_path(&data.join("database/kith.db"), Some(&home)));
        assert!(is_sensitive_artifact_path(&cwd.join(".env"), Some(&home)));
        assert!(!is_sensitive_artifact_path(&cwd.join("report.md"), Some(&home)));

        assert!(resolve_written_file(&cwd, None, Some(&home), "report.md", ArtifactSource::Write).is_some());
        assert!(resolve_written_file(&cwd, None, Some(&home), ".kith/notes.md", ArtifactSource::Write).is_none());
        assert!(
            resolve_written_file(
                &cwd,
                None,
                Some(&home),
                outside.join("scratch.md").to_str().unwrap(),
                ArtifactSource::Write,
            )
            .is_none()
        );
        assert!(
            resolve_written_file(
                &cwd,
                None,
                Some(&home),
                home.join("memory/global.md").to_str().unwrap(),
                ArtifactSource::Write,
            )
            .is_none()
        );
    }
}

#[cfg(test)]
mod review_fix_tests {
    use super::*;
    use std::fs;

    fn git(cwd: &Path, args: &[&str]) -> bool {
        Command::new("git").current_dir(cwd).args(args).output().is_ok_and(|o| o.status.success())
    }

    #[test]
    fn projectless_workspace_inside_kith_home_collects_artifacts() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let cwd = home.join("workspace");
        let project = tmp.path().join("project");
        fs::create_dir_all(&cwd).unwrap();
        fs::create_dir_all(home.join("memory")).unwrap();
        fs::create_dir_all(&project).unwrap();
        fs::write(cwd.join("report.md"), b"# report").unwrap();
        fs::write(home.join("memory/global.md"), b"# memory").unwrap();

        assert!(resolve_written_file(&cwd, None, Some(&home), "report.md", ArtifactSource::Write).is_some());
        assert!(
            resolve_written_file(
                &cwd,
                None,
                Some(&home),
                home.join("memory/global.md").to_str().unwrap(),
                ArtifactSource::Write,
            )
            .is_none()
        );

        let ctx = ArtifactContext::new(cwd.clone(), None, Some(home.clone()), None);
        let call = ToolCallId::new("call-home");
        ctx.observe_started(&call, "shell", &serde_json::json!({ "command": "gen" }));
        fs::write(cwd.join("chart.png"), b"\x89PNG").unwrap();
        let got = ctx.observe_tool_completed(&call, false, "ok");
        assert_eq!(got.iter().map(|c| c.target.as_str()).collect::<Vec<_>>(), vec!["chart.png"]);

        // A workspace outside KITH_HOME still cannot collect KITH_HOME internals.
        assert!(
            resolve_written_file(
                &project,
                None,
                Some(&home),
                cwd.join("report.md").to_str().unwrap(),
                ArtifactSource::Write,
            )
            .is_none()
        );
    }

    #[test]
    fn cwd_inside_untracked_or_ignored_directory_is_snapshotted() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        if !git(root, &["init", "-q"]) {
            return;
        }
        fs::write(root.join("tracked.md"), b"x").unwrap();
        fs::write(root.join(".gitignore"), b"ign/\n").unwrap();
        git(root, &["add", "-A"]);
        git(root, &["-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-qm", "init"]);
        let untracked = root.join("newdir/sub");
        let ignored = root.join("ign/sub");
        fs::create_dir_all(&untracked).unwrap();
        fs::create_dir_all(&ignored).unwrap();
        fs::write(untracked.join("report.md"), b"# r").unwrap();
        fs::write(ignored.join("report.md"), b"# r").unwrap();

        assert!(snapshot_workspace(&untracked).contains_key("report.md"));
        assert!(snapshot_workspace(&ignored).contains_key("report.md"));
        assert!(snapshot_workspace(&root.join("ign")).contains_key("sub/report.md"));
    }

    #[test]
    fn staged_rename_does_not_shift_following_entries() {
        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path();
        if !git(cwd, &["init", "-q"]) {
            return;
        }
        fs::write(cwd.join("old.md"), b"# old").unwrap();
        git(cwd, &["add", "-A"]);
        git(cwd, &["-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-qm", "init"]);
        git(cwd, &["mv", "old.md", "renamed.md"]);
        fs::write(cwd.join("fresh.png"), b"\x89PNG").unwrap();
        let snap = snapshot_workspace(cwd);
        assert!(snap.contains_key("fresh.png"), "{snap:?}");
        assert!(!snap.contains_key("old.md"), "{snap:?}");
    }

    #[test]
    fn walk_stops_after_visit_budget() {
        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path();
        for i in 0..50 {
            fs::write(cwd.join(format!("code_{i}.rs")), b"").unwrap();
        }
        fs::write(cwd.join("report.md"), b"# r").unwrap();
        let mut out = BTreeMap::new();
        let mut visits = MAX_WALK_VISITS - 3;
        walk_deliverables_into(cwd, cwd, 8, &mut out, &mut visits);
        assert!(visits <= MAX_WALK_VISITS + 1);
        assert!(out.len() <= 3, "{out:?}");
    }

    #[test]
    fn background_job_artifacts_are_attributed_to_their_shell_call() {
        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path();
        let ctx = ArtifactContext::new(cwd.to_path_buf(), None, None, None);
        let call = ToolCallId::new("call-bg");
        ctx.observe_started(&call, "shell", &serde_json::json!({ "command": "gen", "background": true }));
        ctx.observe_job_started("job-1");
        assert!(ctx.observe_tool_completed(&call, false, "started").is_empty());
        fs::write(cwd.join("async_report.html"), b"<html></html>").unwrap();
        let finished = ShellJob {
            id: "job-1".into(),
            command: "gen".into(),
            status: ShellJobStatus::Completed,
            exit_code: Some(0),
            started_at: 1,
            finished_at: Some(2),
            backgrounded: false,
        };
        let got = ctx.observe_job_finished(&finished);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].tool_call_id.as_ref(), Some(&call));
    }
}
