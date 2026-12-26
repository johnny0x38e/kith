//! Detect symlinks and directory junctions that leave the writable roots.
//!
//! On Windows the write ACE is inheritable, and `SetNamedSecurityInfoW` propagates it to
//! existing children. That propagation follows reparse points, so a symlink or directory
//! junction inside a writable root that points outside every root would hand the ACE to
//! its target and let the restricted token write there. The helper refuses to start
//! while such a link exists. The scan uses portable `std` metadata so it is tested on
//! every platform: Windows reports both symlinks (`IO_REPARSE_TAG_SYMLINK`) and directory
//! junctions (`IO_REPARSE_TAG_MOUNT_POINT`) as `FileType::is_symlink`.

use std::path::{Path, PathBuf};

/// First symlink or directory junction below any root that resolves outside every root.
pub fn find_escaping_link(roots: &[PathBuf]) -> std::io::Result<Option<PathBuf>> {
    let targets: Vec<PathBuf> = roots
        .iter()
        .filter_map(|root| std::fs::canonicalize(root).ok())
        .map(|path| kith_paths::strip_verbatim_prefix(&path))
        .collect();
    if targets.is_empty() {
        return Ok(None);
    }
    for root in roots {
        if !root.exists() {
            continue;
        }
        if let Some(found) = scan(root, &targets)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

fn scan(dir: &Path, targets: &[PathBuf]) -> std::io::Result<Option<PathBuf>> {
    let entries = std::fs::read_dir(dir)
        .map_err(|err| std::io::Error::other(format!("cannot scan writable root {}: {err}", dir.display())))?;
    for entry in entries {
        let entry = entry
            .map_err(|err| std::io::Error::other(format!("cannot scan writable root {}: {err}", dir.display())))?;
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            if !resolves_inside(&path, targets) {
                return Ok(Some(path));
            }
            continue;
        }
        if meta.is_dir()
            && let Some(found) = scan(&path, targets)?
        {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

fn resolves_inside(link: &Path, targets: &[PathBuf]) -> bool {
    let Ok(resolved) = std::fs::canonicalize(link) else {
        // A dangling link has no target to write through.
        return true;
    };
    let resolved = kith_paths::strip_verbatim_prefix(&resolved);
    targets.iter().any(|target| resolved.starts_with(target))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_symlink_inside_a_root_to_an_outside_directory_is_reported() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, root.join("escape")).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(&outside, root.join("escape")).unwrap();
        let found = find_escaping_link(&[root]).unwrap();
        assert!(found.as_ref().is_some_and(|path| path.ends_with("escape")), "{found:?}");
    }

    #[test]
    fn symlinks_that_stay_inside_roots_are_allowed() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let inside = root.join("inner");
        std::fs::create_dir_all(&inside).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&inside, root.join("link")).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(&inside, root.join("link")).unwrap();
        assert_eq!(find_escaping_link(&[root]).unwrap(), None);
    }

    #[test]
    fn a_second_root_counts_as_inside() {
        let temp = tempfile::tempdir().unwrap();
        let first = temp.path().join("first");
        let second = temp.path().join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&second, first.join("link")).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(&second, first.join("link")).unwrap();
        assert_eq!(find_escaping_link(&[first, second]).unwrap(), None);
    }

    #[test]
    fn a_nested_escape_is_reported() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let nested = root.join("a").join("b");
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, nested.join("escape")).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(&outside, nested.join("escape")).unwrap();
        let found = find_escaping_link(&[root]).unwrap();
        assert!(found.as_ref().is_some_and(|path| path.ends_with("escape")), "{found:?}");
    }
}
