use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Pwsh,
    WindowsPowerShell,
    GitBash,
}

#[derive(Debug)]
pub(super) struct Shell {
    pub program: PathBuf,
    pub kind: Kind,
}

pub(super) const UNAVAILABLE: &str =
    "No usable PowerShell 7, Windows PowerShell 5.1 or Git Bash found. Install one and restart kithd.";

impl Kind {
    pub fn description(self) -> &'static str {
        match self {
            Self::Pwsh => "Run a command in PowerShell 7 (pwsh.exe). Use PowerShell syntax.",
            Self::WindowsPowerShell => concat!(
                "Run a command in Windows PowerShell 5.1 (powershell.exe). ",
                "Avoid &&, ||, ?? and ternary expressions. Use if ($?) for conditional execution and curl.exe for curl."
            ),
            Self::GitBash => "Run a command in Git Bash (bash.exe) on Windows. Use Bash syntax and /c/... paths.",
        }
    }

    pub fn args(self, command: &str) -> Vec<OsString> {
        let (flags, script) = match self {
            Self::GitBash => (["--noprofile", "--norc", "-c"], command.to_owned()),
            _ => (
                ["-NoProfile", "-NonInteractive", "-Command"],
                format!(
                    "$OutputEncoding = [System.Text.UTF8Encoding]::new($false)\n\
                     [Console]::InputEncoding = $OutputEncoding\n\
                     [Console]::OutputEncoding = $OutputEncoding\n{command}"
                ),
            ),
        };
        flags.into_iter().map(OsString::from).chain([script.into()]).collect()
    }
}

fn select(
    pwsh: Vec<PathBuf>,
    powershell: Vec<PathBuf>,
    git_bash: Vec<PathBuf>,
    usable: impl FnMut(&Shell) -> bool,
) -> Option<Shell> {
    [(Kind::Pwsh, pwsh), (Kind::WindowsPowerShell, powershell), (Kind::GitBash, git_bash)]
        .into_iter()
        .flat_map(|(kind, paths)| paths.into_iter().map(move |program| Shell { kind, program }))
        .find(usable)
}

#[cfg(windows)]
fn candidates() -> (Vec<PathBuf>, Vec<PathBuf>, Vec<PathBuf>) {
    use std::env;

    let mut pwsh = Vec::new();
    let mut powershell = Vec::new();
    let mut git_bash = Vec::new();
    for root in ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"].into_iter().filter_map(env::var_os) {
        let root = PathBuf::from(root);
        pwsh.push(root.join("PowerShell/7/pwsh.exe"));
        git_bash.push(root.join("Git/bin/bash.exe"));
    }
    if let Some(root) = env::var_os("SystemRoot") {
        powershell.push(PathBuf::from(root).join("System32/WindowsPowerShell/v1.0/powershell.exe"));
    }
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        git_bash.push(PathBuf::from(local).join("Programs/Git/bin/bash.exe"));
    }
    for dir in env::split_paths(&env::var_os("PATH").unwrap_or_default()).filter(|dir| dir.is_absolute()) {
        pwsh.push(dir.join("pwsh.exe"));
        // Only consider Git for Windows, never the WSL launcher in System32.
        if dir.join("git.exe").is_file()
            && let Some(root) = dir.parent()
            && root.join("git-bash.exe").is_file()
        {
            git_bash.push(root.join("bin/bash.exe"));
        }
    }
    (pwsh, powershell, git_bash)
}

// Registration reads the tool description at startup. Keep that choice for all sessions.
#[cfg(windows)]
pub(super) static SHELL: std::sync::LazyLock<Option<Shell>> = std::sync::LazyLock::new(|| {
    let (pwsh, powershell, git_bash) = candidates();
    let mut seen = std::collections::HashSet::new();
    select(pwsh, powershell, git_bash, |shell| {
        shell.program.is_absolute() && seen.insert(shell.program.clone()) && shell.program.is_file() && probe(shell)
    })
});

#[cfg(windows)]
fn probe(shell: &Shell) -> bool {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let check = match shell.kind {
        Kind::Pwsh => "if ($PSVersionTable.PSVersion.Major -ne 7) { exit 1 }",
        Kind::WindowsPowerShell => "if ($PSVersionTable.PSVersion.ToString(2) -ne '5.1') { exit 1 }",
        Kind::GitBash => r#"[[ -n "$BASH_VERSION" ]]"#,
    };
    let mut command = Command::new(&shell.program);
    kith_paths::hide_console(&mut command);
    command.args(shell.kind.args(check)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let Ok(mut child) = command.spawn() else {
        return false;
    };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if start.elapsed() < Duration::from_secs(3) => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_first_usable_interpreter_or_reports_unavailable() {
        for (failures, expected) in
            [(0, Some(Kind::Pwsh)), (1, Some(Kind::WindowsPowerShell)), (2, Some(Kind::GitBash)), (3, None)]
        {
            let mut attempts = Vec::new();
            let selected = select(vec!["pwsh".into()], vec!["powershell".into()], vec!["bash".into()], |shell| {
                attempts.push(shell.program.clone());
                attempts.len() > failures
            });
            assert_eq!(selected.map(|shell| shell.kind), expected);
            assert_eq!(attempts.len(), (failures + 1).min(3));
        }
        assert!(UNAVAILABLE.contains("restart kithd"));
    }

    #[test]
    fn commands_match_the_advertised_syntax() {
        let command = "echo '中文 路径'";
        for (kind, version) in [(Kind::Pwsh, "7"), (Kind::WindowsPowerShell, "5.1")] {
            assert!(kind.description().contains(version));
            let args = kind.args(command);
            assert_eq!(args[2], "-Command");
            let script = args[3].to_string_lossy();
            assert!(script.contains("UTF8Encoding"));
            assert!(script.ends_with(command));
        }
        assert!(Kind::GitBash.description().contains("Git Bash"));
        assert_eq!(Kind::GitBash.args(command), ["--noprofile", "--norc", "-c", command].map(OsString::from));
    }

    #[cfg(windows)]
    #[test]
    fn installed_interpreters_emit_utf8() {
        let (pwsh, powershell, git_bash) = candidates();
        for (kind, paths) in [(Kind::Pwsh, pwsh), (Kind::WindowsPowerShell, powershell), (Kind::GitBash, git_bash)] {
            let Some(shell) = paths
                .into_iter()
                .filter(|p| p.is_absolute() && p.is_file())
                .map(|program| Shell { kind, program })
                .find(probe)
            else {
                continue;
            };
            let mut command = std::process::Command::new(&shell.program);
            kith_paths::hide_console(&mut command);
            let output = command.args(kind.args("echo '中文 路径'")).output().unwrap();
            assert!(output.status.success(), "{shell:?}: {output:?}");
            assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), "中文 路径", "{shell:?}");
        }
    }
}
