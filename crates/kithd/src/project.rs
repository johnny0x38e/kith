//! Resolve a working directory to the project root used for registration.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn project_root(cwd: &Path) -> io::Result<PathBuf> {
    let cwd = cwd.canonicalize()?;
    if !cwd.is_dir() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "working directory is not a directory"));
    }
    if !cwd.ancestors().any(|dir| dir.join(".git").exists()) {
        return Ok(cwd);
    }
    let probe = git(&cwd, &["rev-parse", "--is-inside-work-tree"])?;
    if !probe.status.success() || probe.stdout.trim_ascii() != b"true" {
        return Ok(cwd);
    }
    let worktrees = git(&cwd, &["worktree", "list", "--porcelain", "-z"])?;
    if !worktrees.status.success() {
        return Err(io::Error::other("failed to list Git worktrees"));
    }
    let root = worktrees
        .stdout
        .split(|byte| *byte == 0)
        .next()
        .and_then(|line| line.strip_prefix(b"worktree "))
        .and_then(|path| std::str::from_utf8(path).ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Git returned an invalid worktree path"))?;
    Path::new(root).canonicalize()
}

fn git(cwd: &Path, args: &[&str]) -> io::Result<std::process::Output> {
    let mut command = Command::new("git");
    command.arg("-C").arg(cwd).args(args);
    kith_paths::hide_console(&mut command);
    command.output()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(cwd: &Path, args: &[&str]) {
        let output = Command::new("git").arg("-C").arg(cwd).args(args).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    }

    #[test]
    fn resolves_plain_directories_git_subdirectories_and_linked_worktrees() {
        let temp = tempfile::tempdir().unwrap();
        let plain = temp.path().join("plain");
        let repo = temp.path().join("repo");
        let linked = temp.path().join("linked worktree");
        std::fs::create_dir_all(&plain).unwrap();
        std::fs::create_dir_all(repo.join("nested")).unwrap();
        assert_eq!(project_root(&plain).unwrap(), plain.canonicalize().unwrap());
        git(&repo, &["init", "-q"]);
        git(
            &repo,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--allow-empty",
                "-qm",
                "init",
            ],
        );
        git(&repo, &["worktree", "add", "-q", "-b", "linked", linked.to_str().unwrap()]);
        assert_eq!(project_root(&repo.join("nested")).unwrap(), repo.canonicalize().unwrap());
        assert_eq!(project_root(&linked).unwrap(), repo.canonicalize().unwrap());
    }
}
