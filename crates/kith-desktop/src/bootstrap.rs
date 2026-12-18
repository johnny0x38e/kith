//! Startup probe and auto-launch for local `kithd` when launching `kith-desktop` (K-071).
//!
//! Pure `std` implementation so it compiles with zero extra dependencies whether or not the
//! `gpui` feature is enabled, and its tests run in default `just test`.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const DEFAULT_URL: &str = "http://127.0.0.1:9495";
const LOG_FILE_NAME: &str = kith_paths::BOOTSTRAP_LOG;

#[derive(Debug, Clone)]
pub struct BootstrapConfig {
    pub home: PathBuf,
    pub base_url: String,
    pub kithd_bin: Option<PathBuf>,
    pub startup_timeout: Duration,
    pub autostart_enabled: bool,
    pub try_user_service: bool,
}

impl BootstrapConfig {
    pub fn from_env() -> Self {
        let home = default_home();
        let base_url = std::env::var("KITH_URL")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_URL.into());
        let kithd_bin =
            std::env::var("KITHD_BIN").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).map(PathBuf::from);
        let disabled = matches!(
            std::env::var("KITH_NO_AUTOSTART").ok().as_deref().map(str::trim),
            Some("1" | "true" | "TRUE" | "yes" | "YES")
        );
        Self {
            home,
            base_url,
            kithd_bin,
            startup_timeout: Duration::from_secs(5),
            autostart_enabled: !disabled,
            try_user_service: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootstrapOutcome {
    AlreadyRunning,
    StartedViaService,
    StartedDirect { pid: u32 },
    Skipped(&'static str),
    Failed(String),
}

pub fn default_home() -> PathBuf {
    kith_paths::home()
}

/// Extract `host:port` when `base_url` is a local loopback HTTP endpoint (`127.0.0.1`,
/// `localhost`, or `[::1]`). Returns `None` for remote URLs or HTTPS.
pub fn parse_loopback_addr(base_url: &str) -> Option<String> {
    let trimmed = base_url.trim().trim_end_matches('/');
    let rest = trimmed.strip_prefix("http://")?;
    let authority = rest.split('/').next()?.trim();
    if authority.is_empty() {
        return None;
    }
    let (host, port) = if let Some(after_bracket) = authority.strip_prefix('[') {
        let (h, tail) = after_bracket.split_once(']')?;
        let port = match tail {
            "" => "80",
            s => s.strip_prefix(':')?,
        };
        (format!("[{h}]"), port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        (h.to_owned(), p)
    } else {
        (authority.to_owned(), "80")
    };
    if port.is_empty() || !port.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let is_loopback = host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost") || host == "[::1]";
    is_loopback.then(|| format!("{host}:{port}"))
}

/// Synchronous HTTP `/healthz` probe over TCP with bounded connect and read timeouts.
pub fn probe_healthz(listen_addr: &str, timeout: Duration) -> bool {
    let Ok(mut addrs) = listen_addr.to_socket_addrs() else {
        return false;
    };
    let Some(sock) = addrs.next() else {
        return false;
    };
    let Ok(mut stream) = TcpStream::connect_timeout(&sock, timeout) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let req = format!("GET /healthz HTTP/1.1\r\nHost: {listen_addr}\r\nConnection: close\r\n\r\n");
    if stream.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut buf = [0u8; 128];
    let Ok(n) = stream.read(&mut buf) else {
        return false;
    };
    let head = String::from_utf8_lossy(&buf[..n]);
    head.starts_with("HTTP/1.1 200") || head.starts_with("HTTP/1.0 200")
}

fn find_kithd_binary(explicit: Option<&Path>) -> PathBuf {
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

fn try_start_installed_user_service(home: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        let _ = home;
        let Ok(user_home) = std::env::var("HOME") else {
            return false;
        };
        let plist = PathBuf::from(user_home).join("Library/LaunchAgents/com.github.johnny0x38e.kithd.plist");
        if !plist.is_file() {
            return false;
        }
        let Ok(uid_out) = Command::new("id").arg("-u").output() else {
            return false;
        };
        if !uid_out.status.success() {
            return false;
        }
        let uid = String::from_utf8_lossy(&uid_out.stdout).trim().to_owned();
        let domain = format!("gui/{uid}");
        let target = format!("{domain}/com.github.johnny0x38e.kithd");
        Command::new("launchctl")
            .args(["kickstart", &target])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
            || Command::new("launchctl")
                .args(["bootstrap", &domain])
                .arg(plist)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
    }
    #[cfg(target_os = "linux")]
    {
        let _ = home;
        let unit = std::env::var("XDG_CONFIG_HOME")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var("HOME").ok().map(|h| PathBuf::from(h).join(".config")))
            .map(|p| p.join("systemd/user/kithd.service"));
        if !unit.is_some_and(|p| p.is_file()) {
            return false;
        }
        Command::new("systemctl")
            .args(["--user", "start", "kithd.service"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(target_os = "windows")]
    {
        if !kith_paths::data(home).join(kith_paths::SERVICE).is_file() {
            return false;
        }
        hidden_command("schtasks")
            .args(["/Run", "/TN", "KithDaemon"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = home;
        false
    }
}

/// Probe `kithd` and launch it if unreachable (first via an installed user-level OS service,
/// otherwise by spawning `kithd` directly). Never panics; returns a structured outcome.
pub fn ensure_daemon_running(config: &BootstrapConfig) -> BootstrapOutcome {
    if !config.autostart_enabled {
        return BootstrapOutcome::Skipped("disabled by KITH_NO_AUTOSTART");
    }
    let Some(listen_addr) = parse_loopback_addr(&config.base_url) else {
        return BootstrapOutcome::Skipped("remote endpoint");
    };
    let probe_timeout = Duration::from_millis(200);
    if probe_healthz(&listen_addr, probe_timeout) {
        return BootstrapOutcome::AlreadyRunning;
    }

    if config.try_user_service && try_start_installed_user_service(&config.home) {
        let svc_deadline = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < svc_deadline {
            if probe_healthz(&listen_addr, probe_timeout) {
                return BootstrapOutcome::StartedViaService;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    if let Err(err) = std::fs::create_dir_all(&config.home) {
        return BootstrapOutcome::Failed(format!("failed to create {}: {err}", config.home.display()));
    }
    let data = kith_paths::data(&config.home);
    let log_path = data.join(LOG_FILE_NAME);
    if let Err(err) = kith_paths::ensure_parent(&log_path) {
        return BootstrapOutcome::Failed(format!("failed to create log directory: {err}"));
    }
    let log_out = match std::fs::OpenOptions::new().create(true).append(true).open(&log_path) {
        Ok(f) => f,
        Err(err) => return BootstrapOutcome::Failed(format!("failed to open {}: {err}", log_path.display())),
    };
    let log_err = match log_out.try_clone() {
        Ok(f) => f,
        Err(err) => return BootstrapOutcome::Failed(format!("failed to clone log handle: {err}")),
    };

    let bin = find_kithd_binary(config.kithd_bin.as_deref());
    #[cfg(windows)]
    let mut cmd = hidden_command(&bin);
    #[cfg(not(windows))]
    let mut cmd = Command::new(&bin);
    cmd.args(["--home", &config.home.to_string_lossy(), "--listen", &listen_addr])
        .env("KITH_HOME", &config.home)
        .env("KITH_DATA_HOME", &data)
        .env("KITHD_LISTEN", &listen_addr)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_out))
        .stderr(Stdio::from(log_err));

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => return BootstrapOutcome::Failed(format!("failed to launch `{}`: {err}", bin.display())),
    };

    let pid = child.id();
    let deadline = Instant::now() + config.startup_timeout;
    loop {
        if probe_healthz(&listen_addr, probe_timeout) {
            let _ = std::thread::Builder::new().name("kithd-desktop-reaper".into()).spawn(move || {
                let _ = child.wait();
            });
            return BootstrapOutcome::StartedDirect { pid };
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                return BootstrapOutcome::Failed(format!(
                    "kithd exited prematurely ({status}); inspect {}",
                    log_path.display()
                ));
            }
            Ok(None) => {}
            Err(err) => return BootstrapOutcome::Failed(format!("failed polling kithd child: {err}")),
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return BootstrapOutcome::Failed(format!(
                "timed out waiting for kithd at {} (log: {})",
                config.base_url,
                log_path.display()
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(windows)]
fn hidden_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn from_env_populates_non_empty_home_and_url() {
        let cfg = BootstrapConfig::from_env();
        assert!(!cfg.home.as_os_str().is_empty());
        assert!(!cfg.base_url.is_empty());
        assert!(cfg.startup_timeout > Duration::ZERO);
    }

    #[test]
    fn loopback_detection_accepts_local_and_rejects_remote() {
        assert_eq!(parse_loopback_addr("http://127.0.0.1:9495"), Some("127.0.0.1:9495".into()));
        assert_eq!(parse_loopback_addr("http://localhost:8080/"), Some("localhost:8080".into()));
        assert_eq!(parse_loopback_addr("http://[::1]:19495"), Some("[::1]:19495".into()));
        assert_eq!(parse_loopback_addr("https://127.0.0.1:9495"), None);
        assert_eq!(parse_loopback_addr("http://192.168.1.50:19495"), None);
        assert_eq!(parse_loopback_addr("https://kith.example.com"), None);
    }

    #[test]
    fn probe_healthz_detects_live_server_and_closed_port() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            if let Ok((mut conn, _)) = listener.accept() {
                let mut buf = [0u8; 256];
                let _ = conn.read(&mut buf);
                let _ = conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
            }
        });

        assert!(probe_healthz(&addr.to_string(), Duration::from_secs(1)));
        server.join().unwrap();

        // Now nothing is listening on addr.
        assert!(!probe_healthz(&addr.to_string(), Duration::from_millis(200)));
    }

    #[test]
    fn ensure_daemon_skips_remote_or_disabled_and_detects_running() {
        let tmp = std::env::temp_dir();
        let remote = BootstrapConfig {
            home: tmp.clone(),
            base_url: "https://remote.example.com".into(),
            kithd_bin: None,
            startup_timeout: Duration::from_secs(1),
            autostart_enabled: true,
            try_user_service: false,
        };
        assert_eq!(ensure_daemon_running(&remote), BootstrapOutcome::Skipped("remote endpoint"));

        let disabled = BootstrapConfig {
            home: tmp.clone(),
            base_url: "http://127.0.0.1:9495".into(),
            kithd_bin: None,
            startup_timeout: Duration::from_secs(1),
            autostart_enabled: false,
            try_user_service: false,
        };
        assert_eq!(ensure_daemon_running(&disabled), BootstrapOutcome::Skipped("disabled by KITH_NO_AUTOSTART"));

        // Live server -> AlreadyRunning without spawning anything.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            if let Ok((mut conn, _)) = listener.accept() {
                let mut buf = [0u8; 256];
                let _ = conn.read(&mut buf);
                let _ = conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
            }
        });
        let running = BootstrapConfig {
            home: tmp,
            base_url: format!("http://{addr}"),
            kithd_bin: Some(PathBuf::from("/nonexistent-kithd")),
            startup_timeout: Duration::from_secs(1),
            autostart_enabled: true,
            try_user_service: false,
        };
        assert_eq!(ensure_daemon_running(&running), BootstrapOutcome::AlreadyRunning);
        server.join().unwrap();
    }

    #[test]
    fn ensure_daemon_launches_real_kithd_binary_when_present() {
        let bin_name = if cfg!(windows) { "kithd.exe" } else { "kithd" };
        let candidate = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug").join(bin_name);
        if !candidate.is_file() {
            return;
        }

        // Reserve a free loopback port, then close the listener so kithd can bind it.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);

        let dir = std::env::temp_dir().join(format!("kith-desktop-bootstrap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let cfg = BootstrapConfig {
            home: dir.clone(),
            base_url: format!("http://{addr}"),
            kithd_bin: Some(candidate),
            startup_timeout: Duration::from_secs(5),
            autostart_enabled: true,
            try_user_service: false,
        };
        let outcome = ensure_daemon_running(&cfg);
        let pid = match outcome {
            BootstrapOutcome::StartedDirect { pid } => pid,
            other => panic!("expected StartedDirect, got {other:?}"),
        };
        assert!(probe_healthz(&addr.to_string(), Duration::from_secs(1)));

        // Calling again detects the running daemon.
        assert_eq!(ensure_daemon_running(&cfg), BootstrapOutcome::AlreadyRunning);

        // Clean up the spawned kithd process and temp home.
        #[cfg(unix)]
        let _ = Command::new("kill").args(["-TERM", &pid.to_string()]).status();
        #[cfg(windows)]
        let _ = hidden_command("taskkill").args(["/PID", &pid.to_string(), "/F"]).status();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
