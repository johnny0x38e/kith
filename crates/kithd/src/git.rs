use kith_protocol::files::{GitChange, GitDiff, GitStatus};
use std::{
    fmt::Write as _,
    path::{Component, Path},
    process::Stdio,
    time::Duration,
};
use tokio::{io::AsyncReadExt, process::Command};

const MAX_DIFF_BYTES: usize = 1024 * 1024;
const MAX_UNTRACKED_DIFF_BYTES: u64 = 512 * 1024;

async fn git(cwd: &Path, args: &[&str]) -> Option<Vec<u8>> {
    const LIMIT: u64 = 8 * 1024 * 1024;
    let mut command = Command::new("git");
    kith_paths::hide_console(command.as_std_mut());
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            command.env_remove(key);
        }
    }
    let mut child = command
        .current_dir(kith_paths::strip_verbatim_prefix(cwd))
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .args(["-c", "core.fsmonitor=false", "-c", "core.untrackedCache=false"])
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut bytes = Vec::new();
    child.stdout.take()?.take(LIMIT + 1).read_to_end(&mut bytes).await.ok()?;
    (bytes.len() as u64 <= LIMIT && child.wait().await.ok()?.success()).then_some(bytes)
}

pub(crate) async fn status(cwd: &Path) -> Option<GitStatus> {
    if !cwd.ancestors().any(|dir| dir.join(".git").exists()) {
        return None;
    }
    tokio::time::timeout(Duration::from_secs(5), async {
        // Porcelain paths start at the repository root even with a pathspec.
        let prefix = if cwd.join(".git").exists() {
            Vec::new()
        } else {
            let mut prefix = git(cwd, &["rev-parse", "--show-prefix"]).await?;
            if prefix.pop() != Some(b'\n') {
                return None;
            }
            prefix
        };
        let raw = git(
            cwd,
            &[
                "status",
                "--porcelain=v2",
                "--branch",
                "-z",
                "--no-ahead-behind",
                "--renames",
                "--untracked-files=all",
                "--ignore-submodules=dirty",
                "--",
                ".",
            ],
        )
        .await?;
        let mut status = parse(&raw, &prefix)?;
        fill_line_counts(cwd, &prefix, &mut status).await;
        Some(status)
    })
    .await
    .ok()
    .flatten()
}

fn parse(raw: &[u8], prefix: &[u8]) -> Option<GitStatus> {
    let mut branch = None;
    let mut oid = None;
    let mut files = std::collections::BTreeMap::new();
    let mut records = raw.split(|&b| b == 0);
    while let Some(line) = records.next() {
        if let Some(head) = line.strip_prefix(b"# branch.head ") {
            branch = Some(String::from_utf8_lossy(head).into_owned());
        } else if let Some(hash) = line.strip_prefix(b"# branch.oid ") {
            oid = hash.get(..8);
        } else {
            let fields = match line.first() {
                Some(b'1') => 9,
                Some(b'2') => {
                    records.next()?;
                    10
                }
                Some(b'u') => 11,
                Some(b'?') => 2,
                _ => continue,
            };
            let path = line.splitn(fields, |&b| b == b' ').nth(fields - 1)?.strip_prefix(prefix)?;
            let xy = if fields == 2 { b"??" } else { line.get(2..4)? };
            files.insert(path, xy);
        }
    }
    let mut branch = branch?;
    if branch == "(detached)" {
        branch = format!("HEAD@{}", String::from_utf8_lossy(oid?));
    }
    let changes = files
        .into_iter()
        .map(|(path, xy)| GitChange {
            path: String::from_utf8_lossy(path).into_owned(),
            status: String::from_utf8_lossy(xy).into_owned(),
            ..GitChange::default()
        })
        .collect();
    Some(GitStatus { branch, changes })
}

async fn fill_line_counts(cwd: &Path, prefix: &[u8], status: &mut GitStatus) {
    let staged = numstat(cwd, prefix, true).await.unwrap_or_default();
    let unstaged = numstat(cwd, prefix, false).await.unwrap_or_default();
    for change in &mut status.changes {
        if let Some((additions, deletions)) = staged.get(&change.path) {
            change.staged_additions = Some(*additions);
            change.staged_deletions = Some(*deletions);
        }
        if change.status == "??" {
            if let Some(additions) = untracked_additions(cwd, &change.path).await {
                change.additions = Some(additions);
                change.deletions = Some(0);
            }
        } else if let Some((additions, deletions)) = unstaged.get(&change.path) {
            change.additions = Some(*additions);
            change.deletions = Some(*deletions);
        }
    }
}

async fn numstat(cwd: &Path, prefix: &[u8], staged: bool) -> Option<std::collections::HashMap<String, (u64, u64)>> {
    let args: &[&str] = if staged {
        &["diff", "--cached", "--numstat", "-z", "-M", "--", "."]
    } else {
        &["diff", "--numstat", "-z", "-M", "--", "."]
    };
    parse_numstat(&git(cwd, args).await?, prefix)
}

fn parse_numstat(raw: &[u8], prefix: &[u8]) -> Option<std::collections::HashMap<String, (u64, u64)>> {
    let mut counts = std::collections::HashMap::new();
    let mut records = raw.split(|&b| b == 0);
    while let Some(record) = records.next() {
        if record.is_empty() {
            continue;
        }
        let mut fields = record.splitn(3, |&b| b == b'\t');
        let additions = parse_numstat_count(fields.next()?)?;
        let deletions = parse_numstat_count(fields.next()?)?;
        let path = fields.next()?;
        let path = if path.is_empty() {
            records.next()?;
            records.next()?
        } else {
            path
        };
        let Some(path) = path.strip_prefix(prefix) else { continue };
        if let (Some(additions), Some(deletions)) = (additions, deletions) {
            counts.insert(String::from_utf8_lossy(path).into_owned(), (additions, deletions));
        }
    }
    Some(counts)
}

fn parse_numstat_count(raw: &[u8]) -> Option<Option<u64>> {
    if raw == b"-" {
        return Some(None);
    }
    std::str::from_utf8(raw).ok()?.parse().ok().map(Some)
}

async fn untracked_additions(cwd: &Path, rel_path: &str) -> Option<u64> {
    if !is_safe_rel_path(rel_path) {
        return None;
    }
    let full = cwd.join(rel_path);
    let meta = tokio::fs::metadata(&full).await.ok()?;
    if !meta.is_file() || meta.len() > MAX_UNTRACKED_DIFF_BYTES {
        return None;
    }
    let bytes = tokio::fs::read(&full).await.ok()?;
    if bytes.contains(&0) {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    Some(if text.is_empty() { 0 } else { text.lines().count() as u64 })
}

fn is_safe_rel_path(rel_path: &str) -> bool {
    if rel_path.is_empty() || rel_path.contains('\0') {
        return false;
    }
    let mut has_normal = false;
    for component in Path::new(rel_path).components() {
        match component {
            Component::Normal(_) => has_normal = true,
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    has_normal
}

fn count_diff_lines(patch: &str) -> (usize, usize) {
    let mut additions = 0usize;
    let mut deletions = 0usize;
    let mut in_hunk = false;
    for line in patch.lines() {
        if line.starts_with("@@ ") {
            in_hunk = true;
        } else if line.starts_with("diff --git ") {
            in_hunk = false;
        } else if in_hunk {
            if line.starts_with('+') {
                additions += 1;
            } else if line.starts_with('-') {
                deletions += 1;
            }
        }
    }
    (additions, deletions)
}

fn is_binary_diff(patch: &str) -> bool {
    patch
        .lines()
        .any(|line| (line.starts_with("Binary files ") && line.ends_with(" differ")) || line == "GIT binary patch")
}

fn build_untracked_patch(rel_path: &str, text: &str) -> (String, usize) {
    if text.is_empty() {
        return (String::new(), 0);
    }
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let count = lines.len();
    let mut patch = String::with_capacity(text.len() + 160);
    let _ = writeln!(patch, "diff --git a/{rel_path} b/{rel_path}");
    let _ = writeln!(patch, "new file mode 100644");
    let _ = writeln!(patch, "--- /dev/null");
    let _ = writeln!(patch, "+++ b/{rel_path}");
    let _ = writeln!(patch, "@@ -0,0 +1,{count} @@");
    for line in lines {
        let stripped = line.strip_suffix('\n').unwrap_or(line);
        let stripped = stripped.strip_suffix('\r').unwrap_or(stripped);
        let _ = writeln!(patch, "+{stripped}");
    }
    if !text.ends_with('\n') {
        let _ = writeln!(patch, "\\ No newline at end of file");
    }
    (patch, count)
}

pub(crate) async fn diff(cwd: &Path, rel_path: &str, staged: bool) -> Option<GitDiff> {
    if !is_safe_rel_path(rel_path) || !cwd.ancestors().any(|dir| dir.join(".git").exists()) {
        return None;
    }
    tokio::time::timeout(Duration::from_secs(5), async {
        let args: &[&str] = if staged {
            &["diff", "--cached", "--no-color", "--no-ext-diff", "-M", "--", rel_path]
        } else {
            &["diff", "--no-color", "--no-ext-diff", "-M", "--", rel_path]
        };
        let raw = git(cwd, args).await?;
        if !raw.is_empty() {
            if raw.len() > MAX_DIFF_BYTES {
                return None;
            }
            let patch = String::from_utf8_lossy(&raw).into_owned();
            if is_binary_diff(&patch) {
                return Some(GitDiff {
                    path: rel_path.to_owned(),
                    staged,
                    patch: String::new(),
                    additions: 0,
                    deletions: 0,
                    binary: true,
                });
            }
            let (additions, deletions) = count_diff_lines(&patch);
            return Some(GitDiff { path: rel_path.to_owned(), staged, patch, additions, deletions, binary: false });
        }

        if staged {
            return Some(GitDiff {
                path: rel_path.to_owned(),
                staged: true,
                patch: String::new(),
                additions: 0,
                deletions: 0,
                binary: false,
            });
        }

        // Untracked files produce empty `git diff` output; synthesize a standard new-file patch.
        let listed = git(cwd, &["ls-files", "--others", "--exclude-standard", "--", rel_path]).await?;
        if listed.is_empty() {
            return Some(GitDiff {
                path: rel_path.to_owned(),
                staged: false,
                patch: String::new(),
                additions: 0,
                deletions: 0,
                binary: false,
            });
        }
        let full = cwd.join(rel_path);
        let meta = tokio::fs::metadata(&full).await.ok()?;
        if !meta.is_file() || meta.len() > MAX_UNTRACKED_DIFF_BYTES {
            return None;
        }
        let bytes = tokio::fs::read(&full).await.ok()?;
        if bytes.contains(&0) {
            return Some(GitDiff {
                path: rel_path.to_owned(),
                staged: false,
                patch: String::new(),
                additions: 0,
                deletions: 0,
                binary: true,
            });
        }
        let Ok(text) = String::from_utf8(bytes) else {
            return Some(GitDiff {
                path: rel_path.to_owned(),
                staged: false,
                patch: String::new(),
                additions: 0,
                deletions: 0,
                binary: true,
            });
        };
        let (patch, additions) = build_untracked_patch(rel_path, &text);
        Some(GitDiff { path: rel_path.to_owned(), staged: false, patch, additions, deletions: 0, binary: false })
    })
    .await
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_status_handles_conflicts_deletions_and_unusual_paths() {
        let raw = b"# branch.head topic\0u UU N... 100644 100644 100644 100644 a b c conflict\0\
                    1 .D N... 100644 100644 000000 a a removed\0? space and\nnewline\0";
        let status = parse(raw, b"").unwrap();
        assert_eq!(
            status.changes,
            [
                GitChange { path: "conflict".into(), status: "UU".into(), ..GitChange::default() },
                GitChange { path: "removed".into(), status: ".D".into(), ..GitChange::default() },
                GitChange { path: "space and\nnewline".into(), status: "??".into(), ..GitChange::default() },
            ]
        );
    }

    #[tokio::test]
    async fn git_status_tracks_external_changes_renames_and_detached_head() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(status(root).await.is_none());
        git(root, &["init", "-b", "test"]).await.unwrap();
        let sub = root.join("nested");
        std::fs::create_dir(&sub).unwrap();
        std::fs::write(sub.join("old"), "original").unwrap();
        git(root, &["add", "."]).await.unwrap();
        git(
            root,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.org",
                "-c",
                "commit.gpgSign=false",
                "-c",
                "core.hooksPath=/dev/null",
                "commit",
                "-m",
                "initial",
            ],
        )
        .await
        .unwrap();
        let clean = status(root).await.unwrap();
        assert_eq!(clean.branch, "test");
        assert!(clean.changes.is_empty());
        git(root, &["checkout", "--detach"]).await.unwrap();
        git(&sub, &["mv", "old", "new name"]).await.unwrap();
        std::fs::write(sub.join("new name"), "edited again").unwrap();
        std::fs::write(sub.join("third"), "external").unwrap();
        std::fs::write(root.join("outside"), "excluded").unwrap();
        let result = status(&sub).await.unwrap();
        assert!(result.branch.starts_with("HEAD@"));
        assert_eq!(result.changes.len(), 2);
        assert_eq!(result.changes[0].path, "new name");
        assert_eq!(result.changes[0].status, "RM");
        assert!(result.changes[0].staged_additions.is_some());
        assert!(result.changes[0].additions.is_some());
        assert_eq!(result.changes[1].path, "third");
        assert_eq!(result.changes[1].status, "??");
        assert_eq!(result.changes[1].additions, Some(1));
        assert_eq!(result.changes[1].deletions, Some(0));
    }

    #[tokio::test]
    async fn git_diff_covers_staged_unstaged_untracked_deleted_and_binary() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "-b", "main"]).await.unwrap();
        std::fs::write(root.join("note.txt"), "line1\nline2\n").unwrap();
        std::fs::write(root.join("gone.txt"), "bye\n").unwrap();
        git(root, &["add", "."]).await.unwrap();
        git(
            root,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.org",
                "-c",
                "commit.gpgSign=false",
                "-c",
                "core.hooksPath=/dev/null",
                "commit",
                "-m",
                "initial",
            ],
        )
        .await
        .unwrap();

        // Stage one edit and make a further unstaged edit on the same file.
        std::fs::write(root.join("note.txt"), "line1\nstaged\n").unwrap();
        git(root, &["add", "note.txt"]).await.unwrap();
        std::fs::write(root.join("note.txt"), "line1\nstaged\nunstaged\n").unwrap();

        let staged = diff(root, "note.txt", true).await.unwrap();
        assert!(staged.staged);
        assert!(!staged.binary);
        assert_eq!((staged.additions, staged.deletions), (1, 1));
        assert!(staged.patch.contains("+staged"));
        assert!(staged.patch.contains("-line2"));

        let unstaged = diff(root, "note.txt", false).await.unwrap();
        assert!(!unstaged.staged);
        assert_eq!((unstaged.additions, unstaged.deletions), (1, 0));
        assert!(unstaged.patch.contains("+unstaged"));

        // Deleted file shows removed lines.
        std::fs::remove_file(root.join("gone.txt")).unwrap();
        let deleted = diff(root, "gone.txt", false).await.unwrap();
        assert_eq!((deleted.additions, deleted.deletions), (0, 1));
        assert!(deleted.patch.contains("-bye"));

        // Untracked text file synthesizes a new-file unified diff; binary sets binary = true.
        std::fs::write(root.join("fresh.txt"), "hello\nworld\n").unwrap();
        let untracked = diff(root, "fresh.txt", false).await.unwrap();
        assert!(!untracked.binary);
        assert_eq!((untracked.additions, untracked.deletions), (2, 0));
        assert!(untracked.patch.contains("+hello"));
        assert!(untracked.patch.contains("+world"));

        std::fs::write(root.join("blob.bin"), [0u8, 1, 2, 3]).unwrap();
        let binary = diff(root, "blob.bin", false).await.unwrap();
        assert!(binary.binary);
        assert!(binary.patch.is_empty());

        // Traversal paths are rejected.
        assert!(diff(root, "../outside", false).await.is_none());
        assert!(diff(root, "/etc/passwd", false).await.is_none());
    }
}
