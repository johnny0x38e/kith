//! Bubblewrap argument list. Building it does not require Linux.

use super::policy::{BackendChoice, HelperPolicy, HelperStage};
use std::ffi::{OsStr, OsString};
use std::path::Path;

/// `bwrap` argv, including argv0, that runs the helper again at the inner stage.
pub fn bwrap_command(bwrap: &Path, helper: &Path, policy: &HelperPolicy) -> Vec<OsString> {
    let mut inner = policy.clone();
    inner.stage = HelperStage::Inner;
    inner.backend = BackendChoice::Landlock;
    let inner_json = serde_json::to_string(&inner).unwrap_or_else(|_| "{}".to_owned());

    let mut args = Vec::new();
    args.push(bwrap.as_os_str().to_os_string());
    push(&mut args, "--unshare-user");
    push(&mut args, "--unshare-pid");
    push(&mut args, "--die-with-parent");
    push(&mut args, "--proc");
    push(&mut args, "/proc");
    push(&mut args, "--ro-bind");
    push(&mut args, "/");
    push(&mut args, "/");
    push(&mut args, "--dev");
    push(&mut args, "/dev");
    for root in &policy.writable_roots {
        if root.exists() {
            push(&mut args, "--bind");
            args.push(root.as_os_str().to_os_string());
            args.push(root.as_os_str().to_os_string());
        }
    }
    for path in &policy.mask_paths {
        if path.is_dir() {
            push(&mut args, "--tmpfs");
            args.push(path.as_os_str().to_os_string());
        } else if path.is_file() {
            push(&mut args, "--ro-bind");
            args.push("/dev/null".into());
            args.push(path.as_os_str().to_os_string());
        }
    }
    // Writable roots inside a masked tree (a project under the data directory, a plugin directory)
    // are bound back after the mask so the process can still use them.
    for path in &policy.allow_subpaths {
        if path.exists() {
            push(&mut args, "--bind");
            args.push(path.as_os_str().to_os_string());
            args.push(path.as_os_str().to_os_string());
        }
    }
    // Read-only binds come after the allow binds so an allow root equal to a project root
    // inside a mask cannot re-open `.git/hooks` / `.git/config` for writing.
    for path in &policy.read_only_subpaths {
        if path.exists() {
            push(&mut args, "--ro-bind");
            args.push(path.as_os_str().to_os_string());
            args.push(path.as_os_str().to_os_string());
        }
    }
    if policy.network_restricted {
        push(&mut args, "--unshare-net");
    }
    if policy.cwd.exists() {
        push(&mut args, "--chdir");
        args.push(policy.cwd.as_os_str().to_os_string());
    }
    push(&mut args, "--");
    args.push(helper.as_os_str().to_os_string());
    push(&mut args, "--kith-sandbox-helper");
    push(&mut args, "--policy");
    args.push(OsString::from(inner_json));
    push(&mut args, "--");
    args
}

fn push(args: &mut Vec<OsString>, value: &str) {
    args.push(OsStr::new(value).to_os_string());
}

/// Search `PATH` for `bwrap`, skipping copies that live inside `skip_under`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn find_bwrap(skip_under: &[std::path::PathBuf]) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        if skip_under.iter().any(|root| !root.as_os_str().is_empty() && dir.starts_with(root)) {
            continue;
        }
        let candidate = dir.join(if cfg!(windows) { "bwrap.exe" } else { "bwrap" });
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::HelperStage;
    use std::path::PathBuf;

    fn policy() -> HelperPolicy {
        HelperPolicy {
            backend: BackendChoice::Bubblewrap,
            stage: HelperStage::Outer,
            cwd: PathBuf::from("/work/proj"),
            project_root: PathBuf::from("/work/proj"),
            writable_roots: vec![PathBuf::from("/work/proj")],
            read_only_subpaths: Vec::new(),
            allow_subpaths: Vec::new(),
            mask_paths: vec![PathBuf::from("/home/user/.ssh")],
            network_restricted: true,
            private_temp_dir: None,
        }
    }

    #[test]
    fn bwrap_args_bind_writable_roots_and_hide_the_network() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("proj");
        let git = project.join(".git");
        std::fs::create_dir_all(git.join("hooks")).unwrap();
        std::fs::write(git.join("config"), "").unwrap();
        let mut policy = policy();
        policy.cwd = project.clone();
        policy.project_root = project.clone();
        policy.writable_roots = vec![project.clone()];
        policy.read_only_subpaths = crate::policy::read_only_subpaths(&project);
        let args = bwrap_command(Path::new("/usr/bin/bwrap"), Path::new("/usr/bin/kithd"), &policy);
        let text: Vec<String> = args.iter().map(|arg| arg.to_string_lossy().into_owned()).collect();
        assert_eq!(text[0], "/usr/bin/bwrap");
        assert!(text.iter().any(|arg| arg == "--unshare-net"));
        assert!(text.windows(3).any(|triple| triple[0] == "--ro-bind" && triple[1] == "/" && triple[2] == "/"));
        let project_text = project.display().to_string();
        assert!(text.windows(3).any(|triple| triple[0] == "--bind" && triple[1] == project_text));
        let git_text = git.display().to_string();
        assert!(!text.windows(3).any(|triple| triple[0] == "--ro-bind" && triple[1] == git_text));
        for protected in [git.join("hooks"), git.join("config")] {
            assert!(args.windows(3).any(|triple| triple[0] == "--ro-bind" && triple[1] == protected));
        }
        let policy_json = text.iter().find(|arg| arg.contains("\"stage\"")).expect("inner policy");
        assert!(policy_json.contains("\"inner\""));
        assert!(policy_json.contains("\"landlock\""));
        assert!(text.iter().any(|arg| arg == "--kith-sandbox-helper"));
    }
}
