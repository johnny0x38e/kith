//! PID-file and health-probe helpers for `kithd` (used by service status and lifecycle tests).

use kith_client::{Endpoint, HttpSseTransport};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const PID_FILE_NAME: &str = kith_paths::PID;
pub const LOG_FILE_NAME: &str = kith_paths::BOOTSTRAP_LOG;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DaemonStatus {
    Running { pid: Option<u32>, version: String, url: String },
    Stopped { url: String, stale_pid: Option<u32> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartOutcome {
    Started { pid: u32, url: String },
    AlreadyRunning { url: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopOutcome {
    Stopped { pid: u32 },
    NotRunning,
}

pub fn pid_file_path(home: &Path) -> PathBuf {
    kith_paths::data(home).join(PID_FILE_NAME)
}

pub fn read_pid(home: &Path) -> Option<u32> {
    std::fs::read_to_string(pid_file_path(home)).ok()?.trim().parse::<u32>().ok()
}

/// Safe, cross-platform check for whether a process with `pid` currently exists.
pub fn is_pid_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(windows)]
    {
        Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
    }
}

/// Request graceful termination (`SIGTERM` on Unix) for `pid`.
pub fn send_terminate(pid: u32) -> std::io::Result<bool> {
    #[cfg(unix)]
    {
        let status = Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?;
        Ok(status.success())
    }
    #[cfg(windows)]
    {
        let status = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?;
        Ok(status.success())
    }
}

/// Locate the `kithd` binary: explicit override, sibling of the current `kith` executable, or `PATH`.
pub fn find_kithd_binary(explicit: Option<&Path>) -> PathBuf {
    if let Some(p) = explicit {
        return p.to_path_buf();
    }
    let bin_name = if cfg!(windows) { "kithd.exe" } else { "kithd" };
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join(bin_name);
        if sibling.is_file() {
            return sibling;
        }
    }
    PathBuf::from(bin_name)
}

/// Extract `host:port` from a base URL such as `http://127.0.0.1:9495` for `KITHD_LISTEN`.
pub fn listen_addr_from_url(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/');
    let without_scheme =
        trimmed.strip_prefix("http://").or_else(|| trimmed.strip_prefix("https://")).unwrap_or(trimmed);
    without_scheme.split('/').next().unwrap_or("127.0.0.1:9495").to_string()
}

/// Probe `kithd` health and inspect the PID file under `home`.
pub async fn daemon_status(home: &Path, endpoint: &Endpoint) -> DaemonStatus {
    let client = HttpSseTransport::new(endpoint.clone());
    let pid = read_pid(home).filter(|&p| is_pid_alive(p));
    if let Ok(ver) = client.version().await {
        return DaemonStatus::Running { pid, version: ver.version, url: endpoint.base_url.clone() };
    }
    let stale_pid = read_pid(home).filter(|&p| !is_pid_alive(p));
    DaemonStatus::Stopped { url: endpoint.base_url.clone(), stale_pid }
}

/// Start `kithd` in the background if it is not already healthy, waiting up to `timeout` for
/// `/healthz` to respond.
pub async fn daemon_start(
    home: &Path,
    endpoint: &Endpoint,
    kithd_bin: Option<&Path>,
    timeout: Duration,
) -> anyhow::Result<StartOutcome> {
    let client = HttpSseTransport::new(endpoint.clone());
    if tokio::time::timeout(Duration::from_secs(1), client.healthz()).await.is_ok_and(|res| res.is_ok()) {
        return Ok(StartOutcome::AlreadyRunning { url: endpoint.base_url.clone() });
    }

    std::fs::create_dir_all(home)?;
    let log_path = kith_paths::data(home).join(LOG_FILE_NAME);
    kith_paths::ensure_parent(&log_path)?;
    let log_out = std::fs::OpenOptions::new().create(true).append(true).open(&log_path)?;
    let log_err = log_out.try_clone()?;

    let bin = find_kithd_binary(kithd_bin);
    let listen = listen_addr_from_url(&endpoint.base_url);
    let mut child = Command::new(&bin)
        .env("KITH_HOME", home)
        .env("KITH_DATA_HOME", kith_paths::data(home))
        .env("KITHD_LISTEN", &listen)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_out))
        .stderr(Stdio::from(log_err))
        .spawn()
        .map_err(|e| anyhow::anyhow!("failed to launch `{}`: {e}", bin.display()))?;

    let spawned_pid = child.id();
    let deadline = Instant::now() + timeout;
    loop {
        if tokio::time::timeout(Duration::from_secs(1), client.healthz()).await.is_ok_and(|res| res.is_ok()) {
            let pid = read_pid(home).unwrap_or(spawned_pid);
            // Reap the child when it eventually exits so callers that stay alive (e.g. desktop
            // apps or integration tests) never leave a zombie process behind.
            let _ = std::thread::Builder::new().name("kithd-reaper".into()).spawn(move || {
                let _ = child.wait();
            });
            return Ok(StartOutcome::Started { pid, url: endpoint.base_url.clone() });
        }
        if let Some(exit) = child.try_wait()? {
            return Err(anyhow::anyhow!("kithd exited prematurely ({exit}); inspect {}", log_path.display()));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let tail = std::fs::read(&log_path)
                .ok()
                .map(|bytes| {
                    let start = bytes.len().saturating_sub(2048);
                    String::from_utf8_lossy(&bytes[start..]).trim().to_owned()
                })
                .filter(|s| !s.is_empty());
            return match tail {
                Some(output) => Err(anyhow::anyhow!(
                    "timed out waiting for kithd at {} (log: {}):\n{output}",
                    endpoint.base_url,
                    log_path.display()
                )),
                None => Err(anyhow::anyhow!(
                    "timed out waiting for kithd at {} (log: {})",
                    endpoint.base_url,
                    log_path.display()
                )),
            };
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Stop the running `kithd` process recorded in `<data>/run/kithd.pid` and wait up to `timeout` for
/// exit. Cleans up stale PID files automatically.
pub async fn daemon_stop(home: &Path, timeout: Duration) -> anyhow::Result<StopOutcome> {
    let Some(pid) = read_pid(home) else {
        return Ok(StopOutcome::NotRunning);
    };
    if !is_pid_alive(pid) {
        let _ = std::fs::remove_file(pid_file_path(home));
        return Ok(StopOutcome::NotRunning);
    }

    send_terminate(pid)?;
    let deadline = Instant::now() + timeout;
    while is_pid_alive(pid) {
        if Instant::now() >= deadline {
            return Err(anyhow::anyhow!("timed out waiting for kithd (pid {pid}) to stop"));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let _ = std::fs::remove_file(pid_file_path(home));
    Ok(StopOutcome::Stopped { pid })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_listen_addr_from_url() {
        assert_eq!(listen_addr_from_url("http://127.0.0.1:9495"), "127.0.0.1:9495");
        assert_eq!(listen_addr_from_url("http://127.0.0.1:9000/"), "127.0.0.1:9000");
        assert_eq!(listen_addr_from_url("https://localhost:8443/api"), "localhost:8443");
    }

    #[test]
    fn current_pid_is_alive() {
        assert!(is_pid_alive(std::process::id()));
    }
}
