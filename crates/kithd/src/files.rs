use kith_protocol::files::{Browse, Contents, FileEntry};
use std::io::{self, Read};
use std::path::{Component, Path};

const LIMIT: usize = 1000;
const MAX_BYTES: u64 = 512 * 1024;

fn denied() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "path unavailable for preview")
}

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
    let (raw, preview) = match req {
        Browse::Tree { path, .. } => (path, false),
        Browse::Preview { path, .. } => (path, true),
        Browse::Folders { .. } | Browse::Before { .. } => return Err(denied()),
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
            Err(err) if preview && err.kind() == io::ErrorKind::NotFound => return Ok(Contents::Text { text: None }),
            result => {
                result?;
            }
        }
    }
    if !target.canonicalize()?.starts_with(&root) {
        return Err(denied());
    }
    if !preview {
        return list(&root, &target, false, &private);
    }
    let meta = target.metadata()?;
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

fn list(root: &Path, dir: &Path, folders: bool, private: &[std::path::PathBuf]) -> io::Result<Contents> {
    if !dir.is_dir() || private.iter().any(|p| dir.starts_with(p)) {
        return Err(denied());
    }
    let mut entries = Vec::new();
    let mut truncated = false;
    let walk = ignore::WalkBuilder::new(dir)
        .max_depth(Some(1))
        .standard_filters(!folders)
        .hidden(false)
        .require_git(false)
        .build();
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
        let rel_path = entry
            .path()
            .strip_prefix(root)
            .map_err(|_| denied())?
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        entries.push(FileEntry { rel_path, name: name.into(), is_dir: kind.is_dir() });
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
        assert!(!names.contains(&"ignored.txt"), ".gitignore file must be excluded: {names:?}");
        assert!(!names.contains(&"ignored_dir"), ".gitignore dir must be excluded: {names:?}");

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
