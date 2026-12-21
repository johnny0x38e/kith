//! Session working-directory file tree state and chat file-reference formatting.
//!
//! Directories are read lazily one level at a time so large repositories stay fast.
#![cfg_attr(not(feature = "gpui"), allow(dead_code))]

use std::collections::{BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};

/// Maximum entries retained for a single directory level.
pub const MAX_DIR_ENTRIES: usize = 1000;

/// Cap raw entries inspected per directory before sorting so huge untracked folders cannot stall the UI.
const MAX_SCAN_ENTRIES: usize = MAX_DIR_ENTRIES * 4;

use kith_protocol::files::FileEntry;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleRow {
    pub rel_path: String,
    pub name: String,
    pub depth: usize,
    pub is_dir: bool,
    pub expanded: bool,
}

#[derive(Debug, Default)]
pub struct FileTree {
    pub remote: bool,
    root: Option<PathBuf>,
    children: HashMap<String, Vec<FileEntry>>,
    expanded: BTreeSet<String>,
    error: Option<String>,
    truncated: bool,
    rows: Vec<VisibleRow>,
}

impl FileTree {
    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    pub fn root_label(&self) -> Option<String> {
        let root = self.root.as_deref()?;
        if let Some(name) = root.file_name() {
            let text = name.to_string_lossy();
            if !text.is_empty() {
                return Some(text.into_owned());
            }
        }
        Some(root.display().to_string())
    }

    pub fn rows(&self) -> &[VisibleRow] {
        &self.rows
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// Point the tree at a session working directory. Keeps expansion state when the path is unchanged.
    pub fn set_root(&mut self, root: Option<PathBuf>) {
        let root = root.filter(|path| !path.as_os_str().is_empty());
        if self.root == root {
            return;
        }
        self.root = root;
        self.children.clear();
        self.expanded.clear();
        self.error = None;
        self.truncated = false;
        self.rows.clear();

        if self.root.is_some() && !self.remote {
            self.load_dir("");
            self.rebuild_rows();
        }
    }

    /// Re-read the root and any directories that are still expanded.
    pub fn refresh(&mut self) {
        if self.remote {
            self.children.clear();
            self.rows.clear();
            self.error = None;
            self.truncated = false;
            return;
        }
        if self.root.is_none() {
            self.children.clear();
            self.expanded.clear();
            self.error = None;
            self.truncated = false;
            self.rows.clear();
            return;
        }

        let prev_expanded: Vec<String> = self.expanded.iter().cloned().collect();
        self.children.clear();
        self.expanded.clear();
        self.error = None;
        self.truncated = false;

        if !self.load_dir("") {
            self.rows.clear();
            return;
        }

        // Reload parents before descendants so removed subtrees are pruned cleanly.
        let mut ordered = prev_expanded;
        ordered.sort_by_key(|path| (path.matches('/').count(), path.len()));
        for dir in ordered {
            if self.parent_contains_dir(&dir) && self.load_dir(&dir) {
                self.expanded.insert(dir);
            }
        }
        self.rebuild_rows();
    }

    /// Expand or collapse a directory by its relative path.
    pub fn toggle_dir(&mut self, rel_path: &str) {
        if self.root.is_none() {
            return;
        }
        if self.expanded.remove(rel_path) {
            self.rebuild_rows();
            return;
        }
        self.error = None;
        if !self.remote && !self.children.contains_key(rel_path) && !self.load_dir(rel_path) {
            return;
        }
        self.expanded.insert(rel_path.to_owned());
        self.rebuild_rows();
    }

    fn parent_contains_dir(&self, rel_path: &str) -> bool {
        let parent = rel_path.rsplit_once('/').map(|(head, _)| head).unwrap_or("");
        self.children
            .get(parent)
            .is_some_and(|entries| entries.iter().any(|entry| entry.is_dir && entry.rel_path == rel_path))
    }

    #[cfg(any(test, feature = "gpui", feature = "web"))]
    pub fn receive(&mut self, path: String, result: Result<kith_protocol::files::Contents, String>) -> Vec<String> {
        let mut reload = Vec::new();
        match result {
            Ok(kith_protocol::files::Contents::Directory { entries, truncated, .. }) => {
                for entry in &entries {
                    if entry.is_dir
                        && self.expanded.contains(&entry.rel_path)
                        && !self.children.contains_key(&entry.rel_path)
                    {
                        reload.push(entry.rel_path.clone());
                    }
                }
                self.truncated |= truncated;
                self.children.insert(path, entries);
            }
            Err(err) => {
                self.expanded.remove(&path);
                self.error = Some(err);
            }
            _ => {}
        }
        self.rebuild_rows();
        reload
    }

    #[cfg(any(test, feature = "gpui", feature = "web"))]
    pub fn needs_load(&self, path: &str) -> bool {
        self.remote && self.expanded.contains(path) && !self.children.contains_key(path)
    }

    fn load_dir(&mut self, rel_dir: &str) -> bool {
        let Some(root) = self.root.as_deref() else {
            return false;
        };
        match read_dir_entries(root, rel_dir) {
            Ok((entries, truncated)) => {
                self.children.insert(rel_dir.to_owned(), entries);
                self.truncated |= truncated;
                true
            }
            Err(err) => {
                self.error = Some(err);
                false
            }
        }
    }

    fn rebuild_rows(&mut self) {
        self.rows.clear();
        self.push_children("", 0);
    }

    fn push_children(&mut self, dir: &str, depth: usize) {
        let Some(entries) = self.children.get(dir).cloned() else {
            return;
        };
        for entry in entries {
            let expanded = entry.is_dir && self.expanded.contains(&entry.rel_path);
            let rel_path = entry.rel_path;
            self.rows.push(VisibleRow {
                rel_path: rel_path.clone(),
                name: entry.name,
                depth,
                is_dir: entry.is_dir,
                expanded,
            });
            if expanded {
                self.push_children(&rel_path, depth + 1);
            }
        }
    }
}

/// Format a file reference snippet to insert into `existing` at UTF-8 byte offset `cursor`.
pub fn format_file_reference(existing: &str, cursor: usize, rel_path: &str) -> String {
    let normalized = rel_path.replace('\\', "/");
    let mention = if normalized.chars().any(|ch| ch.is_whitespace() || ch == '"') {
        let escaped = normalized.replace('"', "\\\"");
        format!("@\"{escaped}\"")
    } else {
        format!("@{normalized}")
    };

    let pos = existing.floor_char_boundary(cursor.min(existing.len()));
    let before = &existing[..pos];
    let after = &existing[pos..];

    let mut out = String::with_capacity(mention.len() + 2);
    if !before.is_empty() && !before.ends_with(char::is_whitespace) {
        out.push(' ');
    }
    out.push_str(&mention);
    if after.is_empty() || !after.starts_with(char::is_whitespace) {
        out.push(' ');
    }
    out
}

fn normalize_rel_path(path: &Path) -> String {
    path.components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn is_safe_rel_dir(rel_dir: &str) -> bool {
    if rel_dir.is_empty() {
        return true;
    }
    let path = Path::new(rel_dir);
    !path.is_absolute() && path.components().all(|c| matches!(c, Component::Normal(_)))
}

#[cfg(not(target_family = "wasm"))]
fn read_dir_entries(root: &Path, rel_dir: &str) -> Result<(Vec<FileEntry>, bool), String> {
    use ignore::WalkBuilder;

    if !is_safe_rel_dir(rel_dir) {
        return Err(format!("invalid directory path: {rel_dir}"));
    }

    let target = if rel_dir.is_empty() { root.to_path_buf() } else { root.join(rel_dir) };
    let meta = std::fs::metadata(&target).map_err(|err| format!("{}: {err}", target.display()))?;
    if !meta.is_dir() {
        return Err(format!("not a directory: {}", target.display()));
    }

    let mut builder = WalkBuilder::new(&target);
    builder
        .max_depth(Some(1))
        .hidden(false)
        .require_git(false)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .ignore(true)
        .parents(true)
        .filter_entry(|entry| {
            !(entry.depth() > 0 && entry.file_name() == ".git" && entry.file_type().is_some_and(|ft| ft.is_dir()))
        });

    let mut entries = Vec::new();
    let mut truncated = false;
    for result in builder.build() {
        let Ok(entry) = result else {
            continue;
        };
        if entry.depth() == 0 {
            continue;
        }
        if entries.len() >= MAX_SCAN_ENTRIES {
            truncated = true;
            break;
        }
        let Ok(rel) = entry.path().strip_prefix(root) else {
            continue;
        };
        let rel_path = normalize_rel_path(rel);
        if rel_path.is_empty() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_dir = entry.file_type().is_some_and(|ft| ft.is_dir());
        entries.push(FileEntry { rel_path, name, is_dir });
    }

    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });

    if entries.len() > MAX_DIR_ENTRIES {
        entries.truncate(MAX_DIR_ENTRIES);
        truncated = true;
    }

    Ok((entries, truncated))
}

#[cfg(target_family = "wasm")]
fn read_dir_entries(_root: &Path, _rel_dir: &str) -> Result<(Vec<FileEntry>, bool), String> {
    Err("local filesystem browsing is unavailable in the browser".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn sorts_dirs_before_files_and_respects_gitignore() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join(".gitignore"), "ignored.log\ntarget/\n").unwrap();
        fs::create_dir(root.join(".git")).unwrap();
        fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::create_dir(root.join("target")).unwrap();
        fs::write(root.join("target/app"), "bin").unwrap();
        fs::create_dir_all(root.join("src/nested")).unwrap();
        fs::write(root.join("src/nested/mod.rs"), "// nested").unwrap();
        fs::write(root.join("src/lib.rs"), "// lib").unwrap();
        fs::write(root.join("src/ignored.log"), "skip").unwrap();
        fs::create_dir(root.join("empty")).unwrap();
        fs::write(root.join("README.md"), "# Kith").unwrap();
        fs::write(root.join("Cargo.toml"), "[package]").unwrap();
        fs::write(root.join("ignored.log"), "skip").unwrap();

        let mut tree = FileTree::default();
        tree.set_root(Some(root.to_path_buf()));

        assert!(tree.error().is_none());
        let top: Vec<(&str, bool, usize)> =
            tree.rows().iter().map(|r| (r.rel_path.as_str(), r.is_dir, r.depth)).collect();
        assert_eq!(
            top,
            vec![
                ("empty", true, 0),
                ("src", true, 0),
                (".gitignore", false, 0),
                ("Cargo.toml", false, 0),
                ("README.md", false, 0),
            ]
        );

        tree.toggle_dir("src");
        let expanded: Vec<(&str, bool, usize, bool)> =
            tree.rows().iter().map(|r| (r.rel_path.as_str(), r.is_dir, r.depth, r.expanded)).collect();
        assert_eq!(
            expanded,
            vec![
                ("empty", true, 0, false),
                ("src", true, 0, true),
                ("src/nested", true, 1, false),
                ("src/lib.rs", false, 1, false),
                (".gitignore", false, 0, false),
                ("Cargo.toml", false, 0, false),
                ("README.md", false, 0, false),
            ]
        );

        // Expanding an empty directory succeeds and stays marked as a directory.
        tree.toggle_dir("empty");
        assert!(tree.rows().iter().any(|r| r.rel_path == "empty" && r.is_dir && r.expanded));

        // Same root preserves expanded directories.
        tree.set_root(Some(root.to_path_buf()));
        assert!(tree.rows().iter().any(|r| r.rel_path == "src/lib.rs"));

        // Collapsing hides descendants.
        tree.toggle_dir("src");
        assert!(!tree.rows().iter().any(|r| r.rel_path == "src/lib.rs"));
    }

    #[test]
    fn refresh_picks_up_new_files_and_prunes_deleted_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("docs")).unwrap();
        fs::create_dir(root.join("tmp_dir")).unwrap();
        fs::write(root.join("docs/a.md"), "a").unwrap();

        let mut tree = FileTree::default();
        tree.set_root(Some(root.to_path_buf()));
        tree.toggle_dir("docs");
        tree.toggle_dir("tmp_dir");

        fs::write(root.join("docs/b.md"), "b").unwrap();
        fs::remove_dir(root.join("tmp_dir")).unwrap();
        tree.refresh();

        assert!(tree.error().is_none());
        let paths: Vec<&str> = tree.rows().iter().map(|r| r.rel_path.as_str()).collect();
        assert_eq!(paths, vec!["docs", "docs/a.md", "docs/b.md"]);
    }

    #[test]
    fn remote_tree_loads_expanded_directories_and_reloads_them_on_refresh() {
        use kith_protocol::files::Contents;
        let mut tree = FileTree { remote: true, ..Default::default() };
        tree.set_root(Some(PathBuf::from("/server/project")));
        assert!(tree.rows().is_empty());
        let root_listing = || Contents::Directory {
            path: "/server/project".into(),
            parent: Some("/server".into()),
            entries: vec![FileEntry { rel_path: "src".into(), name: "src".into(), is_dir: true }],
            truncated: false,
        };
        let src_listing = || Contents::Directory {
            path: "/server/project/src".into(),
            parent: Some("/server/project".into()),
            entries: vec![FileEntry { rel_path: "src/lib.rs".into(), name: "lib.rs".into(), is_dir: false }],
            truncated: false,
        };
        assert!(tree.receive(String::new(), Ok(root_listing())).is_empty());
        tree.toggle_dir("src");
        assert!(tree.needs_load("src"));
        assert!(tree.receive("src".into(), Ok(src_listing())).is_empty());
        assert!(!tree.needs_load("src"));
        assert_eq!(tree.rows().iter().map(|row| row.rel_path.as_str()).collect::<Vec<_>>(), ["src", "src/lib.rs"]);

        tree.refresh();
        assert!(tree.rows().is_empty());
        assert_eq!(tree.receive(String::new(), Ok(root_listing())), ["src"]);
        assert!(tree.receive("src".into(), Ok(src_listing())).is_empty());
        assert_eq!(tree.rows().iter().map(|row| row.rel_path.as_str()).collect::<Vec<_>>(), ["src", "src/lib.rs"]);
    }

    #[test]
    fn missing_root_reports_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("does-not-exist");

        let mut tree = FileTree::default();
        tree.set_root(Some(missing));

        assert!(tree.rows().is_empty());
        assert!(tree.error().is_some());
    }

    #[test]
    fn formats_file_references_with_spacing_and_quotes() {
        assert_eq!(format_file_reference("", 0, "src/app.rs"), "@src/app.rs ");
        assert_eq!(format_file_reference("check", 5, "src/app.rs"), " @src/app.rs ");
        assert_eq!(format_file_reference("check ", 6, "src/app.rs"), "@src/app.rs ");
        assert_eq!(format_file_reference("check this", 6, "src/app.rs"), "@src/app.rs ");
        assert_eq!(format_file_reference("check this", 5, "src/app.rs"), " @src/app.rs");
        assert_eq!(format_file_reference("看下文件", 6, "src/app.rs"), " @src/app.rs ");
        assert_eq!(format_file_reference("", 0, "docs/my notes.md"), "@\"docs/my notes.md\" ");
        assert_eq!(format_file_reference("", 0, r"src\win\mod.rs"), "@src/win/mod.rs ");
    }
}
