//! macOS helper for linking the bundled `Kith.app/Contents/MacOS/kith` binary into a
//! directory on the user's `PATH` (`/usr/local/bin/kith` or `~/.local/bin/kith`).

use std::fs;
#[cfg(target_os = "macos")]
use std::io;
use std::path::{Path, PathBuf};

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CliTarget {
    UsrLocal,
    HomeLocal,
}

#[cfg(target_os = "macos")]
impl CliTarget {
    pub(super) fn path(self) -> Option<PathBuf> {
        match self {
            Self::UsrLocal => Some(PathBuf::from("/usr/local/bin/kith")),
            Self::HomeLocal => kith_paths::user_home().map(|home| home.join(".local/bin/kith")),
        }
    }
}

#[cfg(target_os = "macos")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CliLinkStatus {
    NotInstalled,
    LinkedToSource,
    LinkedElsewhere(PathBuf),
    BlockedByFile,
}

#[cfg(target_os = "macos")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum InstallError {
    Cancelled,
    Failed(String),
}

/// Locate `kith` inside `*.app/Contents/MacOS/kith` next to `current_exe`.
pub(super) fn bundled_cli_path(current_exe: &Path) -> Option<PathBuf> {
    let macos_dir = current_exe.parent()?;
    if macos_dir.file_name()?.to_str()? != "MacOS" {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name()?.to_str()? != "Contents" {
        return None;
    }
    let app_dir = contents_dir.parent()?;
    if !app_dir.file_name()?.to_str()?.ends_with(".app") {
        return None;
    }
    let cli = macos_dir.join("kith");
    (cli.is_file() && !cli.is_dir()).then_some(cli)
}

#[cfg(target_os = "macos")]
pub(super) fn current_bundled_cli_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let resolved = exe.canonicalize().unwrap_or(exe);
    bundled_cli_path(&resolved).or_else(|| bundled_cli_path(&std::env::current_exe().ok()?))
}

#[cfg(target_os = "macos")]
pub(super) fn inspect_link(link_path: &Path, source: &Path) -> CliLinkStatus {
    let Ok(meta) = fs::symlink_metadata(link_path) else {
        return CliLinkStatus::NotInstalled;
    };
    if !meta.file_type().is_symlink() {
        return CliLinkStatus::BlockedByFile;
    }
    let Ok(raw_target) = fs::read_link(link_path) else {
        return CliLinkStatus::BlockedByFile;
    };
    let resolved = if raw_target.is_absolute() {
        raw_target
    } else if let Some(parent) = link_path.parent() {
        parent.join(raw_target)
    } else {
        raw_target
    };
    if same_path(&resolved, source) { CliLinkStatus::LinkedToSource } else { CliLinkStatus::LinkedElsewhere(resolved) }
}

#[cfg(target_os = "macos")]
fn same_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

#[cfg(target_os = "macos")]
fn create_link_direct(source: &Path, link_path: &Path) -> io::Result<()> {
    if let Some(parent) = link_path.parent() {
        fs::create_dir_all(parent)?;
    }
    if let Ok(meta) = fs::symlink_metadata(link_path) {
        if !meta.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} already exists and is not a symlink", link_path.display()),
            ));
        }
        fs::remove_file(link_path)?;
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(source, link_path)
    }
    #[cfg(not(unix))]
    {
        let _ = source;
        Err(io::Error::new(io::ErrorKind::Unsupported, "CLI symlink installation is only supported on Unix"))
    }
}

#[cfg(target_os = "macos")]
fn shell_quote_posix(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

#[cfg(target_os = "macos")]
fn osascript_admin_script(source: &Path, link_path: &Path) -> String {
    let parent = link_path.parent().unwrap_or_else(|| Path::new("/usr/local/bin"));
    let sh_cmd = format!(
        "/bin/mkdir -p {} && /bin/rm -f {} && /bin/ln -s {} {}",
        shell_quote_posix(parent),
        shell_quote_posix(link_path),
        shell_quote_posix(source),
        shell_quote_posix(link_path),
    );
    let applescript_escaped = sh_cmd.replace('\\', r"\\").replace('"', r#"\""#);
    format!("do shell script \"{applescript_escaped}\" with administrator privileges")
}

#[cfg(target_os = "macos")]
fn install_with_osascript(source: &Path, link_path: &Path) -> Result<(), InstallError> {
    let script = osascript_admin_script(source, link_path);
    let output = std::process::Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(&script)
        .output()
        .map_err(|err| InstallError::Failed(err.to_string()))?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("-128") || stderr.to_ascii_lowercase().contains("user canceled") {
            Err(InstallError::Cancelled)
        } else {
            let detail = stderr.trim();
            Err(InstallError::Failed(if detail.is_empty() {
                format!("osascript exited with {}", output.status)
            } else {
                detail.to_owned()
            }))
        }
    }
}

#[cfg(target_os = "macos")]
pub(super) fn install(target: CliTarget) -> Result<PathBuf, InstallError> {
    let source = current_bundled_cli_path()
        .ok_or_else(|| InstallError::Failed("bundled kith CLI not found inside Kith.app".into()))?;
    let link_path =
        target.path().ok_or_else(|| InstallError::Failed("could not resolve target installation path".into()))?;
    if inspect_link(&link_path, &source) == CliLinkStatus::BlockedByFile {
        return Err(InstallError::Failed(format!("{} already exists and is not a symlink", link_path.display())));
    }
    match create_link_direct(&source, &link_path) {
        Ok(()) => Ok(link_path),
        Err(err) if target == CliTarget::UsrLocal && err.kind() == io::ErrorKind::PermissionDenied => {
            install_with_osascript(&source, &link_path)?;
            if inspect_link(&link_path, &source) == CliLinkStatus::LinkedToSource {
                Ok(link_path)
            } else {
                Err(InstallError::Failed(format!("link verification failed for {}", link_path.display())))
            }
        }
        Err(err) => Err(InstallError::Failed(err.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_cli_path_finds_kith_inside_app_bundle_and_ignores_non_bundle() {
        let tmp = tempfile::tempdir().unwrap();
        let macos_dir = tmp.path().join("Kith.app/Contents/MacOS");
        fs::create_dir_all(&macos_dir).unwrap();
        let desktop = macos_dir.join("kith-desktop");
        let cli = macos_dir.join("kith");
        fs::write(&desktop, b"desktop").unwrap();
        fs::write(&cli, b"cli").unwrap();

        assert_eq!(bundled_cli_path(&desktop), Some(cli));

        let plain_dir = tmp.path().join("bin");
        fs::create_dir_all(&plain_dir).unwrap();
        let plain_desktop = plain_dir.join("kith-desktop");
        fs::write(&plain_desktop, b"desktop").unwrap();
        fs::write(plain_dir.join("kith"), b"cli").unwrap();
        assert_eq!(bundled_cli_path(&plain_desktop), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn inspect_and_create_link_handles_new_existing_stale_and_regular_file() {
        let tmp = tempfile::tempdir().unwrap();
        let macos_dir = tmp.path().join("Kith.app/Contents/MacOS");
        fs::create_dir_all(&macos_dir).unwrap();
        let source = macos_dir.join("kith");
        fs::write(&source, b"cli").unwrap();

        let link = tmp.path().join("usr/local/bin/kith");
        assert_eq!(inspect_link(&link, &source), CliLinkStatus::NotInstalled);

        create_link_direct(&source, &link).unwrap();
        assert_eq!(inspect_link(&link, &source), CliLinkStatus::LinkedToSource);

        // Re-linking updates a stale symlink cleanly.
        let other = tmp.path().join("other-kith");
        fs::write(&other, b"other").unwrap();
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&other, &link).unwrap();
        assert_eq!(inspect_link(&link, &source), CliLinkStatus::LinkedElsewhere(other));

        create_link_direct(&source, &link).unwrap();
        assert_eq!(inspect_link(&link, &source), CliLinkStatus::LinkedToSource);

        // Never overwrite a regular file.
        fs::remove_file(&link).unwrap();
        fs::write(&link, b"regular").unwrap();
        assert_eq!(inspect_link(&link, &source), CliLinkStatus::BlockedByFile);
        assert!(create_link_direct(&source, &link).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn shell_quote_and_osascript_escape_paths() {
        assert_eq!(
            shell_quote_posix(Path::new("/Applications/Kith.app/Contents/MacOS/kith")),
            "'/Applications/Kith.app/Contents/MacOS/kith'"
        );
        assert_eq!(
            shell_quote_posix(Path::new("/Applications/John's Kith.app/kith")),
            r"'/Applications/John'\''s Kith.app/kith'"
        );

        let script = osascript_admin_script(
            Path::new("/Applications/Kith \"Beta\".app/Contents/MacOS/kith"),
            Path::new("/usr/local/bin/kith"),
        );
        assert!(script.starts_with("do shell script \""));
        assert!(script.ends_with("\" with administrator privileges"));
        assert!(script.contains(r#"\"Beta\""#));
    }
}
