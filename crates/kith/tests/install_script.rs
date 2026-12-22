#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn install_script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/install.sh")
}

fn make_stage_dir(root: &Path, service_running: bool) -> PathBuf {
    let stage = root.join("stage");
    fs::create_dir_all(&stage).unwrap();
    fs::write(stage.join("kithd"), "#!/bin/sh\necho fake-kithd\n").unwrap();
    fs::set_permissions(stage.join("kithd"), fs::Permissions::from_mode(0o755)).unwrap();
    let status_exit = if service_running { 0 } else { 1 };
    let stub = format!(
        r#"#!/bin/sh
echo "$*" >> "$KITH_TEST_LOG"
if [ "${{1:-}}" = "service" ] && [ "${{2:-}}" = "status" ]; then
    exit {status_exit}
fi
if [ "${{1:-}}" = "paths" ]; then
    echo "home: $HOME/.kith"
    echo "data: $HOME/.kith/data"
    exit 0
fi
exit 0
"#
    );
    fs::write(stage.join("kith"), stub).unwrap();
    fs::set_permissions(stage.join("kith"), fs::Permissions::from_mode(0o755)).unwrap();
    stage
}

fn run_install(stage: &Path, home: &Path, log: &Path, args: &[&str]) -> Output {
    Command::new("sh")
        .arg(stage.join("install.sh"))
        .args(args)
        .env("HOME", home)
        .env("KITH_TEST_LOG", log)
        .env("PATH", format!("{}:/usr/bin:/bin", home.join(".local/bin").display()))
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn prepare_test_dir() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).unwrap();
    (tmp, home)
}

#[test]
fn non_interactive_fresh_install_links_cli_and_prints_start_hint() {
    let (tmp, home) = prepare_test_dir();
    let stage = make_stage_dir(tmp.path(), false);
    fs::copy(install_script(), stage.join("install.sh")).unwrap();
    let dest = tmp.path().join("dest");
    let log = tmp.path().join("kith.log");

    let out = run_install(&stage, &home, &log, &["--yes", dest.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("kith service install --enable --now"), "{stdout}");
    assert!(dest.join("kith").is_file());
    assert!(home.join(".local/bin/kith").is_symlink());
    assert!(home.join(".local/bin/kithd").is_symlink());
    let calls = fs::read_to_string(&log).unwrap_or_default();
    assert!(!calls.contains("service install"), "unexpected service install: {calls}");
}

#[test]
fn start_flag_runs_service_install_and_conflicting_flags_fail() {
    let (tmp, home) = prepare_test_dir();
    let stage = make_stage_dir(tmp.path(), false);
    fs::copy(install_script(), stage.join("install.sh")).unwrap();
    let dest = tmp.path().join("dest");
    let log = tmp.path().join("kith.log");

    let conflict = run_install(&stage, &home, &log, &["--start", "--no-start", dest.to_str().unwrap()]);
    assert_eq!(conflict.status.code(), Some(2));

    let out = run_install(&stage, &home, &log, &["--yes", "--start", dest.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let calls = fs::read_to_string(&log).unwrap();
    assert!(calls.contains("service install --enable --now"), "{calls}");
}

#[test]
fn upgrade_restarts_running_service_automatically_without_prompting_install() {
    let (tmp, home) = prepare_test_dir();
    let dest = tmp.path().join("dest");
    let log = tmp.path().join("kith.log");

    let old_stage = make_stage_dir(&tmp.path().join("old"), true);
    fs::copy(install_script(), old_stage.join("install.sh")).unwrap();
    let first = run_install(&old_stage, &home, &log, &["--yes", "--start", dest.to_str().unwrap()]);
    assert!(first.status.success());
    fs::remove_file(&log).unwrap();

    let new_stage = make_stage_dir(&tmp.path().join("new"), true);
    fs::copy(install_script(), new_stage.join("install.sh")).unwrap();
    // Omit --yes too: with stdin=/dev/null and no TTY, upgrade runs silently and restarts service.
    let second = run_install(&new_stage, &home, &log, &[dest.to_str().unwrap()]);
    assert!(second.status.success(), "stderr: {}", String::from_utf8_lossy(&second.stderr));
    let stdout = String::from_utf8_lossy(&second.stdout);
    assert!(stdout.contains("Restarted the Kith user service."), "{stdout}");
    let calls = fs::read_to_string(&log).unwrap();
    assert!(calls.contains("service status"), "{calls}");
    assert!(calls.contains("service stop"), "{calls}");
    assert!(calls.contains("service start"), "{calls}");
    assert!(!calls.contains("service install"), "{calls}");
}
