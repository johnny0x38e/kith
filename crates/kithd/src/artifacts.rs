//! Artifact collection and safe content reading for sessions (K-212).
//!
//! An artifact is a newly produced deliverable the owner would take outside the
//! conversation: a document, image, media file, spreadsheet, archive, or a
//! standalone page/data file created by `write`, `shell`, or a plugin. Routine
//! edits to existing files are changes, not artifacts; they stay in the
//! turn-file diff views. Links in assistant messages are references, not
//! artifacts, and are not collected.

use ignore::WalkBuilder;
use kith_protocol::artifact::{Artifact, ArtifactKind, ArtifactSource};
use kith_protocol::event::{AgentEvent, ItemDone, ItemStart};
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
const MAX_GIT_BYTES: usize = 4 * 1024 * 1024;
const MAX_GIT_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_ARTIFACTS_PER_TOOL: usize = 50;
pub const MAX_ARTIFACT_CONTENT_BYTES: u64 = 25 * 1024 * 1024;

const IGNORED_DIRS: &[&str] = &[
    ".git",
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
    "out",
    "coverage",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceStamp {
    pub size_bytes: u64,
    pub mtime_ms: u64,
    pub absolute_path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactCandidate {
    // Retained for stored-record compatibility; new candidates leave it `None`
    // because links are no longer collected as artifacts.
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
    Write { path: String, is_edit: bool, existed_before: bool },
    Diff { source: ArtifactSource, before: BTreeMap<String, WorkspaceStamp> },
}

pub struct ArtifactContext {
    pub cwd: PathBuf,
    pub project_root: Option<PathBuf>,
    pub home: Option<PathBuf>,
    pub project_id: Option<ProjectId>,
    pending: Mutex<HashMap<ToolCallId, PendingTool>>,
}

impl ArtifactContext {
    pub fn new(
        cwd: PathBuf,
        project_root: Option<PathBuf>,
        home: Option<PathBuf>,
        project_id: Option<ProjectId>,
    ) -> Self {
        Self { cwd, project_root, home, project_id, pending: Mutex::new(HashMap::new()) }
    }

    pub fn observe_started(&self, tool_call_id: &ToolCallId, name: &str, input: &serde_json::Value) {
        let pending = if name == "write" || name == "edit" {
            input.get("path").and_then(serde_json::Value::as_str).map(|p| {
                let joined = if Path::new(p).is_absolute() { PathBuf::from(p) } else { self.cwd.join(p) };
                PendingTool::Write { path: p.to_owned(), is_edit: name == "edit", existed_before: joined.exists() }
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
        summary: &str,
    ) -> Vec<ArtifactCandidate> {
        let Some(pending) = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(tool_call_id)
        else {
            return Vec::new();
        };
        if is_error {
            return Vec::new();
        }
        match pending {
            PendingTool::Write { path, is_edit, existed_before } => {
                // Only deliverable types qualify, and only when newly created or
                // regenerated in place by `write`. `edit` of an existing file is a
                // routine change. Existing non-deliverables rewritten by `write`
                // stay changes.
                if !is_deliverable(Path::new(&path)) {
                    return Vec::new();
                }
                if is_edit && existed_before {
                    return Vec::new();
                }
                let Some(resolved) = resolve_written_file(
                    &self.cwd,
                    self.project_root.as_deref(),
                    self.home.as_deref(),
                    &path,
                    ArtifactSource::Write,
                ) else {
                    return Vec::new();
                };
                let mut candidate = resolved;
                candidate.tool_call_id = Some(tool_call_id.clone());
                vec![candidate]
            }
            PendingTool::Diff { source, before } => {
                let after = snapshot_workspace(&self.cwd);
                let changed = diff_workspace(&before, &after, MAX_ARTIFACTS_PER_TOOL);
                let mut out = Vec::with_capacity(changed.len() + 1);
                for (rel, stamp) in changed {
                    // Only newly created deliverables qualify. Existing files that
                    // merely changed (code, config, logs) stay in the diff views;
                    // a deliverable already in the library is refreshed by the
                    // write path, not by a workspace diff.
                    if before.contains_key(&rel) || !is_deliverable(Path::new(&rel)) {
                        continue;
                    }
                    if let Some(mut candidate) = build_file_candidate(
                        &self.cwd,
                        self.project_root.as_deref(),
                        self.home.as_deref(),
                        &stamp.absolute_path,
                        Some(rel),
                        source,
                    ) {
                        candidate.tool_call_id = Some(tool_call_id.clone());
                        out.push(candidate);
                    }
                }
                if source == ArtifactSource::Shell
                    && let Some(spill_path) = extract_spill_path(summary)
                    && is_deliverable(&spill_path)
                    && let Some(mut candidate) = build_file_candidate(
                        &self.cwd,
                        self.project_root.as_deref(),
                        self.home.as_deref(),
                        &spill_path,
                        None,
                        ArtifactSource::Shell,
                    )
                {
                    candidate.tool_call_id = Some(tool_call_id.clone());
                    if !out.iter().any(|existing| existing.absolute_path == candidate.absolute_path) {
                        out.push(candidate);
                    }
                }
                out
            }
        }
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
            | "web_fetch"
            | "web_search"
            | "todo"
            | "ask_user"
            | "task"
            | "skill"
            | "plugin_load"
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

/// Snapshot changed/untracked files in a Git repository, or walk a non-Git directory respecting
/// `.gitignore` and common build/cache exclusions.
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
    let prefix = if prefix.is_empty() { prefix } else { format!("{prefix}/") };
    let stdout = run_git_raw(
        cwd,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--ignored=no",
            "--ignore-submodules=dirty",
            "--",
            ".",
        ],
    )?;
    let mut out = BTreeMap::new();
    for raw in stdout.split(|&b| b == 0) {
        if raw.len() < 4 || raw[2] != b' ' {
            continue;
        }
        let x = raw[0];
        let y = raw[1];
        if x == b'D' || y == b'D' {
            continue;
        }
        let path_str = String::from_utf8_lossy(&raw[3..]).replace('\\', "/");
        let rel = if !prefix.is_empty()
            && let Some(stripped) = path_str.strip_prefix(&prefix)
        {
            stripped.to_owned()
        } else if !prefix.is_empty() {
            continue;
        } else {
            path_str
        };
        if rel.is_empty() || rel.starts_with(".git/") || rel.contains("/.git/") {
            continue;
        }
        let abs = cwd.join(&rel);
        if let Some(stamp) = file_stamp(&abs) {
            out.insert(rel, stamp);
            if out.len() >= MAX_WALK_ENTRIES {
                break;
            }
        }
    }
    Some(out)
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
    let walker = WalkBuilder::new(cwd)
        .max_depth(Some(8))
        .standard_filters(true)
        .hidden(true)
        .require_git(false)
        .filter_entry(|entry| {
            if entry.depth() == 0 {
                return true;
            }
            let name = entry.file_name().to_string_lossy();
            !IGNORED_DIRS.contains(&name.as_ref())
        })
        .build();
    for entry in walker.flatten() {
        if out.len() >= MAX_WALK_ENTRIES {
            break;
        }
        if !entry.file_type().is_some_and(|ft| ft.is_file()) {
            continue;
        }
        let path = entry.path();
        let Ok(rel) = path.strip_prefix(cwd) else { continue };
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if rel_str.is_empty() || rel_str.starts_with(".git/") || rel_str.contains("/.git/") {
            continue;
        }
        if let Some(stamp) = file_stamp(path) {
            out.insert(rel_str, stamp);
        }
    }
    out
}

pub fn diff_workspace(
    before: &BTreeMap<String, WorkspaceStamp>,
    after: &BTreeMap<String, WorkspaceStamp>,
    limit: usize,
) -> Vec<(String, WorkspaceStamp)> {
    let mut changed = Vec::new();
    for (rel, stamp) in after {
        let is_new_or_modified = match before.get(rel) {
            None => true,
            Some(prev) => stamp.size_bytes != prev.size_bytes || stamp.mtime_ms != prev.mtime_ms,
        };
        if is_new_or_modified {
            changed.push((rel.clone(), stamp.clone()));
        }
    }
    changed.sort_by(|(rel_a, stamp_a), (rel_b, stamp_b)| {
        let rank_a = artifact_priority(ArtifactKind::from_path(Path::new(rel_a)));
        let rank_b = artifact_priority(ArtifactKind::from_path(Path::new(rel_b)));
        rank_a.cmp(&rank_b).then_with(|| stamp_b.mtime_ms.cmp(&stamp_a.mtime_ms)).then_with(|| rel_a.cmp(rel_b))
    });
    changed.truncate(limit);
    changed
}

/// Whether a file qualifies as a deliverable artifact: documents, images,
/// media, spreadsheets, archives, and standalone pages/data files the owner
/// takes outside the conversation. Code and configuration files are routine
/// workspace changes, not artifacts; they stay in the turn-file diff views.
/// Temporary and build outputs (logs, lock files, `~` backups) are excluded.
fn is_deliverable(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_ascii_lowercase();
    if name.ends_with('~')
        || name.ends_with(".log")
        || name == "package-lock.json"
        || name == "cargo.lock"
        || name == "pnpm-lock.yaml"
        || name == "yarn.lock"
        || name == "go.sum"
        || name == "composer.lock"
        || name == ".ds_store"
        || name == "thumbs.db"
    {
        return false;
    }
    matches!(
        ArtifactKind::from_path(path),
        ArtifactKind::Image | ArtifactKind::Document | ArtifactKind::Media | ArtifactKind::Other
    )
}

fn artifact_priority(kind: ArtifactKind) -> u8 {
    match kind {
        ArtifactKind::Image => 0,
        ArtifactKind::Document => 1,
        ArtifactKind::Media => 2,
        ArtifactKind::Code => 3,
        ArtifactKind::Link => 4,
        ArtifactKind::Other => 5,
    }
}

fn file_stamp(path: &Path) -> Option<WorkspaceStamp> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mtime_ms =
        meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
    Some(WorkspaceStamp { size_bytes: meta.len(), mtime_ms, absolute_path: path.to_path_buf() })
}

pub fn resolve_written_file(
    cwd: &Path,
    project_root: Option<&Path>,
    home: Option<&Path>,
    raw_path: &str,
    source: ArtifactSource,
) -> Option<ArtifactCandidate> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate_path = Path::new(trimmed);
    let joined = if candidate_path.is_absolute() { candidate_path.to_path_buf() } else { cwd.join(candidate_path) };
    build_file_candidate(cwd, project_root, home, &joined, None, source)
}

fn build_file_candidate(
    cwd: &Path,
    project_root: Option<&Path>,
    home: Option<&Path>,
    path: &Path,
    rel_hint: Option<String>,
    source: ArtifactSource,
) -> Option<ArtifactCandidate> {
    let canonical = path.canonicalize().ok()?;
    let meta = std::fs::metadata(&canonical).ok()?;
    if !meta.is_file() {
        return None;
    }
    if is_sensitive_artifact_path(&canonical, home) || path_contains_git_dir(&canonical) {
        return None;
    }
    let target = rel_hint.unwrap_or_else(|| display_target(cwd, project_root, &canonical));
    let title = canonical.file_name().and_then(|s| s.to_str()).filter(|s| !s.is_empty()).unwrap_or(&target).to_owned();
    let kind = ArtifactKind::from_path(&canonical);
    Some(ArtifactCandidate {
        kind,
        source,
        target,
        title,
        absolute_path: Some(canonical.to_string_lossy().into_owned()),
        tool_call_id: None,
        entry_id: None,
        size_bytes: Some(meta.len()),
    })
}

fn display_target(cwd: &Path, project_root: Option<&Path>, canonical: &Path) -> String {
    if let Ok(rel) = canonical.strip_prefix(cwd) {
        return rel.to_string_lossy().replace('\\', "/");
    }
    if let Some(root) = project_root
        && let Ok(rel) = canonical.strip_prefix(root)
    {
        return rel.to_string_lossy().replace('\\', "/");
    }
    canonical.to_string_lossy().replace('\\', "/")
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

pub fn extract_spill_path(summary: &str) -> Option<PathBuf> {
    let marker = "full output saved to ";
    let idx = summary.find(marker)?;
    let rest = summary[idx + marker.len()..].trim();
    let path_str = rest.split([']', '\n', '\r']).next()?.trim();
    if path_str.is_empty() {
        return None;
    }
    Some(PathBuf::from(path_str))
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
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "pdf" => "application/pdf",
        "json" => "application/json; charset=utf-8",
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "csv" => "text/csv; charset=utf-8",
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

        // New deliverables qualify; modified existing files, build outputs,
        // logs, and deletions do not.
        fs::write(cwd.join("report.md"), b"# Hello\n").unwrap();
        fs::write(cwd.join("chart.png"), b"\x89PNG").unwrap();
        fs::write(cwd.join("existing.md"), b"after").unwrap();
        fs::write(cwd.join("debug.log"), b"noise").unwrap();
        fs::write(cwd.join("target/debug/out.o"), b"new build output").unwrap();

        let candidates = ctx.observe_tool_completed(&call, false, "done");
        let targets: Vec<&str> = candidates.iter().map(|c| c.target.as_str()).collect();
        assert_eq!(targets, vec!["chart.png", "report.md"], "only new deliverables become artifacts: {candidates:?}");
    }

    #[test]
    fn tracks_git_repo_shell_outputs_and_ignored_target_files() {
        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path();
        let git_ok = Command::new("git").current_dir(cwd).arg("init").output().is_ok_and(|o| o.status.success());
        if !git_ok {
            return;
        }
        fs::write(cwd.join(".gitignore"), b"target/\n").unwrap();
        fs::create_dir_all(cwd.join("target")).unwrap();
        let ctx = ArtifactContext::new(cwd.to_path_buf(), None, None, None);
        let call = ToolCallId::new("call-git");
        ctx.observe_started(&call, "shell", &serde_json::json!({ "command": "gen" }));

        fs::write(cwd.join("chart.png"), b"\x89PNG\r\n\x1a\n").unwrap();
        fs::write(cwd.join("target/ignored.bin"), b"noise").unwrap();
        fs::write(cwd.join("notes.txt"), b"hi\n").unwrap();
        fs::write(cwd.join("main.rs"), b"fn main() {}\n").unwrap();

        let candidates = ctx.observe_tool_completed(&call, false, "done");
        let targets: Vec<&str> = candidates.iter().map(|c| c.target.as_str()).collect();
        assert_eq!(
            targets,
            vec!["chart.png", "notes.txt"],
            "new image/document deliverables become artifacts; ignored target output and new code do not: {candidates:?}"
        );
    }

    #[test]
    fn write_of_code_is_a_change_but_write_of_deliverable_is_an_artifact() {
        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path();
        let ctx = ArtifactContext::new(cwd.to_path_buf(), None, None, None);

        // New code file via `write`: a routine change, not an artifact.
        let code_call = ToolCallId::new("call-code");
        ctx.observe_started(&code_call, "write", &serde_json::json!({ "path": "src/main.rs" }));
        fs::create_dir_all(cwd.join("src")).unwrap();
        fs::write(cwd.join("src/main.rs"), b"fn main() {}\n").unwrap();
        assert!(ctx.observe_tool_completed(&code_call, false, "ok").is_empty());

        // New document via `write`: a deliverable.
        let doc_call = ToolCallId::new("call-doc");
        ctx.observe_started(&doc_call, "write", &serde_json::json!({ "path": "docs/report.md" }));
        fs::create_dir_all(cwd.join("docs")).unwrap();
        fs::write(cwd.join("docs/report.md"), b"# Report\n").unwrap();
        let got = ctx.observe_tool_completed(&doc_call, false, "ok");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].target, "docs/report.md");

        // `edit` on an existing document: a routine change, not an artifact.
        let edit_call = ToolCallId::new("call-edit");
        ctx.observe_started(
            &edit_call,
            "edit",
            &serde_json::json!({ "path": "docs/report.md", "old_string": "Report", "new_string": "Final" }),
        );
        fs::write(cwd.join("docs/report.md"), b"# Final\n").unwrap();
        assert!(ctx.observe_tool_completed(&edit_call, false, "ok").is_empty());
    }

    #[test]
    fn blocks_sensitive_credential_paths_and_git_internals() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let data = kith_paths::data(&home);
        fs::create_dir_all(home.join("credentials")).unwrap();
        fs::create_dir_all(home.join("tls")).unwrap();
        fs::create_dir_all(data.join("database")).unwrap();
        fs::write(home.join("credentials/token"), b"secret").unwrap();
        fs::write(home.join("tls/key.pem"), b"secret").unwrap();
        fs::write(data.join("database/kith.db"), b"secret").unwrap();
        fs::write(tmp.path().join(".env"), b"SECRET=1").unwrap();
        fs::write(tmp.path().join("report.md"), b"# ok").unwrap();

        assert!(is_sensitive_artifact_path(&home.join("credentials/token"), Some(&home)));
        assert!(is_sensitive_artifact_path(&home.join("tls/key.pem"), Some(&home)));
        assert!(is_sensitive_artifact_path(&data.join("database/kith.db"), Some(&home)));
        assert!(is_sensitive_artifact_path(&tmp.path().join(".env"), Some(&home)));
        assert!(!is_sensitive_artifact_path(&tmp.path().join("report.md"), Some(&home)));
        assert!(resolve_written_file(tmp.path(), None, Some(&home), "report.md", ArtifactSource::Write).is_some());
    }
}
