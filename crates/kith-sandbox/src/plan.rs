//! Turn a sandbox runtime into the command the shell tool spawns.

use crate::policy::{
    BackendChoice, HelperPolicy, HelperStage, SandboxRuntime, mask_paths, masks_that_keep_writable, read_only_subpaths,
    writable_roots,
};
use crate::status::{NetworkReport, StatusKind, status_line};
use kith_protocol::config::SandboxNetwork;
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::Path;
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
}
