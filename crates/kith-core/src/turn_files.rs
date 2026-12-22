//! Capture file contents within a session working directory for per-turn comparisons.

use ignore::WalkBuilder;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileContents {
    Bytes(Vec<u8>),
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub files: BTreeMap<PathBuf, FileContents>,
    pub incomplete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub path: PathBuf,
    pub before: Option<FileContents>,
    pub after: Option<FileContents>,
}

/// Capture regular files without following symlinks, respecting ignore rules.
/// A failed walk or a file that cannot be captured makes the snapshot incomplete.
pub fn capture(root: &Path, max_file_bytes: u64, max_total_bytes: u64) -> io::Result<Snapshot> {
    if !root.is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "working directory is not available"));
    }
    let root = root.canonicalize()?;
    let mut snapshot = Snapshot { files: BTreeMap::new(), incomplete: false };
    let mut total = 0u64;
    let walk = WalkBuilder::new(&root)
        .hidden(false)
        .require_git(false)
        .filter_entry(|entry| entry.file_name() != ".git")
        .build();
    for entry in walk {
        let Ok(entry) = entry else {
            snapshot.incomplete = true;
            continue;
        };
        let path = entry.path();
        let Ok(relative) = path.strip_prefix(&root) else {
            snapshot.incomplete = true;
            continue;
        };
        if relative.components().any(|part| part.as_os_str() == ".git") {
            continue;
        }
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let content = match entry.metadata() {
            Ok(meta) if meta.len() <= max_file_bytes && meta.len() <= max_total_bytes.saturating_sub(total) => {
                let limit = max_file_bytes.min(max_total_bytes.saturating_sub(total));
                let read = path.canonicalize().and_then(|resolved| {
                    if !resolved.starts_with(&root) {
                        return Err(io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            "file is outside working directory",
                        ));
                    }
                    let mut bytes = Vec::new();
                    std::fs::File::open(resolved)?.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
                    Ok(bytes)
                });
                match read {
                    Ok(bytes)
                        if bytes.len() as u64 <= max_file_bytes
                            && bytes.len() as u64 <= max_total_bytes.saturating_sub(total) =>
                    {
                        total += bytes.len() as u64;
                        FileContents::Bytes(bytes)
                    }
                    _ => FileContents::Unavailable,
                }
            }
            _ => FileContents::Unavailable,
        };
        snapshot.incomplete |= content == FileContents::Unavailable;
        snapshot.files.insert(relative.to_path_buf(), content);
    }
    Ok(snapshot)
}

/// Compare two complete snapshots. Incomplete snapshots cannot establish a reliable file list.
pub fn compare(before: &Snapshot, after: &Snapshot) -> Option<Vec<FileChange>> {
    if before.incomplete || after.incomplete {
        return None;
    }
    let paths: BTreeSet<_> = before.files.keys().chain(after.files.keys()).collect();
    Some(
        paths
            .into_iter()
            .filter_map(|path| {
                let old = before.files.get(path);
                let new = after.files.get(path);
                (old != new).then(|| FileChange { path: path.clone(), before: old.cloned(), after: new.cloned() })
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_created_modified_and_deleted_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("edit"), b"before").unwrap();
        std::fs::write(dir.path().join("delete"), b"old").unwrap();
        let before = capture(dir.path(), 1024, 4096).unwrap();
        std::fs::write(dir.path().join("edit"), b"after").unwrap();
        std::fs::remove_file(dir.path().join("delete")).unwrap();
        std::fs::write(dir.path().join("new"), b"new").unwrap();
        let after = capture(dir.path(), 1024, 4096).unwrap();
        let changes = compare(&before, &after).unwrap();
        assert_eq!(
            changes.iter().map(|change| change.path.as_path()).collect::<Vec<_>>(),
            [Path::new("delete"), Path::new("edit"), Path::new("new"),]
        );
        assert_eq!(changes[0].after, None);
        assert_eq!(changes[2].before, None);
    }

    #[test]
    fn refuses_to_report_a_complete_comparison_when_capture_is_limited() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("large"), b"content").unwrap();
        let limited = capture(dir.path(), 3, 4096).unwrap();
        let complete = capture(dir.path(), 1024, 4096).unwrap();
        assert!(limited.incomplete);
        assert!(compare(&limited, &complete).is_none());
    }

    #[test]
    fn excludes_git_and_ignored_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".git")).unwrap();
        std::fs::write(dir.path().join(".git/config"), b"private").unwrap();
        std::fs::write(dir.path().join(".gitignore"), "ignored\n").unwrap();
        std::fs::write(dir.path().join("ignored"), b"ignored").unwrap();
        std::fs::write(dir.path().join("tracked"), b"visible").unwrap();
        let snapshot = capture(dir.path(), 1024, 4096).unwrap();
        assert!(!snapshot.incomplete);
        assert!(snapshot.files.contains_key(Path::new("tracked")));
        assert!(!snapshot.files.contains_key(Path::new("ignored")));
        assert!(!snapshot.files.contains_key(Path::new(".git/config")));
    }
}
