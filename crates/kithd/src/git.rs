use kith_protocol::files::{GitChange, GitStatus};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command};

async fn git(cwd: &Path, args: &[&str]) -> Option<Vec<u8>> {
    const LIMIT: u64 = 8 * 1024 * 1024;
    let mut command = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            command.env_remove(key);
        }
    }
    let mut child = command
        .current_dir(cwd)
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
        parse(&raw, &prefix)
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
        })
        .collect();
    Some(GitStatus { branch, changes })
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
                GitChange { path: "conflict".into(), status: "UU".into() },
                GitChange { path: "removed".into(), status: ".D".into() },
                GitChange { path: "space and\nnewline".into(), status: "??".into() },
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
        assert_eq!(
            result.changes,
            [
                GitChange { path: "new name".into(), status: "RM".into() },
                GitChange { path: "third".into(), status: "??".into() },
            ]
        );
    }
}
