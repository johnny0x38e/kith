//! Turn a sandbox runtime into the command the shell tool spawns.

use crate::policy::{
    BackendChoice, HelperPolicy, HelperStage, SandboxRuntime, allowed_inside_masks, dedup_paths, mask_paths,
    masks_that_keep_writable, plugin_writable_roots, read_only_subpaths, user_home, windows_private_temp_dir,
    writable_roots,
};
use crate::status::{NetworkReport, StatusKind, status_line};
use kith_protocol::config::SandboxNetwork;
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnPlan {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub status_line: String,
    /// Enforcing backend when the plan wraps the command (`bubblewrap`, `seatbelt`, ...);
    /// `None` for a direct (unsandboxed) plan. Used only for execution logging.
    pub backend: Option<&'static str>,
}

impl SpawnPlan {
    /// Backend label for log fields: the enforcing backend, or `off`/`unavailable` is the
    /// caller's choice when this is a direct plan.
    pub fn sandbox_backend(&self) -> &'static str {
        self.backend.unwrap_or("direct")
    }
}

impl SandboxRuntime {
    /// Whether shell commands will actually be wrapped by an enforceable OS backend.
    /// `enabled` alone is not enough: a missing or failing helper cannot enforce the policy.
    pub fn enforces(&self) -> bool {
        self.enabled && self.helper.as_deref().is_some_and(|helper| probe_helper(helper).is_ok())
    }
}

pub fn plan_shell(
    runtime: &SandboxRuntime,
    project_root: &Path,
    cwd: &Path,
    program: &OsStr,
    args: &[OsString],
) -> Result<SpawnPlan, String> {
    if !runtime.enabled {
        tracing::debug!(
            kind = "shell",
            backend = "off",
            enforced = false,
            network = ?runtime.network,
            program = %program.to_string_lossy(),
            cwd = %cwd.display(),
            "sandbox plan"
        );
        return Ok(direct(program, args, &status_line(&StatusKind::Off)));
    }
    match sandboxed(runtime, project_root, cwd, program, args) {
        Ok(plan) => {
            tracing::debug!(
                kind = "shell",
                backend = plan.sandbox_backend(),
                enforced = true,
                network = ?runtime.network,
                program = %program.to_string_lossy(),
                cwd = %cwd.display(),
                "sandbox plan"
            );
            Ok(plan)
        }
        Err(reason) if cfg!(windows) => Err(status_line(&StatusKind::Unavailable { reason })),
        Err(reason) => {
            // Unix falls back to an unsandboxed run (pre-existing rule, K-224 owns it); make it
            // visible instead of silently dropping confinement.
            tracing::warn!(
                kind = "shell",
                backend = "unavailable",
                enforced = false,
                network = ?runtime.network,
                program = %program.to_string_lossy(),
                cwd = %cwd.display(),
                reason = %reason,
                "shell sandbox unavailable; running without OS sandbox"
            );
            Ok(direct(program, args, &status_line(&StatusKind::Unavailable { reason })))
        }
    }
}

/// What a plugin or MCP child process needs from the sandbox (K-180).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginSandbox {
    /// Registered project roots the process may write inside.
    pub project_roots: Vec<PathBuf>,
    /// The plugin's own directory: working directory, executable, and writable data.
    pub plugin_dir: Option<PathBuf>,
    /// Working directory when `plugin_dir` itself must not be writable. A global MCP server's
    /// config sits directly in `KITH_HOME`, so its process runs with `KITH_HOME` as cwd but
    /// writes nowhere there — otherwise it could rewrite every plugin, session, and memory
    /// file on disk (K-180 follow-up).
    pub cwd_override: Option<PathBuf>,
    /// The internal MCP HTTP adapter talks to a remote server, so it keeps the network even when
    /// the sandbox restricts it.
    pub allow_network: bool,
}

impl PluginSandbox {
    pub fn new(project_roots: Vec<PathBuf>, plugin_dir: Option<PathBuf>) -> Self {
        Self { project_roots, plugin_dir, cwd_override: None, allow_network: false }
    }

    /// Run the process in `cwd` without making it (or its parent) writable.
    pub fn with_cwd(mut self, cwd: PathBuf) -> Self {
        self.cwd_override = Some(cwd);
        self
    }

    pub fn allowing_network(mut self) -> Self {
        self.allow_network = true;
        self
    }
}

/// Wrap a plugin or MCP child process in the same OS sandbox as `shell` (K-180).
///
/// Plugin processes are shared across projects, so the policy is built from the global sandbox
/// switch and every registered project root. A disabled runtime returns the original command
/// with the `off` status line; on Windows a missing or failing helper blocks the plugin, matching
/// the `shell` rule (K-224).
pub fn plan_plugin(
    runtime: &SandboxRuntime,
    plugin: &PluginSandbox,
    program: &OsStr,
    args: &[OsString],
) -> Result<SpawnPlan, String> {
    if !runtime.enabled {
        tracing::debug!(
            kind = "plugin",
            backend = "off",
            enforced = false,
            network = ?runtime.network,
            allow_network = plugin.allow_network,
            program = %program.to_string_lossy(),
            "sandbox plan"
        );
        return Ok(direct(program, args, &status_line(&StatusKind::Off)));
    }
    match sandboxed_plugin(runtime, plugin, program, args) {
        Ok(plan) => {
            tracing::debug!(
                kind = "plugin",
                backend = plan.sandbox_backend(),
                enforced = true,
                network = ?runtime.network,
                allow_network = plugin.allow_network,
                program = %program.to_string_lossy(),
                "sandbox plan"
            );
            Ok(plan)
        }
        Err(reason) if cfg!(windows) => Err(status_line(&StatusKind::PluginUnavailable { reason })),
        Err(reason) => {
            tracing::warn!(
                kind = "plugin",
                backend = "unavailable",
                enforced = false,
                network = ?runtime.network,
                allow_network = plugin.allow_network,
                program = %program.to_string_lossy(),
                reason = %reason,
                "plugin sandbox unavailable; plugin running without OS sandbox"
            );
            Ok(direct(program, args, &status_line(&StatusKind::PluginUnavailable { reason })))
        }
    }
}

fn sandboxed_plugin(
    runtime: &SandboxRuntime,
    plugin: &PluginSandbox,
    program: &OsStr,
    args: &[OsString],
) -> Result<SpawnPlan, String> {
    let helper = runtime.helper.as_deref().ok_or("sandbox helper is not available")?;
    let backend = probe_helper(helper)?;
    let policy = build_plugin_policy(runtime, backend, plugin);
    let json = serde_json::to_string(&policy).map_err(|err| err.to_string())?;
    let mut planned = vec![
        OsString::from("--kith-sandbox-helper"),
        OsString::from("--policy"),
        OsString::from(json),
        OsString::from("--"),
        program.to_os_string(),
    ];
    planned.extend(args.iter().cloned());
    Ok(SpawnPlan {
        program: helper.as_os_str().to_os_string(),
        args: planned,
        status_line: plugin_status_line(backend, runtime, plugin),
        backend: Some(backend_label(backend)),
    })
}

fn plugin_status_line(backend: BackendChoice, runtime: &SandboxRuntime, plugin: &PluginSandbox) -> String {
    let restricted = runtime.network == SandboxNetwork::Restricted && !plugin.allow_network;
    let network = if !restricted {
        NetworkReport::Enabled
    } else if backend == BackendChoice::RestrictedToken {
        NetworkReport::NotEnforced
    } else {
        NetworkReport::Restricted
    };
    let read_limited = matches!(backend, BackendChoice::Bubblewrap | BackendChoice::Seatbelt);
    status_line(&StatusKind::PluginActive { backend, network, read_limited })
}

/// Build the policy for a plugin or MCP child process.
///
/// The process may write every registered project root (the session workspace is one of them),
/// its own directory (working directory, executable, data) and the temp directories.
/// `KITH_HOME` is not masked: the plugin lives under it and its directory is writable, and
/// Landlock cannot subtract reads. The secret files inside it stay hidden from the backends
/// that can deny reads (bubblewrap masks files it can bind, Seatbelt denies them by path).
fn build_plugin_policy(runtime: &SandboxRuntime, backend: BackendChoice, plugin: &PluginSandbox) -> HelperPolicy {
    let roots: Vec<PathBuf> = plugin.project_roots.iter().map(|root| kith_paths::strip_verbatim_prefix(root)).collect();
    let plugin_dir = plugin.plugin_dir.as_deref().map(kith_paths::strip_verbatim_prefix);
    let writable = plugin_writable_roots(&roots, plugin_dir.as_deref(), runtime.kith_home.as_deref());
    let private_temp_dir = cfg!(windows).then(|| windows_private_temp_dir(runtime.kith_home.as_deref()));
    let masks = plugin_masks(runtime.kith_home.as_deref());
    let allow_subpaths = allowed_inside_masks(&masks, &writable);
    let cwd = plugin
        .cwd_override
        .as_deref()
        .map(kith_paths::strip_verbatim_prefix)
        .or(plugin_dir.clone())
        .or_else(|| runtime.kith_home.clone())
        .unwrap_or_else(|| PathBuf::from("."));
    let project_root = roots.first().cloned().unwrap_or_else(|| cwd.clone());
    // `.git/hooks` and `.git/config` stay read-only under every project root (K-210).
    let read_only: Vec<PathBuf> = roots.iter().flat_map(|root| read_only_subpaths(root)).collect();
    HelperPolicy {
        backend,
        stage: HelperStage::Outer,
        cwd,
        project_root,
        writable_roots: writable,
        read_only_subpaths: read_only,
        mask_paths: masks,
        allow_subpaths,
        network_restricted: runtime.network == SandboxNetwork::Restricted && !plugin.allow_network,
        private_temp_dir,
    }
}

/// Secret files a plugin process must not read. `KITH_HOME` itself is not masked outright:
/// MCP server commands may live in it, and plugin directories inside it are writable. Only the
/// credential and configuration files are hidden. These masks only take effect on backends
/// that can deny reads (bubblewrap, Seatbelt); Landlock and the Windows restricted token
/// ignore them, which the status line reports as `read-all write-limited`.
fn plugin_masks(kith_home: Option<&Path>) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(home) = kith_home {
        for sub in ["credentials", "providers.toml", "config.toml", "state/remote.json"] {
            paths.push(home.join(sub));
        }
        // The database lives under the data home, which KITH_DATA_HOME can move elsewhere:
        // derive it from kith_paths instead of assuming `<home>/data/database` (K-180).
        paths.push(kith_paths::data(home).join(kith_paths::DATABASE));
        paths.push(kith_paths::data(home).join("database"));
    }
    if let Some(home) = user_home() {
        for rel in [".ssh", ".aws", ".azure", ".kube", ".config/gh", ".config/gcloud"] {
            paths.push(home.join(rel));
        }
    }
    dedup_paths(paths)
}

fn build_policy(runtime: &SandboxRuntime, backend: BackendChoice, project_root: &Path, cwd: &Path) -> HelperPolicy {
    let project_root = kith_paths::strip_verbatim_prefix(project_root);
    let cwd = kith_paths::strip_verbatim_prefix(cwd);
    let writable = writable_roots(&project_root, &cwd, runtime.kith_home.as_deref());
    let private_temp_dir = cfg!(windows).then(|| windows_private_temp_dir(runtime.kith_home.as_deref()));
    let mut masks = masks_that_keep_writable(&mask_paths(runtime.kith_home.as_deref()), &writable);
    if let Some(home) = runtime.kith_home.as_ref().and_then(|p| p.canonicalize().ok())
        && let Ok(root) = project_root.canonicalize()
        && crate::is_workspace(&home, &root)
    {
        masks.push(home);
    }
    // Writable roots inside a masked tree (the workspace inside KITH_HOME) are bound back after
    // the mask by bubblewrap and re-allowed after the Seatbelt deny, so the session can use its
    // own directory without opening the rest of the home tree (B3 regression fix, K-180).
    let allow_subpaths = allowed_inside_masks(&masks, &writable);
    HelperPolicy {
        backend,
        stage: HelperStage::Outer,
        cwd,
        project_root: project_root.clone(),
        writable_roots: writable,
        read_only_subpaths: read_only_subpaths(&project_root),
        mask_paths: masks,
        allow_subpaths,
        network_restricted: runtime.network == SandboxNetwork::Restricted,
        private_temp_dir,
    }
}

fn sandboxed(
    runtime: &SandboxRuntime,
    project_root: &Path,
    cwd: &Path,
    program: &OsStr,
    args: &[OsString],
) -> Result<SpawnPlan, String> {
    let helper = runtime.helper.as_deref().ok_or("sandbox helper is not available")?;
    let backend = probe_helper(helper)?;
    let policy = build_policy(runtime, backend, project_root, cwd);
    let json = serde_json::to_string(&policy).map_err(|err| err.to_string())?;
    let mut planned = vec![
        OsString::from("--kith-sandbox-helper"),
        OsString::from("--policy"),
        OsString::from(json),
        OsString::from("--"),
        program.to_os_string(),
    ];
    planned.extend(args.iter().cloned());
    let network = if backend == BackendChoice::RestrictedToken && policy.network_restricted {
        NetworkReport::NotEnforced
    } else if policy.network_restricted {
        NetworkReport::Restricted
    } else {
        NetworkReport::Enabled
    };
    let read_limited = matches!(backend, BackendChoice::Bubblewrap | BackendChoice::Seatbelt);
    Ok(SpawnPlan {
        program: helper.as_os_str().to_os_string(),
        args: planned,
        status_line: status_line(&StatusKind::Active { backend, network, read_limited }),
        backend: Some(backend_label(backend)),
    })
}

fn direct(program: &OsStr, args: &[OsString], status: &str) -> SpawnPlan {
    SpawnPlan { program: program.to_os_string(), args: args.to_vec(), status_line: status.to_owned(), backend: None }
}

/// Stable backend label for log fields, matching the probe output names.
fn backend_label(backend: BackendChoice) -> &'static str {
    match backend {
        BackendChoice::Bubblewrap => "bubblewrap",
        BackendChoice::Landlock => "landlock",
        BackendChoice::Seatbelt => "seatbelt",
        BackendChoice::RestrictedToken => "restricted-token",
        // `Auto` is a request marker, never a probed backend; keep the log total.
        BackendChoice::Auto => "auto",
    }
}

/// Ask the helper which backend this machine can enforce. The result is cached
/// for the process. The probe runs in the helper so Landlock is never applied
/// to the service itself.
pub fn probe_helper(helper: &Path) -> Result<BackendChoice, String> {
    static CACHE: OnceLock<Result<BackendChoice, String>> = OnceLock::new();
    CACHE.get_or_init(|| probe_uncached(helper)).clone()
}

fn probe_uncached(helper: &Path) -> Result<BackendChoice, String> {
    let mut command = Command::new(helper);
    command.arg("--kith-sandbox-helper").arg("--probe");
    kith_paths::hide_console(&mut command);
    #[cfg(windows)]
    command.stdin(Stdio::null());
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("cannot start sandbox helper: {err}"))?;
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut stdout = String::new();
                let mut stderr = String::new();
                if let Some(mut pipe) = child.stdout.take() {
                    let _ = pipe.read_to_string(&mut stdout);
                }
                if let Some(mut pipe) = child.stderr.take() {
                    let _ = pipe.read_to_string(&mut stderr);
                }
                if !status.success() {
                    let detail = stderr.trim();
                    return Err(if detail.is_empty() {
                        format!("sandbox probe failed ({status})")
                    } else {
                        truncate(detail)
                    });
                }
                return parse_probe(stdout.trim());
            }
            Ok(None) if started.elapsed() > Duration::from_secs(5) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("sandbox probe timed out".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(err) => return Err(format!("sandbox probe failed: {err}")),
        }
    }
}

fn parse_probe(stdout: &str) -> Result<BackendChoice, String> {
    if cfg!(windows) && stdout.trim() != "restricted-token" {
        return Err("sandbox probe did not receive the restricted child's confirmation".into());
    }
    match stdout.lines().next().unwrap_or("").trim() {
        "bubblewrap" => Ok(BackendChoice::Bubblewrap),
        "landlock" => Ok(BackendChoice::Landlock),
        "seatbelt" => Ok(BackendChoice::Seatbelt),
        "restricted-token" => Ok(BackendChoice::RestrictedToken),
        other => Err(format!("sandbox probe returned {other:?}")),
    }
}

fn truncate(text: &str) -> String {
    let mut out = String::new();
    for (index, ch) in text.chars().enumerate() {
        if index == 300 {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::config::SandboxNetwork;

    #[cfg(windows)]
    #[test]
    fn restricted_token_requires_the_child_marker() {
        assert_eq!(parse_probe("restricted-token\r\n").unwrap(), BackendChoice::RestrictedToken);
        assert!(parse_probe("").is_err());
        assert!(parse_probe("seatbelt").is_err());
        assert!(parse_probe("restricted-token\nunexpected").is_err());
    }

    #[test]
    fn disabled_runtime_keeps_the_original_command() {
        let plan = plan_shell(
            &SandboxRuntime::off(),
            Path::new("/proj"),
            Path::new("/proj"),
            OsStr::new("sh"),
            &[OsString::from("-c"), OsString::from("echo hi")],
        )
        .unwrap();
        assert_eq!(plan.program, "sh");
        assert_eq!(plan.args, vec![OsString::from("-c"), OsString::from("echo hi")]);
        assert_eq!(plan.status_line, "[sandbox] off");
    }

    #[test]
    fn build_policy_strips_windows_verbatim_prefixes_from_cwd_and_project_root() {
        let runtime = SandboxRuntime::off();
        let drive = build_policy(
            &runtime,
            BackendChoice::RestrictedToken,
            Path::new(r"\\?\C:\Users\Johnny\repo"),
            Path::new(r"\\?\C:\Users\Johnny\repo\sub"),
        );
        assert_eq!(drive.project_root, Path::new(r"C:\Users\Johnny\repo"));
        assert_eq!(drive.cwd, Path::new(r"C:\Users\Johnny\repo\sub"));

        let unc = build_policy(
            &runtime,
            BackendChoice::RestrictedToken,
            Path::new(r"\\?\UNC\server\share"),
            Path::new(r"\\?\UNC\server\share\sub"),
        );
        assert_eq!(unc.project_root, Path::new(r"\\server\share"));
        assert_eq!(unc.cwd, Path::new(r"\\server\share\sub"));
    }

    #[test]
    fn missing_helper_blocks_windows_commands_and_reports_the_unix_fallback() {
        let runtime =
            SandboxRuntime { enabled: true, network: SandboxNetwork::Restricted, helper: None, kith_home: None };
        let plan = plan_shell(&runtime, Path::new("/proj"), Path::new("/proj"), OsStr::new("sh"), &[]);
        if cfg!(windows) {
            let err = plan.unwrap_err();
            assert!(err.contains("command blocked"));
            assert!(!err.contains("ran without"));
        } else {
            let plan = plan.unwrap();
            assert_eq!(plan.program, "sh");
            assert!(plan.status_line.contains("unavailable"));
            assert!(plan.status_line.contains("without OS sandbox"));
        }
    }

    fn plugin_policy(kith_home: &Path, plugin_dir: &Path, projects: &[&Path]) -> HelperPolicy {
        let runtime = SandboxRuntime {
            enabled: true,
            network: SandboxNetwork::Restricted,
            helper: None,
            kith_home: Some(kith_home.to_path_buf()),
        };
        let plugin =
            PluginSandbox::new(projects.iter().map(|p| p.to_path_buf()).collect(), Some(plugin_dir.to_path_buf()));
        build_plugin_policy(&runtime, BackendChoice::Landlock, &plugin)
    }

    #[test]
    fn plugin_policy_writes_projects_and_its_own_directory_but_hides_credentials() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("kith");
        let plugin_dir = home.join("plugins/acme");
        let project = tmp.path().join("proj");
        let outside = tmp.path().join("outside");
        for dir in [&plugin_dir, &project, &outside, &home.join("credentials")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(home.join("credentials/token"), "secret").unwrap();
        let policy = plugin_policy(&home, &plugin_dir, &[&project]);
        assert!(policy.writable_roots.contains(&plugin_dir.canonicalize().unwrap()));
        assert!(policy.writable_roots.contains(&project.canonicalize().unwrap()));
        assert!(!policy.writable_roots.contains(&outside));
        // KITH_HOME itself is never hidden (the plugin lives in it), but its credentials are.
        assert!(!policy.mask_paths.contains(&home.canonicalize().unwrap()));
        assert!(policy.mask_paths.iter().any(|path| path.ends_with("credentials")));
        assert!(policy.mask_paths.iter().any(|path| path.ends_with("database")));
        assert_eq!(policy.cwd, plugin_dir);
    }

    #[test]
    fn plugin_policy_keeps_a_project_inside_the_data_directory_writable() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("kith");
        let workspace = home.join("workspace");
        let plugin_dir = home.join("plugins/acme");
        std::fs::create_dir_all(&workspace).unwrap();
        std::fs::create_dir_all(&plugin_dir).unwrap();
        let policy = plugin_policy(&home, &plugin_dir, &[&workspace]);
        assert!(policy.writable_roots.contains(&workspace.canonicalize().unwrap()));
        // A session workspace inside the data directory is writable, and so is a project; only the
        // database, credentials and owner settings inside KITH_HOME are hidden.
        assert!(policy.mask_paths.iter().any(|path| path.ends_with("data/database") || path.ends_with("database")));
        assert!(!policy.mask_paths.iter().any(|path| path == &home.canonicalize().unwrap()));
    }

    #[test]
    fn plugin_plan_follows_the_global_switch_and_blocks_windows_without_a_helper() {
        let off = plan_plugin(
            &SandboxRuntime::off(),
            &PluginSandbox::new(Vec::new(), None),
            OsStr::new("node"),
            &[OsString::from("plugin.js")],
        )
        .unwrap();
        assert_eq!(off.program, "node");
        assert_eq!(off.status_line, "[sandbox] off");

        let runtime =
            SandboxRuntime { enabled: true, network: SandboxNetwork::Restricted, helper: None, kith_home: None };
        let plan = plan_plugin(
            &runtime,
            &PluginSandbox::new(Vec::new(), None),
            OsStr::new("node"),
            &[OsString::from("plugin.js")],
        );
        if cfg!(windows) {
            let err = plan.unwrap_err();
            assert!(err.contains("plugin blocked"), "{err}");
            assert!(!err.contains("ran without"));
        } else {
            let plan = plan.unwrap();
            assert_eq!(plan.program, "node");
            assert!(plan.status_line.contains("unavailable"), "{}", plan.status_line);
            assert!(plan.status_line.contains("plugin ran without OS sandbox"));
        }
    }

    #[test]
    fn build_policy_reallows_the_workspace_inside_kith_home() {
        // B3 regression: when the session workspace lives inside KITH_HOME, the home mask must
        // not hide it — bubblewrap re-binds it and Seatbelt re-allows it via `allow_subpaths`.
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("kith");
        let workspace = home.join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        std::fs::create_dir_all(home.join("projects")).unwrap();
        let runtime = SandboxRuntime {
            enabled: true,
            network: SandboxNetwork::Restricted,
            helper: None,
            kith_home: Some(home.clone()),
        };
        let policy = build_policy(&runtime, BackendChoice::Bubblewrap, &workspace, &workspace);
        let workspace = workspace.canonicalize().unwrap();
        assert!(policy.mask_paths.iter().any(|path| path == &home.canonicalize().unwrap()), "home must stay masked");
        assert!(
            policy.allow_subpaths.contains(&workspace),
            "workspace must be re-bound after the mask; allow={:?} masks={:?}",
            policy.allow_subpaths,
            policy.mask_paths
        );
        assert!(policy.writable_roots.contains(&workspace));
    }

    #[test]
    fn global_mcp_policy_keeps_kith_home_unwritable() {
        // B2: a global MCP server's config directory is KITH_HOME itself. The process runs
        // there as cwd but must not gain write access to the whole data home.
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("kith");
        let project = tmp.path().join("proj");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        let runtime = SandboxRuntime {
            enabled: true,
            network: SandboxNetwork::Restricted,
            helper: None,
            kith_home: Some(home.clone()),
        };
        let plugin = PluginSandbox::new(vec![project.clone()], None).with_cwd(home.clone());
        let policy = build_plugin_policy(&runtime, BackendChoice::Landlock, &plugin);
        assert_eq!(policy.cwd, home, "global MCP still runs in its config directory");
        let home = home.canonicalize().unwrap();
        assert!(!policy.writable_roots.contains(&home), "KITH_HOME must not be writable: {:?}", policy.writable_roots);
        assert!(policy.writable_roots.contains(&project.canonicalize().unwrap()));
    }

    #[test]
    fn plugin_masks_cover_the_real_database_and_remote_state() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("kith");
        std::fs::create_dir_all(&home).unwrap();
        let masks = plugin_masks(Some(&home));
        let db_dir = kith_paths::data(&home).join("database");
        assert!(masks.iter().any(|path| path.ends_with("database")), "database dir must be masked: {masks:?}");
        assert!(masks.iter().any(|path| path.ends_with("state/remote.json")), "remote state must be masked: {masks:?}");
        let _ = db_dir;
    }

    #[test]
    fn plugin_status_lines_name_the_backend_and_network_state() {
        let line = status_line(&StatusKind::PluginActive {
            backend: BackendChoice::Seatbelt,
            network: NetworkReport::Enabled,
            read_limited: true,
        });
        assert_eq!(line, "[sandbox] on (macos seatbelt, network enabled)");
        let line = status_line(&StatusKind::PluginActive {
            backend: BackendChoice::RestrictedToken,
            network: NetworkReport::NotEnforced,
            read_limited: false,
        });
        assert_eq!(line, "[sandbox] on (windows restricted token, read-all write-limited, network not enforced)");
        let line = status_line(&StatusKind::PluginActive {
            backend: BackendChoice::Landlock,
            network: NetworkReport::Restricted,
            read_limited: false,
        });
        assert!(line.contains("read-all write-limited"), "{line}");
        assert!(status_line(&StatusKind::PluginUnavailable { reason: "no landlock".into() }).contains("plugin"));
    }

    #[test]
    fn windows_private_temp_dir_prefers_kith_home_tmp() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("kith-home");
        assert_eq!(windows_private_temp_dir(Some(&home)), home.join("tmp"));
        assert_eq!(windows_private_temp_dir(None), std::env::temp_dir().join("kith-sandbox-tmp"));
    }
}
