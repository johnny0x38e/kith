//! Artifact collection and safe content reading for sessions (K-212).
//!
//! Tracks files produced by `edit`/`write`, files created or updated in the workspace by `shell` or
//! plugins (before/after diffing using Git status when available, or an `.ignore`-aware walk
//! otherwise), and HTTP(S) links produced in assistant messages.

use ignore::WalkBuilder;
use kith_protocol::artifact::{Artifact, ArtifactKind, ArtifactSource};
use kith_protocol::event::{AgentEvent, ItemDone, ItemStart};
use kith_protocol::ids::{ArtifactId, EntryId, ProjectId, SessionId, ToolCallId};
use kith_protocol::message::{ContentBlock, Role};
use kith_store::StoreHandle;
use kith_store::artifact_repo::{ArtifactRepository, NewArtifact};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant, UNIX_EPOCH};

const MAX_WALK_ENTRIES: usize = 2_000;
const MAX_GIT_BYTES: usize = 4 * 1024 * 1024;
const MAX_GIT_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_ARTIFACTS_PER_TOOL: usize = 50;
const MAX_LINKS_PER_MESSAGE: usize = 20;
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
    Write { path: String },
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
            input.get("path").and_then(serde_json::Value::as_str).map(|p| PendingTool::Write { path: p.to_owned() })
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
            PendingTool::Write { path } => {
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

    pub fn observe_message_completed(
        &self,
        entry_id: &EntryId,
        role: Role,
        content: &[ContentBlock],
    ) -> Vec<ArtifactCandidate> {
        if role != Role::Assistant {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for block in content {
            if let ContentBlock::Text { text } = block {
                for (url, title) in extract_message_links(text) {
                    if seen.insert(url.clone()) {
                        out.push(ArtifactCandidate {
                            kind: ArtifactKind::Link,
                            source: ArtifactSource::Message,
                            target: url,
                            title,
                            absolute_path: None,
                            tool_call_id: None,
                            entry_id: Some(entry_id.clone()),
                            size_bytes: None,
                        });
                        if out.len() >= MAX_LINKS_PER_MESSAGE {
                            return out;
                        }
                    }
                }
            }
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
            AgentEvent::ItemCompleted { item: ItemDone::Message { entry, message }, .. } => {
                self.observe_message_completed(entry, message.role, &message.content)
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

/// Extract unique `(url, title)` HTTP(S) links from assistant message text.
pub fn extract_message_links(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    // 1. Markdown links `[label](https://...)` and image embeds `![alt](url)`.
    let bytes = text.as_bytes();
    let mut covered: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < bytes.len() && out.len() < MAX_LINKS_PER_MESSAGE {
        let is_image = bytes[i] == b'!' && i + 1 < bytes.len() && bytes[i + 1] == b'[';
        let bracket_start = if is_image {
            i + 1
        } else if bytes[i] == b'[' {
            i
        } else {
            i += 1;
            continue;
        };
        if let Some(rel_close_bracket) = text[bracket_start + 1..].find("](") {
            let url_start = bracket_start + 1 + rel_close_bracket + 2;
            if let Some(rel_close_paren) = text[url_start..].find(')') {
                let end = url_start + rel_close_paren + 1;
                covered.push((i, end));
                if !is_image {
                    let label = text[bracket_start + 1..bracket_start + 1 + rel_close_bracket].trim();
                    let raw_url = text[url_start..url_start + rel_close_paren].trim();
                    if let Some(clean_url) = normalize_http_url(raw_url)
                        && seen.insert(clean_url.clone())
                    {
                        let title =
                            if label.is_empty() { link_display_title(&clean_url) } else { truncate_label(label, 80) };
                        out.push((clean_url, title));
                    }
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }

    // 2. Bare `http://` or `https://` URLs outside covered markdown spans.
    let mut rest = text;
    let mut base = 0usize;
    while !rest.is_empty() && out.len() < MAX_LINKS_PER_MESSAGE {
        let http_pos = rest.find("http://");
        let https_pos = rest.find("https://");
        let next = match (http_pos, https_pos) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        let Some(pos) = next else { break };
        let abs_start = base + pos;
        rest = &rest[pos..];
        let end =
            rest.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '`')).unwrap_or(rest.len());
        let raw = &rest[..end];
        rest = &rest[end..];
        base = abs_start + end;
        if covered.iter().any(|&(s, e)| abs_start >= s && abs_start < e) {
            continue;
        }
        if let Some(clean_url) = normalize_http_url(raw)
            && seen.insert(clean_url.clone())
        {
            let title = link_display_title(&clean_url);
            out.push((clean_url, title));
        }
    }

    out
}

fn normalize_http_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches(['.', ',', ';', ':', ')', ']', '}', '\'', '"']);
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return None;
    }
    let rest = trimmed.split_once("://")?.1;
    let host = rest.split(['/', '?', '#']).next()?;
    if host.is_empty() || host.contains('@') && host.split('@').next()?.contains(':') {
        return None;
    }
    if host.chars().any(|c| c.is_whitespace()) {
        return None;
    }
    Some(trimmed.to_owned())
}

fn link_display_title(url: &str) -> String {
    let without_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
    truncate_label(without_scheme.trim_end_matches('/'), 80)
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in s.chars().enumerate() {
        if idx == max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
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
    fn detects_shell_generated_files_via_workspace_diff_and_ignores_deleted_and_build_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path();
        fs::create_dir_all(cwd.join("target/debug")).unwrap();
        fs::write(cwd.join("existing.txt"), b"same").unwrap();
        fs::write(cwd.join("target/debug/out.o"), b"old").unwrap();

        let before = snapshot_workspace(cwd);

        fs::write(cwd.join("report.md"), b"# Hello\n").unwrap();
        fs::write(cwd.join("target/debug/out.o"), b"new build output").unwrap();
        fs::remove_file(cwd.join("existing.txt")).unwrap();

        let after = snapshot_workspace(cwd);
        let changed = diff_workspace(&before, &after, 50);
        let paths: Vec<&str> = changed.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, vec!["report.md"]);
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
        let before = snapshot_workspace(cwd);

        fs::write(cwd.join("chart.png"), b"\x89PNG\r\n\x1a\n").unwrap();
        fs::write(cwd.join("target/ignored.bin"), b"noise").unwrap();

        let after = snapshot_workspace(cwd);
        let changed = diff_workspace(&before, &after, 50);
        let paths: Vec<&str> = changed.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, vec!["chart.png"]);
    }

    #[test]
    fn extracts_markdown_and_bare_http_links_safely() {
        let text = "See [Rust docs](https://doc.rust-lang.org/book/) and https://example.com/path?q=1. \
                    Ignore ![img](https://example.com/a.png) and javascript:alert(1).";
        let links = extract_message_links(text);
        assert_eq!(
            links,
            vec![
                ("https://doc.rust-lang.org/book/".into(), "Rust docs".into()),
                ("https://example.com/path?q=1".into(), "example.com/path?q=1".into()),
            ]
        );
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
