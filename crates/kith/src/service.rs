//! User-level service management for `kithd`:
//! - macOS: `launchd` LaunchAgent (`~/Library/LaunchAgents/io.kith.kithd.plist`)
//! - Linux: `systemd --user` unit (`~/.config/systemd/user/kithd.service`)
//! - Windows: Task Scheduler user-level logon task (`KithDaemon`, `<home>\kithd-task.xml`)
//!
//! All three manifest renderers are compiled on every platform so unit tests validate every
//! target's output regardless of host OS.

use crate::daemon::{LOG_FILE_NAME, find_kithd_binary, listen_addr_from_url};
use kith_client::Endpoint;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(any(unix, windows))]
use std::process::Stdio;

pub const LAUNCHD_LABEL: &str = "io.kith.kithd";
pub const SYSTEMD_UNIT_NAME: &str = "kithd.service";
pub const WINDOWS_TASK_NAME: &str = "KithDaemon";
pub const WINDOWS_TASK_XML_FILE: &str = "kithd-task.xml";
pub const DEFAULT_TLS_DIR: &str = "tls";
pub const DEFAULT_TLS_CERT_FILE: &str = "cert.pem";
pub const DEFAULT_TLS_KEY_FILE: &str = "key.pem";

/// Default TLS certificate and private key paths under `<home>/tls/`.
pub fn default_tls_paths(home: &Path) -> (PathBuf, PathBuf) {
    let dir = home.join(DEFAULT_TLS_DIR);
    (dir.join(DEFAULT_TLS_CERT_FILE), dir.join(DEFAULT_TLS_KEY_FILE))
}

/// Options passed from `kith service run/start/restart` to `kithd`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServiceOptions {
    pub listen: Option<String>,
    pub allow_remote: bool,
    pub allow_insecure_http: bool,
    pub tls_cert: Option<PathBuf>,
    pub tls_key: Option<PathBuf>,
    pub allowed_hosts: Vec<String>,
    pub web_dir: Option<PathBuf>,
}

impl ServiceOptions {
    pub fn is_default(&self) -> bool {
        self.listen.is_none()
            && !self.allow_remote
            && !self.allow_insecure_http
            && self.tls_cert.is_none()
            && self.tls_key.is_none()
            && self.allowed_hosts.is_empty()
            && self.web_dir.is_none()
    }
}

/// Platform-neutral parameters needed to start `kithd` and render a user-level service definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceSpec {
    pub kithd_bin: PathBuf,
    pub home: PathBuf,
    pub listen_addr: String,
    pub log_path: PathBuf,
    pub allow_remote: bool,
    pub allow_insecure_http: bool,
    pub tls_cert: Option<PathBuf>,
    pub tls_key: Option<PathBuf>,
    pub allowed_hosts: Vec<String>,
    pub web_dir: Option<PathBuf>,
}

impl ServiceSpec {
    pub fn new(
        home: &Path,
        endpoint: &Endpoint,
        explicit_bin: Option<&Path>,
        options: &ServiceOptions,
    ) -> anyhow::Result<Self> {
        if options.tls_cert.is_some() != options.tls_key.is_some() {
            anyhow::bail!("both --tls-cert and --tls-key must be set together");
        }
        let kithd_bin = resolve_absolute_bin(find_kithd_binary(explicit_bin));
        let abs_home = std::fs::canonicalize(home).unwrap_or_else(|_| absolute_path(home));
        let log_path = abs_home.join(LOG_FILE_NAME);
        let listen_addr = options
            .listen
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                let from_url = listen_addr_from_url(&endpoint.base_url);
                if options.allow_remote
                    && let Ok(parsed) = from_url.parse::<SocketAddr>()
                    && parsed.ip().is_loopback()
                {
                    format!("0.0.0.0:{}", parsed.port())
                } else {
                    from_url
                }
            });
        let spec = Self {
            kithd_bin,
            home: abs_home,
            listen_addr,
            log_path,
            allow_remote: options.allow_remote,
            allow_insecure_http: options.allow_insecure_http,
            tls_cert: options.tls_cert.as_deref().map(absolute_path),
            tls_key: options.tls_key.as_deref().map(absolute_path),
            allowed_hosts: normalize_hosts(&options.allowed_hosts),
            web_dir: options.web_dir.as_deref().map(absolute_path),
        };
        spec.validate()?;
        Ok(spec)
    }

    fn validate(&self) -> anyhow::Result<()> {
        let addr: SocketAddr = self
            .listen_addr
            .parse()
            .map_err(|_| anyhow::anyhow!("invalid listen address `{}` (expected IP:port)", self.listen_addr))?;
        if !addr.ip().is_loopback() {
            if !self.allow_remote {
                anyhow::bail!("refusing to bind non-loopback address {} without --allow-remote", self.listen_addr);
            }
            if self.tls_cert.is_none() && !self.allow_insecure_http {
                let (default_cert, default_key) = default_tls_paths(&self.home);
                match (default_cert.is_file(), default_key.is_file()) {
                    (true, true) => {}
                    (true, false) => anyhow::bail!(
                        "found default TLS certificate {} without matching private key {}",
                        default_cert.display(),
                        default_key.display()
                    ),
                    (false, true) => anyhow::bail!(
                        "found default TLS private key {} without matching certificate {}",
                        default_key.display(),
                        default_cert.display()
                    ),
                    (false, false) => anyhow::bail!(
                        "refusing to bind non-loopback address {} without TLS (place {} and {}, pass --tls-cert and --tls-key, or pass --allow-insecure-http)",
                        self.listen_addr,
                        default_cert.display(),
                        default_key.display()
                    ),
                }
            }
        }
        Ok(())
    }

    pub fn kithd_args(&self) -> Vec<String> {
        let mut args = vec![
            "--home".to_string(),
            self.home.to_string_lossy().into_owned(),
            "--listen".to_string(),
            self.listen_addr.clone(),
        ];
        if self.allow_remote {
            args.push("--allow-remote".into());
        }
        if self.allow_insecure_http {
            args.push("--allow-insecure-http".into());
        }
        if let Some(cert) = &self.tls_cert {
            args.push("--tls-cert".into());
            args.push(cert.to_string_lossy().into_owned());
        }
        if let Some(key) = &self.tls_key {
            args.push("--tls-key".into());
            args.push(key.to_string_lossy().into_owned());
        }
        if !self.allowed_hosts.is_empty() {
            args.push("--allowed-hosts".into());
            args.push(self.allowed_hosts.join(","));
        }
        if let Some(web_dir) = &self.web_dir {
            args.push("--web-dir".into());
            args.push(web_dir.to_string_lossy().into_owned());
        }
        args
    }
}

fn absolute_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        return path.to_path_buf();
    }
    std::env::current_dir().map(|cwd| cwd.join(path)).unwrap_or_else(|_| path.to_path_buf())
}

fn normalize_hosts(hosts: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in hosts {
        for part in raw.split(',') {
            let host = part.trim();
            if !host.is_empty() && !out.iter().any(|existing: &String| existing.eq_ignore_ascii_case(host)) {
                out.push(host.to_owned());
            }
        }
    }
    out
}

fn resolve_absolute_bin(bin: PathBuf) -> PathBuf {
    if bin.is_absolute() {
        return bin;
    }
    if bin.exists() {
        return std::fs::canonicalize(&bin).unwrap_or(bin);
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(&bin);
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    bin
}

fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn systemd_quote(raw: &str) -> String {
    let escaped = raw.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%");
    format!("\"{escaped}\"")
}

/// Render a macOS `launchd` LaunchAgent plist XML for `kithd`.
pub fn render_launchd_plist(spec: &ServiceSpec) -> String {
    let bin = xml_escape(&spec.kithd_bin.to_string_lossy());
    let home = xml_escape(&spec.home.to_string_lossy());
    let listen = xml_escape(&spec.listen_addr);
    let log = xml_escape(&spec.log_path.to_string_lossy());
    let mut program_args = vec![format!("    <string>{bin}</string>")];
    program_args.extend(spec.kithd_args().iter().map(|arg| format!("    <string>{}</string>", xml_escape(arg))));
    let program_args = program_args.join("\n");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{LAUNCHD_LABEL}</string>
  <key>ProgramArguments</key>
  <array>
{program_args}
  </array>
  <key>EnvironmentVariables</key>
  <dict>
    <key>KITH_HOME</key>
    <string>{home}</string>
    <key>KITHD_LISTEN</key>
    <string>{listen}</string>
  </dict>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <dict>
    <key>SuccessfulExit</key>
    <false/>
  </dict>
  <key>StandardOutPath</key>
  <string>{log}</string>
  <key>StandardErrorPath</key>
  <string>{log}</string>
</dict>
</plist>
"#
    )
}

/// Render a Linux `systemd --user` unit file for `kithd`.
pub fn render_systemd_unit(spec: &ServiceSpec) -> String {
    let bin = systemd_quote(&spec.kithd_bin.to_string_lossy());
    let args = spec.kithd_args().iter().map(|arg| systemd_quote(arg)).collect::<Vec<_>>().join(" ");
    let home_val = spec.home.to_string_lossy();
    let env_home = systemd_quote(&format!("KITH_HOME={home_val}"));
    let env_listen = systemd_quote(&format!("KITHD_LISTEN={}", spec.listen_addr));
    let log = spec.log_path.to_string_lossy();
    format!(
        "[Unit]\n\
Description=Kith local agent daemon (kithd)\n\
After=network.target\n\
\n\
[Service]\n\
Type=simple\n\
ExecStart={bin} {args}\n\
Environment={env_home}\n\
Environment={env_listen}\n\
Restart=on-failure\n\
RestartSec=2\n\
StandardOutput=append:{log}\n\
StandardError=append:{log}\n\
\n\
[Install]\n\
WantedBy=default.target\n"
    )
}

/// Render a Windows Task Scheduler v1.2 XML definition for a user-level logon task (no UAC).
pub fn render_windows_task_xml(spec: &ServiceSpec) -> String {
    let bin = xml_escape(&spec.kithd_bin.to_string_lossy());
    let home = xml_escape(&spec.home.to_string_lossy());
    let args =
        spec.kithd_args().iter().map(|arg| format!("&quot;{}&quot;", xml_escape(arg))).collect::<Vec<_>>().join(" ");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Kith local agent daemon (kithd)</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <RestartOnFailure>
      <Interval>PT1M</Interval>
      <Count>3</Count>
    </RestartOnFailure>
    <Enabled>true</Enabled>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{bin}</Command>
      <Arguments>{args}</Arguments>
      <WorkingDirectory>{home}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>
"#
    )
}

/// Canonical path where the user-level service file is written on the current OS.
pub fn service_file_path(home: &Path) -> anyhow::Result<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let _ = home;
        let user_home = std::env::var("HOME").map_err(|_| anyhow::anyhow!("HOME is not set"))?;
        Ok(PathBuf::from(user_home).join("Library/LaunchAgents").join(format!("{LAUNCHD_LABEL}.plist")))
    }
    #[cfg(target_os = "linux")]
    {
        let _ = home;
        let config_dir = std::env::var("XDG_CONFIG_HOME")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var("HOME").ok().map(|h| PathBuf::from(h).join(".config")))
            .ok_or_else(|| anyhow::anyhow!("neither XDG_CONFIG_HOME nor HOME is set"))?;
        Ok(config_dir.join("systemd/user").join(SYSTEMD_UNIT_NAME))
    }
    #[cfg(target_os = "windows")]
    {
        Ok(home.join(WINDOWS_TASK_XML_FILE))
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = home;
        Err(anyhow::anyhow!("user-level service installation is not supported on this OS"))
    }
}

/// Outcome of installing or starting a user-level service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceOutcome {
    pub backend: &'static str,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceStopOutcome {
    Stopped { backend: &'static str },
    NotRunning,
}

#[cfg(target_os = "macos")]
fn macos_uid() -> anyhow::Result<String> {
    let out = Command::new("id").arg("-u").output()?;
    if !out.status.success() {
        return Err(anyhow::anyhow!("`id -u` failed"));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Install or update the manifest, then start the user-level OS service.
pub fn start_user_service(
    home: &Path,
    endpoint: &Endpoint,
    explicit_bin: Option<&Path>,
    options: &ServiceOptions,
) -> anyhow::Result<ServiceOutcome> {
    std::fs::create_dir_all(home)?;
    let abs_home = std::fs::canonicalize(home).unwrap_or_else(|_| absolute_path(home));
    let path = service_file_path(&abs_home)?;
    let reuse_existing = path.is_file() && options.is_default() && explicit_bin.is_none();
    if !reuse_existing {
        let spec = ServiceSpec::new(&abs_home, endpoint, explicit_bin, options)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        write_service_manifest(&path, &spec)?;
    }
    start_platform_service(&path, !reuse_existing)?;
    Ok(ServiceOutcome { backend: platform_backend(), path })
}

/// Restart the user-level service, updating its manifest when new options are given.
pub fn restart_user_service(
    home: &Path,
    endpoint: &Endpoint,
    explicit_bin: Option<&Path>,
    options: &ServiceOptions,
) -> anyhow::Result<ServiceOutcome> {
    let abs_home = std::fs::canonicalize(home).unwrap_or_else(|_| absolute_path(home));
    let path = service_file_path(&abs_home)?;
    if options.is_default() && explicit_bin.is_none() {
        if !path.is_file() {
            anyhow::bail!("kithd service is not installed; run `kith service start` first");
        }
        restart_platform_service(&path)?;
        return Ok(ServiceOutcome { backend: platform_backend(), path });
    }
    start_user_service(home, endpoint, explicit_bin, options)
}

/// Stop the user-level OS service and disable it from starting again at login.
pub fn stop_user_service(home: &Path) -> anyhow::Result<ServiceStopOutcome> {
    let abs_home = std::fs::canonicalize(home).unwrap_or_else(|_| absolute_path(home));
    let path = service_file_path(&abs_home)?;
    stop_platform_service(&path)
}

fn platform_backend() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "launchd"
    }
    #[cfg(target_os = "linux")]
    {
        "systemd --user"
    }
    #[cfg(target_os = "windows")]
    {
        "Windows Task Scheduler"
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        "unsupported"
    }
}

#[cfg(target_os = "macos")]
fn write_service_manifest(path: &Path, spec: &ServiceSpec) -> anyhow::Result<()> {
    std::fs::write(path, render_launchd_plist(spec))?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn write_service_manifest(path: &Path, spec: &ServiceSpec) -> anyhow::Result<()> {
    std::fs::write(path, render_systemd_unit(spec))?;
    Ok(())
}

#[cfg(target_os = "windows")]
fn write_service_manifest(path: &Path, spec: &ServiceSpec) -> anyhow::Result<()> {
    std::fs::write(path, render_windows_task_xml(spec))?;
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn write_service_manifest(_path: &Path, _spec: &ServiceSpec) -> anyhow::Result<()> {
    Err(anyhow::anyhow!("user-level service installation is not supported on this OS"))
}

#[cfg(target_os = "macos")]
fn start_platform_service(path: &Path, rewritten: bool) -> anyhow::Result<()> {
    let domain = format!("gui/{}", macos_uid()?);
    let target = format!("{domain}/{LAUNCHD_LABEL}");
    let _ = Command::new("launchctl")
        .args(["enable", &target])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if rewritten {
        let _ = Command::new("launchctl")
            .args(["bootout", &target])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let status = Command::new("launchctl").args(["bootstrap", &domain, &path.to_string_lossy()]).status()?;
        if !status.success() {
            anyhow::bail!("launchctl bootstrap failed ({status})");
        }
        let _ = Command::new("launchctl").args(["kickstart", "-k", &target]).status();
        return Ok(());
    }
    let loaded = Command::new("launchctl")
        .args(["print", &target])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !loaded {
        let status = Command::new("launchctl").args(["bootstrap", &domain, &path.to_string_lossy()]).status()?;
        if !status.success() {
            anyhow::bail!("launchctl bootstrap failed ({status})");
        }
    } else {
        let _ = Command::new("launchctl")
            .args(["kickstart", &target])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn restart_platform_service(path: &Path) -> anyhow::Result<()> {
    let domain = format!("gui/{}", macos_uid()?);
    let target = format!("{domain}/{LAUNCHD_LABEL}");
    let _ = Command::new("launchctl")
        .args(["enable", &target])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let loaded = Command::new("launchctl")
        .args(["print", &target])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !loaded {
        let status = Command::new("launchctl").args(["bootstrap", &domain, &path.to_string_lossy()]).status()?;
        if !status.success() {
            anyhow::bail!("launchctl bootstrap failed ({status})");
        }
    }
    let status = Command::new("launchctl").args(["kickstart", "-k", &target]).status()?;
    if !status.success() {
        anyhow::bail!("launchctl kickstart failed ({status})");
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn stop_platform_service(path: &Path) -> anyhow::Result<ServiceStopOutcome> {
    let domain = format!("gui/{}", macos_uid()?);
    let target = format!("{domain}/{LAUNCHD_LABEL}");
    let loaded = Command::new("launchctl")
        .args(["print", &target])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !loaded {
        if path.exists() {
            let _ = Command::new("launchctl")
                .args(["disable", &target])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        return Ok(ServiceStopOutcome::NotRunning);
    }
    let _ = Command::new("launchctl")
        .args(["bootout", &target])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = Command::new("launchctl")
        .args(["disable", &target])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    Ok(ServiceStopOutcome::Stopped { backend: "launchd" })
}

#[cfg(target_os = "linux")]
fn start_platform_service(path: &Path, rewritten: bool) -> anyhow::Result<()> {
    let _ = path;
    let reload = Command::new("systemctl").args(["--user", "daemon-reload"]).status()?;
    if !reload.success() {
        anyhow::bail!("systemctl --user daemon-reload failed ({reload})");
    }
    let enable = Command::new("systemctl").args(["--user", "enable", SYSTEMD_UNIT_NAME]).status()?;
    if !enable.success() {
        anyhow::bail!("systemctl --user enable failed ({enable})");
    }
    let action = if rewritten { "restart" } else { "start" };
    let started = Command::new("systemctl").args(["--user", action, SYSTEMD_UNIT_NAME]).status()?;
    if !started.success() {
        anyhow::bail!("systemctl --user {action} failed ({started})");
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn restart_platform_service(_path: &Path) -> anyhow::Result<()> {
    let enable = Command::new("systemctl").args(["--user", "enable", SYSTEMD_UNIT_NAME]).status()?;
    if !enable.success() {
        anyhow::bail!("systemctl --user enable failed ({enable})");
    }
    let restarted = Command::new("systemctl").args(["--user", "restart", SYSTEMD_UNIT_NAME]).status()?;
    if !restarted.success() {
        anyhow::bail!("systemctl --user restart failed ({restarted})");
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn stop_platform_service(_path: &Path) -> anyhow::Result<ServiceStopOutcome> {
    let active = Command::new("systemctl")
        .args(["--user", "is-active", "--quiet", SYSTEMD_UNIT_NAME])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    let _ = Command::new("systemctl")
        .args(["--user", "disable", "--now", SYSTEMD_UNIT_NAME])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if active {
        Ok(ServiceStopOutcome::Stopped { backend: "systemd --user" })
    } else {
        Ok(ServiceStopOutcome::NotRunning)
    }
}

#[cfg(target_os = "windows")]
fn start_platform_service(path: &Path, rewritten: bool) -> anyhow::Result<()> {
    if rewritten {
        let _ = Command::new("schtasks").args(["/End", "/TN", WINDOWS_TASK_NAME]).status();
        let create = Command::new("schtasks")
            .args(["/Create", "/TN", WINDOWS_TASK_NAME, "/XML", &path.to_string_lossy(), "/F"])
            .status()?;
        if !create.success() {
            anyhow::bail!("schtasks /Create failed ({create})");
        }
    }
    let enable = Command::new("schtasks").args(["/Change", "/TN", WINDOWS_TASK_NAME, "/Enable"]).status()?;
    if !enable.success() {
        anyhow::bail!("schtasks /Change /Enable failed ({enable})");
    }
    let _ = Command::new("schtasks").args(["/Run", "/TN", WINDOWS_TASK_NAME]).status();
    Ok(())
}

#[cfg(target_os = "windows")]
fn restart_platform_service(_path: &Path) -> anyhow::Result<()> {
    let _ = Command::new("schtasks").args(["/End", "/TN", WINDOWS_TASK_NAME]).status();
    let run = Command::new("schtasks").args(["/Run", "/TN", WINDOWS_TASK_NAME]).status()?;
    if !run.success() {
        anyhow::bail!("schtasks /Run failed ({run})");
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn stop_platform_service(path: &Path) -> anyhow::Result<ServiceStopOutcome> {
    let exists = Command::new("schtasks")
        .args(["/Query", "/TN", WINDOWS_TASK_NAME])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
        || path.exists();
    let _ = Command::new("schtasks").args(["/End", "/TN", WINDOWS_TASK_NAME]).status();
    let _ = Command::new("schtasks").args(["/Change", "/TN", WINDOWS_TASK_NAME, "/Disable"]).status();
    if exists {
        Ok(ServiceStopOutcome::Stopped { backend: "Windows Task Scheduler" })
    } else {
        Ok(ServiceStopOutcome::NotRunning)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn start_platform_service(_path: &Path, _rewritten: bool) -> anyhow::Result<()> {
    Err(anyhow::anyhow!("user-level service installation is not supported on this OS"))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn restart_platform_service(_path: &Path) -> anyhow::Result<()> {
    Err(anyhow::anyhow!("user-level service management is not supported on this OS"))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn stop_platform_service(_path: &Path) -> anyhow::Result<ServiceStopOutcome> {
    Err(anyhow::anyhow!("user-level service management is not supported on this OS"))
}

/// Run `kithd` in the foreground, inheriting stdio, and return its exit code.
pub async fn run_foreground(
    home: &Path,
    endpoint: &Endpoint,
    explicit_bin: Option<&Path>,
    options: &ServiceOptions,
) -> anyhow::Result<i32> {
    let spec = ServiceSpec::new(home, endpoint, explicit_bin, options)?;
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let error = Command::new(&spec.kithd_bin)
            .args(spec.kithd_args())
            .env("KITH_HOME", &spec.home)
            .env("KITHD_LISTEN", &spec.listen_addr)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .exec();
        Err(anyhow::anyhow!("failed to launch `{}`: {error}", spec.kithd_bin.display()))
    }
    #[cfg(not(unix))]
    {
        let status = tokio::process::Command::new(&spec.kithd_bin)
            .args(spec.kithd_args())
            .env("KITH_HOME", &spec.home)
            .env("KITHD_LISTEN", &spec.listen_addr)
            .stdin(std::process::Stdio::inherit())
            .stdout(std::process::Stdio::inherit())
            .stderr(std::process::Stdio::inherit())
            .status()
            .await
            .map_err(|err| anyhow::anyhow!("failed to launch `{}`: {err}", spec.kithd_bin.display()))?;
        Ok(status.code().unwrap_or(130))
    }
}

/// Stop and remove the user-level OS service for `kithd`.
pub fn uninstall_user_service(home: &Path) -> anyhow::Result<PathBuf> {
    let path = service_file_path(home)?;

    #[cfg(target_os = "macos")]
    {
        if let Ok(uid) = macos_uid() {
            let target = format!("gui/{uid}/{LAUNCHD_LABEL}");
            let _ = Command::new("launchctl")
                .args(["bootout", &target])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let _ = Command::new("launchctl")
                .args(["disable", &target])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        if path.exists() {
            std::fs::remove_file(&path)?;
        }
        Ok(path)
    }

    #[cfg(target_os = "linux")]
    {
        let _ = Command::new("systemctl")
            .args(["--user", "disable", "--now", SYSTEMD_UNIT_NAME])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if path.exists() {
            std::fs::remove_file(&path)?;
        }
        let _ = Command::new("systemctl")
            .args(["--user", "daemon-reload"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        Ok(path)
    }

    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("schtasks").args(["/End", "/TN", WINDOWS_TASK_NAME]).status();
        let _ = Command::new("schtasks").args(["/Delete", "/TN", WINDOWS_TASK_NAME, "/F"]).status();
        if path.exists() {
            std::fs::remove_file(&path)?;
        }
        Ok(path)
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = path;
        Err(anyhow::anyhow!("user-level service uninstallation is not supported on this OS"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_spec() -> ServiceSpec {
        ServiceSpec {
            kithd_bin: PathBuf::from("/opt/Kith App/bin/kithd"),
            home: PathBuf::from("/Users/johnny/.kith"),
            listen_addr: "127.0.0.1:9495".into(),
            log_path: PathBuf::from("/Users/johnny/.kith/kithd.log"),
            allow_remote: false,
            allow_insecure_http: false,
            tls_cert: None,
            tls_key: None,
            allowed_hosts: Vec::new(),
            web_dir: None,
        }
    }

    #[test]
    fn options_validate_remote_listen_and_tls_pairs() {
        let ep = Endpoint { base_url: "http://127.0.0.1:9495".into(), token: None };
        let dir = tempfile::tempdir().unwrap();
        let default = ServiceOptions::default();
        let spec = ServiceSpec::new(dir.path(), &ep, None, &default).unwrap();
        assert_eq!(spec.listen_addr, "127.0.0.1:9495");

        let remote = ServiceOptions {
            listen: Some("0.0.0.0:9495".into()),
            allow_remote: true,
            allow_insecure_http: true,
            ..ServiceOptions::default()
        };
        assert!(ServiceSpec::new(dir.path(), &ep, None, &remote).is_ok());

        let missing_remote_opt_in =
            ServiceOptions { listen: Some("0.0.0.0:9495".into()), allow_remote: true, ..ServiceOptions::default() };
        assert!(ServiceSpec::new(dir.path(), &ep, None, &missing_remote_opt_in).is_err());

        let missing_remote = ServiceOptions {
            listen: Some("0.0.0.0:9495".into()),
            allow_insecure_http: true,
            ..ServiceOptions::default()
        };
        assert!(ServiceSpec::new(dir.path(), &ep, None, &missing_remote).is_err());

        let unpaired_tls =
            ServiceOptions { tls_cert: Some(PathBuf::from("/tmp/cert.pem")), ..ServiceOptions::default() };
        assert!(ServiceSpec::new(dir.path(), &ep, None, &unpaired_tls).is_err());
    }

    #[test]
    fn remote_defaults_to_unspecified_listen_and_default_tls_paths() {
        let dir = tempfile::tempdir().unwrap();
        let ep = Endpoint { base_url: "http://127.0.0.1:9495".into(), token: None };
        let custom_port_ep = Endpoint { base_url: "http://127.0.0.1:8443".into(), token: None };

        // `--allow-remote --allow-insecure-http` without `--listen` defaults to 0.0.0.0:<port>.
        let http_remote = ServiceOptions { allow_remote: true, allow_insecure_http: true, ..ServiceOptions::default() };
        let spec = ServiceSpec::new(dir.path(), &ep, None, &http_remote).unwrap();
        assert_eq!(spec.listen_addr, "0.0.0.0:9495");
        let spec_custom = ServiceSpec::new(dir.path(), &custom_port_ep, None, &http_remote).unwrap();
        assert_eq!(spec_custom.listen_addr, "0.0.0.0:8443");

        // `--allow-remote` alone fails until `<home>/tls/{cert,key}.pem` exist.
        let tls_remote = ServiceOptions { allow_remote: true, ..ServiceOptions::default() };
        let err = ServiceSpec::new(dir.path(), &ep, None, &tls_remote).unwrap_err().to_string();
        assert!(err.contains("cert.pem") && err.contains("key.pem"), "unexpected error: {err}");

        let (default_cert, default_key) = default_tls_paths(dir.path());
        std::fs::create_dir_all(default_cert.parent().unwrap()).unwrap();
        std::fs::write(&default_cert, "cert").unwrap();
        assert!(ServiceSpec::new(dir.path(), &ep, None, &tls_remote).is_err());

        std::fs::write(&default_key, "key").unwrap();
        let spec = ServiceSpec::new(dir.path(), &ep, None, &tls_remote).unwrap();
        assert_eq!(spec.listen_addr, "0.0.0.0:9495");
        assert!(spec.tls_cert.is_none());
        assert!(spec.tls_key.is_none());
    }

    #[test]
    fn normalized_hosts_and_args_include_remote_options() {
        let spec = ServiceSpec {
            allow_remote: true,
            allow_insecure_http: true,
            tls_cert: Some(PathBuf::from("/etc/kith/cert.pem")),
            tls_key: Some(PathBuf::from("/etc/kith/key.pem")),
            allowed_hosts: vec!["kith.lan".into(), "192.168.1.4".into()],
            web_dir: Some(PathBuf::from("/srv/kith/web")),
            ..sample_spec()
        };
        assert_eq!(
            normalize_hosts(&[" kith.lan , KITH.LAN ".into(), "192.168.1.4".into()]),
            vec!["kith.lan".to_string(), "192.168.1.4".to_string()]
        );
        let args = spec.kithd_args().join(" ");
        for expected in [
            "--home /Users/johnny/.kith",
            "--listen 127.0.0.1:9495",
            "--allow-remote",
            "--allow-insecure-http",
            "--tls-cert /etc/kith/cert.pem",
            "--tls-key /etc/kith/key.pem",
            "--allowed-hosts kith.lan,192.168.1.4",
            "--web-dir /srv/kith/web",
        ] {
            assert!(args.contains(expected), "missing {expected} in {args}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn renders_valid_launchd_plist_with_xml_escaping() {
        let mut spec = sample_spec();
        spec.home = PathBuf::from("/Users/a&b/.kith");
        spec.allow_remote = true;
        spec.allow_insecure_http = true;
        spec.allowed_hosts = vec!["kith.lan".into()];
        let plist = render_launchd_plist(&spec);
        assert!(plist.contains("<string>io.kith.kithd</string>"));
        assert!(plist.contains("<string>/Users/a&amp;b/.kith</string>"));
        assert!(plist.contains("<key>RunAtLoad</key>"));
        assert!(plist.contains("<key>SuccessfulExit</key>"));
        assert!(plist.contains("<string>127.0.0.1:9495</string>"));
        assert!(plist.contains("<string>--allow-remote</string>"));
        assert!(plist.contains("<string>--allow-insecure-http</string>"));
        assert!(plist.contains("<string>kith.lan</string>"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn renders_valid_systemd_user_unit() {
        let mut spec = sample_spec();
        spec.allow_remote = true;
        spec.allow_insecure_http = true;
        spec.allowed_hosts = vec!["kith.lan".into()];
        let unit = render_systemd_unit(&spec);
        assert!(unit.contains("[Unit]"));
        assert!(unit.contains(
            "ExecStart=\"/opt/Kith App/bin/kithd\" \"--home\" \"/Users/johnny/.kith\" \"--listen\" \"127.0.0.1:9495\" \"--allow-remote\" \"--allow-insecure-http\" \"--allowed-hosts\" \"kith.lan\""
        ));
        assert!(unit.contains("Restart=on-failure"));
        assert!(unit.contains("WantedBy=default.target"));
    }

    #[test]
    fn renders_valid_windows_task_scheduler_xml() {
        let spec = ServiceSpec {
            kithd_bin: PathBuf::from(r"C:\Program Files\Kith\kithd.exe"),
            home: PathBuf::from(r"C:\Users\Johnny\.kith"),
            listen_addr: "0.0.0.0:9495".into(),
            log_path: PathBuf::from(r"C:\Users\Johnny\.kith\kithd.log"),
            allow_remote: true,
            allow_insecure_http: true,
            tls_cert: None,
            tls_key: None,
            allowed_hosts: vec!["kith.lan".into()],
            web_dir: None,
        };
        let xml = render_windows_task_xml(&spec);
        assert!(xml.contains("<LogonTrigger>"));
        assert!(xml.contains("<RunLevel>LeastPrivilege</RunLevel>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains(r"<Command>C:\Program Files\Kith\kithd.exe</Command>"));
        assert!(xml.contains("&quot;--home&quot; &quot;C:\\Users\\Johnny\\.kith&quot;"));
        assert!(xml.contains("&quot;--allow-remote&quot;"));
        assert!(xml.contains("&quot;--allow-insecure-http&quot;"));
        assert!(xml.contains("&quot;--allowed-hosts&quot; &quot;kith.lan&quot;"));
    }
}
