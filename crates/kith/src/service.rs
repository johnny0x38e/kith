//! User-level service management for `kithd`:
//! - macOS: `launchd` LaunchAgent (`~/Library/LaunchAgents/com.github.johnny0x38e.kithd.plist`)
//! - Linux: `systemd --user` unit (`~/.config/systemd/user/kithd.service`)
//! - Windows: Task Scheduler user-level logon task (`KithDaemon`, `<data>/state/service/kithd-task.xml`)
//!
//! All three manifest renderers are compiled on every platform so unit tests validate every
//! target's output regardless of host OS.

use crate::daemon::{LOG_FILE_NAME, find_kithd_binary, listen_addr_from_url};
use kith_client::Endpoint;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(unix)]
use std::process::Stdio;

pub const LAUNCHD_LABEL: &str = "com.github.johnny0x38e.kithd";
pub const SYSTEMD_UNIT_NAME: &str = "kithd.service";
pub const WINDOWS_TASK_NAME: &str = "KithDaemon";
pub const WINDOWS_TASK_XML_FILE: &str = kith_paths::SERVICE;
pub const DEFAULT_TLS_DIR: &str = "tls";
pub const DEFAULT_TLS_CERT_FILE: &str = "cert.pem";
pub const DEFAULT_TLS_KEY_FILE: &str = "key.pem";

/// Default TLS certificate and private key paths under `<home>/tls/`.
pub fn default_tls_paths(home: &Path) -> (PathBuf, PathBuf) {
    let dir = home.join(DEFAULT_TLS_DIR);
    (dir.join(DEFAULT_TLS_CERT_FILE), dir.join(DEFAULT_TLS_KEY_FILE))
}

/// Options passed from `kith service run/install` to `kithd`.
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
        let log_path = kith_paths::data(&abs_home).join(LOG_FILE_NAME);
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
        args.push("--data-home".into());
        args.push(kith_paths::data(&self.home).to_string_lossy().into_owned());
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
        Ok(kith_paths::data(home).join(WINDOWS_TASK_XML_FILE))
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = home;
        Err(anyhow::anyhow!("user-level service installation is not supported on this OS"))
    }
}

mod logs;
pub use logs::logs;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Start,
    Stop,
    Restart,
    Enable,
    Disable,
}

#[derive(Debug, serde::Serialize)]
pub struct ServiceStatus {
    pub manager: &'static str,
    pub path: PathBuf,
    pub installed: bool,
    pub running: bool,
    pub enabled: bool,
    pub pid: Option<u32>,
}

fn checked(program: &str, args: &[&str]) -> anyhow::Result<String> {
    let output = Command::new(program).args(args).output()?;
    anyhow::ensure!(output.status.success(), "{program} failed: {}", String::from_utf8_lossy(&output.stderr).trim());
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(target_os = "macos")]
fn macos_uid() -> anyhow::Result<String> {
    let out = Command::new("id").arg("-u").output()?;
    if !out.status.success() {
        return Err(anyhow::anyhow!("`id -u` failed"));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

pub fn install(
    home: &Path,
    endpoint: &Endpoint,
    bin: Option<&Path>,
    options: &ServiceOptions,
    enable: bool,
    now: bool,
) -> anyhow::Result<()> {
    let spec = ServiceSpec::new(home, endpoint, bin, options)?;
    std::fs::create_dir_all(home)?;
    kith_paths::ensure_parent(&spec.log_path)?;
    let path = service_file_path(home)?;
    kith_paths::ensure_parent(&path)?;
    #[cfg(target_os = "linux")]
    {
        write_service_manifest(&path, &spec)?;
        checked("systemctl", &["--user", "daemon-reload"])?;
    }
    #[cfg(target_os = "macos")]
    {
        let manual = manual_plist(home);
        kith_paths::ensure_parent(&manual)?;
        write_service_manifest(&manual, &spec)?;
        if path.is_file() {
            write_service_manifest(&path, &spec)?;
        }
        checked("launchctl", &["enable", &format!("gui/{}/{LAUNCHD_LABEL}", macos_uid()?)])?;
    }
    #[cfg(windows)]
    {
        let at_login = enable || inspect(home)?.enabled;
        write_task(&path, &spec, at_login)?;
    }
    if enable {
        control(home, Operation::Enable)?;
    }
    if now {
        control(home, Operation::Restart)?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn manual_plist(home: &Path) -> PathBuf {
    kith_paths::data(home).join("state/service/com.github.johnny0x38e.kithd.plist")
}

pub fn inspect(home: &Path) -> anyhow::Result<ServiceStatus> {
    let path = service_file_path(home)?;
    let mut status = ServiceStatus {
        manager: platform_backend(),
        installed: path.is_file(),
        path,
        running: false,
        enabled: false,
        pid: None,
    };
    #[cfg(target_os = "linux")]
    {
        let out = Command::new("systemctl")
            .args(["--user", "show", SYSTEMD_UNIT_NAME, "--property=LoadState,ActiveState,UnitFileState,MainPID"])
            .output()?;
        let report = String::from_utf8_lossy(&out.stdout);
        if !out.status.success() && !report.contains("LoadState=not-found") {
            anyhow::bail!("systemctl --user: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        parse_systemd(&report, &mut status);
    }
    #[cfg(target_os = "macos")]
    {
        let domain = format!("gui/{}", macos_uid()?);
        let target = format!("{domain}/{LAUNCHD_LABEL}");
        let disabled = checked("launchctl", &["print-disabled", &domain])?;
        status.enabled =
            status.installed && !disabled.lines().any(|line| line.contains(LAUNCHD_LABEL) && line.contains("disabled"));
        let manual = manual_plist(home);
        if !status.installed && manual.is_file() {
            status.installed = true;
            status.path = manual;
        }
        let out = Command::new("launchctl").args(["print", &target]).output()?;
        if out.status.success() {
            let report = String::from_utf8_lossy(&out.stdout);
            status.running = report.lines().any(|line| line.trim() == "state = running");
            status.pid = report.lines().find_map(|line| line.trim().strip_prefix("pid = ")?.parse().ok());
        }
    }
    #[cfg(windows)]
    {
        let report = powershell(
            r#"$t = Get-ScheduledTask -TaskPath '\' | Where-Object { $_.TaskName -eq 'KithDaemon' }
if ($t) { 'installed'; if ($t.State -eq 'Running') { 'running' }; if ($t.Settings.Enabled -and $t.Triggers[0].Enabled) { 'enabled' } }"#,
        )?;
        status.installed = report.lines().any(|s| s == "installed");
        status.running = report.lines().any(|s| s == "running");
        status.enabled = report.lines().any(|s| s == "enabled");
        if status.running {
            status.pid = crate::daemon::read_pid(home).filter(|&pid| crate::daemon::is_pid_alive(pid));
        }
    }
    Ok(status)
}

#[cfg(any(target_os = "linux", test))]
fn parse_systemd(report: &str, status: &mut ServiceStatus) {
    for line in report.lines() {
        match line.split_once('=') {
            Some(("LoadState", "loaded")) => status.installed = true,
            Some(("ActiveState", state)) => status.running = state == "active",
            Some(("UnitFileState", state)) => status.enabled = matches!(state, "enabled" | "enabled-runtime"),
            Some(("MainPID", pid)) => status.pid = pid.parse().ok().filter(|&pid| pid != 0),
            _ => {}
        }
    }
}

pub fn control(home: &Path, operation: Operation) -> anyhow::Result<()> {
    let status = inspect(home)?;
    anyhow::ensure!(status.installed, "No user service installed. Run 'kith service install' first.");
    #[cfg(target_os = "linux")]
    {
        let verb = match operation {
            Operation::Start => "start",
            Operation::Stop => "stop",
            Operation::Restart => "restart",
            Operation::Enable => "enable",
            Operation::Disable => "disable",
        };
        checked("systemctl", &["--user", verb, SYSTEMD_UNIT_NAME])?;
    }
    #[cfg(target_os = "macos")]
    {
        let domain = format!("gui/{}", macos_uid()?);
        let target = format!("{domain}/{LAUNCHD_LABEL}");
        let login = service_file_path(home)?;
        let manual = manual_plist(home);
        let loaded = Command::new("launchctl").args(["print", &target]).output()?.status.success();
        match operation {
            Operation::Enable => {
                kith_paths::ensure_parent(&login)?;
                if manual.is_file() {
                    std::fs::copy(&manual, &login)?;
                }
                checked("launchctl", &["enable", &target])?;
            }
            Operation::Disable => {
                if login.is_file() {
                    kith_paths::ensure_parent(&manual)?;
                    std::fs::copy(&login, &manual)?;
                    std::fs::remove_file(login)?;
                }
            }
            Operation::Stop => {
                if loaded {
                    checked("launchctl", &["bootout", &target])?;
                }
            }
            Operation::Start | Operation::Restart => {
                if loaded && operation == Operation::Restart {
                    checked("launchctl", &["bootout", &target])?;
                } else if loaded {
                    if !status.running {
                        checked("launchctl", &["kickstart", &target])?;
                    }
                    return Ok(());
                }
                checked("launchctl", &["bootstrap", &domain, &status.path.to_string_lossy()])?;
            }
        }
    }
    #[cfg(windows)]
    match operation {
        Operation::Start | Operation::Restart => {
            if operation == Operation::Restart && status.running {
                checked("schtasks", &["/End", "/TN", WINDOWS_TASK_NAME])?;
            }
            if !status.running || operation == Operation::Restart {
                checked("schtasks", &["/Run", "/TN", WINDOWS_TASK_NAME])?;
            }
        }
        Operation::Stop => {
            if status.running {
                checked("schtasks", &["/End", "/TN", WINDOWS_TASK_NAME])?;
            }
        }
        Operation::Enable | Operation::Disable => {
            let value = if operation == Operation::Enable { "$true" } else { "$false" };
            powershell(&format!(
                r#"$t = Get-ScheduledTask -TaskPath '\' -TaskName KithDaemon
$t.Triggers[0].Enabled = {value}
Set-ScheduledTask -TaskPath '\' -TaskName KithDaemon -Trigger $t.Triggers | Out-Null"#
            ))?;
        }
    }
    Ok(())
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

#[cfg(windows)]
fn powershell(script: &str) -> anyhow::Result<String> {
    let script = format!("$ErrorActionPreference = 'Stop'\n{script}");
    checked("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", &script])
}

#[cfg(windows)]
fn write_task(path: &Path, spec: &ServiceSpec, enable: bool) -> anyhow::Result<()> {
    let mut xml = render_windows_task_xml(spec);
    if !enable {
        xml = xml.replacen("<Enabled>true</Enabled>", "<Enabled>false</Enabled>", 1);
    }
    std::fs::write(path, xml)?;
    checked("schtasks", &["/Create", "/TN", WINDOWS_TASK_NAME, "/XML", &path.to_string_lossy(), "/F"])?;
    Ok(())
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
        let target = format!("gui/{}/{LAUNCHD_LABEL}", macos_uid()?);
        if Command::new("launchctl").args(["print", &target]).output()?.status.success() {
            checked("launchctl", &["bootout", &target])?;
        }
        for file in [&path, &manual_plist(home)] {
            if file.is_file() {
                std::fs::remove_file(file)?;
            }
        }
        Ok(path)
    }

    #[cfg(target_os = "linux")]
    {
        if path.exists() {
            checked("systemctl", &["--user", "disable", "--now", SYSTEMD_UNIT_NAME])?;
            std::fs::remove_file(&path)?;
            checked("systemctl", &["--user", "daemon-reload"])?;
        }
        Ok(path)
    }

    #[cfg(target_os = "windows")]
    {
        let status = inspect(home)?;
        if status.running {
            checked("schtasks", &["/End", "/TN", WINDOWS_TASK_NAME])?;
        }
        if status.installed {
            checked("schtasks", &["/Delete", "/TN", WINDOWS_TASK_NAME, "/F"])?;
        }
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
    #[test]
    fn active_and_enabled_are_independent() {
        let mut state = ServiceStatus {
            manager: "systemd --user",
            path: PathBuf::new(),
            installed: false,
            running: false,
            enabled: false,
            pid: None,
        };
        parse_systemd("LoadState=loaded\nActiveState=active\nUnitFileState=disabled\nMainPID=42", &mut state);
        assert!(state.installed && state.running && !state.enabled);
        assert_eq!(state.pid, Some(42));
        parse_systemd("ActiveState=inactive\nUnitFileState=enabled\nMainPID=0", &mut state);
        assert!(!state.running && state.enabled);
        assert_eq!(state.pid, None);
    }

    use super::*;

    fn sample_spec() -> ServiceSpec {
        ServiceSpec {
            kithd_bin: PathBuf::from("/opt/Kith App/bin/kithd"),
            home: PathBuf::from("/Users/johnny/.kith"),
            listen_addr: "127.0.0.1:9495".into(),
            log_path: PathBuf::from("/Users/johnny/.kith/data/logs/bootstrap.log"),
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
            "--data-home ",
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
        assert!(plist.contains("<string>com.github.johnny0x38e.kithd</string>"));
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
            log_path: PathBuf::from(r"C:\Users\Johnny\.kith\data\logs\bootstrap.log"),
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
