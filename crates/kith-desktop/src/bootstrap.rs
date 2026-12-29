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
    pub expected_version: Option<String>,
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
            expected_version: Some(env!("CARGO_PKG_VERSION").into()),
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

fn http_get(
    listen_addr: &str,
    path: &str,
    bearer: Option<&str>,
    timeout: Duration,
    max_bytes: usize,
) -> Option<String> {
    let mut addrs = listen_addr.to_socket_addrs().ok()?;
    let sock = addrs.next()?;
    let mut stream = TcpStream::connect_timeout(&sock, timeout).ok()?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let req = match bearer {
        Some(token) => format!(
            "GET {path} HTTP/1.1\r\nHost: {listen_addr}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
        ),
        None => format!("GET {path} HTTP/1.1\r\nHost: {listen_addr}\r\nConnection: close\r\n\r\n"),
    };
    stream.write_all(req.as_bytes()).ok()?;

    let mut resp = Vec::with_capacity(512);
    let mut chunk = [0u8; 1024];
    while resp.len() < max_bytes {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                let take = n.min(max_bytes - resp.len());
                resp.extend_from_slice(&chunk[..take]);
            }
            Err(_) if !resp.is_empty() => break,
            Err(_) => return None,
        }
    }
    let text = String::from_utf8_lossy(&resp);
    if !(text.starts_with("HTTP/1.1 200") || text.starts_with("HTTP/1.0 200")) {
        return None;
    }
    let (_, body) = text.split_once("\r\n\r\n")?;
    Some(body.to_owned())
}

/// Query `GET /v1/version` over loopback TCP and return the reported `version` string, if any.
pub fn probe_daemon_version(listen_addr: &str, timeout: Duration) -> Option<String> {
    let body = http_get(listen_addr, "/v1/version", None, timeout, 8192)?;
    extract_json_string_field(&body, "version")
}

/// Query `GET /v1/sessions` with the local bearer token and return the number of active turns.
/// Returns `None` if the token is missing or the daemon response cannot be verified.
pub fn probe_running_sessions(home: &Path, listen_addr: &str, timeout: Duration) -> Option<usize> {
    let token = std::fs::read_to_string(home.join(kith_paths::TOKEN)).ok()?;
    let token = token.trim();
    if token.is_empty() {
        return None;
    }
    let body = http_get(listen_addr, "/v1/sessions?limit=50", Some(token), timeout, 262_144)?;
    parse_running_sessions_count(&body)
}

fn parse_json_string(input: &str) -> Option<(String, &str)> {
    let mut chars = input.char_indices();
    if chars.next()?.1 != '"' {
        return None;
    }
    let mut out = String::new();
    let mut escaped = false;
    for (idx, ch) in chars {
        if escaped {
            match ch {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => out.push(other),
            }
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Some((out, &input[idx + 1..]));
        } else {
            out.push(ch);
        }
    }
    None
}

fn extract_json_string_field(body: &str, key: &str) -> Option<String> {
    let start = body.find('{')?;
    let mut rest = &body[start..];
    let mut depth = 0usize;
    while !rest.is_empty() {
        let ch = rest.chars().next()?;
        match ch {
            '{' => {
                depth += 1;
                rest = &rest[1..];
            }
            '}' => {
                depth = depth.saturating_sub(1);
                rest = &rest[1..];
                if depth == 0 {
                    break;
                }
            }
            '"' => {
                let (token, after) = parse_json_string(rest)?;
                rest = after;
                if depth == 1 {
                    let trimmed = rest.trim_start();
                    if let Some(after_colon) = trimmed.strip_prefix(':') {
                        let value_part = after_colon.trim_start();
                        if token == key {
                            return parse_json_string(value_part).map(|(val, _)| val);
                        }
                        rest = value_part;
                    }
                }
            }
            other => {
                rest = &rest[other.len_utf8()..];
            }
        }
    }
    None
}

fn extract_json_usize_field(body: &str, key: &str) -> Option<usize> {
    let start = body.find('{')?;
    let mut rest = &body[start..];
    let mut depth = 0usize;
    while !rest.is_empty() {
        let ch = rest.chars().next()?;
        match ch {
            '{' => {
                depth += 1;
                rest = &rest[1..];
            }
            '}' => {
                depth = depth.saturating_sub(1);
                rest = &rest[1..];
                if depth == 0 {
                    break;
                }
            }
            '"' => {
                let (token, after) = parse_json_string(rest)?;
                rest = after;
                if depth == 1 {
                    let trimmed = rest.trim_start();
                    if let Some(after_colon) = trimmed.strip_prefix(':') {
                        let value_part = after_colon.trim_start();
                        if token == key {
                            let digits_len = value_part.bytes().take_while(u8::is_ascii_digit).count();
                            if digits_len == 0 {
                                return None;
                            }
                            return value_part[..digits_len].parse::<usize>().ok();
                        }
                        rest = value_part;
                    }
                }
            }
            other => {
                rest = &rest[other.len_utf8()..];
            }
        }
    }
    None
}

fn count_active_session_statuses(body: &str) -> Option<usize> {
    let start = body.find('{')?;
    let mut rest = &body[start..];
    let mut depth = 0usize;
    let mut sessions_array = None;
    while !rest.is_empty() {
        let ch = rest.chars().next()?;
        match ch {
            '{' => {
                depth += 1;
                rest = &rest[1..];
            }
            '}' => {
                depth = depth.saturating_sub(1);
                rest = &rest[1..];
                if depth == 0 {
                    break;
                }
            }
            '"' => {
                let (token, after) = parse_json_string(rest)?;
                rest = after;
                if depth == 1 {
                    let trimmed = rest.trim_start();
                    if let Some(after_colon) = trimmed.strip_prefix(':') {
                        let value_part = after_colon.trim_start();
                        if token == "sessions" && value_part.starts_with('[') {
                            sessions_array = Some(value_part);
                            break;
                        }
                        rest = value_part;
                    }
                }
            }
            other => {
                rest = &rest[other.len_utf8()..];
            }
        }
    }

    let mut rest = sessions_array?;
    let mut array_depth = 0usize;
    let mut obj_depth = 0usize;
    let mut active = 0usize;
    while !rest.is_empty() {
        let ch = rest.chars().next()?;
        match ch {
            '[' => {
                array_depth += 1;
                rest = &rest[1..];
            }
            ']' => {
                array_depth = array_depth.saturating_sub(1);
                rest = &rest[1..];
                if array_depth == 0 {
                    return Some(active);
                }
            }
            '{' => {
                obj_depth += 1;
                rest = &rest[1..];
            }
            '}' => {
                obj_depth = obj_depth.saturating_sub(1);
                rest = &rest[1..];
            }
            '"' => {
                let (token, after) = parse_json_string(rest)?;
                rest = after;
                if array_depth == 1 && obj_depth == 1 {
                    let trimmed = rest.trim_start();
                    if let Some(after_colon) = trimmed.strip_prefix(':') {
                        let value_part = after_colon.trim_start();
                        if token == "status"
                            && let Some((status, after_val)) = parse_json_string(value_part)
                        {
                            if matches!(status.as_str(), "running" | "waiting_permission") {
                                active += 1;
                            }
                            rest = after_val;
                            continue;
                        }
                        rest = value_part;
                    }
                }
            }
            other => {
                rest = &rest[other.len_utf8()..];
            }
        }
    }
    None
}

fn parse_running_sessions_count(body: &str) -> Option<usize> {
    extract_json_usize_field(body, "running_sessions").or_else(|| count_active_session_statuses(body))
}

fn read_pid(home: &Path) -> Option<u32> {
    let path = kith_paths::data(home).join(kith_paths::PID);
    std::fs::read_to_string(path).ok()?.trim().parse::<u32>().ok()
}

fn is_pid_alive(pid: u32) -> bool {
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
        hidden_command("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        false
    }
}

fn terminate_pid(pid: u32) -> bool {
    #[cfg(unix)]
    {
        Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(windows)]
    {
        hidden_command("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        false
    }
}

#[cfg(target_os = "macos")]
fn macos_service_plist(home: &Path) -> Option<PathBuf> {
    if let Ok(user_home) = std::env::var("HOME") {
        let login = PathBuf::from(user_home).join("Library/LaunchAgents/com.github.johnny0x38e.kithd.plist");
        if login.is_file() {
            return Some(login);
        }
    }
    let manual = kith_paths::data(home).join("state/service/com.github.johnny0x38e.kithd.plist");
    manual.is_file().then_some(manual)
}

fn try_stop_installed_user_service(home: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        if macos_service_plist(home).is_none() {
            return false;
        }
        let Ok(uid_out) = Command::new("id").arg("-u").output() else {
            return false;
        };
        if !uid_out.status.success() {
            return false;
        }
        let uid = String::from_utf8_lossy(&uid_out.stdout).trim().to_owned();
        let target = format!("gui/{uid}/com.github.johnny0x38e.kithd");
        Command::new("launchctl")
            .args(["bootout", &target])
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
            .args(["--user", "stop", "kithd.service"])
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
            .args(["/End", "/TN", "KithDaemon"])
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

fn wait_until_stopped(listen_addr: &str, pid: Option<u32>, probe_timeout: Duration, wait_timeout: Duration) -> bool {
    let deadline = Instant::now() + wait_timeout;
    while Instant::now() < deadline {
        if !probe_healthz(listen_addr, probe_timeout) && pid.is_none_or(|p| !is_pid_alive(p)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    !probe_healthz(listen_addr, probe_timeout) && pid.is_none_or(|p| !is_pid_alive(p))
}

/// Stop a local `kithd` instance (via installed user service first, then `<data>/run/kithd.pid`)
/// and wait for both the process and listening port to exit.
pub fn stop_local_daemon(config: &BootstrapConfig, listen_addr: &str, probe_timeout: Duration) -> bool {
    let wait_timeout = Duration::from_secs(3);
    if config.try_user_service && try_stop_installed_user_service(&config.home) {
        let pid = read_pid(&config.home);
        if wait_until_stopped(listen_addr, pid, probe_timeout, wait_timeout) {
            return true;
        }
    }
    if let Some(pid) = read_pid(&config.home)
        && is_pid_alive(pid)
        && terminate_pid(pid)
        && wait_until_stopped(listen_addr, Some(pid), probe_timeout, wait_timeout)
    {
        let _ = std::fs::remove_file(kith_paths::data(&config.home).join(kith_paths::PID));
        return true;
    }
    !probe_healthz(listen_addr, probe_timeout)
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
        let Some(plist) = macos_service_plist(home) else {
            return false;
        };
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
    let query_timeout = Duration::from_secs(2);
    if probe_healthz(&listen_addr, probe_timeout) {
        let Some(expected) = config.expected_version.as_deref() else {
            return BootstrapOutcome::AlreadyRunning;
        };
        let Some(running) = probe_daemon_version(&listen_addr, query_timeout) else {
            return BootstrapOutcome::AlreadyRunning;
        };
        if running == expected {
            return BootstrapOutcome::AlreadyRunning;
        }
        match probe_running_sessions(&config.home, &listen_addr, query_timeout) {
            Some(0) => {}
            Some(_) => {
                return BootstrapOutcome::Skipped("local kithd has running sessions");
            }
            None => {
                return BootstrapOutcome::Skipped("could not verify running sessions on local kithd");
            }
        }
        if !stop_local_daemon(config, &listen_addr, probe_timeout) {
            return BootstrapOutcome::Failed(format!(
                "local kithd at {} is running version {running} (expected {expected}) and could not be stopped",
                config.base_url
            ));
        }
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
    let mut command = Command::new(program);
    kith_paths::hide_console(&mut command);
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
            expected_version: Some(env!("CARGO_PKG_VERSION").into()),
            startup_timeout: Duration::from_secs(1),
            autostart_enabled: true,
            try_user_service: false,
        };
        assert_eq!(ensure_daemon_running(&remote), BootstrapOutcome::Skipped("remote endpoint"));

        let disabled = BootstrapConfig {
            home: tmp.clone(),
            base_url: "http://127.0.0.1:9495".into(),
            kithd_bin: None,
            expected_version: Some(env!("CARGO_PKG_VERSION").into()),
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
            expected_version: Some(env!("CARGO_PKG_VERSION").into()),
            startup_timeout: Duration::from_secs(1),
            autostart_enabled: true,
            try_user_service: false,
        };
        assert_eq!(ensure_daemon_running(&running), BootstrapOutcome::AlreadyRunning);
        server.join().unwrap();
    }

    #[test]
    fn extract_json_string_field_reads_top_level_version() {
        assert_eq!(
            extract_json_string_field(
                r#"{"name":"kithd","uptime_seconds":5,"version":"0.1.0-alpha.7","protocol":1}"#,
                "version"
            ),
            Some("0.1.0-alpha.7".into())
        );
        assert_eq!(
            extract_json_string_field(r#"{"nested":{"version":"wrong"},"version": "1.2.3"}"#, "version"),
            Some("1.2.3".into())
        );
        assert_eq!(extract_json_string_field(r#"{"version": 123}"#, "version"), None);
        assert_eq!(extract_json_string_field(r#"{"name":"kithd"}"#, "version"), None);
    }

    #[test]
    fn probe_daemon_version_reads_version_endpoint() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            if let Ok((mut conn, _)) = listener.accept() {
                let mut buf = [0u8; 256];
                let _ = conn.read(&mut buf);
                let body = r#"{"name":"kithd","version":"0.1.0-alpha.7","protocol":1}"#;
                let resp = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                let _ = conn.write_all(resp.as_bytes());
            }
        });
        assert_eq!(probe_daemon_version(&addr.to_string(), Duration::from_secs(1)), Some("0.1.0-alpha.7".into()));
        server.join().unwrap();
        assert_eq!(probe_daemon_version(&addr.to_string(), Duration::from_millis(200)), None);
    }

    #[test]
    fn parse_running_sessions_count_handles_explicit_count_and_session_statuses() {
        assert_eq!(parse_running_sessions_count(r#"{"running_sessions":0,"sessions":[]}"#), Some(0));
        assert_eq!(parse_running_sessions_count(r#"{"running_sessions":2,"sessions":[]}"#), Some(2));
        assert_eq!(
            parse_running_sessions_count(
                r#"{"sessions":[{"status":"idle"},{"status":"running"},{"status":"waiting_permission"}]}"#
            ),
            Some(2)
        );
        assert_eq!(
            parse_running_sessions_count(r#"{"sessions":[{"id":"s1","status":"idle"},{"id":"s2","status":"error"}]}"#),
            Some(0)
        );
        assert_eq!(parse_running_sessions_count(r#"{"error":{"code":"unauthorized"}}"#), None);
        assert_eq!(parse_running_sessions_count(r#"{"sessions":[{"id":"s1","status":"idle""#), None);
    }

    #[test]
    fn ensure_daemon_skips_restart_when_mismatched_daemon_has_running_sessions() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for _ in 0..3 {
                if let Ok((mut conn, _)) = listener.accept() {
                    let mut buf = [0u8; 512];
                    let n = conn.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    if req.starts_with("GET /v1/version ") {
                        let body = r#"{"name":"kithd","version":"0.0.1-old","protocol":1}"#;
                        let resp = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                        let _ = conn.write_all(resp.as_bytes());
                    } else if req.starts_with("GET /v1/sessions") {
                        assert!(req.contains("Authorization: Bearer test-local-token"));
                        let body = r#"{"running_sessions":1,"sessions":[]}"#;
                        let resp = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                        let _ = conn.write_all(resp.as_bytes());
                    } else {
                        let _ = conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
                    }
                }
            }
        });
        let dir = std::env::temp_dir().join(format!("kith-desktop-busy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let token_path = dir.join(kith_paths::TOKEN);
        kith_paths::ensure_parent(&token_path).unwrap();
        std::fs::write(&token_path, "test-local-token\n").unwrap();
        let cfg = BootstrapConfig {
            home: dir.clone(),
            base_url: format!("http://{addr}"),
            kithd_bin: Some(PathBuf::from("/nonexistent-kithd")),
            expected_version: Some("0.1.0-new".into()),
            startup_timeout: Duration::from_secs(1),
            autostart_enabled: true,
            try_user_service: false,
        };
        assert_eq!(ensure_daemon_running(&cfg), BootstrapOutcome::Skipped("local kithd has running sessions"));
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ensure_daemon_skips_restart_when_running_sessions_cannot_be_verified() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                if let Ok((mut conn, _)) = listener.accept() {
                    let mut buf = [0u8; 256];
                    let n = conn.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    if req.starts_with("GET /v1/version ") {
                        let body = r#"{"name":"kithd","version":"0.0.1-old","protocol":1}"#;
                        let resp = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                        let _ = conn.write_all(resp.as_bytes());
                    } else {
                        let _ = conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
                    }
                }
            }
        });
        let dir = std::env::temp_dir().join(format!("kith-desktop-unverified-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = BootstrapConfig {
            home: dir,
            base_url: format!("http://{addr}"),
            kithd_bin: Some(PathBuf::from("/nonexistent-kithd")),
            expected_version: Some("0.1.0-new".into()),
            startup_timeout: Duration::from_secs(1),
            autostart_enabled: true,
            try_user_service: false,
        };
        assert_eq!(
            ensure_daemon_running(&cfg),
            BootstrapOutcome::Skipped("could not verify running sessions on local kithd")
        );
        server.join().unwrap();
    }

    #[test]
    fn ensure_daemon_reports_failure_when_mismatched_daemon_cannot_be_stopped() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            // Serve /healthz, /v1/version, /v1/sessions, and final /healthz after stop attempt.
            for _ in 0..4 {
                if let Ok((mut conn, _)) = listener.accept() {
                    let mut buf = [0u8; 512];
                    let n = conn.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    if req.starts_with("GET /v1/version ") {
                        let body = r#"{"name":"kithd","version":"0.0.1-old","protocol":1}"#;
                        let resp = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                        let _ = conn.write_all(resp.as_bytes());
                    } else if req.starts_with("GET /v1/sessions") {
                        let body = r#"{"running_sessions":0,"sessions":[]}"#;
                        let resp = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                        let _ = conn.write_all(resp.as_bytes());
                    } else {
                        let _ = conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
                    }
                }
            }
        });
        let dir = std::env::temp_dir().join(format!("kith-desktop-mismatch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let token_path = dir.join(kith_paths::TOKEN);
        kith_paths::ensure_parent(&token_path).unwrap();
        std::fs::write(&token_path, "test-local-token\n").unwrap();
        let cfg = BootstrapConfig {
            home: dir.clone(),
            base_url: format!("http://{addr}"),
            kithd_bin: Some(PathBuf::from("/nonexistent-kithd")),
            expected_version: Some("0.1.0-new".into()),
            startup_timeout: Duration::from_secs(1),
            autostart_enabled: true,
            try_user_service: false,
        };
        let outcome = ensure_daemon_running(&cfg);
        assert!(
            matches!(
                outcome,
                BootstrapOutcome::Failed(ref msg) if msg.contains("0.0.1-old") && msg.contains("0.1.0-new")
            ),
            "expected version mismatch failure, got {outcome:?}"
        );
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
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
            expected_version: Some(env!("CARGO_PKG_VERSION").into()),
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

        // Calling again with the matching version detects the running daemon.
        assert_eq!(ensure_daemon_running(&cfg), BootstrapOutcome::AlreadyRunning);

        // Calling with a different expected version stops the old daemon and launches a new one.
        let mut mismatch_cfg = cfg.clone();
        mismatch_cfg.expected_version = Some("0.0.0-mismatch".into());
        let restarted_pid = match ensure_daemon_running(&mismatch_cfg) {
            BootstrapOutcome::StartedDirect { pid } => pid,
            other => panic!("expected restarted StartedDirect, got {other:?}"),
        };
        assert_ne!(restarted_pid, pid);

        // Clean up the spawned kithd process and temp home.
        #[cfg(unix)]
        let _ = Command::new("kill").args(["-TERM", &restarted_pid.to_string()]).status();
        #[cfg(windows)]
        let _ = hidden_command("taskkill").args(["/PID", &restarted_pid.to_string(), "/F"]).status();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
