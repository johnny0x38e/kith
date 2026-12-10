//! User-level OS service hosting for `kithd` (K-071):
//! - macOS: `launchd` LaunchAgent (`~/Library/LaunchAgents/io.kith.kithd.plist`)
//! - Linux: `systemd --user` unit (`~/.config/systemd/user/kithd.service`)
//! - Windows: Task Scheduler user-level logon task (`KithDaemon`, `<home>\kithd-task.xml`)
//!
//! All three manifest renderers are compiled on every platform so unit tests validate every
//! target's output regardless of host OS.

use crate::daemon::{LOG_FILE_NAME, find_kithd_binary, listen_addr_from_url};
use kith_client::Endpoint;
use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(unix)]
use std::process::Stdio;

pub const LAUNCHD_LABEL: &str = "io.kith.kithd";
pub const SYSTEMD_UNIT_NAME: &str = "kithd.service";
pub const WINDOWS_TASK_NAME: &str = "KithDaemon";
pub const WINDOWS_TASK_XML_FILE: &str = "kithd-task.xml";

/// Platform-neutral parameters needed to render a user-level service definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceSpec {
    pub kithd_bin: PathBuf,
    pub home: PathBuf,
    pub listen_addr: String,
    pub log_path: PathBuf,
}

impl ServiceSpec {
    pub fn from_endpoint(home: &Path, endpoint: &Endpoint, explicit_bin: Option<&Path>) -> Self {
        let kithd_bin = resolve_absolute_bin(find_kithd_binary(explicit_bin));
        let abs_home = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
        let log_path = abs_home.join(LOG_FILE_NAME);
        let listen_addr = listen_addr_from_url(&endpoint.base_url);
        Self { kithd_bin, home: abs_home, listen_addr, log_path }
    }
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
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{LAUNCHD_LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{bin}</string>
    <string>--home</string>
    <string>{home}</string>
    <string>--listen</string>
    <string>{listen}</string>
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
    let home_val = spec.home.to_string_lossy();
    let home_arg = systemd_quote(&home_val);
    let listen_arg = systemd_quote(&spec.listen_addr);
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
ExecStart={bin} --home {home_arg} --listen {listen_arg}\n\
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
    let listen = xml_escape(&spec.listen_addr);
    let args = format!("--home &quot;{home}&quot; --listen &quot;{listen}&quot;");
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

/// Outcome of installing a user-level service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceInstallOutcome {
    pub backend: &'static str,
    pub path: PathBuf,
}

#[cfg(target_os = "macos")]
fn macos_uid() -> anyhow::Result<String> {
    let out = Command::new("id").arg("-u").output()?;
    if !out.status.success() {
        return Err(anyhow::anyhow!("`id -u` failed"));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Install and start `kithd` as a user-level OS service (`launchd` / `systemd --user` / Task Scheduler).
pub fn install_user_service(
    home: &Path,
    endpoint: &Endpoint,
    explicit_bin: Option<&Path>,
) -> anyhow::Result<ServiceInstallOutcome> {
    std::fs::create_dir_all(home)?;
    let spec = ServiceSpec::from_endpoint(home, endpoint, explicit_bin);
    let path = service_file_path(&spec.home)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    #[cfg(target_os = "macos")]
    {
        std::fs::write(&path, render_launchd_plist(&spec))?;
        let domain = format!("gui/{}", macos_uid()?);
        let target = format!("{domain}/{LAUNCHD_LABEL}");
        // Unload any prior registration first so re-installing updates cleanly.
        let _ = Command::new("launchctl")
            .args(["bootout", &target])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let status = Command::new("launchctl").args(["bootstrap", &domain, &path.to_string_lossy()]).status()?;
        if !status.success() {
            return Err(anyhow::anyhow!("launchctl bootstrap failed ({status})"));
        }
        let _ = Command::new("launchctl").args(["kickstart", "-k", &target]).status();
        Ok(ServiceInstallOutcome { backend: "launchd", path })
    }

    #[cfg(target_os = "linux")]
    {
        std::fs::write(&path, render_systemd_unit(&spec))?;
        let reload = Command::new("systemctl").args(["--user", "daemon-reload"]).status()?;
        if !reload.success() {
            return Err(anyhow::anyhow!("systemctl --user daemon-reload failed ({reload})"));
        }
        let enable = Command::new("systemctl").args(["--user", "enable", "--now", SYSTEMD_UNIT_NAME]).status()?;
        if !enable.success() {
            return Err(anyhow::anyhow!("systemctl --user enable --now failed ({enable})"));
        }
        Ok(ServiceInstallOutcome { backend: "systemd --user", path })
    }

    #[cfg(target_os = "windows")]
    {
        std::fs::write(&path, render_windows_task_xml(&spec))?;
        let create = Command::new("schtasks")
            .args(["/Create", "/TN", WINDOWS_TASK_NAME, "/XML", &path.to_string_lossy(), "/F"])
            .status()?;
        if !create.success() {
            return Err(anyhow::anyhow!("schtasks /Create failed ({create})"));
        }
        let _ = Command::new("schtasks").args(["/Run", "/TN", WINDOWS_TASK_NAME]).status();
        Ok(ServiceInstallOutcome { backend: "Windows Task Scheduler", path })
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = (spec, path);
        Err(anyhow::anyhow!("user-level service installation is not supported on this OS"))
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

    #[cfg(unix)]
    fn sample_spec() -> ServiceSpec {
        ServiceSpec {
            kithd_bin: PathBuf::from("/opt/Kith App/bin/kithd"),
            home: PathBuf::from("/Users/johnny/.kith"),
            listen_addr: "127.0.0.1:7433".into(),
            log_path: PathBuf::from("/Users/johnny/.kith/kithd.log"),
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn renders_valid_launchd_plist_with_xml_escaping() {
        let mut spec = sample_spec();
        spec.home = PathBuf::from("/Users/a&b/.kith");
        let plist = render_launchd_plist(&spec);
        assert!(plist.contains("<string>io.kith.kithd</string>"));
        assert!(plist.contains("<string>/Users/a&amp;b/.kith</string>"));
        assert!(plist.contains("<key>RunAtLoad</key>"));
        assert!(plist.contains("<key>SuccessfulExit</key>"));
        assert!(plist.contains("<string>127.0.0.1:7433</string>"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn renders_valid_systemd_user_unit() {
        let unit = render_systemd_unit(&sample_spec());
        assert!(unit.contains("[Unit]"));
        assert!(unit.contains(
            "ExecStart=\"/opt/Kith App/bin/kithd\" --home \"/Users/johnny/.kith\" --listen \"127.0.0.1:7433\""
        ));
        assert!(unit.contains("Restart=on-failure"));
        assert!(unit.contains("WantedBy=default.target"));
    }

    #[test]
    fn renders_valid_windows_task_scheduler_xml() {
        let spec = ServiceSpec {
            kithd_bin: PathBuf::from(r"C:\Program Files\Kith\kithd.exe"),
            home: PathBuf::from(r"C:\Users\Johnny\.kith"),
            listen_addr: "127.0.0.1:7433".into(),
            log_path: PathBuf::from(r"C:\Users\Johnny\.kith\kithd.log"),
        };
        let xml = render_windows_task_xml(&spec);
        assert!(xml.contains("<LogonTrigger>"));
        assert!(xml.contains("<RunLevel>LeastPrivilege</RunLevel>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains(r"<Command>C:\Program Files\Kith\kithd.exe</Command>"));
        assert!(xml.contains("--home &quot;C:\\Users\\Johnny\\.kith&quot;"));
    }
}
