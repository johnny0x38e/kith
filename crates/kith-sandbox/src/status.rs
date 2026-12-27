//! One-line status prefixed to shell output and shown by `kith doctor`.

use super::policy::BackendChoice;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkReport {
    Restricted,
    Enabled,
    /// The filesystem sandbox is active and the network policy could not be applied.
    NotEnforced,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusKind {
    Off,
    Unavailable {
        reason: String,
    },
    Active {
        backend: BackendChoice,
        network: NetworkReport,
        /// Whether this backend can deny reads of masked paths.
        read_limited: bool,
    },
    /// A plugin or MCP child process runs inside the sandbox.
    PluginActive {
        backend: BackendChoice,
        network: NetworkReport,
        /// Whether this backend can deny reads of masked paths (bubblewrap/Seatbelt).
        read_limited: bool,
    },
    /// A plugin or MCP child process could not be sandboxed.
    PluginUnavailable {
        reason: String,
    },
}

pub fn status_line(kind: &StatusKind) -> String {
    match kind {
        StatusKind::Off => "[sandbox] off".to_owned(),
        StatusKind::Unavailable { reason } if cfg!(windows) => {
            format!(
                "[sandbox] unavailable ({reason}) — command blocked. Run kith doctor outside this session before retrying."
            )
        }
        StatusKind::Unavailable { reason } => {
            format!("[sandbox] unavailable ({reason}); command ran without OS sandbox")
        }
        StatusKind::PluginActive { backend, network, read_limited } => {
            // Landlock and restricted tokens cannot hide reads, so credential masks do not
            // apply there; say so instead of claiming the same protection as bubblewrap.
            let backend = match backend {
                BackendChoice::Landlock if !read_limited => "linux landlock+seccomp, read-all write-limited",
                BackendChoice::RestrictedToken => "windows restricted token, read-all write-limited",
                other => backend_name(*other),
            };
            format!("[sandbox] on ({backend}, {})", network_name(network))
        }
        StatusKind::PluginUnavailable { reason } if cfg!(windows) => {
            format!("[sandbox] unavailable ({reason}) — plugin blocked")
        }
        StatusKind::PluginUnavailable { reason } => {
            format!("[sandbox] unavailable ({reason}); plugin ran without OS sandbox")
        }
        StatusKind::Active { backend, network, read_limited } => {
            let backend = match backend {
                BackendChoice::Landlock if *read_limited => "linux landlock+seccomp",
                BackendChoice::Landlock => "linux landlock+seccomp, read-all write-limited",
                BackendChoice::RestrictedToken => "windows restricted token, read-all write-limited",
                other => backend_name(*other),
            };
            format!("[sandbox] on ({backend}, {})", network_name(network))
        }
    }
}

fn backend_name(backend: BackendChoice) -> &'static str {
    match backend {
        BackendChoice::Seatbelt => "macos seatbelt",
        BackendChoice::Bubblewrap => "linux bubblewrap+landlock+seccomp",
        BackendChoice::Landlock => "linux landlock+seccomp",
        BackendChoice::RestrictedToken => "windows restricted token",
        BackendChoice::Auto => "sandbox",
    }
}

fn network_name(network: &NetworkReport) -> &'static str {
    match network {
        NetworkReport::Restricted => "network restricted",
        NetworkReport::Enabled => "network enabled",
        NetworkReport::NotEnforced => "network not enforced",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_lines_name_the_backend_and_do_not_claim_a_gap_is_enforced() {
        assert_eq!(status_line(&StatusKind::Off), "[sandbox] off");
        let unavailable = status_line(&StatusKind::Unavailable { reason: "no landlock".into() });
        assert!(unavailable.contains("unavailable"));
        assert!(unavailable.contains(if cfg!(windows) { "command blocked" } else { "without OS sandbox" }));
        let windows = status_line(&StatusKind::Active {
            backend: BackendChoice::RestrictedToken,
            network: NetworkReport::NotEnforced,
            read_limited: false,
        });
        assert!(windows.contains("windows restricted token") && windows.contains("network not enforced"));
        assert!(!windows.contains("network restricted"));
        let landlock = status_line(&StatusKind::Active {
            backend: BackendChoice::Landlock,
            network: NetworkReport::Restricted,
            read_limited: false,
        });
        assert!(landlock.contains("read-all write-limited") && landlock.contains("network restricted"));
    }
}
