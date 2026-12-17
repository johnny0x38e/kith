//! Turn a sandbox runtime into the command the shell tool spawns.

use crate::policy::{
    BackendChoice, HelperPolicy, HelperStage, SandboxRuntime, mask_paths, masks_that_keep_writable, read_only_subpaths,
    writable_roots,
};
use crate::status::{NetworkReport, StatusKind, status_line};
use kith_protocol::owner::SandboxNetwork;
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
    /// `enabled` alone is not enough: a missing or failing helper means commands run unsandboxed.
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
) -> SpawnPlan {
    if !runtime.enabled {
        return direct(program, args, &status_line(&StatusKind::Off));
    }
    let Some(helper) = runtime.helper.as_deref() else {
        return direct(
            program,
            args,
            &status_line(&StatusKind::Unavailable { reason: "sandbox helper is not available".into() }),
        );
    };
    let backend = match probe_helper(helper) {
        Ok(backend) => backend,
        Err(reason) => {
            return direct(program, args, &status_line(&StatusKind::Unavailable { reason }));
        }
    };
    let writable = writable_roots(project_root, cwd);
    let mut masks = masks_that_keep_writable(&mask_paths(runtime.kith_home.as_deref()), &writable);
    if let Some(home) = runtime.kith_home.as_ref().and_then(|p| p.canonicalize().ok())
        && crate::is_workspace(&home, project_root)
    {
        masks.push(home);
    }
    let policy = HelperPolicy {
        backend,
        stage: HelperStage::Outer,
        cwd: cwd.to_path_buf(),
        project_root: project_root.to_path_buf(),
        writable_roots: writable,
        read_only_subpaths: read_only_subpaths(project_root),
        mask_paths: masks,
        network_restricted: runtime.network == SandboxNetwork::Restricted,
    };
    let json = match serde_json::to_string(&policy) {
        Ok(json) => json,
        Err(err) => {
            return direct(program, args, &status_line(&StatusKind::Unavailable { reason: err.to_string() }));
        }
    };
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
    SpawnPlan {
        program: helper.as_os_str().to_os_string(),
        args: planned,
        status_line: status_line(&StatusKind::Active { backend, network, read_limited }),
    }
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
    let mut child = Command::new(helper)
        .arg("--kith-sandbox-helper")
        .arg("--probe")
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
    use kith_protocol::owner::SandboxNetwork;

    #[test]
    fn disabled_runtime_keeps_the_original_command() {
        let plan = plan_shell(
            &SandboxRuntime::off(),
            Path::new("/proj"),
            Path::new("/proj"),
            OsStr::new("sh"),
            &[OsString::from("-c"), OsString::from("echo hi")],
        );
        assert_eq!(plan.program, "sh");
        assert_eq!(plan.args, vec![OsString::from("-c"), OsString::from("echo hi")]);
        assert_eq!(plan.status_line, "[sandbox] off");
    }

    #[test]
    fn missing_helper_is_visible_and_does_not_change_the_command() {
        let runtime =
            SandboxRuntime { enabled: true, network: SandboxNetwork::Restricted, helper: None, kith_home: None };
        let plan = plan_shell(&runtime, Path::new("/proj"), Path::new("/proj"), OsStr::new("sh"), &[]);
        assert_eq!(plan.program, "sh");
        assert!(plan.status_line.contains("unavailable"));
        assert!(plan.status_line.contains("without OS sandbox"));
    }
}
