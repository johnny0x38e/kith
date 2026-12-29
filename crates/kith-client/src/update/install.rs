//! Platform installation helpers for verified Desktop and Server update packages.

use super::verify::UpdateError;
use super::{InstallOutcome, ReleaseAsset};
use std::path::{Path, PathBuf};

/// Detected installation layout for the currently running `kith` CLI binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerInstallLocation {
    /// Standalone server directory containing `kith` and sibling `kithd`.
    ServerDir(PathBuf),
    /// `kith` linked from a macOS `Kith.app/Contents/MacOS/` bundle.
    DesktopAppBundle(PathBuf),
    /// System-managed package location (such as `/usr/bin/kith`).
    SystemPackage(PathBuf),
    /// Unpackaged binary (such as a `cargo run` build directory).
    NotPackaged(PathBuf),
}

/// Classify the installation directory for `current_exe`.
pub fn detect_server_install_dir(current_exe: Option<&Path>) -> ServerInstallLocation {
    let exe = match current_exe.map(Path::to_path_buf).or_else(|| std::env::current_exe().ok()) {
        Some(path) => path.canonicalize().unwrap_or(path),
        None => return ServerInstallLocation::NotPackaged(PathBuf::new()),
    };
    if let Some(app) = app_bundle_root(&exe) {
        return ServerInstallLocation::DesktopAppBundle(app);
    }
    let Some(dir) = exe.parent().map(Path::to_path_buf) else {
        return ServerInstallLocation::NotPackaged(exe);
    };
    if is_system_bin_dir(&dir) {
        return ServerInstallLocation::SystemPackage(dir);
    }
    let daemon = dir.join(if cfg!(windows) { "kithd.exe" } else { "kithd" });
    let installer = dir.join(if cfg!(windows) { "install.ps1" } else { "install.sh" });
    if daemon.is_file() && installer.is_file() {
        ServerInstallLocation::ServerDir(dir)
    } else {
        ServerInstallLocation::NotPackaged(dir)
    }
}

/// Return `*.app` root when `exe` lives inside `*.app/Contents/MacOS/<bin>`.
pub fn app_bundle_root(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    if macos.file_name()?.to_str()? != "MacOS" {
        return None;
    }
    let contents = macos.parent()?;
    if contents.file_name()?.to_str()? != "Contents" {
        return None;
    }
    let app = contents.parent()?;
    if !app.file_name()?.to_str()?.ends_with(".app") {
        return None;
    }
    Some(app.to_path_buf())
}

fn is_system_bin_dir(dir: &Path) -> bool {
    if cfg!(unix) {
        let s = dir.to_string_lossy();
        matches!(s.as_ref(), "/usr/bin" | "/bin" | "/usr/sbin" | "/sbin") || s.starts_with("/usr/lib/")
    } else {
        false
    }
}

#[cfg(unix)]
fn shell_quote_posix(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

/// Install a verified Desktop update package according to the current OS.
pub fn install_desktop_update(downloaded_path: &Path, asset: &ReleaseAsset) -> Result<InstallOutcome, UpdateError> {
    #[cfg(target_os = "macos")]
    {
        let _ = asset;
        install_desktop_macos(downloaded_path)
    }
    #[cfg(windows)]
    {
        let _ = asset;
        install_desktop_windows(downloaded_path)
    }
    #[cfg(target_os = "linux")]
    {
        Ok(install_desktop_linux(downloaded_path, asset))
    }
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    {
        let _ = asset;
        Ok(InstallOutcome::ManualInstall { downloaded_path: downloaded_path.to_path_buf(), command: None })
    }
}

#[cfg(target_os = "macos")]
struct MountGuard {
    mount_point: PathBuf,
    mounted: bool,
}

#[cfg(target_os = "macos")]
impl Drop for MountGuard {
    fn drop(&mut self) {
        if self.mounted {
            let _ = std::process::Command::new("/usr/bin/hdiutil")
                .args(["detach", "-force"])
                .arg(&self.mount_point)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
    }
}

#[cfg(target_os = "macos")]
fn dir_is_writable(dir: &Path) -> bool {
    tempfile::Builder::new().prefix(".kith-write-check-").tempfile_in(dir).is_ok()
}

#[cfg(target_os = "macos")]
fn install_desktop_macos(dmg_path: &Path) -> Result<InstallOutcome, UpdateError> {
    use std::process::{Command, Stdio};

    let exe = std::env::current_exe().map_err(|err| UpdateError::Install(err.to_string()))?;
    let resolved_exe = exe.canonicalize().unwrap_or(exe);
    let Some(target_app) = app_bundle_root(&resolved_exe) else {
        return Ok(InstallOutcome::ManualInstall { downloaded_path: dmg_path.to_path_buf(), command: None });
    };
    let Some(target_parent) = target_app.parent() else {
        return Err(UpdateError::Install(format!("cannot determine parent directory of {}", target_app.display())));
    };
    let cache_dir = dmg_path.parent().unwrap_or_else(|| Path::new("/tmp"));

    let mount_tmp = tempfile::Builder::new().prefix("kith-dmg-").tempdir_in(cache_dir)?;
    let attach = Command::new("/usr/bin/hdiutil")
        .args(["attach", "-nobrowse", "-readonly", "-mountpoint"])
        .arg(mount_tmp.path())
        .arg(dmg_path)
        .output()
        .map_err(|err| UpdateError::Install(format!("failed to run hdiutil: {err}")))?;
    if !attach.status.success() {
        let stderr = String::from_utf8_lossy(&attach.stderr);
        return Err(UpdateError::Install(format!("hdiutil attach failed: {}", stderr.trim())));
    }
    let mount_guard = MountGuard { mount_point: mount_tmp.path().to_path_buf(), mounted: true };

    let mounted_app = mount_tmp.path().join("Kith.app");
    if !mounted_app.join("Contents/MacOS/kith-desktop").is_file() {
        return Err(UpdateError::Install("downloaded disk image does not contain Kith.app".into()));
    }

    // Keep the staged app outside auto-deleted temp dirs so the detached relaunch script can move it.
    let pid = std::process::id();
    let staging_dir = cache_dir.join(format!("staging-{pid}"));
    if staging_dir.exists() {
        let _ = std::fs::remove_dir_all(&staging_dir);
    }
    std::fs::create_dir_all(&staging_dir)?;
    let staged_app = staging_dir.join("Kith.app");
    let copy_status = Command::new("/usr/bin/ditto")
        .arg(&mounted_app)
        .arg(&staged_app)
        .status()
        .map_err(|err| UpdateError::Install(format!("failed to run ditto: {err}")))?;
    drop(mount_guard);
    drop(mount_tmp);
    if !copy_status.success() {
        let _ = std::fs::remove_dir_all(&staging_dir);
        return Err(UpdateError::Install("failed to copy Kith.app from disk image".into()));
    }

    let backup_app = target_parent.join(format!(".Kith.app.old.{pid}"));
    let q_target = shell_quote_posix(&target_app);
    let q_staged = shell_quote_posix(&staged_app);
    let q_backup = shell_quote_posix(&backup_app);
    let q_staging = shell_quote_posix(&staging_dir);

    if dir_is_writable(target_parent) {
        let script = format!(
            "#!/bin/sh\n\
             set -eu\n\
             pid={pid}\n\
             i=0\n\
             while [ \"$i\" -lt 75 ] && kill -0 \"$pid\" 2>/dev/null; do\n\
               sleep 0.2\n\
               i=$((i + 1))\n\
             done\n\
             rm -rf {q_backup}\n\
             mv {q_target} {q_backup}\n\
             if mv {q_staged} {q_target}; then\n\
               rm -rf {q_backup} {q_staging}\n\
               /usr/bin/open -n {q_target}\n\
             else\n\
               mv {q_backup} {q_target}\n\
               exit 1\n\
             fi\n"
        );
        let script_path = staging_dir.join("apply-update.sh");
        std::fs::write(&script_path, script)?;
        Command::new("/bin/sh")
            .arg(&script_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| UpdateError::Install(format!("failed to spawn update helper: {err}")))?;
        return Ok(InstallOutcome::Relaunching);
    }

    // Perform the privileged swap before quitting so a cancelled prompt leaves Kith running.
    let swap_cmd = format!(
        "/bin/rm -rf {q_backup} && /bin/mv {q_target} {q_backup} && \
         ( /bin/mv {q_staged} {q_target} && /bin/rm -rf {q_backup} {q_staging} || \
         ( /bin/mv {q_backup} {q_target} && exit 1 ) )"
    );
    let escaped = swap_cmd.replace('\\', r"\\").replace('"', r#"\""#);
    let osascript = format!("do shell script \"{escaped}\" with administrator privileges");
    let output = Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(&osascript)
        .output()
        .map_err(|err| UpdateError::Install(format!("failed to run osascript: {err}")))?;
    if !output.status.success() {
        let _ = std::fs::remove_dir_all(&staging_dir);
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("-128") || stderr.to_ascii_lowercase().contains("user canceled") {
            return Err(UpdateError::Cancelled);
        }
        return Err(UpdateError::Install(stderr.trim().to_owned()));
    }

    let relaunch = format!(
        "pid={pid}; i=0; while [ \"$i\" -lt 75 ] && kill -0 \"$pid\" 2>/dev/null; do sleep 0.2; i=$((i + 1)); done; /usr/bin/open -n {q_target}"
    );
    Command::new("/bin/sh")
        .args(["-c", &relaunch])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| UpdateError::Install(format!("failed to schedule relaunch: {err}")))?;
    Ok(InstallOutcome::Relaunching)
}

#[cfg(windows)]
fn install_desktop_windows(installer_path: &Path) -> Result<InstallOutcome, UpdateError> {
    std::process::Command::new(installer_path)
        .args(["/SILENT", "/CLOSEAPPLICATIONS", "/NORESTART", "/LAUNCHAFTERUPDATE=1"])
        .spawn()
        .map_err(|err| UpdateError::Install(format!("failed to launch installer: {err}")))?;
    Ok(InstallOutcome::Relaunching)
}

#[cfg(target_os = "linux")]
fn install_desktop_linux(package_path: &Path, asset: &ReleaseAsset) -> InstallOutcome {
    let quoted = shell_quote_posix(package_path);
    let command = match asset.format {
        super::AssetFormat::Deb => format!("sudo apt install {quoted}"),
        super::AssetFormat::Rpm => {
            if std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|dir| dir.join("dnf").is_file()))
            {
                format!("sudo dnf install {quoted}")
            } else {
                format!("sudo rpm -Uvh {quoted}")
            }
        }
        _ => return InstallOutcome::ManualInstall { downloaded_path: package_path.to_path_buf(), command: None },
    };
    InstallOutcome::ManualInstall { downloaded_path: package_path.to_path_buf(), command: Some(command) }
}

fn find_server_root(extracted_dir: &Path, installer_name: &str) -> Option<PathBuf> {
    if extracted_dir.join(installer_name).is_file() {
        return Some(extracted_dir.to_path_buf());
    }
    for entry in std::fs::read_dir(extracted_dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() && path.join(installer_name).is_file() {
            return Some(path);
        }
    }
    None
}

/// Extract a verified Kith Server archive and run its installer targeting `dest_dir`.
pub fn install_server_update(
    archive_path: &Path,
    asset: &ReleaseAsset,
    dest_dir: &Path,
) -> Result<InstallOutcome, UpdateError> {
    let _ = asset;
    #[cfg(unix)]
    {
        install_server_unix(archive_path, asset, dest_dir)
    }
    #[cfg(windows)]
    {
        install_server_windows(archive_path, dest_dir)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (archive_path, dest_dir);
        Err(UpdateError::Install("unsupported platform for server upgrade".into()))
    }
}

#[cfg(unix)]
fn install_server_unix(
    archive_path: &Path,
    asset: &ReleaseAsset,
    dest_dir: &Path,
) -> Result<InstallOutcome, UpdateError> {
    use std::process::Command;

    let parent = archive_path.parent().unwrap_or_else(|| Path::new("/tmp"));
    let extract_dir = tempfile::Builder::new().prefix("kith-server-").tempdir_in(parent)?;
    let status = match asset.format {
        super::AssetFormat::TarGz => {
            Command::new("tar").args(["-xzf"]).arg(archive_path).arg("-C").arg(extract_dir.path()).status()
        }
        super::AssetFormat::Zip => {
            if cfg!(target_os = "macos") {
                Command::new("/usr/bin/ditto").args(["-x", "-k"]).arg(archive_path).arg(extract_dir.path()).status()
            } else {
                Command::new("unzip").args(["-q"]).arg(archive_path).arg("-d").arg(extract_dir.path()).status()
            }
        }
        other => {
            return Err(UpdateError::Install(format!("unexpected server archive format: {other:?}")));
        }
    }
    .map_err(|err| UpdateError::Install(format!("failed to extract archive: {err}")))?;
    if !status.success() {
        return Err(UpdateError::Install(format!("archive extraction exited with {status}")));
    }

    let root = find_server_root(extract_dir.path(), "install.sh")
        .ok_or_else(|| UpdateError::Install("extracted archive does not contain install.sh".into()))?;
    let installer = root.join("install.sh");
    let run_status = Command::new("/bin/sh")
        .arg(&installer)
        .arg("--yes")
        .arg(dest_dir)
        .status()
        .map_err(|err| UpdateError::Install(format!("failed to run install.sh: {err}")))?;
    if !run_status.success() {
        return Err(UpdateError::Install(format!("install.sh exited with {run_status}")));
    }
    Ok(InstallOutcome::Completed)
}

#[cfg(windows)]
fn install_server_windows(archive_path: &Path, dest_dir: &Path) -> Result<InstallOutcome, UpdateError> {
    use std::process::{Command, Stdio};

    let parent = archive_path.parent().unwrap_or_else(|| Path::new("."));
    let pid = std::process::id();
    let staging_dir = parent.join(format!("server-staging-{pid}"));
    if staging_dir.exists() {
        let _ = std::fs::remove_dir_all(&staging_dir);
    }
    std::fs::create_dir_all(&staging_dir)?;

    let esc = |p: &Path| p.to_string_lossy().replace('\'', "''");
    let extract_cmd =
        format!("Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force", esc(archive_path), esc(&staging_dir));
    let status = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &extract_cmd])
        .status()
        .map_err(|err| UpdateError::Install(format!("failed to extract archive: {err}")))?;
    if !status.success() {
        let _ = std::fs::remove_dir_all(&staging_dir);
        return Err(UpdateError::Install(format!("Expand-Archive exited with {status}")));
    }

    let Some(root) = find_server_root(&staging_dir, "install.ps1") else {
        let _ = std::fs::remove_dir_all(&staging_dir);
        return Err(UpdateError::Install("extracted archive does not contain install.ps1".into()));
    };
    let installer = root.join("install.ps1");
    let apply_cmd = format!(
        "Wait-Process -Id {pid} -Timeout 15 -ErrorAction SilentlyContinue; \
         & '{}' -Yes -Destination '{}'; \
         Remove-Item -LiteralPath '{}' -Recurse -Force -ErrorAction SilentlyContinue",
        esc(&installer),
        esc(dest_dir),
        esc(&staging_dir)
    );
    Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &apply_cmd])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| UpdateError::Install(format!("failed to launch upgrade helper: {err}")))?;
    Ok(InstallOutcome::HandedOff)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_bundle_root_recognizes_macos_bundle_paths() {
        assert_eq!(
            app_bundle_root(Path::new("/Applications/Kith.app/Contents/MacOS/kith-desktop")),
            Some(PathBuf::from("/Applications/Kith.app"))
        );
        assert_eq!(app_bundle_root(Path::new("/usr/local/bin/kith")), None);
        assert_eq!(app_bundle_root(Path::new("/tmp/target/debug/kith-desktop")), None);
    }

    #[test]
    fn server_install_detection_handles_bundle_system_and_server_dirs() {
        assert_eq!(
            detect_server_install_dir(Some(Path::new("/Applications/Kith.app/Contents/MacOS/kith"))),
            ServerInstallLocation::DesktopAppBundle(PathBuf::from("/Applications/Kith.app"))
        );
        if cfg!(unix) {
            assert_eq!(
                detect_server_install_dir(Some(Path::new("/usr/bin/kith"))),
                ServerInstallLocation::SystemPackage(PathBuf::from("/usr/bin"))
            );
        }
        let dir = tempfile::tempdir().unwrap();
        let kith = dir.path().join(if cfg!(windows) { "kith.exe" } else { "kith" });
        let kithd = dir.path().join(if cfg!(windows) { "kithd.exe" } else { "kithd" });
        let installer = dir.path().join(if cfg!(windows) { "install.ps1" } else { "install.sh" });
        std::fs::write(&kith, b"").unwrap();
        std::fs::write(&kithd, b"").unwrap();
        std::fs::write(&installer, b"").unwrap();
        let expected = dir.path().canonicalize().unwrap_or_else(|_| dir.path().to_path_buf());
        assert_eq!(detect_server_install_dir(Some(&kith)), ServerInstallLocation::ServerDir(expected));
    }

    #[test]
    fn find_server_root_finds_top_level_or_nested_installer() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("Kith-Server-0.1.0-linux-x86_64");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("install.sh"), b"#!/bin/sh\n").unwrap();
        assert_eq!(find_server_root(dir.path(), "install.sh"), Some(nested));
    }
}
