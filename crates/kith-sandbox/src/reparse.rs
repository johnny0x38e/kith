//! Detect symlinks and directory junctions that leave the writable roots.
//!
//! On Windows the write ACE is inheritable, and `SetNamedSecurityInfoW` propagates it to
//! existing children. That propagation follows reparse points, so a symlink or directory
//! junction inside a writable root that points outside every root would hand the ACE to
//! its target and let the restricted token write there. The helper refuses to start
//! while such a link exists. The scan uses portable `std` metadata so it is tested on
//! every platform: Windows reports both symlinks (`IO_REPARSE_TAG_SYMLINK`) and directory
//! junctions (`IO_REPARSE_TAG_MOUNT_POINT`) as `FileType::is_symlink`.
//!
//! Known residuals, documented rather than hidden: hardlinks are not detected (`std` has
//! no portable file-index comparison, and a hardlink shares its target's DACL), nor are
//! reparse points that are not name surrogates (cloud/dedup tags). The roots themselves
//! are trusted by policy and resolved before containment is judged, so a root that is
//! itself a junction is granted through its resolved target. And the check cannot be
//! atomic with the later grant: a concurrent actor swapping a scanned directory for a
//! junction in between is a residual TOCTOU window (exploiting it needs an
//! already-privileged concurrent process). ACEs granted by older builds are never
//! revoked, so links planted before this scan existed may already hold ACEs outside.
//!
//! The platform temp directories are excluded by the caller: `%TEMP%` is shared by every
//! application and routinely contains junctions to outside locations, so scanning it
//! would block every sandboxed command and re-walk the whole temp tree on each run.
//!
//! The scan fails closed: an unreadable directory, a metadata error other than a vanished
//! entry, or a root that cannot be canonicalized is reported as an `Err` (the helper
//! refuses to start), never as "no escaping link".

use std::path::{Component, Path, PathBuf};

/// Deepest directory nesting the scan descends into before failing closed.
const MAX_SCAN_DEPTH: usize = 64;

/// First symlink or directory junction below any root that resolves outside every root.
pub fn find_escaping_link(roots: &[PathBuf]) -> std::io::Result<Option<PathBuf>> {
    let targets: Vec<PathBuf> = roots
        .iter()
        .filter_map(|root| std::fs::canonicalize(root).ok())
        .map(|path| kith_paths::strip_verbatim_prefix(&path))
        .collect();
    if targets.is_empty() {
        // Roots exist but none can be canonicalized: containment cannot be judged, so
        // refuse rather than grant unscanned. No roots at all means nothing is granted.
        if roots.iter().any(|root| root.exists()) {
            return Err(std::io::Error::other("cannot canonicalize any writable root to scan for escaping links"));
        }
        return Ok(None);
    }
    for root in roots {
        if !root.exists() {
            continue;
        }
        if let Some(found) = scan(root, &targets, 0)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

fn scan(dir: &Path, targets: &[PathBuf], depth: usize) -> std::io::Result<Option<PathBuf>> {
    if depth > MAX_SCAN_DEPTH {
        return Err(std::io::Error::other(format!(
            "writable root nesting exceeds the scan depth limit at {}",
            dir.display()
        )));
    }
    let entries = std::fs::read_dir(dir)
        .map_err(|err| std::io::Error::new(err.kind(), format!("cannot scan {}: {err}", dir.display())))?;
    for entry in entries {
        let entry =
            entry.map_err(|err| std::io::Error::new(err.kind(), format!("cannot scan {}: {err}", dir.display())))?;
        let path = entry.path();
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            // The entry vanished between read_dir and stat; nothing to grant through.
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => {
                return Err(std::io::Error::new(err.kind(), format!("cannot inspect {}: {err}", path.display())));
            }
        };
        if meta.file_type().is_symlink() {
            if !resolves_inside(&path, targets)? {
                return Ok(Some(path));
            }
            continue;
        }
        if meta.is_dir()
            && let Some(found) = scan(&path, targets, depth + 1)?
        {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

fn resolves_inside(link: &Path, targets: &[PathBuf]) -> std::io::Result<bool> {
    match std::fs::canonicalize(link) {
        Ok(resolved) => {
            let resolved = kith_paths::strip_verbatim_prefix(&resolved);
            Ok(targets.iter().any(|target| resolved.starts_with(target)))
        }
        Err(_) => {
            // canonicalize also fails for a dangling link and for an unreachable target
            // (e.g. an offline UNC junction). Resolve the link text lexically instead:
            // a dangling link that stays inside is harmless, one that points outside is
            // not — and must not be waved through just because its target is unreachable
            // right now but reachable when the ACE propagates.
            let target = std::fs::read_link(link).map_err(|err| {
                std::io::Error::new(err.kind(), format!("cannot read link {}: {err}", link.display()))
            })?;
            let base = if target.is_absolute() {
                target
            } else {
                link.parent().map_or_else(|| target.clone(), |parent| parent.join(&target))
            };
            let normalized = normalize_lexically(&kith_paths::strip_verbatim_prefix(&base));
            Ok(targets.iter().any(|root| normalized.starts_with(root)))
        }
    }
}

/// Collapse `.` / `..` lexically, without touching the filesystem.
fn normalize_lexically(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn link_dir(target: &Path, link: &Path) {
        std::os::unix::fs::symlink(target, link).unwrap();
    }
    #[cfg(windows)]
    fn link_dir(target: &Path, link: &Path) {
        std::os::windows::fs::symlink_dir(target, link).unwrap();
    }

    #[test]
    fn a_symlink_inside_a_root_to_an_outside_directory_is_reported() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        link_dir(&outside, &root.join("escape"));
        let found = find_escaping_link(&[root]).unwrap();
        assert!(found.as_ref().is_some_and(|path| path.ends_with("escape")), "{found:?}");
    }

    #[test]
    fn symlinks_that_stay_inside_roots_are_allowed() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let inside = root.join("inner");
        std::fs::create_dir_all(&inside).unwrap();
        link_dir(&inside, &root.join("link"));
        assert_eq!(find_escaping_link(&[root]).unwrap(), None);
    }

    #[test]
    fn a_second_root_counts_as_inside() {
        let temp = tempfile::tempdir().unwrap();
        let first = temp.path().join("first");
        let second = temp.path().join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        link_dir(&second, &first.join("link"));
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
        link_dir(&outside, &nested.join("escape"));
        let found = find_escaping_link(&[root]).unwrap();
        assert!(found.as_ref().is_some_and(|path| path.ends_with("escape")), "{found:?}");
    }

    #[test]
    fn a_dangling_link_that_points_outside_is_reported_but_one_inside_is_allowed() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        std::fs::create_dir_all(root.join("inner")).unwrap();
        // Both targets do not exist, so canonicalize fails for both; the lexical
        // fallback must still tell them apart.
        link_dir(&root.join("inner/missing"), &root.join("dangling-inside"));
        assert_eq!(find_escaping_link(std::slice::from_ref(&root)).unwrap(), None);
        link_dir(&temp.path().join("missing-outside"), &root.join("dangling-outside"));
        let found = find_escaping_link(&[root]).unwrap();
        assert!(found.as_ref().is_some_and(|path| path.ends_with("dangling-outside")), "{found:?}");
    }

    #[test]
    fn missing_roots_scan_clean() {
        let temp = tempfile::tempdir().unwrap();
        assert_eq!(find_escaping_link(&[temp.path().join("does-not-exist")]).unwrap(), None);
        assert_eq!(find_escaping_link(&[]).unwrap(), None);
    }

    #[test]
    fn a_root_that_is_itself_a_link_is_judged_against_its_resolved_target() {
        let temp = tempfile::tempdir().unwrap();
        let real = temp.path().join("real");
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        link_dir(&outside, &real.join("escape"));
        let root_link = temp.path().join("root-link");
        link_dir(&real, &root_link);
        let found = find_escaping_link(&[root_link]).unwrap();
        assert!(found.as_ref().is_some_and(|path| path.ends_with("escape")), "{found:?}");
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_directory_fails_closed() {
        use std::os::unix::fs::PermissionsExt as _;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let locked = root.join("locked");
        std::fs::create_dir_all(&locked).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let result = find_escaping_link(std::slice::from_ref(&root));
        let _ = std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700));
        // Root can still read it; that only proves the environment, not the scan.
        if std::fs::read_dir(&locked).is_ok() {
            return;
        }
        assert!(result.is_err(), "unreadable directory must fail closed, got {result:?}");
    }
}
