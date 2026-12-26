//! Turn a sandbox runtime into the command the shell tool spawns.

use crate::policy::{
    BackendChoice, HelperPolicy, HelperStage, SandboxRuntime, allowed_inside_masks, dedup_paths, mask_paths,
    masks_that_keep_writable, plugin_writable_roots, read_only_subpaths, user_home, writable_roots,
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
        return Ok(direct(program, args, &status_line(&StatusKind::Off)));
    }
    match sandboxed(runtime, project_root, cwd, program, args) {
        Ok(plan) => Ok(plan),
        Err(reason) if cfg!(windows) => Err(status_line(&StatusKind::Unavailable { reason })),
        Err(reason) => Ok(direct(program, args, &status_line(&StatusKind::Unavailable { reason }))),
    }
}

/// What a plugin or MCP child process needs from the sandbox (K-180).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginSandbox {
    /// Registered project roots the process may write inside.
    pub project_roots: Vec<PathBuf>,
    /// The plugin's own directory: working directory, executable, and writable data.
    pub plugin_dir: Option<PathBuf>,
    /// The internal MCP HTTP adapter talks to a remote server, so it keeps the network even when
    /// the sandbox restricts it.
    pub allow_network: bool,
}

impl PluginSandbox {
    pub fn new(project_roots: Vec<PathBuf>, plugin_dir: Option<PathBuf>) -> Self {
        Self { project_roots, plugin_dir, allow_network: false }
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
        return Ok(direct(program, args, &status_line(&StatusKind::Off)));
    }
    match sandboxed_plugin(runtime, plugin, program, args) {
        Ok(plan) => Ok(plan),
        Err(reason) if cfg!(windows) => Err(status_line(&StatusKind::PluginUnavailable { reason })),
        Err(reason) => Ok(direct(program, args, &status_line(&StatusKind::PluginUnavailable { reason }))),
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
    status_line(&StatusKind::PluginActive { backend, network })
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
    let writable = plugin_writable_roots(&roots, plugin_dir.as_deref());
    let masks = plugin_masks(runtime.kith_home.as_deref());
    let allow_subpaths = allowed_inside_masks(&masks, &writable);
    let cwd = plugin_dir.clone().or_else(|| runtime.kith_home.clone()).unwrap_or_else(|| PathBuf::from("."));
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
    }
}

/// Secret files a plugin process must not read. `KITH_HOME` itself is not masked outright:
/// MCP server commands may live in it, and plugin directories inside it are writable. Only the
/// credential and configuration files are hidden.
fn plugin_masks(kith_home: Option<&Path>) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(home) = kith_home {
        for sub in [
            "credentials",
            "credentials/token",
            "credentials/api-keys.toml",
            "data/database",
            "providers.toml",
            "config.toml",
        ] {
            paths.push(home.join(sub));
        }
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
    let writable = writable_roots(&project_root, &cwd);
    let mut masks = masks_that_keep_writable(&mask_paths(runtime.kith_home.as_deref()), &writable);
    if let Some(home) = runtime.kith_home.as_ref().and_then(|p| p.canonicalize().ok())
        && crate::is_workspace(&home, &project_root)
    {
        masks.push(home);
    }
    HelperPolicy {
        backend,
        stage: HelperStage::Outer,
        cwd,
        project_root: project_root.clone(),
        writable_roots: writable,
        read_only_subpaths: read_only_subpaths(&project_root),
        mask_paths: masks,
        allow_subpaths: Vec::new(),
        network_restricted: runtime.network == SandboxNetwork::Restricted,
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
    })
}

fn direct(program: &OsStr, args: &[OsString], status: &str) -> SpawnPlan {
    SpawnPlan { program: program.to_os_string(), args: args.to_vec(), status_line: status.to_owned() }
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
        assert!(policy.mask_paths.iter().any(|path| path.ends_with("api-keys.toml")));
        assert_eq!(policy.cwd, plugin_dir.canonicalize().unwrap());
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
    fn plugin_status_lines_name_the_backend_and_network_state() {
        let line = status_line(&StatusKind::PluginActive {
            backend: BackendChoice::Seatbelt,
            network: NetworkReport::Enabled,
        });
        assert_eq!(line, "[sandbox] on (macos seatbelt, network enabled)");
        let line = status_line(&StatusKind::PluginActive {
            backend: BackendChoice::RestrictedToken,
            network: NetworkReport::NotEnforced,
        });
        assert_eq!(line, "[sandbox] on (windows restricted token, network not enforced)");
        assert!(status_line(&StatusKind::PluginUnavailable { reason: "no landlock".into() }).contains("plugin"));
    }
}
