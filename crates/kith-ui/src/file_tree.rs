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

#[derive(Debug)]
pub struct FileTree {
    pub remote: bool,
    /// Show dotfiles (names starting with `.`). `.git` itself is never shown.
    show_hidden: bool,
    /// Include git-ignored entries in listings. Remote listings are filtered
    /// client-side; local listings pass this through to the walker.
    include_ignored: bool,
    root: Option<PathBuf>,
    children: HashMap<String, Vec<FileEntry>>,
    expanded: BTreeSet<String>,
    error: Option<String>,
    truncated: bool,
    rows: Vec<VisibleRow>,
    /// Remote refresh is in flight: the next root response must reload every
    /// expanded directory instead of trusting the cached listings.
    refreshing: bool,
}

impl Default for FileTree {
    fn default() -> Self {
        Self {
            remote: false,
            show_hidden: false,
            include_ignored: true,
            root: None,
            children: HashMap::new(),
            expanded: BTreeSet::new(),
            error: None,
            truncated: false,
            rows: Vec::new(),
            refreshing: false,
        }
    }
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

    pub fn is_expanded(&self, rel_path: &str) -> bool {
        self.expanded.contains(rel_path)
    }

    pub fn show_hidden(&self) -> bool {
        self.show_hidden
    }

    pub fn include_ignored(&self) -> bool {
        self.include_ignored
    }

    /// Toggle dotfile visibility and re-filter already-loaded listings.
    /// Hidden entries are kept in `children` so toggling back is instant;
    /// remote trees simply re-filter what the server returned.
    pub fn set_show_hidden(&mut self, show: bool) {
        if self.show_hidden == show {
            return;
        }
        self.show_hidden = show;
        self.rebuild_rows();
    }

    /// Toggle git-ignored visibility. Local trees reload from disk (the walker
    /// needs the flag); remote trees re-filter what the server returned.
    pub fn set_include_ignored(&mut self, include: bool) {
        if self.include_ignored == include {
            return;
        }
        self.include_ignored = include;
        if self.remote {
            self.rebuild_rows();
        } else {
            self.refresh();
        }
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// Point the tree at a session working directory. Keeps expansion state when the path is unchanged.
    pub fn set_root(&mut self, root: Option<PathBuf>) {
        // `canonicalize` on Windows yields `\\?\C:\...`; strip the extended-length
        // prefix at the boundary so every consumer (header label, tooltip, file
        // operations, error text) sees the familiar drive path.
        let root =
            root.filter(|path| !path.as_os_str().is_empty()).map(|path| kith_paths::strip_verbatim_prefix(&path));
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

    /// Refresh the tree without an empty intermediate frame.
    ///
    /// Local trees read every expanded directory into a scratch map first and
    /// swap it in only on success, so a failed read keeps the previous rows.
    /// Remote trees keep the previous rows while the caller refetches: the
    /// root response replaces its listing in place and triggers the usual
    /// expanded-directory reloads, so the list never blanks out waiting for
    /// the network. Wasm builds have no local walker; their `refresh` is a
    /// no-op and the remote path drives reloads.
    pub fn refresh(&mut self) {
        if self.remote {
            // Keep the current rows on screen; `receive` reloads the expanded
            // directories once the fresh root listing lands.
            self.refreshing = true;
            return;
        }
        let Some(root) = self.root.clone() else {
            return;
        };
        let mut fresh: HashMap<String, Vec<FileEntry>> = HashMap::new();
        let mut truncated = false;
        let Ok((entries, dir_truncated)) = read_dir_entries(&root, "", self.include_ignored) else {
            return;
        };
        truncated |= dir_truncated;
        fresh.insert(String::new(), entries);

        // Reload parents before descendants so removed subtrees are pruned cleanly.
        let mut ordered: Vec<String> = self.expanded.iter().cloned().collect();
        ordered.sort_by_key(|path| (path.matches('/').count(), path.len()));
        let mut expanded = BTreeSet::new();
        for dir in ordered {
            let parent = dir.rsplit_once('/').map(|(head, _)| head).unwrap_or("");
            let Some(parent_entries) = fresh.get(parent) else { continue };
            if !parent_entries.iter().any(|entry| entry.is_dir && entry.rel_path == dir) {
                continue;
            }
            // A directory that vanished mid-refresh is pruned, not an error.
            if let Ok((entries, dir_truncated)) = read_dir_entries(&root, &dir, self.include_ignored) {
                truncated |= dir_truncated;
                fresh.insert(dir.clone(), entries);
                expanded.insert(dir);
            }
        }
        self.children = fresh;
        self.expanded = expanded;
        self.error = None;
        self.truncated = truncated;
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

    #[cfg(any(test, feature = "gpui", feature = "web"))]
    pub fn receive(&mut self, path: String, result: Result<kith_protocol::files::Contents, String>) -> Vec<String> {
        let mut reload = Vec::new();
        match result {
            Ok(kith_protocol::files::Contents::Directory { entries, truncated, .. }) => {
                // During a refresh the cached child listings are stale: an
                // expanded directory counts as needing a reload even though
                // `children` still holds its previous listing.
                let force_reload = self.refreshing && path.is_empty();
                for entry in &entries {
                    if entry.is_dir
                        && self.expanded.contains(&entry.rel_path)
                        && (force_reload || !self.children.contains_key(&entry.rel_path))
                    {
                        reload.push(entry.rel_path.clone());
                    }
                }
                if path.is_empty() {
                    // The root landing ends the in-flight refresh; nested
                    // listings arrive through the reloads above.
                    let stale: Vec<String> = self
                        .children
                        .keys()
                        .filter(|key| !key.is_empty() && !reload.iter().any(|dir| dir == *key))
                        .cloned()
                        .collect();
                    for key in stale {
                        self.children.remove(&key);
                    }
                    self.refreshing = false;
                }
                self.truncated |= truncated;
                // The server stamps `ignored` (and `is_hidden`) on remote
                // listings; keep them so the visibility toggles filter remote
                // rows the same way they filter local ones. Older servers omit
                // `ignored`, which defaults to false.
                let entries = entries
                    .into_iter()
                    .map(|mut entry| {
                        entry.is_hidden |= entry.name.starts_with('.');
                        entry
                    })
                    .collect();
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

    /// Load one directory for the initial `set_root` population. Refresh uses
    /// its own scratch-map path instead, so this stays a simple insert.
    fn load_dir(&mut self, rel_dir: &str) -> bool {
        let Some(root) = self.root.as_deref() else {
            return false;
        };
        match read_dir_entries(root, rel_dir, self.include_ignored) {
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
            if entry.name == ".git" {
                continue;
            }
            if entry.is_hidden && !self.show_hidden {
                continue;
            }
            if entry.ignored && !self.include_ignored {
                continue;
            }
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
fn read_dir_entries(root: &Path, rel_dir: &str, include_ignored: bool) -> Result<(Vec<FileEntry>, bool), String> {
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
        .git_ignore(!include_ignored)
        .git_global(!include_ignored)
        .git_exclude(!include_ignored)
        .ignore(!include_ignored)
        .parents(!include_ignored)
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
        let is_hidden = name.starts_with('.');
        entries.push(FileEntry { rel_path, name, is_dir, is_hidden, ignored: false });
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
fn read_dir_entries(_root: &Path, _rel_dir: &str, _include_ignored: bool) -> Result<(Vec<FileEntry>, bool), String> {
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
        // Default: hidden files filtered out, git-ignored entries shown.
        assert_eq!(
            top,
            vec![
                ("empty", true, 0),
                ("src", true, 0),
                ("target", true, 0),
                ("Cargo.toml", false, 0),
                ("ignored.log", false, 0),
                ("README.md", false, 0),
            ]
        );

        // Turning ignored off hides them again (walker reload).
        tree.set_include_ignored(false);
        let top: Vec<&str> = tree.rows().iter().map(|r| r.rel_path.as_str()).collect();
        assert_eq!(top, vec!["empty", "src", "Cargo.toml", "README.md"]);

        // Turning hidden on reveals dotfiles (but never .git itself).
        tree.set_show_hidden(true);
        let top: Vec<&str> = tree.rows().iter().map(|r| r.rel_path.as_str()).collect();
        assert!(top.contains(&".gitignore"), "expected .gitignore visible: {top:?}");
        assert!(!top.contains(&".git"), ".git must never show: {top:?}");
        tree.set_show_hidden(false);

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
            entries: vec![FileEntry {
                rel_path: "src".into(),
                name: "src".into(),
                is_dir: true,
                is_hidden: false,
                ignored: false,
            }],
            truncated: false,
        };
        let src_listing = || Contents::Directory {
            path: "/server/project/src".into(),
            parent: Some("/server/project".into()),
            entries: vec![FileEntry {
                rel_path: "src/lib.rs".into(),
                name: "lib.rs".into(),
                is_dir: false,
                is_hidden: false,
                ignored: false,
            }],
            truncated: false,
        };
        assert!(tree.receive(String::new(), Ok(root_listing())).is_empty());
        tree.toggle_dir("src");
        assert!(tree.needs_load("src"));
        assert!(tree.receive("src".into(), Ok(src_listing())).is_empty());
        assert!(!tree.needs_load("src"));
        assert_eq!(tree.rows().iter().map(|row| row.rel_path.as_str()).collect::<Vec<_>>(), ["src", "src/lib.rs"]);

        // Remote refresh keeps the previous rows until the refetch lands, so
        // the list never blanks out; the root response reloads expanded dirs.
        tree.refresh();
        assert_eq!(tree.rows().iter().map(|row| row.rel_path.as_str()).collect::<Vec<_>>(), ["src", "src/lib.rs"]);
        assert_eq!(tree.receive(String::new(), Ok(root_listing())), ["src"]);
        assert!(tree.receive("src".into(), Ok(src_listing())).is_empty());
        assert_eq!(tree.rows().iter().map(|row| row.rel_path.as_str()).collect::<Vec<_>>(), ["src", "src/lib.rs"]);
    }

    #[test]
    fn remote_tree_filters_server_stamped_ignored_and_hidden_entries() {
        use kith_protocol::files::Contents;
        let mut tree = FileTree { remote: true, ..Default::default() };
        tree.set_root(Some(PathBuf::from("/server/project")));
        let listing = || Contents::Directory {
            path: "/server/project".into(),
            parent: Some("/server".into()),
            entries: vec![
                FileEntry {
                    rel_path: "src".into(),
                    name: "src".into(),
                    is_dir: true,
                    is_hidden: false,
                    ignored: false,
                },
                FileEntry {
                    rel_path: "target".into(),
                    name: "target".into(),
                    is_dir: true,
                    is_hidden: false,
                    ignored: true,
                },
                FileEntry {
                    rel_path: ".env".into(),
                    name: ".env".into(),
                    is_dir: false,
                    is_hidden: true,
                    ignored: false,
                },
            ],
            truncated: false,
        };
        tree.receive(String::new(), Ok(listing()));
        // Defaults: ignored shown, hidden hidden.
        let rows: Vec<&str> = tree.rows().iter().map(|row| row.rel_path.as_str()).collect();
        assert_eq!(rows, vec!["src", "target"]);

        // Turning ignored off filters the server-stamped entries client-side.
        tree.set_include_ignored(false);
        let rows: Vec<&str> = tree.rows().iter().map(|row| row.rel_path.as_str()).collect();
        assert_eq!(rows, vec!["src"]);

        // Hidden entries stay hidden until the toggle is on.
        tree.set_show_hidden(true);
        let rows: Vec<&str> = tree.rows().iter().map(|row| row.rel_path.as_str()).collect();
        assert_eq!(rows, vec!["src", ".env"]);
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

    #[cfg(windows)]
    #[test]
    fn set_root_strips_windows_verbatim_prefix() {
        let mut tree = FileTree { remote: true, ..Default::default() };
        tree.set_root(Some(PathBuf::from(r"\\?\C:\Users\Admin\Projects\kith")));
        assert_eq!(tree.root(), Some(Path::new(r"C:\Users\Admin\Projects\kith")));
        assert_eq!(tree.root_label().as_deref(), Some("kith"));

        let mut tree = FileTree { remote: true, ..Default::default() };
        tree.set_root(Some(PathBuf::from(r"\\?\UNC\server\share\kith")));
        assert_eq!(tree.root(), Some(Path::new(r"\\server\share\kith")));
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
