#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith::daemon::{
    DaemonStatus, StartOutcome, StopOutcome, daemon_start, daemon_status, daemon_stop, is_pid_alive, pid_file_path,
};
use kith_client::Endpoint;
use kithd::PidFileGuard;
use std::process::{Command, Stdio};
use std::time::Duration;
use tokio::net::TcpListener;

#[test]
fn pid_file_guard_writes_and_cleans_up_only_its_own_pid() {
    let dir = tempfile::tempdir().unwrap();
    let guard = PidFileGuard::acquire(dir.path()).unwrap();
    let path = guard.path().to_path_buf();
    assert_eq!(std::fs::read_to_string(&path).unwrap().trim(), std::process::id().to_string());
    drop(guard);
    assert!(!path.exists());

    // If another process overwrote the PID file, dropping the old guard leaves it intact.
    let guard = PidFileGuard::acquire(dir.path()).unwrap();
    std::fs::write(&path, "999999\n").unwrap();
    drop(guard);
    assert_eq!(std::fs::read_to_string(&path).unwrap().trim(), "999999");
}

#[tokio::test]
async fn daemon_stop_terminates_process_and_cleans_stale_pid_file() {
    let dir = tempfile::tempdir().unwrap();

    // Missing PID file -> NotRunning.
    assert_eq!(daemon_stop(dir.path(), Duration::from_secs(2)).await.unwrap(), StopOutcome::NotRunning);

    // Spawn a real background process, record its PID, and stop it via daemon_stop.
    #[cfg(unix)]
    let mut child = Command::new("sleep")
        .arg("60")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    #[cfg(windows)]
    let mut child = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", "Start-Sleep -Seconds 60"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    kith_paths::ensure_parent(&pid_file_path(dir.path())).unwrap();
    std::fs::write(pid_file_path(dir.path()), format!("{pid}\n")).unwrap();
    assert!(is_pid_alive(pid));

    // Reap in a background thread so the child doesn't stay a zombie after SIGTERM.
    let reaper = std::thread::spawn(move || {
        let _ = child.wait();
    });

    let outcome = daemon_stop(dir.path(), Duration::from_secs(5)).await.unwrap();
    reaper.join().unwrap();
    assert_eq!(outcome, StopOutcome::Stopped { pid });
    assert!(!pid_file_path(dir.path()).exists());
    assert!(!is_pid_alive(pid));

    // Stale PID file pointing to a dead PID is cleaned up cleanly.
    std::fs::write(pid_file_path(dir.path()), format!("{pid}\n")).unwrap();
    assert_eq!(daemon_stop(dir.path(), Duration::from_secs(2)).await.unwrap(), StopOutcome::NotRunning);
    assert!(!pid_file_path(dir.path()).exists());
}

#[tokio::test]
async fn daemon_status_probes_live_server_and_reports_stopped_after_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let ep = Endpoint { base_url: format!("http://{addr}"), token: None };

    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, kithd::routes::router()).await;
    });
    let _guard = PidFileGuard::acquire(dir.path()).unwrap();

    let st = daemon_status(dir.path(), &ep).await;
    assert_eq!(
        st,
        DaemonStatus::Running {
            pid: Some(std::process::id()),
            version: env!("CARGO_PKG_VERSION").to_string(),
            url: ep.base_url.clone(),
        }
    );

    handle.abort();
    let _ = handle.await;
    drop(_guard);

    let st2 = daemon_status(dir.path(), &ep).await;
    assert!(matches!(st2, DaemonStatus::Stopped { .. }));
}

#[tokio::test]
async fn daemon_start_status_stop_real_kithd_binary_when_present() {
    let bin_name = if cfg!(windows) { "kithd.exe" } else { "kithd" };
    let candidates = [
        std::env::current_exe().ok().and_then(|p| p.parent()?.parent().map(|d| d.join(bin_name))),
        Some(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug").join(bin_name)),
    ];
    let Some(kithd_bin) = candidates.into_iter().flatten().find(|p| p.is_file()) else {
        return;
    };

    let dir = tempfile::tempdir().unwrap();
    // Reserve an ephemeral free port, then release it for kithd to bind.
    let probe = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = probe.local_addr().unwrap().port();
    drop(probe);

    let ep = Endpoint { base_url: format!("http://127.0.0.1:{port}"), token: None };
    let started = daemon_start(dir.path(), &ep, Some(&kithd_bin), Duration::from_secs(15)).await.unwrap();
    let pid = match started {
        StartOutcome::Started { pid, .. } => pid,
        other => panic!("expected Started, got {other:?}"),
    };

    // Starting again is idempotent.
    assert_eq!(
        daemon_start(dir.path(), &ep, Some(&kithd_bin), Duration::from_secs(2)).await.unwrap(),
        StartOutcome::AlreadyRunning { url: ep.base_url.clone() }
    );

    // Status reports running with matching PID.
    assert_eq!(
        daemon_status(dir.path(), &ep).await,
        DaemonStatus::Running {
            pid: Some(pid),
            version: env!("CARGO_PKG_VERSION").to_string(),
            url: ep.base_url.clone(),
        }
    );

    // Stop terminates kithd gracefully and removes kithd.pid.
    assert_eq!(daemon_stop(dir.path(), Duration::from_secs(5)).await.unwrap(), StopOutcome::Stopped { pid });
    assert!(!pid_file_path(dir.path()).exists());
    assert!(matches!(daemon_status(dir.path(), &ep).await, DaemonStatus::Stopped { .. }));
}
