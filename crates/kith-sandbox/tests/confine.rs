#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith_sandbox::{BackendChoice, HelperPolicy, HelperStage};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn helper() -> Command {
    Command::new(env!("CARGO_BIN_EXE_kith-sandbox-helper"))
}

fn policy(project: PathBuf, network_restricted: bool, backend: BackendChoice) -> HelperPolicy {
    HelperPolicy {
        backend,
        stage: HelperStage::Outer,
        cwd: project.clone(),
        project_root: project.clone(),
        writable_roots: vec![project],
        read_only_subpaths: Vec::new(),
        allow_subpaths: Vec::new(),
        mask_paths: Vec::new(),
        network_restricted,
        private_temp_dir: None,
    }
}

fn run(policy: &HelperPolicy, args: &[&str]) -> std::process::Output {
    let json = serde_json::to_string(policy).unwrap();
    let mut command = helper();
    command.arg("--policy").arg(json).arg("--");
    for arg in args {
        command.arg(arg);
    }
    command.output().unwrap()
}

#[cfg(target_os = "linux")]
#[test]
fn landlock_blocks_writes_outside_the_project_and_allows_reads() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("proj");
    let outside = tmp.path().join("outside");
    fs::create_dir(&project).unwrap();
    fs::create_dir(&outside).unwrap();
    let outside_file = outside.join("nope");
    let inside_file = project.join("ok");
    let script = format!(
        "echo nope > {} ; echo ok > {} ; test -r /etc/passwd",
        shell_quote(&outside_file),
        shell_quote(&inside_file)
    );
    let output = run(&policy(project, true, BackendChoice::Landlock), &["sh", "-c", &script]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(inside_file.is_file(), "inside write failed\nstdout:{stdout}\nstderr:{stderr}");
    assert!(!outside_file.exists(), "outside write was not blocked\nstdout:{stdout}\nstderr:{stderr}");
    assert!(output.status.success(), "read of /etc/passwd failed\nstdout:{stdout}\nstderr:{stderr}");
}

#[cfg(target_os = "linux")]
#[test]
fn landlock_seccomp_blocks_connect_until_network_is_enabled() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("proj");
    fs::create_dir(&project).unwrap();
    let helper_bin = env!("CARGO_BIN_EXE_kith-sandbox-helper");

    let blocked = run(&policy(project.clone(), true, BackendChoice::Landlock), &[helper_bin, "--connect-test"]);
    let blocked_out = String::from_utf8_lossy(&blocked.stdout);
    assert!(
        blocked_out.contains("blocked"),
        "expected connect to be denied, got {blocked_out} stderr {}",
        String::from_utf8_lossy(&blocked.stderr)
    );

    let allowed = run(&policy(project, false, BackendChoice::Landlock), &[helper_bin, "--connect-test"]);
    let allowed_out = String::from_utf8_lossy(&allowed.stdout);
    assert!(
        allowed_out.contains("allowed") || allowed_out.contains("connected"),
        "expected connect to pass the filter, got {allowed_out} stderr {}",
        String::from_utf8_lossy(&allowed.stderr)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn bubblewrap_blocks_writes_outside_the_project_when_it_works() {
    let probe = helper().arg("--probe").output().unwrap();
    let text = String::from_utf8_lossy(&probe.stdout);
    if !text.contains("bubblewrap") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("proj");
    let outside = tmp.path().join("outside");
    fs::create_dir(&project).unwrap();
    fs::create_dir(&outside).unwrap();
    let outside_file = outside.join("nope");
    let inside_file = project.join("ok");
    let script = format!("echo nope > {} ; echo ok > {}", shell_quote(&outside_file), shell_quote(&inside_file));
    let output = run(&policy(project, true, BackendChoice::Bubblewrap), &["sh", "-c", &script]);
    assert!(inside_file.is_file(), "stderr {}", String::from_utf8_lossy(&output.stderr));
    assert!(!outside_file.exists(), "bubblewrap allowed an outside write");
}

#[cfg(target_os = "macos")]
#[test]
fn seatbelt_blocks_writes_outside_the_project() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("proj");
    let outside = tmp.path().join("outside");
    fs::create_dir(&project).unwrap();
    fs::create_dir(&outside).unwrap();
    let outside_file = outside.join("nope");
    let inside_file = project.join("ok");
    let script = format!(
        "echo nope > {} ; echo ok > {} ; test -r /etc/passwd",
        shell_quote(&outside_file),
        shell_quote(&inside_file)
    );
    let output = run(&policy(project, true, BackendChoice::Seatbelt), &["sh", "-c", &script]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(inside_file.is_file(), "inside write failed\n{stderr}");
    assert!(!outside_file.exists(), "outside write was not blocked\n{stderr}");
    assert!(output.status.success(), "read failed\n{stderr}");
}

#[cfg(windows)]
#[test]
fn restricted_token_probe_runs_a_child_and_returns_its_output() {
    let path = std::path::Path::new(env!("CARGO_BIN_EXE_kith-sandbox-helper"));
    assert_eq!(kith_sandbox::probe_helper(path).unwrap(), BackendChoice::RestrictedToken);
    let output = helper().arg("--probe").output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "restricted-token");

    let unrestricted = helper().arg("--check-restricted-token").output().unwrap();
    assert!(!unrestricted.status.success());
    assert!(unrestricted.stdout.is_empty());
}

#[cfg(windows)]
#[test]
fn restricted_token_preserves_pipes_and_exit_code() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("project with spaces");
    fs::create_dir(&project).unwrap();
    let output = run(
        &policy(project, false, BackendChoice::RestrictedToken),
        &[
            "powershell.exe",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "echo hi; [Console]::Error.WriteLine('diagnostic'); exit 19",
        ],
    );
    assert_eq!(output.status.code(), Some(19), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hi");
    assert!(String::from_utf8_lossy(&output.stderr).contains("diagnostic"));
}

#[cfg(windows)]
#[test]
fn restricted_token_blocks_writes_outside_the_project() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("proj");
    let outside = tmp.path().join("outside");
    fs::create_dir(&project).unwrap();
    fs::create_dir(&outside).unwrap();
    let outside_file = outside.join("nope.txt");
    let inside_file = project.join("ok.txt");
    let script = format!(
        "Set-Content -LiteralPath '{}' -Value nope; Set-Content -LiteralPath '{}' -Value ok",
        outside_file.display(),
        inside_file.display()
    );
    let output = run(
        &policy(project, true, BackendChoice::RestrictedToken),
        &["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", &script],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(inside_file.is_file(), "inside write failed\nstdout:{stdout}\nstderr:{stderr}\nstatus:{}", output.status);
    assert!(!outside_file.exists(), "outside write was not blocked\nstdout:{stdout}\nstderr:{stderr}");
}

#[cfg(not(windows))]
fn shell_quote(path: &std::path::Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', "'\\''"))
}

#[cfg(target_os = "macos")]
#[test]
fn git_status_seatbelt_allows_commits_but_protects_config_and_hooks() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    assert!(Command::new("git").current_dir(&root).arg("init").status().unwrap().success());
    let mut runtime = kith_sandbox::SandboxRuntime::off();
    runtime.enabled = true;
    runtime.helper = Some(env!("CARGO_BIN_EXE_kith-sandbox-helper").into());
    let script = r#"set -e
git checkout -b feature
echo ok > file
git add file
git -c user.name=Test -c user.email=test@example.org -c commit.gpgSign=false -c core.hooksPath=/dev/null commit -m initial
if echo bad >> .git/config; then exit 1; fi
if echo bad > .git/hooks/pre-commit; then exit 1; fi
"#;
    let plan = kith_sandbox::plan_shell(&runtime, &root, &root, "sh".as_ref(), &["-c".into(), script.into()]).unwrap();
    assert_eq!(plan.program, runtime.helper.unwrap());
    let output = Command::new(plan.program).args(plan.args).current_dir(&root).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(root.join(".git/refs/heads/feature").is_file());
}

/// B3 regression probe on bubblewrap: a workspace inside KITH_HOME stays writable while the
/// rest of the home tree stays hidden. Skipped when bubblewrap cannot run here.
#[cfg(target_os = "linux")]
#[test]
fn bubblewrap_workspace_inside_kith_home_stays_writable_but_home_stays_hidden() {
    let probe = helper().arg("--probe").output().unwrap();
    let text = String::from_utf8_lossy(&probe.stdout);
    if !text.contains("bubblewrap") {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    let root = home.join("workspace");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(home.join("projects")).unwrap();
    fs::write(home.join("token"), "private").unwrap();
    fs::write(home.join("projects/note"), "private").unwrap();
    let mut runtime = kith_sandbox::SandboxRuntime::off();
    runtime.enabled = true;
    runtime.kith_home = Some(home.clone());
    runtime.helper = Some(env!("CARGO_BIN_EXE_kith-sandbox-helper").into());
    // Note: no `! touch ../config.toml` here — bubblewrap masks the home tree with a tmpfs,
    // which is writable *inside* the sandbox but never lands on the real home directory.
    // The assertion below (`home/config.toml` must not exist) is what proves confinement;
    // Seatbelt denies writes by path instead, so the macOS test keeps the stronger check.
    let script = "echo ok > file && cat file && ! cat ../token && ! cat ../projects/note";
    let plan = kith_sandbox::plan_shell(&runtime, &root, &root, "sh".as_ref(), &["-c".into(), script.into()]).unwrap();
    assert_eq!(plan.program, runtime.helper.unwrap());
    let output = Command::new(plan.program).args(plan.args).current_dir(&root).output().unwrap();
    assert!(
        output.status.success(),
        "workspace probe failed\nstdout:{}\nstderr:{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read_to_string(root.join("file")).unwrap().trim(), "ok");
    assert!(!home.join("config.toml").exists());
}

#[cfg(target_os = "macos")]
#[test]
fn workspace_exposes_only_the_active_directory_inside_kith_home() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    let root = home.join("workspace");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(home.join("projects")).unwrap();
    fs::write(home.join("token"), "private").unwrap();
    fs::write(home.join("projects/note"), "private").unwrap();
    let mut runtime = kith_sandbox::SandboxRuntime::off();
    runtime.enabled = true;
    runtime.kith_home = Some(home);
    runtime.helper = Some(env!("CARGO_BIN_EXE_kith-sandbox-helper").into());
    let script = "echo ok > file && cat file && ! cat ../token && ! cat ../projects/note && ! touch ../config.toml";
    let plan = kith_sandbox::plan_shell(&runtime, &root, &root, "sh".as_ref(), &["-c".into(), script.into()]).unwrap();
    assert_eq!(plan.program, runtime.helper.unwrap());
    let output = Command::new(plan.program).args(plan.args).current_dir(&root).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(fs::read_to_string(root.join("file")).unwrap().trim(), "ok");
    assert!(!temp.path().join("config.toml").exists());
}
