//! One pair of roots per running instance. Standalone library callers that supply
//! a temporary home keep their data under that home, independent of the process.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::{env, fs, io};

pub const OPENAI_MODELS: &str = "cache/models/oauth/openai.json";
pub const OPENAI: &str = "credentials/oauth/openai.json";
pub const TOKEN: &str = "credentials/token";
pub const API_KEYS: &str = "credentials/api-keys.toml";
pub const REMOTE_SERVICES: &str = "credentials/remote/services";
pub const WINDOW: &str = "state/desktop/window.json";
pub const UI_PREFS: &str = "state/desktop/ui.json";
pub const SERVERS: &str = "state/desktop/servers.json";
pub const REMOTE_ACCESS: &str = "state/remote.json";
pub const SERVICE: &str = "state/service/kithd-task.xml";
pub const DATABASE: &str = "database/kith.db";
pub const PID: &str = "run/kithd.pid";
pub const BOOTSTRAP_LOG: &str = "logs/bootstrap.log";
pub const MODELS: &str = "cache/models";
pub const UPDATES_CACHE: &str = "cache/updates";

#[derive(Clone, Debug)]
pub struct Paths {
    pub home: PathBuf,
    pub data: PathBuf,
}

static INSTANCE: OnceLock<Paths> = OnceLock::new();

fn variable(key: &str) -> Option<PathBuf> {
    env::var_os(key).filter(|s| !s.to_string_lossy().trim().is_empty()).map(PathBuf::from)
}

fn absolute(path: PathBuf) -> PathBuf {
    std::path::absolute(&path).unwrap_or(path)
}

fn platform_data(profile: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        profile.join("Library/Application Support/Kith")
    } else if cfg!(windows) {
        variable("LOCALAPPDATA").unwrap_or_else(|| profile.join("AppData/Local")).join("Kith")
    } else {
        variable("XDG_DATA_HOME")
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| profile.join(".local/share"))
            .join("kith")
    }
}

fn resolve(profile: &Path, home: Option<PathBuf>, data: Option<PathBuf>) -> Paths {
    let data = data.unwrap_or_else(|| home.as_ref().map_or_else(|| platform_data(profile), |h| h.join("data")));
    Paths { home: absolute(home.unwrap_or_else(|| profile.join(".kith"))), data: absolute(data) }
}

/// Call once at startup before passing the user root to any subsystem.
pub fn init(home: Option<PathBuf>, data: Option<PathBuf>) -> &'static Paths {
    INSTANCE.get_or_init(|| {
        let profile = env::home_dir().unwrap_or_else(|| PathBuf::from("."));
        resolve(&profile, home.or_else(|| variable("KITH_HOME")), data.or_else(|| variable("KITH_DATA_HOME")))
    })
}

pub fn home() -> PathBuf {
    init(None, None).home.clone()
}

/// User home directory (`~`), for locations shared with other tools (e.g. compat skill dirs).
pub fn user_home() -> Option<PathBuf> {
    env::home_dir()
}

pub fn data(home: &Path) -> PathBuf {
    if let Some(paths) = INSTANCE.get()
        && (paths.home == home || paths.home.canonicalize().is_ok_and(|p| p == home))
    {
        return paths.data.clone();
    }
    home.join("data")
}

/// Application data directory of the running instance once paths are initialized.
/// Before initialization, applies the startup rules to `KITH_HOME` and `KITH_DATA_HOME`.
/// Without either variable this is the platform default data directory.
pub fn default_data_home() -> PathBuf {
    if let Some(paths) = INSTANCE.get() {
        return paths.data.clone();
    }
    let profile = env::home_dir().unwrap_or_else(|| PathBuf::from("."));
    resolve(&profile, variable("KITH_HOME"), variable("KITH_DATA_HOME")).data
}

pub fn oauth(home: &Path, provider: &str) -> io::Result<PathBuf> {
    Ok(home.join("credentials/oauth").join(provider_file(provider, "json")?))
}

pub fn oauth_lock(home: &Path, provider: &str) -> io::Result<PathBuf> {
    Ok(data(home).join("run/oauth").join(provider_file(provider, "lock")?))
}

fn provider_file(id: &str, ext: &str) -> io::Result<String> {
    if id.is_empty() || !id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-')) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid OAuth provider id"));
    }
    Ok(format!("{id}.{ext}"))
}

pub fn model_cache(dir: &Path, id: &str) -> PathBuf {
    // Encode separators and percent signs even for hand-written provider configurations.
    let name = id.replace('%', "%25").replace('/', "%2F").replace('\\', "%5C").replace(':', "%3A");
    dir.join(format!("{name}.json"))
}

pub fn ensure_parent(path: &Path) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    Ok(())
}

pub fn credentials(home: &Path) -> PathBuf {
    home.join("credentials")
}

/// Only change permissions on the credential tree, never on a user-supplied home.
pub fn ensure_credentials(home: &Path, path: &Path) -> io::Result<()> {
    let root = credentials(home);
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let relative = parent.strip_prefix(&root).map_err(|_| io::ErrorKind::InvalidInput)?;
    let mut dir = root.clone();
    private_dir(&dir)?;
    for component in relative.components() {
        let std::path::Component::Normal(name) = component else { return Err(io::ErrorKind::InvalidInput.into()) };
        dir.push(name);
        private_dir(&dir)?;
    }
    Ok(())
}

fn private_dir(dir: &Path) -> io::Result<()> {
    if dir.is_symlink() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "credential directory is a symbolic link"));
    }
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)?;
    #[cfg(windows)]
    restrict_credentials(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Start a console program without a visible console window.
///
/// `kithd` runs without a console (Windows service, logon task or the GUI-subsystem desktop
/// entry), so a child such as PowerShell, `git` or a plugin server would otherwise allocate its
/// own console and pop a window on the desktop.
pub fn hide_console(command: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// Strip Windows extended-length (`\\?\`) prefixes from drive and UNC paths.
///
/// `std::fs::canonicalize` on Windows returns verbatim paths such as `\\?\C:\repo` or
/// `\\?\UNC\server\share\repo`. Passing those as a child process's working directory makes
/// `cmd.exe` treat the path as UNC and fall back to `C:\Windows`, breaking relative commands.
/// Non-drive / non-`UNC` device namespaces (for example `\\?\Volume{...}`) are left untouched.
pub fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path.to_path_buf();
    };
    let Some(rest) = text.strip_prefix(r"\\?\").or_else(|| text.strip_prefix("//?/")) else {
        return path.to_path_buf();
    };
    let bytes = rest.as_bytes();
    if bytes.len() > 4 && bytes[..3].eq_ignore_ascii_case(b"UNC") && matches!(bytes[3], b'\\' | b'/') {
        return PathBuf::from(format!(r"\\{}", rest[4..].replace('/', "\\")));
    }
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        if bytes.len() == 2 {
            return PathBuf::from(format!(r"{}:\", bytes[0] as char));
        }
        if matches!(bytes[2], b'\\' | b'/') {
            return PathBuf::from(rest.replace('/', "\\"));
        }
    }
    path.to_path_buf()
}

#[cfg(windows)]
fn restrict_credentials(dir: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    let system = variable("SystemRoot").ok_or(io::ErrorKind::NotFound)?.join("System32");
    let identity = Command::new(system.join("whoami.exe"))
        .args(["/user", "/fo", "csv", "/nh"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    let text = String::from_utf8_lossy(&identity.stdout);
    let sid = text.trim().rsplit(',').next().unwrap_or_default().trim_matches('"');
    if !identity.status.success()
        || !sid.starts_with("S-1-")
        || !sid[4..].bytes().all(|b| b.is_ascii_digit() || b == b'-')
    {
        return Err(io::Error::other("cannot resolve current Windows user SID"));
    }
    let result = Command::new(system.join("icacls.exe"))
        .arg(dir)
        .args(["/inheritance:r", "/grant:r"])
        .arg(format!("*{sid}:(OI)(CI)F"))
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    if !result.status.success() {
        return Err(io::Error::other("cannot restrict Kith credential directory"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_roots_are_independent_of_the_platform_default() {
        let profile = env::temp_dir();
        let home = profile.join(".kith");
        let defaults = resolve(&profile, None, None);
        assert_eq!(defaults.home, home);
        assert_eq!(defaults.data, platform_data(&profile));
        assert_eq!(resolve(&profile, Some(home.clone()), None).data, home.join("data"));
        let data = profile.join("custom data");
        assert_eq!(resolve(&profile, Some(home.clone()), Some(data.clone())).data, data);
        assert_eq!(resolve(&profile, None, Some(data.clone())).data, data);
    }

    #[test]
    fn default_data_home_follows_the_initialized_instance_or_the_platform_default() {
        let expected = INSTANCE.get().map_or_else(
            || {
                let profile = env::home_dir().unwrap_or_else(|| PathBuf::from("."));
                resolve(&profile, variable("KITH_HOME"), variable("KITH_DATA_HOME")).data
            },
            |paths| paths.data.clone(),
        );
        assert_eq!(default_data_home(), expected);
    }

    #[cfg(windows)]
    #[test]
    fn hidden_console_programs_still_report_output() {
        let mut command = std::process::Command::new("cmd");
        command.args(["/C", "echo kith"]);
        hide_console(&mut command);
        let output = command.output().expect("cmd runs");
        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "kith");
    }

    #[test]
    fn oauth_files_are_scoped_to_a_provider() {
        let root = Path::new("home");
        assert_eq!(oauth(root, "openai").unwrap(), root.join("credentials/oauth/openai.json"));
        assert_eq!(oauth_lock(root, "other").unwrap(), root.join("data/run/oauth/other.lock"));
        for invalid in ["", "..", "a/b", "a\\b", "C:"] {
            assert!(oauth(root, invalid).is_err());
            assert!(oauth_lock(root, invalid).is_err());
        }
    }

    #[test]
    fn strip_verbatim_prefix_normalizes_drive_and_unc_paths() {
        for (input, expected) in [
            (r"\\?\C:\Users\Johnny\kith", r"C:\Users\Johnny\kith"),
            (r"\\?\C:\", r"C:\"),
            (r"\\?\C:/Users/Johnny/kith", r"C:\Users\Johnny\kith"),
            (r"//?/D:/work/repo", r"D:\work\repo"),
            (r"\\?\C:", r"C:\"),
            (r"\\?\UNC\server\share\dir", r"\\server\share\dir"),
            (r"\\?\unc\server\share\dir", r"\\server\share\dir"),
            (r"\\?\UNC\server/share/dir", r"\\server\share\dir"),
            (r"//?/UNC\server\share", r"\\server\share"),
            (r"C:\Users\Johnny\kith", r"C:\Users\Johnny\kith"),
            (r"\\server\share\dir", r"\\server\share\dir"),
            (r"\\.\NUL", r"\\.\NUL"),
            (r"\\?\Volume{1234}\folder", r"\\?\Volume{1234}\folder"),
            (r"\\?\UNC", r"\\?\UNC"),
            ("/home/johnny/Projects/kith", "/home/johnny/Projects/kith"),
            (r"\\?\中路径", r"\\?\中路径"),
        ] {
            assert_eq!(
                strip_verbatim_prefix(Path::new(input)).as_os_str(),
                std::ffi::OsStr::new(expected),
                "input={input:?}"
            );
        }
    }
}
