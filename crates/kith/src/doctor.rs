//! `kith doctor`: inspect kithd health, listen port, token, provider keys, and SQLite database (K-144).

use kith_client::{ClientError, Endpoint, HttpSseTransport};
use serde::Serialize;
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::net::{TcpListener, ToSocketAddrs};
use std::path::Path;

const SQLITE_HEADER: &[u8; 16] = b"SQLite format 3\0";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Ok,
    Warn,
    Fail,
}

impl CheckStatus {
    pub fn tag(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Fail => "fail",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DoctorCheck {
    pub name: &'static str,
    pub status: CheckStatus,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DoctorReport {
    pub checks: Vec<DoctorCheck>,
}

impl DoctorReport {
    pub fn has_failures(&self) -> bool {
        self.checks.iter().any(|c| c.status == CheckStatus::Fail)
    }

    pub fn get(&self, name: &str) -> Option<&DoctorCheck> {
        self.checks.iter().find(|c| c.name == name)
    }

    pub fn format_text(&self) -> String {
        let mut out = String::new();
        for check in &self.checks {
            out.push_str(&format!("[{:4}] {:12} {}\n", check.status.tag(), check.name, check.detail));
        }
        out
    }
}

/// Run diagnostic checks against `home` and `endpoint`.
pub async fn run_doctor(home: &Path, endpoint: &Endpoint) -> DoctorReport {
    let client = HttpSseTransport::new(endpoint.clone());
    let mut checks = Vec::with_capacity(6);

    // 1. kithd reachability and version.
    let (daemon_up, daemon_check) = match client.version().await {
        Ok(ver) => (
            true,
            DoctorCheck {
                name: "kithd",
                status: CheckStatus::Ok,
                detail: format!("running v{} (protocol v{}) at {}", ver.version, ver.protocol, endpoint.base_url),
            },
        ),
        Err(err) => {
            let pid_hint = read_pid_hint(home);
            (
                false,
                DoctorCheck {
                    name: "kithd",
                    status: CheckStatus::Fail,
                    detail: format!("unreachable at {} ({err}){pid_hint}", endpoint.base_url),
                },
            )
        }
    };
    checks.push(daemon_check);

    // 2. Listen port status.
    checks.push(check_port(&endpoint.base_url, daemon_up));

    // 3. Bearer token availability, file mode, and live auth check.
    let (authed, token_check) = check_token(home, endpoint, &client, daemon_up).await;
    checks.push(token_check);

    // 4. Provider API key configuration.
    checks.push(check_provider_key(home, &client, authed).await);

    // 5. SQLite database integrity and accessibility.
    checks.push(check_database(home, &client, daemon_up, authed).await);

    // 6. OS sandbox for shell commands. Unavailable is a warning, not a failure.
    checks.push(check_sandbox(home, &client, authed).await);

    DoctorReport { checks }
}

async fn check_sandbox(home: &Path, client: &HttpSseTransport, authed: bool) -> DoctorCheck {
    let prefs = if authed {
        client.owner_config().await.map(|config| config.sandbox).unwrap_or_else(|_| local_sandbox_prefs(home))
    } else {
        local_sandbox_prefs(home)
    };
    if !prefs.enabled {
        return DoctorCheck { name: "sandbox", status: CheckStatus::Warn, detail: "sandbox is off".into() };
    }
    let Some(helper) = kith_sandbox::discover_helper() else {
        return DoctorCheck {
            name: "sandbox",
            status: CheckStatus::Warn,
            detail: "sandbox is on, but the helper binary was not found; commands run without an OS sandbox".into(),
        };
    };
    match kith_sandbox::probe_helper(&helper) {
        Ok(backend) => DoctorCheck {
            name: "sandbox",
            status: CheckStatus::Ok,
            detail: format!("sandbox is on ({})", sandbox_backend_name(backend)),
        },
        Err(err) => DoctorCheck {
            name: "sandbox",
            status: CheckStatus::Warn,
            detail: format!(
                "sandbox is on, but the platform mechanism is unavailable ({err}); commands run without an OS sandbox"
            ),
        },
    }
}

fn local_sandbox_prefs(home: &Path) -> kith_protocol::owner::SandboxPrefs {
    fs::read_to_string(home.join("config.toml"))
        .ok()
        .and_then(|text| toml::from_str::<kith_protocol::owner::OwnerConfig>(&text).ok())
        .map(|config| config.sandbox)
        .unwrap_or_default()
}

fn sandbox_backend_name(backend: kith_sandbox::BackendChoice) -> &'static str {
    match backend {
        kith_sandbox::BackendChoice::Auto => "auto",
        kith_sandbox::BackendChoice::Landlock => "landlock",
        kith_sandbox::BackendChoice::Bubblewrap => "bubblewrap",
        kith_sandbox::BackendChoice::Seatbelt => "seatbelt",
        kith_sandbox::BackendChoice::RestrictedToken => "restricted-token",
    }
}

fn read_pid_hint(home: &Path) -> String {
    let pid_path = kith_paths::data(home).join(kith_paths::PID);
    match fs::read_to_string(&pid_path).ok().and_then(|s| s.trim().parse::<u32>().ok()) {
        Some(pid) => format!("; pid file {} references pid {pid}", pid_path.display()),
        None => String::new(),
    }
}

fn parse_host_port(base_url: &str) -> Option<String> {
    let stripped = base_url.strip_prefix("http://").or_else(|| base_url.strip_prefix("https://"))?;
    let authority = stripped.split('/').next()?;
    if authority.is_empty() {
        return None;
    }
    if authority.contains(':') && (!authority.starts_with('[') || authority.contains("]:")) {
        Some(authority.to_owned())
    } else if base_url.starts_with("https://") {
        Some(format!("{authority}:443"))
    } else {
        Some(format!("{authority}:80"))
    }
}

fn check_port(base_url: &str, daemon_up: bool) -> DoctorCheck {
    let Some(addr) = parse_host_port(base_url) else {
        return DoctorCheck {
            name: "port",
            status: CheckStatus::Fail,
            detail: format!("invalid kithd URL `{base_url}`"),
        };
    };
    if daemon_up {
        return DoctorCheck { name: "port", status: CheckStatus::Ok, detail: format!("{addr} serving kithd") };
    }
    let resolved = addr.to_socket_addrs().ok().and_then(|mut it| it.next());
    let Some(sock) = resolved else {
        return DoctorCheck { name: "port", status: CheckStatus::Warn, detail: format!("could not resolve `{addr}`") };
    };
    match TcpListener::bind(sock) {
        Ok(listener) => {
            drop(listener);
            DoctorCheck {
                name: "port",
                status: CheckStatus::Warn,
                detail: format!("{addr} is free (kithd is not running)"),
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::AddrInUse => DoctorCheck {
            name: "port",
            status: CheckStatus::Fail,
            detail: format!("{addr} is already in use by another process"),
        },
        Err(err) => {
            DoctorCheck { name: "port", status: CheckStatus::Warn, detail: format!("cannot bind {addr}: {err}") }
        }
    }
}

fn file_mode_too_open(path: &Path) -> Option<u32> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(path).ok()?.permissions().mode() & 0o777;
        (mode & 0o077 != 0).then_some(mode)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

async fn check_token(
    home: &Path,
    endpoint: &Endpoint,
    client: &HttpSseTransport,
    daemon_up: bool,
) -> (bool, DoctorCheck) {
    let token_path = home.join(kith_paths::TOKEN);
    if endpoint.token.as_deref().is_none_or(|t| t.trim().is_empty()) {
        return (
            false,
            DoctorCheck {
                name: "token",
                status: CheckStatus::Fail,
                detail: format!("missing bearer token (checked --token/KITH_TOKEN and {})", token_path.display()),
            },
        );
    }
    let perm_warn = file_mode_too_open(&token_path)
        .map(|mode| format!(" (warning: {} has mode {:04o}, expected 0600)", token_path.display(), mode));

    if daemon_up {
        match client.owner_config().await {
            Ok(_) => {
                let (status, detail) = match perm_warn {
                    Some(warn) => (CheckStatus::Warn, format!("accepted by kithd{warn}")),
                    None => (CheckStatus::Ok, "accepted by kithd".into()),
                };
                (true, DoctorCheck { name: "token", status, detail })
            }
            Err(ClientError::Unauthorized) => (
                false,
                DoctorCheck {
                    name: "token",
                    status: CheckStatus::Fail,
                    detail: "rejected by kithd (401 unauthorized)".into(),
                },
            ),
            Err(err) => (
                false,
                DoctorCheck {
                    name: "token",
                    status: CheckStatus::Warn,
                    detail: format!("could not verify token against kithd: {err}"),
                },
            ),
        }
    } else {
        let (status, detail) = match perm_warn {
            Some(warn) => (CheckStatus::Warn, format!("token present{warn}")),
            None => (CheckStatus::Ok, format!("token present ({})", token_path.display())),
        };
        (false, DoctorCheck { name: "token", status, detail })
    }
}

async fn check_provider_key(home: &Path, client: &HttpSseTransport, authed: bool) -> DoctorCheck {
    let keys_path = home.join(kith_paths::API_KEYS);
    let oauth_path = home.join(kith_paths::OPENAI);
    let mut perm_warns = Vec::new();
    for path in [&keys_path, &oauth_path] {
        if let Some(mode) = file_mode_too_open(path) {
            perm_warns.push(format!("{} has mode {:04o}, expected 0600", path.display(), mode));
        }
    }
    let perm_warn = (!perm_warns.is_empty()).then(|| format!(" (warning: {})", perm_warns.join("; ")));

    if authed {
        match client.provider_settings().await {
            Ok(settings) => {
                let configured: Vec<String> = settings
                    .providers
                    .iter()
                    .filter(|p| p.has_key || p.plan_account.is_some())
                    .map(|p| if p.plan_account.is_some() { format!("{} (ChatGPT)", p.id) } else { p.id.clone() })
                    .collect();
                if configured.is_empty() {
                    return DoctorCheck {
                        name: "provider_key",
                        status: CheckStatus::Fail,
                        detail: "no provider credentials configured; add an API key or sign in with ChatGPT".into(),
                    };
                }
                let default_spec = settings.default.as_deref().unwrap_or("none");
                let (status, suffix) = match perm_warn {
                    Some(warn) => (CheckStatus::Warn, warn),
                    None => (CheckStatus::Ok, String::new()),
                };
                return DoctorCheck {
                    name: "provider_key",
                    status,
                    detail: format!(
                        "default={default_spec}; credentials present for [{}]{suffix}",
                        configured.join(", ")
                    ),
                };
            }
            Err(err) => {
                return DoctorCheck {
                    name: "provider_key",
                    status: CheckStatus::Warn,
                    detail: format!("could not query /v1/providers: {err}"),
                };
            }
        }
    }

    // Offline fallback: check well-known env vars, `<home>/credentials/api-keys.toml`, and `<home>/credentials/oauth/openai.json`.
    let mut found = Vec::new();
    for env_name in ["DEEPSEEK_API_KEY", "ANTHROPIC_API_KEY", "OPENAI_API_KEY"] {
        if std::env::var(env_name).ok().is_some_and(|v| !v.trim().is_empty()) {
            found.push(env_name.to_owned());
        }
    }
    if let Ok(text) = fs::read_to_string(&keys_path)
        && let Ok(table) = toml::from_str::<toml::Table>(&text)
    {
        let entries = table.get("keys").and_then(toml::Value::as_table).unwrap_or(&table);
        for (k, v) in entries {
            if v.as_str().is_some_and(|s| !s.trim().is_empty()) && !found.contains(k) {
                found.push(format!("{k} (file)"));
            }
        }
    }
    if let Ok(text) = fs::read_to_string(&oauth_path)
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(&text)
        && value.get("tokens").is_some_and(serde_json::Value::is_object)
    {
        found.push("openai (ChatGPT)".into());
    }
    if found.is_empty() {
        DoctorCheck {
            name: "provider_key",
            status: CheckStatus::Fail,
            detail: format!(
                "no provider credentials found in env, {}, or {}",
                keys_path.display(),
                oauth_path.display()
            ),
        }
    } else {
        let (status, suffix) = match perm_warn {
            Some(warn) => (CheckStatus::Warn, warn),
            None => (CheckStatus::Ok, String::new()),
        };
        DoctorCheck {
            name: "provider_key",
            status,
            detail: format!("credentials present: [{}]{suffix}", found.join(", ")),
        }
    }
}

async fn check_database(home: &Path, client: &HttpSseTransport, daemon_up: bool, authed: bool) -> DoctorCheck {
    let db_path = kith_paths::data(home).join(kith_paths::DATABASE);
    if !db_path.exists() {
        return DoctorCheck {
            name: "database",
            status: if daemon_up { CheckStatus::Fail } else { CheckStatus::Warn },
            detail: format!("database file not found at {}", db_path.display()),
        };
    }

    let mut header = [0u8; 16];
    let size = match File::open(&db_path).and_then(|mut f| {
        let len = f.metadata()?.len();
        f.read_exact(&mut header)?;
        Ok(len)
    }) {
        Ok(len) => len,
        Err(err) => {
            return DoctorCheck {
                name: "database",
                status: CheckStatus::Fail,
                detail: format!("cannot read {}: {err}", db_path.display()),
            };
        }
    };
    if &header != SQLITE_HEADER {
        return DoctorCheck {
            name: "database",
            status: CheckStatus::Fail,
            detail: format!("{} is not a valid SQLite 3 database", db_path.display()),
        };
    }
    if let Err(err) = OpenOptions::new().read(true).write(true).open(&db_path) {
        return DoctorCheck {
            name: "database",
            status: CheckStatus::Fail,
            detail: format!("{} is not writable: {err}", db_path.display()),
        };
    }

    if authed {
        match client.list_projects().await {
            Ok(projects) => DoctorCheck {
                name: "database",
                status: CheckStatus::Ok,
                detail: format!("{} ({size} bytes, {} projects)", db_path.display(), projects.len()),
            },
            Err(err) => DoctorCheck {
                name: "database",
                status: CheckStatus::Fail,
                detail: format!("SQLite query via kithd failed: {err}"),
            },
        }
    } else {
        DoctorCheck {
            name: "database",
            status: CheckStatus::Ok,
            detail: format!("{} ({size} bytes, SQLite header valid)", db_path.display()),
        }
    }
}
