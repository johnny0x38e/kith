//! macOS Seatbelt profile text. Generating the profile does not require macOS.

use super::policy::HelperPolicy;
use std::path::Path;

const BASE: &str = include_str!("seatbelt_base_policy.sbpl");
const NETWORK: &str = include_str!("seatbelt_network_policy.sbpl");

pub fn profile(policy: &HelperPolicy) -> String {
    let mut out = String::new();
    out.push_str(BASE);
    // SBPL has no PIPE vnode type; sandbox-exec reports it as an unbound variable.
    // Reads everywhere, then writes only on the writable roots. Codex's profile
    // does not add a pipe or socket vnode rule either.
    out.push_str("\n; reads everywhere, then writes only on the writable roots\n");
    out.push_str("(allow file-read*)\n");
    for root in &policy.writable_roots {
        let path = sbpl_string(root);
        out.push_str(&format!("(allow file-write* (subpath \"{path}\"))\n"));
    }
    if policy.network_restricted {
        out.push_str(
            "\n(deny network*)\n(allow network-bind (local unix-socket))\n(allow network-inbound (local unix-socket))\n(allow network-outbound (remote unix-socket))\n",
        );
    } else {
        out.push_str("\n(allow network*)\n");
        out.push_str(NETWORK);
    }
    out.push_str("\n; last matching rule wins, so these denies override the read allow\n");
    for path in &policy.mask_paths {
        let rendered = sbpl_string(path);
        let filter = if path.is_dir() { "subpath" } else { "literal" };
        out.push_str(&format!("(deny file-read* file-write* ({filter} \"{rendered}\"))\n"));
    }
    // Writable roots inside a masked tree stay usable after the deny above.
    for path in &policy.allow_subpaths {
        let rendered = sbpl_string(path);
        out.push_str(&format!("(allow file-read* file-write* (subpath \"{rendered}\"))\n"));
    }
    for path in &policy.read_only_subpaths {
        let rendered = sbpl_string(path);
        out.push_str(&format!("(deny file-write* (subpath \"{rendered}\"))\n"));
    }
    out
}

fn sbpl_string(path: &Path) -> String {
    let rendered = path.display().to_string();
    // SBPL paths are POSIX; a Windows host only generates profiles in tests.
    let rendered = if cfg!(windows) { rendered.replace('\\', "/") } else { rendered };
    rendered.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(target_os = "macos")]
pub fn sandbox_exec() -> &'static Path {
    Path::new("/usr/bin/sandbox-exec")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::{BackendChoice, HelperStage};
    use std::path::PathBuf;

    #[test]
    fn profile_allows_the_project_denies_the_network_and_puts_secret_denies_last() {
        let policy = HelperPolicy {
            backend: BackendChoice::Seatbelt,
            stage: HelperStage::Outer,
            cwd: PathBuf::from("/work/proj"),
            project_root: PathBuf::from("/work/proj"),
            writable_roots: vec![PathBuf::from("/work/proj"), PathBuf::from("/tmp")],
            read_only_subpaths: crate::policy::read_only_subpaths(Path::new("/work/proj")),
            allow_subpaths: Vec::new(),
            mask_paths: vec![PathBuf::from("/Users/me/.ssh")],
            network_restricted: true,
            private_temp_dir: None,
        };
        let text = profile(&policy);
        assert!(text.contains("(deny default)"));
        let read_at = text.find("(allow file-read*)").expect("read allow");
        let write_at = text.find("(subpath \"/work/proj\")").expect("project write");
        let deny_ssh = text.find("(deny file-read* file-write*").expect("ssh deny");
        let deny_git = text.rfind("(deny file-write* (subpath \"/work/proj/.git/config\")").expect("git deny");
        assert!(read_at < write_at && write_at < deny_ssh && deny_ssh < deny_git);
        assert!(text.contains("(deny network*)"));
        assert!(!text.contains("(allow network*)\n"));
        assert!(!text.contains("vnode-type PIPE"));
    }

    #[test]
    fn enabled_network_allows_ip() {
        let policy = HelperPolicy {
            backend: BackendChoice::Seatbelt,
            stage: HelperStage::Outer,
            cwd: PathBuf::from("/work"),
            project_root: PathBuf::from("/work"),
            writable_roots: vec![PathBuf::from("/work")],
            read_only_subpaths: Vec::new(),
            allow_subpaths: Vec::new(),
            mask_paths: Vec::new(),
            network_restricted: false,
            private_temp_dir: None,
        };
        let text = profile(&policy);
        assert!(text.contains("(allow network*)"));
        assert!(text.contains("com.apple.networkd"));
    }
}
