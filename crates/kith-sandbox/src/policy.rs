//! Policy shared by the parent process and the sandbox helper.

use kith_protocol::owner::{SandboxNetwork, SandboxPrefs};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Backend named in a helper policy. `Auto` is resolved inside the helper.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendChoice {
    Auto,
    Landlock,
    Bubblewrap,
    Seatbelt,
    RestrictedToken,
}

/// `Outer` may start bubblewrap. `Inner` only applies landlock and seccomp.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HelperStage {
    Outer,
    Inner,
}

/// JSON passed to the helper on the command line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelperPolicy {
    pub backend: BackendChoice,
    pub stage: HelperStage,
    pub cwd: PathBuf,
    pub project_root: PathBuf,
    pub writable_roots: Vec<PathBuf>,
    pub read_only_subpaths: Vec<PathBuf>,
    pub mask_paths: Vec<PathBuf>,
    pub network_restricted: bool,
}

/// What one live session should do with shell commands.
///
/// `enabled: false` runs the shell exactly as it did before this crate existed.
/// The default is off so unit tests that build a tool context stay unsandboxed.
/// The service turns it on from owner settings, which default to on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxRuntime {
    pub enabled: bool,
    pub network: SandboxNetwork,
    pub helper: Option<PathBuf>,
    pub kith_home: Option<PathBuf>,
}

impl Default for SandboxRuntime {
    fn default() -> Self {
        Self::off()
    }
}

impl SandboxRuntime {
    pub fn off() -> Self {
        Self { enabled: false, network: SandboxNetwork::default(), helper: None, kith_home: None }
    }

    /// `project_override` wins over the global switch. `None` inherits it.
    pub fn from_prefs(
        prefs: SandboxPrefs,
        project_override: Option<bool>,
        helper: Option<PathBuf>,
        kith_home: Option<PathBuf>,
    ) -> Self {
        let kith_home = kith_home.map(|path| path.canonicalize().unwrap_or(path));
        Self { enabled: project_override.unwrap_or(prefs.enabled), network: prefs.network, helper, kith_home }
    }
}

/// Executable that can re-enter [`crate::run_helper`].
///
/// `kithd` and `kith` dispatch the helper flag. Test binaries do not, so this
/// looks for the `kith-sandbox-helper` binary next to `target/debug` instead of
/// treating the test harness as a helper.
pub fn discover_helper() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("KITH_SANDBOX_HELPER") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }
    let exe = std::env::current_exe().ok()?;
    let stem = exe.file_stem()?.to_string_lossy();
    if stem == "kithd" || stem == "kith" || stem == "kith-sandbox-helper" {
        return Some(exe);
    }
    let mut dir = exe.parent()?.to_path_buf();
    if dir.file_name().and_then(|name| name.to_str()) == Some("deps") {
        dir.pop();
    }
    let name = if cfg!(windows) { "kith-sandbox-helper.exe" } else { "kith-sandbox-helper" };
    let candidate = dir.join(name);
    candidate.is_file().then_some(candidate)
}

pub fn user_home() -> Option<PathBuf> {
    let raw = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    let path = PathBuf::from(raw);
    (!path.as_os_str().is_empty()).then_some(path)
}

/// Project, session cwd, and the platform temp directories the shell may write.
pub fn writable_roots(project_root: &Path, cwd: &Path) -> Vec<PathBuf> {
    let mut roots = vec![project_root.to_path_buf()];
    if cwd != project_root {
        roots.push(cwd.to_path_buf());
    }
    roots.push(std::env::temp_dir());
    if cfg!(unix) {
        roots.push(PathBuf::from("/tmp"));
    }
    if cfg!(target_os = "linux") {
        roots.push(PathBuf::from("/dev/shm"));
    }
    if cfg!(target_os = "macos") {
        roots.push(PathBuf::from("/private/tmp"));
        roots.push(PathBuf::from("/private/var/folders"));
    }
    dedup_paths(roots)
}

/// Only the two managed directories may be exposed inside the private data directory.
pub fn is_workspace(home: &Path, root: &Path) -> bool {
    kith_protocol::work_mode::WorkMode::ALL.iter().any(|mode| root == home.join("workspaces").join(mode.as_str()))
}

/// Paths the sandbox should hide when the backend can deny reads.
pub fn mask_paths(kith_home: Option<&Path>) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(home) = kith_home {
        paths.push(home.to_path_buf());
        paths.push(kith_paths::data(home));
    }
    if let Some(home) = user_home() {
        for rel in [".ssh", ".aws", ".azure", ".kube", ".config/gh", ".config/gcloud"] {
            paths.push(home.join(rel));
        }
    }
    dedup_paths(paths)
}

/// Drop a mask that would hide a directory the command is allowed to write.
pub fn masks_that_keep_writable(masks: &[PathBuf], writable: &[PathBuf]) -> Vec<PathBuf> {
    masks.iter().filter(|mask| !writable.iter().any(|root| root.starts_with(mask))).cloned().collect()
}

pub fn read_only_subpaths(project_root: &Path) -> Vec<PathBuf> {
    let git = project_root.join(".git");
    vec![git.join("hooks"), git.join("config")]
}

fn dedup_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for path in paths {
        let canonical = path.canonicalize().unwrap_or(path);
        if !out.contains(&canonical) {
            out.push(canonical);
        }
    }
    out
}
