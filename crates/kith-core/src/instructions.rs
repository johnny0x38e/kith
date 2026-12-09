//! Project instruction file discovery, hierarchical merging, and content-hash incremental reload.
//!
//! Per Q12, Kith reads `AGENTS.md` and `CLAUDE.md` only (never `KITH.md`). Directories are walked
//! from the nearest Git root down to the session `cwd` (or `cwd` alone when no `.git` ancestor
//! exists), merging broader parent rules before narrower child rules.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Supported project instruction filenames in per-directory merge order.
pub const INSTRUCTION_FILE_NAMES: &[&str] = &["AGENTS.md", "CLAUDE.md"];

/// Maximum UTF-8 byte size kept per instruction file.
pub const MAX_INSTRUCTION_FILE_BYTES: usize = 32 * 1024;

/// Maximum combined UTF-8 byte size across all merged instruction files.
pub const MAX_INSTRUCTIONS_TOTAL_BYTES: usize = 64 * 1024;

/// One loaded project instruction file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstructionEntry {
    pub path: PathBuf,
    pub display_path: String,
    pub hash: u64,
    pub content: String,
    pub truncated: bool,
}

/// Summary returned by [`InstructionCache::refresh`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstructionRefresh {
    pub changed: bool,
    pub added: Vec<PathBuf>,
    pub updated: Vec<PathBuf>,
    pub removed: Vec<PathBuf>,
}

/// Incremental cache of project instruction files keyed by path and content hash.
#[derive(Debug, Clone, Default)]
pub struct InstructionCache {
    entries: Vec<InstructionEntry>,
    rendered: String,
}

impl InstructionCache {
    pub fn entries(&self) -> &[InstructionEntry] {
        &self.entries
    }

    pub fn rendered(&self) -> &str {
        &self.rendered
    }

    /// Re-scan instruction files for `cwd`. Only rebuilds the rendered block when the ordered list
    /// of paths or any file's content hash changed.
    pub fn refresh(&mut self, cwd: &Path) -> InstructionRefresh {
        let next = discover_and_load(cwd);
        let prev_by_path: HashMap<&Path, u64> =
            self.entries.iter().map(|entry| (entry.path.as_path(), entry.hash)).collect();
        let next_by_path: HashMap<&Path, u64> = next.iter().map(|entry| (entry.path.as_path(), entry.hash)).collect();

        let mut added = Vec::new();
        let mut updated = Vec::new();
        let mut removed = Vec::new();

        for entry in &next {
            match prev_by_path.get(entry.path.as_path()) {
                None => added.push(entry.path.clone()),
                Some(&old_hash) if old_hash != entry.hash => updated.push(entry.path.clone()),
                Some(_) => {}
            }
        }
        for entry in &self.entries {
            if !next_by_path.contains_key(entry.path.as_path()) {
                removed.push(entry.path.clone());
            }
        }

        let same_order = self.entries.len() == next.len()
            && self.entries.iter().zip(&next).all(|(a, b)| a.path == b.path && a.hash == b.hash);

        if same_order {
            return InstructionRefresh::default();
        }

        self.entries = next;
        self.rendered = render_entries(&self.entries);
        InstructionRefresh { changed: true, added, updated, removed }
    }
}

/// Discover directories from project root down to `cwd`.
///
/// If an ancestor contains `.git` (directory or worktree file), returns `[git_root, ..., cwd]`.
/// Otherwise returns `[cwd]` so unrelated parent directories outside a repository are never read.
fn ancestor_chain(cwd: &Path) -> (PathBuf, Vec<PathBuf>) {
    let base = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    let mut chain = Vec::new();
    let mut found_git = false;

    let mut current = Some(base.as_path());
    while let Some(dir) = current {
        chain.push(dir.to_path_buf());
        if dir.join(".git").exists() {
            found_git = true;
            break;
        }
        current = dir.parent();
    }

    if found_git {
        chain.reverse();
        let root = chain.first().cloned().unwrap_or_else(|| base.clone());
        (root, chain)
    } else {
        (base.clone(), vec![base])
    }
}

fn discover_and_load(cwd: &Path) -> Vec<InstructionEntry> {
    if !cwd.is_dir() {
        return Vec::new();
    }

    let (root, dirs) = ancestor_chain(cwd);
    let mut seen_canonical = HashSet::new();
    let mut entries = Vec::new();
    let mut total_bytes = 0usize;

    'outer: for dir in dirs {
        for &name in INSTRUCTION_FILE_NAMES {
            let candidate = dir.join(name);
            let Ok(meta) = std::fs::metadata(&candidate) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let canonical = std::fs::canonicalize(&candidate).unwrap_or_else(|_| candidate.clone());
            if !seen_canonical.insert(canonical.clone()) {
                continue;
            }
            let Ok(raw_bytes) = std::fs::read(&candidate) else {
                continue;
            };
            let raw_text = String::from_utf8_lossy(&raw_bytes);
            let trimmed = raw_text.trim();
            if trimmed.is_empty() {
                continue;
            }

            let remaining = MAX_INSTRUCTIONS_TOTAL_BYTES.saturating_sub(total_bytes);
            if remaining == 0 {
                break 'outer;
            }

            let cap = MAX_INSTRUCTION_FILE_BYTES.min(remaining);
            let (content, truncated) = truncate_utf8_bytes(trimmed, cap);
            total_bytes = total_bytes.saturating_add(content.len());

            let display_path = candidate
                .strip_prefix(&root)
                .ok()
                .map(normalize_display_path)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| name.to_owned());

            entries.push(InstructionEntry {
                path: canonical,
                display_path,
                hash: fnv1a_64(&raw_bytes),
                content,
                truncated,
            });
        }
    }

    entries
}

fn render_entries(entries: &[InstructionEntry]) -> String {
    if entries.is_empty() {
        return String::new();
    }
    let mut out = String::from("# Project Instructions\n");
    for entry in entries {
        out.push_str("\n## ");
        out.push_str(&entry.display_path);
        out.push('\n');
        out.push_str(&entry.content);
        if entry.truncated {
            out.push_str("\n[instruction file truncated]");
        }
        out.push('\n');
    }
    out.trim_end().to_owned()
}

fn truncate_utf8_bytes(text: &str, max_bytes: usize) -> (String, bool) {
    if text.len() <= max_bytes {
        return (text.to_owned(), false);
    }
    let cut = text.floor_char_boundary(max_bytes);
    (text[..cut].to_owned(), true)
}

fn normalize_display_path(path: &Path) -> String {
    path.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/")
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    const OFFSET: u64 = 0xcbf29ce484222325;
    const PRIME: u64 = 0x100000001b3;
    let mut hash = OFFSET;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn merges_parent_to_child_agents_and_claude_and_ignores_kith_md() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir(root.join(".git")).unwrap();
        fs::write(root.join("AGENTS.md"), "root agents rule").unwrap();
        fs::write(root.join("KITH.md"), "must never be loaded").unwrap();

        let sub = root.join("crates/app");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join("CLAUDE.md"), "sub claude rule").unwrap();
        fs::write(sub.join("AGENTS.md"), "sub agents rule").unwrap();

        let mut cache = InstructionCache::default();
        let first = cache.refresh(&sub);
        assert!(first.changed);
        assert_eq!(first.added.len(), 3);
        assert!(first.updated.is_empty());
        assert!(first.removed.is_empty());

        let names: Vec<&str> = cache.entries().iter().map(|e| e.display_path.as_str()).collect();
        assert_eq!(names, vec!["AGENTS.md", "crates/app/AGENTS.md", "crates/app/CLAUDE.md"]);

        let rendered = cache.rendered();
        let p1 = rendered.find("root agents rule").unwrap();
        let p2 = rendered.find("sub agents rule").unwrap();
        let p3 = rendered.find("sub claude rule").unwrap();
        assert!(p1 < p2 && p2 < p3);
        assert!(!rendered.contains("must never be loaded"));
    }

    #[test]
    fn incremental_refresh_tracks_hash_updates_additions_and_removals() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir(root.join(".git")).unwrap();
        fs::write(root.join("AGENTS.md"), "v1").unwrap();

        let mut cache = InstructionCache::default();
        let r1 = cache.refresh(root);
        assert!(r1.changed);
        assert_eq!(r1.added.len(), 1);

        // Unchanged content yields no reload.
        let r2 = cache.refresh(root);
        assert!(!r2.changed);
        assert!(r2.added.is_empty() && r2.updated.is_empty() && r2.removed.is_empty());

        // Modifying content triggers incremental update.
        fs::write(root.join("AGENTS.md"), "v2").unwrap();
        fs::write(root.join("CLAUDE.md"), "extra").unwrap();
        let r3 = cache.refresh(root);
        assert!(r3.changed);
        assert_eq!(r3.updated.len(), 1);
        assert_eq!(r3.added.len(), 1);
        assert!(cache.rendered().contains("v2"));
        assert!(cache.rendered().contains("extra"));

        // Removing a file removes it from the rendered block.
        fs::remove_file(root.join("CLAUDE.md")).unwrap();
        let r4 = cache.refresh(root);
        assert!(r4.changed);
        assert_eq!(r4.removed.len(), 1);
        assert!(!cache.rendered().contains("extra"));
    }

    #[test]
    fn without_git_root_reads_only_cwd() {
        let tmp = tempfile::tempdir().unwrap();
        let parent = tmp.path();
        let child = parent.join("nested");
        fs::create_dir(&child).unwrap();
        fs::write(parent.join("AGENTS.md"), "outside rule").unwrap();
        fs::write(child.join("AGENTS.md"), "local rule").unwrap();

        let mut cache = InstructionCache::default();
        cache.refresh(&child);
        assert_eq!(cache.entries().len(), 1);
        assert!(cache.rendered().contains("local rule"));
        assert!(!cache.rendered().contains("outside rule"));
    }

    #[test]
    fn caps_large_instruction_files() {
        let tmp = tempfile::tempdir().unwrap();
        let big = "a".repeat(MAX_INSTRUCTION_FILE_BYTES + 1024);
        fs::write(tmp.path().join("AGENTS.md"), big).unwrap();

        let mut cache = InstructionCache::default();
        cache.refresh(tmp.path());
        assert_eq!(cache.entries().len(), 1);
        assert!(cache.entries()[0].truncated);
        assert_eq!(cache.entries()[0].content.len(), MAX_INSTRUCTION_FILE_BYTES);
        assert!(cache.rendered().contains("[instruction file truncated]"));
    }
}
