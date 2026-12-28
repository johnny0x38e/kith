use kith_protocol::files::{Browse, Contents, FileEntry};
use std::io::{self, Read};
use std::path::{Component, Path};

const LIMIT: usize = 1000;
const MAX_BYTES: u64 = 512 * 1024;
/// Bounds for the recursive workspace search: at most this many raw entries
/// are visited and at most this many matches are returned. Walking stops as
/// soon as a bound is hit, so a huge or pathological tree cannot stall the
/// request; the response reports truncation instead of silently dropping.
const SEARCH_SCAN_LIMIT: usize = 50_000;
const SEARCH_RESULT_LIMIT: usize = 500;

fn denied() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "path unavailable for preview")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Tree,
    Preview,
    Download,
}

/// Upper bound for a remote file downloaded for local opening (25 MiB, the
/// same limit as artifact content).
const MAX_DOWNLOAD_BYTES: u64 = 25 * 1024 * 1024;

pub(crate) fn browse(req: Browse, cwd: Option<&str>, home: Option<&Path>) -> io::Result<Contents> {
    let mut private = Vec::new();
    if let Some(home) = home {
        private.push(home.canonicalize()?);
        let data = kith_paths::data(home);
        private.push(data.canonicalize().unwrap_or(data));
    }
    if let Browse::Folders { path } = req {
        let dir = crate::session::expand_home(&path);
        if !dir.is_absolute() {
            return Err(denied());
        }
        let dir = dir.canonicalize()?;
        return list(&dir, &dir, true, &private);
    }
    let root = Path::new(cwd.ok_or_else(denied)?).canonicalize()?;
    if private.first().is_some_and(|home| kith_sandbox::is_workspace(home, &root)) {
        private.remove(0);
    }
    match &req {
        Browse::Search { query, show_hidden, include_ignored, .. } => {
            return search_workspace(
                &root,
                &private,
                query,
                SearchVisibility { show_hidden: *show_hidden, include_ignored: *include_ignored },
                false,
            );
        }
        Browse::ProjectSearch { query, show_hidden, include_ignored, .. } => {
            return search_workspace(
                &root,
                &private,
                query,
                SearchVisibility { show_hidden: *show_hidden, include_ignored: *include_ignored },
                true,
            );
        }
        _ => {}
    }
    let (raw, mode) = match req {
        Browse::Tree { path, .. } => (path, Mode::Tree),
        Browse::Preview { path, .. } => (path, Mode::Preview),
        Browse::Download { path, .. } => (path, Mode::Download),
        Browse::Folders { .. } | Browse::Before { .. } | Browse::Search { .. } | Browse::ProjectSearch { .. } => {
            return Err(denied());
        }
    };
    let path = Path::new(&raw);
    let rel = if path.is_absolute() { path.strip_prefix(&root).map_err(|_| denied())? } else { path };
    let mut target = root.clone();
    for part in rel.components() {
        if part == Component::CurDir {
            continue;
        }
        let Component::Normal(name) = part else { return Err(denied()) };
        if name == ".git" {
            return Err(denied());
        }
        target.push(name);
        if private.iter().any(|p| target.starts_with(p)) {
            return Err(denied());
        }
        match target.symlink_metadata() {
            Ok(meta) if meta.is_symlink() => return Err(denied()),
            Err(err) if mode == Mode::Preview && err.kind() == io::ErrorKind::NotFound => {
                return Ok(Contents::Text { text: None });
            }
            result => {
                result?;
            }
        }
    }
    if !target.canonicalize()?.starts_with(&root) {
        return Err(denied());
    }
    if mode == Mode::Tree {
        return list(&root, &target, false, &private);
    }
    let meta = target.metadata()?;
    if mode == Mode::Download {
        if !meta.is_file() || meta.len() > MAX_DOWNLOAD_BYTES {
            return Err(denied());
        }
        let mut bytes = Vec::new();
        std::fs::File::open(&target)?.take(MAX_DOWNLOAD_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_DOWNLOAD_BYTES {
            return Err(denied());
        }
        let file_name =
            target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "download".into());
        return Ok(Contents::Binary { file_name, bytes });
    }
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return Err(denied());
    }
    let mut text = String::new();
    std::fs::File::open(target)?.take(MAX_BYTES + 1).read_to_string(&mut text)?;
    if text.len() as u64 > MAX_BYTES || text.contains('\0') {
        return Err(denied());
    }
    Ok(Contents::Text { text: Some(text) })
}

#[derive(Clone, Copy)]
struct SearchVisibility {
    show_hidden: bool,
    include_ignored: bool,
}

/// Return whether all characters in `needle` appear in order in `haystack` (both already lowercased).
fn is_subsequence(haystack: &str, needle: &str) -> bool {
    let mut chars = needle.chars();
    let Some(mut wanted) = chars.next() else {
        return true;
    };
    for ch in haystack.chars() {
        if ch == wanted {
            let Some(next) = chars.next() else {
                return true;
            };
            wanted = next;
        }
    }
    false
}

/// Rank a search hit so the most useful entries surface first when the result
/// cap truncates: exact-name matches beat path-only matches, path-only beats
/// fuzzy subsequence matches, directories beat files inside each tier,
/// shallower paths win, then lexical order keeps the output deterministic.
/// Lower is better.
fn search_rank(entry: &FileEntry, needle: &str) -> (u8, u8, usize, String) {
    let name_lower = entry.name.to_lowercase();
    let tier = if name_lower == needle {
        0
    } else if name_lower.starts_with(needle) {
        1
    } else if name_lower.contains(needle) {
        2
    } else if entry.rel_path.to_lowercase().contains(needle) {
        3
    } else {
        4
    };
    let depth = entry.rel_path.matches('/').count();
    (tier, u8::from(!entry.is_dir), depth, entry.rel_path.to_lowercase())
}

/// Depth cap for descending into a gitignored directory while ignored entries
/// are shown: a shallow look inside `node_modules`/`target` is useful, a full
/// recursive walk of one would eat the whole scan budget.
const SEARCH_IGNORED_DIR_MAX_DEPTH: usize = 2;

fn build_search_matcher(root: &Path) -> Option<ignore::gitignore::Gitignore> {
    let mut m = ignore::gitignore::GitignoreBuilder::new(root);
    m.add(root.join(".gitignore"));
    m.add(root.join(".ignore"));
    m.build().ok()
}

/// Whether any ancestor (or the entry itself) is gitignored, per the root matcher.
fn search_path_is_ignored(entry_path: &Path, is_dir: bool, matcher: &Option<ignore::gitignore::Gitignore>) -> bool {
    let Some(matcher) = matcher else { return false };
    matcher.matched(entry_path, is_dir).is_ignore()
}

/// `filter_entry` prune for the recursive search: never descend into `.git`
/// or private data dirs, and — while ignored entries are shown — only look
/// `SEARCH_IGNORED_DIR_MAX_DEPTH` levels into an ignored directory, so a
/// `node_modules` subtree cannot eat the whole scan budget. With ignored
/// entries hidden the walker's own gitignore filters already prune those
/// directories before descent.
fn search_entry_kept(
    entry: &ignore::DirEntry,
    root: &Path,
    private: &[std::path::PathBuf],
    matcher: &Option<ignore::gitignore::Gitignore>,
    visibility: SearchVisibility,
) -> bool {
    if entry.depth() == 0 {
        return true;
    }
    if entry.file_name() == ".git" {
        return false;
    }
    if private.iter().any(|p| entry.path().starts_with(p)) {
        return false;
    }
    if !visibility.include_ignored {
        return true;
    }
    let Some(kind) = entry.file_type() else { return true };
    if !kind.is_dir() {
        return true;
    }
    // Untangle the relative depth below the ignored ancestor's root: walk
    // ancestors until one is ignored, then cap by depth below it.
    let Ok(rel) = entry.path().strip_prefix(root) else { return true };
    let parts: Vec<_> = rel.components().collect();
    for end in 1..=parts.len() {
        let prefix: std::path::PathBuf = parts[..end].iter().map(|c| c.as_os_str()).collect();
        let prefix_is_dir = end < parts.len() || kind.is_dir();
        if search_path_is_ignored(&root.join(&prefix), prefix_is_dir, matcher) {
            return parts.len() - end <= SEARCH_IGNORED_DIR_MAX_DEPTH;
        }
    }
    true
}

/// Recursively search the workspace by file name. The walker mirrors the
/// one-level `list` rules (never `.git`, never private data dirs, symlinks
/// are not followed by default). The `ignore` crate applies the gitignore and
/// hidden filters itself so the walker *prunes* filtered directories before
/// descending — with ignored entries hidden, `node_modules` and friends cost
/// nothing, and the scan budget goes to visible files only. When ignored
/// entries are shown the walker still prunes `.git`/private dirs and stops
/// below `SEARCH_IGNORED_DIR_MAX_DEPTH` inside ignored directories; the root
/// matcher stamps each hit `ignored` so the client can dim those rows.
fn search_workspace(
    root: &Path,
    private: &[std::path::PathBuf],
    query: &str,
    visibility: SearchVisibility,
    list_top_on_empty: bool,
) -> io::Result<Contents> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() && !list_top_on_empty {
        return Ok(Contents::SearchResults { entries: Vec::new() });
    }
    let mut builder = ignore::WalkBuilder::new(root);
    builder
        .hidden(!visibility.show_hidden)
        .require_git(false)
        .follow_links(false)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .ignore(true)
        .parents(true);
    if needle.is_empty() {
        builder.max_depth(Some(1));
    }
    // Gitignore/Hidden pruning sets the walker's shape; when the caller wants
    // to *see* ignored entries, open the filters back up but cap the depth
    // spent inside any ignored directory. Hidden entries stay pruned unless
    // shown: with `show_hidden` off, dot dirs are never descended.
    if visibility.include_ignored {
        builder.git_ignore(false).git_global(false).git_exclude(false).ignore(false).parents(false);
    }
    let matcher = build_search_matcher(root);
    let filter_matcher = build_search_matcher(root);
    let root_owned = root.to_path_buf();
    let private_owned: Vec<std::path::PathBuf> = private.to_vec();
    builder
        .filter_entry(move |entry| search_entry_kept(entry, &root_owned, &private_owned, &filter_matcher, visibility));

    let mut entries = Vec::new();
    let mut scanned = 0usize;
    for result in builder.build() {
        let Ok(entry) = result else { continue };
        if entry.depth() == 0 {
            continue;
        }
        scanned += 1;
        if scanned > SEARCH_SCAN_LIMIT {
            break;
        }
        let name = entry.file_name().to_string_lossy();
        // `.git` and private dirs are pruned by `filter_entry`; this stays as a
        // belt-and-braces check for entries the walker still surfaces.
        if name == ".git" || private.iter().any(|p| entry.path().starts_with(p)) {
            continue;
        }
        let Some(kind) = entry.file_type() else { continue };
        let is_dir = kind.is_dir();
        if !is_dir && !kind.is_file() {
            continue;
        }
        let is_hidden = name.starts_with('.');
        // The walker already prunes hidden/ignored entries per the toggles;
        // the matcher only stamps the survivors so the client can dim the
        // ignored ones it asked to see.
        let ignored = search_path_is_ignored(entry.path(), is_dir, &matcher);
        if ignored && !visibility.include_ignored {
            continue;
        }
        let rel_path = entry
            .path()
            .strip_prefix(root)
            .map_err(|_| denied())?
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        if rel_path.is_empty() {
            continue;
        }
        if !needle.is_empty() {
            let name_lower = name.to_lowercase();
            let path_lower = rel_path.to_lowercase();
            let hit =
                name_lower.contains(&needle) || path_lower.contains(&needle) || is_subsequence(&path_lower, &needle);
            if !hit {
                continue;
            }
        }
        entries.push(FileEntry { rel_path, name: name.into_owned(), is_dir, is_hidden, ignored });
        if entries.len() > SEARCH_RESULT_LIMIT {
            break;
        }
    }
    if needle.is_empty() {
        entries.sort_by_cached_key(|entry| (u8::from(!entry.is_dir), entry.rel_path.to_lowercase()));
    } else {
        entries.sort_by_cached_key(|entry| search_rank(entry, &needle));
    }
    entries.truncate(SEARCH_RESULT_LIMIT);
    Ok(Contents::SearchResults { entries })
}

/// Store an uploaded file under `<cwd>/.kith/uploads/` and return its path
/// relative to the session working directory. Same names get a numeric suffix
/// instead of overwriting an earlier upload.
pub(crate) fn write_upload(cwd: &str, name: &str, bytes: &[u8]) -> io::Result<String> {
    let root = Path::new(cwd).canonicalize()?;
    let dir = root.join(".kith").join("uploads");
    std::fs::create_dir_all(&dir)?;
    let (stem, ext) = match name.rfind('.') {
        Some(index) if index > 0 => (&name[..index], &name[index..]),
        _ => (name, ""),
    };
    let mut candidate = dir.join(name);
    let mut counter = 1u32;
    while candidate.exists() {
        candidate = dir.join(format!("{stem}-{counter}{ext}"));
        counter += 1;
    }
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&candidate)?;
    std::io::Write::write_all(&mut file, bytes)?;
    let rel = candidate.strip_prefix(&root).map_err(|_| denied())?;
    Ok(rel.to_string_lossy().replace('\\', "/"))
}

fn list(root: &Path, dir: &Path, folders: bool, private: &[std::path::PathBuf]) -> io::Result<Contents> {
    if !dir.is_dir() || private.iter().any(|p| dir.starts_with(p)) {
        return Err(denied());
    }
    let mut entries = Vec::new();
    let mut truncated = false;
    // Always list git-ignored entries (stamped `ignored`) so the client can
    // filter them itself; the folders picker keeps standard filters.
    let mut builder = ignore::WalkBuilder::new(dir);
    builder.max_depth(Some(1)).hidden(false).require_git(false);
    if folders {
        builder.standard_filters(true);
    } else {
        builder.git_ignore(false).git_global(false).git_exclude(false).ignore(false).parents(false);
    }
    let walk = builder.build();
    let matcher = if folders {
        None
    } else {
        let mut m = ignore::gitignore::GitignoreBuilder::new(dir);
        m.add(dir.join(".gitignore"));
        m.add(dir.join(".ignore"));
        m.build().ok()
    };
    for (index, entry) in walk.enumerate() {
        if index > LIMIT * 4 {
            truncated = true;
            break;
        }
        let entry = entry.map_err(io::Error::other)?;
        if entry.depth() == 0 || entry.file_name() == ".git" || private.iter().any(|p| entry.path().starts_with(p)) {
            continue;
        }
        let Some(kind) = entry.file_type() else { continue };
        if !(kind.is_dir() || !folders && kind.is_file()) {
            continue;
        }
        let Some(name) = entry.file_name().to_str() else { continue };
        let is_hidden = name.starts_with('.');
        let ignored = matcher
            .as_ref()
            .is_some_and(|m| m.matched(entry.path(), entry.file_type().is_some_and(|ft| ft.is_dir())).is_ignore());
        let rel_path = entry
            .path()
            .strip_prefix(root)
            .map_err(|_| denied())?
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        entries.push(FileEntry { rel_path, name: name.into(), is_dir: kind.is_dir(), is_hidden, ignored });
    }
    entries.sort_by_cached_key(|entry| (!entry.is_dir, entry.name.to_lowercase(), entry.name.clone()));
    truncated |= entries.len() > LIMIT;
    entries.truncate(LIMIT);
    Ok(Contents::Directory {
        path: dir.display().to_string(),
        parent: dir.parent().map(|p| p.display().to_string()),
        entries,
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::ids::SessionId;

    #[test]
    fn uploads_land_under_kith_uploads_without_overwriting() {
        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path().to_str().unwrap();
        let first = write_upload(cwd, "report.md", b"one").unwrap();
        let second = write_upload(cwd, "report.md", b"two").unwrap();
        assert_eq!(first, ".kith/uploads/report.md");
        assert_eq!(second, ".kith/uploads/report-1.md");
        assert_eq!(std::fs::read(tmp.path().join(&first)).unwrap(), b"one");
        assert_eq!(std::fs::read(tmp.path().join(&second)).unwrap(), b"two");
    }

    #[test]
    fn workspace_preview_keeps_private_and_sibling_files_out() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let layout = kith_store::layout::DataLayout::new(home);
        let cwd = layout.ensure_workspace_dir().unwrap();
        std::fs::write(cwd.join("doc"), "text").unwrap();
        let preview = |path: &str| {
            browse(Browse::Preview { session: SessionId::new("test"), path: path.into() }, cwd.to_str(), Some(home))
        };
        assert!(matches!(preview("doc"),Ok(Contents::Text{text:Some(s)}) if s=="text"));
        assert!(preview("../../token").is_err());
        assert!(preview("../coding/file").is_err());
        assert!(preview(".git/config").is_err());
    }

    #[test]
    fn preview_is_scoped_and_bounded() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let home = root.join("private");
        std::fs::create_dir(&home).unwrap();
        std::fs::write(home.join("token"), "secret").unwrap();
        std::fs::write(root.join("file"), "server").unwrap();
        std::fs::write(root.join("big"), vec![b'x'; MAX_BYTES as usize + 1]).unwrap();
        let preview = |path: &str| {
            browse(Browse::Preview { session: SessionId::new("s"), path: path.into() }, root.to_str(), Some(&home))
        };
        assert!(matches!(preview("file"), Ok(Contents::Text { text: Some(s) }) if s == "server"));
        assert!(matches!(preview("new"), Ok(Contents::Text { text: None })));
        for path in ["../file", "private/token", "big", "/outside"] {
            assert!(preview(path).is_err());
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&home, root.join("link")).unwrap();
            assert!(preview("link/token").is_err());
        }
    }

    #[test]
    fn tree_respects_gitignore_boundaries_and_excludes_git_and_private_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let home = root.join("kith-home");
        std::fs::create_dir(&home).unwrap();
        std::fs::create_dir(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/config"), "git").unwrap();
        std::fs::write(root.join(".gitignore"), "ignored.txt\nignored_dir/\n").unwrap();
        std::fs::write(root.join("ignored.txt"), "secret").unwrap();
        std::fs::create_dir(root.join("ignored_dir")).unwrap();
        std::fs::write(root.join("ignored_dir/nested.txt"), "x").unwrap();
        std::fs::write(root.join("visible.rs"), "fn main() {}").unwrap();
        std::fs::create_dir(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "pub fn ok() {}").unwrap();

        let tree = |path: &str| {
            browse(Browse::Tree { session: SessionId::new("s"), path: path.into() }, root.to_str(), Some(&home))
        };
        let Ok(Contents::Directory { entries, truncated, .. }) = tree("") else {
            panic!("expected root directory listing");
        };
        assert!(!truncated);
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&"visible.rs"), "expected visible.rs in {names:?}");
        assert!(names.contains(&"src"), "expected src in {names:?}");
        assert!(!names.contains(&".git"), ".git must be excluded: {names:?}");
        assert!(!names.contains(&"kith-home"), "private kith home must be excluded: {names:?}");
        // Ignored entries are listed and stamped so the client can filter them.
        assert!(names.contains(&"ignored.txt"), "ignored.txt must be listed: {names:?}");
        assert!(names.contains(&"ignored_dir"), "ignored_dir must be listed: {names:?}");
        assert!(
            entries.iter().find(|e| e.name == "ignored.txt").is_some_and(|e| e.ignored),
            "ignored.txt must be stamped ignored: {entries:?}"
        );
        assert!(
            entries.iter().find(|e| e.name == "visible.rs").is_some_and(|e| !e.ignored),
            "visible.rs must not be stamped ignored: {entries:?}"
        );

        assert!(tree("src").is_ok());
        for forbidden in ["../", ".git", "kith-home", "/outside"] {
            assert!(tree(forbidden).is_err(), "expected error for {forbidden}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&home, root.join("link")).unwrap();
            assert!(tree("link").is_err());
        }
    }

    #[test]
    fn download_returns_bounded_bytes_and_rejects_out_of_scope_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        std::fs::write(root.join("doc.bin"), [0xff, 0x00, 0x01]).unwrap();
        std::fs::write(root.join("big.bin"), vec![b'x'; (MAX_DOWNLOAD_BYTES + 1) as usize]).unwrap();

        let dl = |path: &str| {
            browse(Browse::Download { session: SessionId::new("s"), path: path.into() }, root.to_str(), None)
        };
        let Ok(Contents::Binary { file_name, bytes }) = dl("doc.bin") else {
            panic!("expected binary download");
        };
        assert_eq!(file_name, "doc.bin");
        assert_eq!(bytes, vec![0xff, 0x00, 0x01]);
        for forbidden in ["../outside", "big.bin", "missing.bin"] {
            assert!(dl(forbidden).is_err(), "expected error for {forbidden}");
        }
    }

    #[test]
    fn search_walks_the_whole_tree_and_honours_visibility_toggles() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let home = root.join("kith-home");
        std::fs::create_dir(&home).unwrap();
        std::fs::write(root.join(".gitignore"), "ignored.log\nnode_modules/\n").unwrap();
        std::fs::create_dir(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("src/nested")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "x").unwrap();
        std::fs::write(root.join("src/nested/deep-lib.rs"), "x").unwrap();
        std::fs::write(root.join("ignored.log"), "x").unwrap();
        std::fs::write(root.join(".hidden-lib.rs"), "x").unwrap();
        std::fs::create_dir(root.join(".config")).unwrap();
        std::fs::write(root.join(".config/lib-cache.txt"), "x").unwrap();
        std::fs::write(home.join("lib-secret.txt"), "x").unwrap();
        // A deep ignored subtree like `node_modules`: the search must not
        // descend into it by default, and only peek shallowly when ignored
        // entries are shown.
        std::fs::create_dir_all(root.join("node_modules/pkg/a/b/c")).unwrap();
        std::fs::write(root.join("node_modules/pkg/lib-shallow.js"), "x").unwrap();
        std::fs::write(root.join("node_modules/pkg/a/lib-deep.js"), "x").unwrap();
        std::fs::write(root.join("node_modules/pkg/a/b/lib-deeper.js"), "x").unwrap();
        std::fs::write(root.join("node_modules/pkg/a/b/c/lib-deepest.js"), "x").unwrap();

        let search = |query: &str, show_hidden: bool, include_ignored: bool| {
            browse(
                Browse::Search { session: SessionId::new("s"), query: query.into(), show_hidden, include_ignored },
                root.to_str(),
                Some(&home),
            )
        };
        let paths = |contents: &Contents| -> Vec<String> {
            match contents {
                Contents::SearchResults { entries, .. } => entries.iter().map(|e| e.rel_path.clone()).collect(),
                other => panic!("expected search results, got {other:?}"),
            }
        };

        // Recursive, case-insensitive name match; ignored entries hidden by default.
        let found = paths(&search("LIB", false, false).unwrap());
        assert!(found.contains(&"src/lib.rs".to_owned()), "{found:?}");
        assert!(found.contains(&"src/nested/deep-lib.rs".to_owned()), "{found:?}");
        assert!(!found.iter().any(|path| path.contains("ignored")), "{found:?}");
        assert!(!found.iter().any(|path| path.starts_with('.')), "{found:?}");
        assert!(!found.iter().any(|path| path.contains("kith-home")), "{found:?}");
        assert!(!found.iter().any(|path| path.contains(".git")), "{found:?}");
        // Ignored subtrees are pruned entirely, so nothing under
        // `node_modules` leaks in even though the names match.
        assert!(!found.iter().any(|path| path.contains("node_modules")), "{found:?}");

        // Showing ignored peeks only shallowly into ignored directories:
        // depth 1-2 below `node_modules/` surface, deeper levels do not.
        let found = paths(&search("lib", false, true).unwrap());
        assert!(found.contains(&"node_modules/pkg/lib-shallow.js".to_owned()), "{found:?}");
        assert!(found.contains(&"node_modules/pkg/a/lib-deep.js".to_owned()), "{found:?}");
        assert!(!found.iter().any(|path| path.contains("lib-deeper")), "{found:?}");
        assert!(!found.iter().any(|path| path.contains("lib-deepest")), "{found:?}");

        // Showing hidden surfaces dotfiles and visible children of dot dirs.
        let found = paths(&search("lib", true, false).unwrap());
        assert!(found.contains(&".hidden-lib.rs".to_owned()), "{found:?}");
        assert!(found.contains(&".config/lib-cache.txt".to_owned()), "{found:?}");

        // Showing ignored surfaces gitignored files, stamped as ignored.
        let Ok(Contents::SearchResults { entries, .. }) = search("ignored", false, true) else {
            panic!("expected search results");
        };
        assert!(entries.iter().any(|entry| entry.rel_path == "ignored.log" && entry.ignored), "{entries:?}");

        // Empty query returns no results rather than the whole tree.
        let found = paths(&search("  ", false, false).unwrap());
        assert!(found.is_empty(), "{found:?}");

        // Fuzzy subsequence match finds paths when characters appear in order.
        let found = paths(&search("snlib", false, false).unwrap());
        assert!(found.contains(&"src/nested/deep-lib.rs".to_owned()), "{found:?}");
    }

    #[test]
    fn project_search_lists_top_level_on_empty_query_and_matches_fuzzy_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let home = root.join("kith-home");
        std::fs::create_dir(&home).unwrap();
        std::fs::create_dir(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("crates/kith-ui/src")).unwrap();
        std::fs::write(root.join("crates/kith-ui/src/app.rs"), "fn main() {}").unwrap();
        std::fs::write(root.join("README.md"), "# hi").unwrap();
        std::fs::write(root.join(".hidden"), "secret").unwrap();
        std::fs::write(home.join("secret.txt"), "x").unwrap();

        let paths = |contents: &Contents| -> Vec<String> {
            match contents {
                Contents::SearchResults { entries, .. } => entries.iter().map(|e| e.rel_path.clone()).collect(),
                other => panic!("expected search results, got {other:?}"),
            }
        };

        let top = paths(
            &browse(
                Browse::ProjectSearch {
                    project: None,
                    query: String::new(),
                    show_hidden: false,
                    include_ignored: false,
                },
                root.to_str(),
                Some(&home),
            )
            .unwrap(),
        );
        assert_eq!(top, vec!["crates".to_owned(), "README.md".to_owned()]);

        let fuzzy = paths(
            &browse(
                Browse::ProjectSearch {
                    project: None,
                    query: "uiapp".into(),
                    show_hidden: false,
                    include_ignored: false,
                },
                root.to_str(),
                Some(&home),
            )
            .unwrap(),
        );
        assert!(fuzzy.contains(&"crates/kith-ui/src/app.rs".to_owned()), "{fuzzy:?}");
    }

    #[test]
    fn tree_enforces_entry_limit_and_preview_rejects_binary_files() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        for i in 0..=LIMIT {
            std::fs::write(root.join(format!("f{i:04}.txt")), "ok").unwrap();
        }
        std::fs::write(root.join("nul.bin"), b"hello\0world").unwrap();
        std::fs::write(root.join("badutf8.bin"), [0xff, 0xfe, 0xfd]).unwrap();

        let Ok(Contents::Directory { entries, truncated, .. }) =
            browse(Browse::Tree { session: SessionId::new("s"), path: String::new() }, root.to_str(), None)
        else {
            panic!("expected directory listing");
        };
        assert_eq!(entries.len(), LIMIT);
        assert!(truncated);

        assert!(
            browse(Browse::Preview { session: SessionId::new("s"), path: "nul.bin".into() }, root.to_str(), None,)
                .is_err()
        );
        assert!(
            browse(Browse::Preview { session: SessionId::new("s"), path: "badutf8.bin".into() }, root.to_str(), None,)
                .is_err()
        );
    }
}
