//! kithd: the long-running Kith service.
//!
//! Planned routes (docs §2.3):
//!   POST /v1/sessions                         create session
//!   POST /v1/sessions/{id}/messages           send user message (starts a turn)
//!   GET  /v1/sessions/{id}/events             SSE, resumable via Last-Event-ID = seq
//!   POST /v1/sessions/{id}/permissions/{pid}  answer an approval prompt
//!   POST /v1/sessions/{id}/interrupt
//!   /v1/plugins/*, /v1/memory/*, /v1/admin/*

use kithd::auth::{
    AuthConfig, DEFAULT_LISTEN_ADDR, ListenConfig, load_or_create_token, normalize_allowed_host, resolve_tls_paths,
};
use kithd::routes::{AppState, api_router_with_web};
use kithd::session::{SessionManager, SessionManagerConfig};
use kithd::{PidFileGuard, load_provider_registry, open_and_reconcile_store};
use std::ffi::OsStr;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};

fn packaged_web_dir_for(exe: &Path) -> Option<PathBuf> {
    let bin = exe.parent()?;
    if bin.ends_with("Contents/MacOS") {
        let dir = bin.parent()?.join("Resources/web");
        return dir.join("index.html").is_file().then_some(dir);
    }
    let sibling = bin.join("web");
    if sibling.join("index.html").is_file() {
        return Some(sibling);
    }
    if bin.file_name() == Some(OsStr::new("bin")) {
        let fhs = bin.parent()?.join("share/kith/web");
        if fhs.join("index.html").is_file() {
            return Some(fhs);
        }
    }
    None
}

fn packaged_web_dir() -> Option<PathBuf> {
    packaged_web_dir_for(&std::env::current_exe().ok()?)
}

/// Find the Web assets in a source checkout so `just kithd` and `kith service run` work without
/// passing `--web-dir` once `just web-build` has populated `crates/kith-web/www`.
fn source_web_dir_from(start: &Path) -> Option<PathBuf> {
    start.ancestors().find_map(|dir| {
        let candidate = dir.join("crates/kith-web/www");
        candidate.join("index.html").is_file().then_some(candidate)
    })
}

fn source_web_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    let cwd = std::env::current_dir().ok();
    exe.as_deref()
        .and_then(Path::parent)
        .and_then(source_web_dir_from)
        .or_else(|| cwd.as_deref().and_then(source_web_dir_from))
}

#[derive(Default)]
struct CliOverrides {
    version: bool,
    home: Option<PathBuf>,
    data_home: Option<PathBuf>,
    listen: Option<String>,
    web_dir: Option<PathBuf>,
    allow_remote: bool,
    allow_insecure_http: bool,
    tls_cert: Option<PathBuf>,
    tls_key: Option<PathBuf>,
    allowed_hosts: Vec<String>,
}

fn parse_cli_args<I: IntoIterator<Item = String>>(args: I) -> anyhow::Result<CliOverrides> {
    let mut out = CliOverrides::default();
    let mut iter = args.into_iter().skip(1);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--version" | "-V" => {
                out.version = true;
            }
            "--home" => {
                let val = iter.next().ok_or_else(|| anyhow::anyhow!("--home requires a directory path"))?;
                out.home = Some(PathBuf::from(val));
            }
            "--data-home" => {
                let val = iter.next().ok_or_else(|| anyhow::anyhow!("--data-home requires a directory path"))?;
                out.data_home = Some(PathBuf::from(val));
            }
            "--web-dir" => {
                let val = iter.next().ok_or_else(|| anyhow::anyhow!("--web-dir requires a directory path"))?;
                out.web_dir = Some(PathBuf::from(val));
            }
            "--listen" => {
                let val = iter.next().ok_or_else(|| anyhow::anyhow!("--listen requires a host:port address"))?;
                out.listen = Some(val);
            }
            "--allow-remote" => {
                out.allow_remote = true;
            }
            "--allow-insecure-http" => {
                out.allow_insecure_http = true;
            }
            "--tls-cert" => {
                let val = iter.next().ok_or_else(|| anyhow::anyhow!("--tls-cert requires a PEM file path"))?;
                out.tls_cert = Some(PathBuf::from(val));
            }
            "--tls-key" => {
                let val = iter.next().ok_or_else(|| anyhow::anyhow!("--tls-key requires a PEM file path"))?;
                out.tls_key = Some(PathBuf::from(val));
            }
            "--allowed-hosts" => {
                let val = iter.next().ok_or_else(|| anyhow::anyhow!("--allowed-hosts requires hostnames"))?;
                out.allowed_hosts.extend(val.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned));
            }
            other => {
                if let Some(val) = other.strip_prefix("--home=") {
                    out.home = Some(PathBuf::from(val));
                } else if let Some(val) = other.strip_prefix("--data-home=") {
                    out.data_home = Some(PathBuf::from(val));
                } else if let Some(val) = other.strip_prefix("--web-dir=") {
                    out.web_dir = Some(PathBuf::from(val));
                } else if let Some(val) = other.strip_prefix("--listen=") {
                    out.listen = Some(val.to_owned());
                } else if let Some(val) = other.strip_prefix("--tls-cert=") {
                    out.tls_cert = Some(PathBuf::from(val));
                } else if let Some(val) = other.strip_prefix("--tls-key=") {
                    out.tls_key = Some(PathBuf::from(val));
                } else if let Some(val) = other.strip_prefix("--allowed-hosts=") {
                    out.allowed_hosts
                        .extend(val.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned));
                } else {
                    return Err(anyhow::anyhow!("unknown argument `{other}`"));
                }
            }
        }
    }
    Ok(out)
}

fn main() -> anyhow::Result<()> {
    if kith_sandbox::args_request_helper() {
        std::process::exit(kith_sandbox::run_helper());
    }
    // Capture the local UTC offset before starting Tokio worker threads.
    kithd::logging::capture_local_offset();
    if std::env::args().nth(1).as_deref() == Some(kithd::plugins::MCP_HTTP_BRIDGE_ARG) {
        return tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?
            .block_on(kithd::plugins::run_mcp_http_bridge());
    }
    let cli = parse_cli_args(std::env::args())?;
    if cli.version {
        println!("kithd {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let home = kith_paths::init(cli.home.clone(), cli.data_home.clone()).home.clone();
    if let Err(err) = kithd::logging::init(&home) {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
            .with_timer(kithd::logging::LocalTime::current())
            .with_writer(kithd::RedactingMakeWriter::new(std::io::stderr))
            .try_init();
        tracing::warn!(%err, "failed to initialize rotating log file; logging to stderr only");
    }
    tokio::runtime::Builder::new_multi_thread().enable_all().build()?.block_on(run_server(cli, home))
}

async fn run_server(cli: CliOverrides, home: PathBuf) -> anyhow::Result<()> {
    let store = open_and_reconcile_store(&home)?;
    let token = load_or_create_token(&home)?;
    let providers = load_provider_registry(&home)?;

    tracing::info!(
        default_model = %providers.default_spec(),
        providers = ?providers.provider_ids(),
        "loaded provider registry"
    );

    // Loopback only by default; remote exposure requires explicit opt-in, authentication, and TLS
    // (explicit paths or `<home>/tls/{cert,key}.pem`) unless plaintext HTTP is explicitly allowed.
    let allow_remote =
        cli.allow_remote || matches!(std::env::var("KITHD_ALLOW_REMOTE").as_deref(), Ok("1" | "true" | "yes"));
    let allow_insecure_http = cli.allow_insecure_http
        || matches!(std::env::var("KITHD_ALLOW_INSECURE_HTTP").as_deref(), Ok("1" | "true" | "yes"));
    let requested: SocketAddr = cli
        .listen
        .or_else(|| std::env::var("KITHD_LISTEN").ok())
        .unwrap_or_else(|| DEFAULT_LISTEN_ADDR.into())
        .parse()?;
    let port = requested.port();
    let loopback = SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, port));
    let tls_cert = cli.tls_cert.or_else(|| std::env::var_os("KITHD_TLS_CERT").map(PathBuf::from));
    let tls_key = cli.tls_key.or_else(|| std::env::var_os("KITHD_TLS_KEY").map(PathBuf::from));
    let tls = resolve_tls_paths(&home, tls_cert.clone(), tls_key.clone(), allow_remote && !allow_insecure_http)
        .map_err(anyhow::Error::msg)?;
    let has_auth = !token.trim().is_empty();
    ListenConfig { addr: loopback, allow_remote: false, tls: None, allow_insecure_http: false, has_auth }
        .validate()
        .map_err(anyhow::Error::msg)?;
    if allow_remote {
        ListenConfig {
            addr: SocketAddr::from((std::net::Ipv4Addr::UNSPECIFIED, port)),
            allow_remote: true,
            tls: tls.clone(),
            allow_insecure_http,
            has_auth,
        }
        .validate()
        .map_err(anyhow::Error::msg)?;
    }

    let mut session_cfg = SessionManagerConfig::with_providers(providers);
    session_cfg.data_layout = Some(kith_store::layout::DataLayout::new(&home));
    session_cfg.user_home = kith_paths::user_home();
    let sessions = SessionManager::new(store.clone(), session_cfg);
    let web_dir = cli
        .web_dir
        .or_else(|| std::env::var_os("KITH_WEB_DIR").map(PathBuf::from))
        .or_else(packaged_web_dir)
        .or_else(source_web_dir)
        .unwrap_or_else(|| kith_paths::data(&home).join("web"));
    let mut auth = AuthConfig::with_store(token, store);
    auth.set_allow_ip_hosts(false);
    let mut allowed_hosts = Vec::new();
    for raw in cli
        .allowed_hosts
        .into_iter()
        .chain(std::env::var("KITHD_ALLOWED_HOSTS").unwrap_or_default().split(',').map(str::to_owned))
    {
        if let Some(host) = normalize_allowed_host(&raw)
            && !allowed_hosts.contains(&host)
        {
            allowed_hosts.push(host);
        }
    }
    let origins: Vec<String> = std::env::var("KITHD_CORS_ORIGINS")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect();
    if !requested.ip().is_loopback() && !requested.ip().is_unspecified() {
        let host = match requested.ip() {
            IpAddr::V6(ip) => format!("[{ip}]"),
            IpAddr::V4(ip) => ip.to_string(),
        };
        if !allowed_hosts.iter().any(|value| value.eq_ignore_ascii_case(&host)) {
            allowed_hosts.push(host);
        }
    }
    auth.allowed_hosts = allowed_hosts;
    auth.set_allowed_origins(origins).map_err(anyhow::Error::msg)?;
    let state = AppState::new(sessions.clone());
    let app = api_router_with_web(state.clone(), auth.clone(), web_dir);
    let remote = kithd::listen::RemoteAccess::new(kithd::listen::RemoteAccessConfig {
        home: home.clone(),
        port,
        loopback_url: format!("http://{loopback}"),
        app: app.clone(),
        auth,
        tls_cert,
        tls_key,
        cli_locked: false,
    });
    let _ = state.remote.set(remote.clone());
    remote.start_if_requested(allow_remote, allow_insecure_http).await.map_err(anyhow::Error::msg)?;
    let listener = tokio::net::TcpListener::bind(loopback).await?;
    let tailscale = remote.clone();
    tokio::spawn(async move {
        tailscale.refresh_tailscale().await;
    });
    let _pid_guard = PidFileGuard::acquire(&home)?;
    tracing::info!(%loopback, pid = std::process::id(), tls = false, "kithd listening");
    let serve_res = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(shutdown())
        .await;
    remote.shutdown().await;
    sessions.plugins().shutdown().await;
    serve_res?;
    Ok(())
}

async fn shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut sigterm) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = sigterm.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::audit::{AuditDecision, ToolCallRecord, ToolCallStatus};
    use kith_protocol::event::ResolvedBy;
    use kith_protocol::ids::{ProjectId, SessionId, ToolCallId};
    use kith_protocol::permission::Risk;
    use kith_store::audit_repo::AuditRepository;
    use kith_store::session_repo::SessionRepository;
    use kith_store::{SessionStatus, Store, layout::DataLayout};

    #[test]
    fn packaged_web_dir_resolves_bundle_sibling_and_fhs_layouts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();

        let mac_bin = root.join("Kith.app/Contents/MacOS");
        let mac_web = root.join("Kith.app/Contents/Resources/web");
        std::fs::create_dir_all(&mac_bin).unwrap();
        std::fs::create_dir_all(&mac_web).unwrap();
        std::fs::write(mac_web.join("index.html"), "<!doctype html>").unwrap();
        assert_eq!(packaged_web_dir_for(&mac_bin.join("kithd")), Some(mac_web));

        let portable_bin = root.join("portable");
        let portable_web = portable_bin.join("web");
        std::fs::create_dir_all(&portable_web).unwrap();
        std::fs::write(portable_web.join("index.html"), "<!doctype html>").unwrap();
        assert_eq!(packaged_web_dir_for(&portable_bin.join("kithd")), Some(portable_web));

        let fhs_bin = root.join("usr/bin");
        let fhs_web = root.join("usr/share/kith/web");
        std::fs::create_dir_all(&fhs_bin).unwrap();
        std::fs::create_dir_all(&fhs_web).unwrap();
        std::fs::write(fhs_web.join("index.html"), "<!doctype html>").unwrap();
        assert_eq!(packaged_web_dir_for(&fhs_bin.join("kithd")), Some(fhs_web));

        assert_eq!(packaged_web_dir_for(&root.join("empty/kithd")), None);
    }

    #[test]
    fn source_web_dir_is_found_from_target_build_directories() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let web = root.join("crates/kith-web/www");
        let bin_dir = root.join("target/debug");
        std::fs::create_dir_all(&bin_dir).unwrap();
        std::fs::create_dir_all(&web).unwrap();
        std::fs::write(web.join("index.html"), "<!doctype html>").unwrap();
        assert_eq!(source_web_dir_from(&bin_dir), Some(web.clone()));
        assert_eq!(source_web_dir_from(&bin_dir.join("nested")), Some(web));
        let outside = tempfile::tempdir().unwrap();
        assert_eq!(source_web_dir_from(outside.path()), None);
    }

    #[test]
    fn parse_cli_args_accepts_home_and_listen_flags() {
        let parsed = parse_cli_args([
            "kithd".into(),
            "--home".into(),
            "/tmp/kith-home".into(),
            "--data-home=/tmp/kith data".into(),
            "--listen=127.0.0.1:7999".into(),
            "--web-dir".into(),
            "/tmp/kith-web".into(),
            "--allow-remote".into(),
            "--allow-insecure-http".into(),
            "--tls-cert=/tmp/cert.pem".into(),
            "--tls-key".into(),
            "/tmp/key.pem".into(),
            "--allowed-hosts=kith.example.com,dev.example.com".into(),
        ])
        .unwrap();
        assert_eq!(parsed.home, Some(PathBuf::from("/tmp/kith-home")));
        assert_eq!(parsed.data_home, Some(PathBuf::from("/tmp/kith data")));
        assert_eq!(parsed.listen.as_deref(), Some("127.0.0.1:7999"));
        assert_eq!(parsed.web_dir, Some(PathBuf::from("/tmp/kith-web")));
        assert!(parsed.allow_remote);
        assert!(parsed.allow_insecure_http);
        assert_eq!(parsed.tls_cert, Some(PathBuf::from("/tmp/cert.pem")));
        assert_eq!(parsed.tls_key, Some(PathBuf::from("/tmp/key.pem")));
        assert_eq!(parsed.allowed_hosts, vec!["kith.example.com", "dev.example.com"]);

        assert!(parse_cli_args(["kithd".into(), "--version".into()]).unwrap().version);
        assert!(parse_cli_args(["kithd".into(), "-V".into()]).unwrap().version);
        assert!(parse_cli_args(["kithd".into(), "--bogus".into()]).is_err());
        assert!(parse_cli_args(["kithd".into(), "--home".into()]).is_err());
        assert!(parse_cli_args(["kithd".into(), "--web-dir".into()]).is_err());
    }

    #[tokio::test]
    async fn startup_reconciles_interrupted_sessions_and_abandoned_tool_calls() {
        let dir = tempfile::tempdir().unwrap();
        let layout = DataLayout::new(dir.path());
        kith_paths::ensure_parent(&layout.db_path()).unwrap();
        let conn = rusqlite::Connection::open(layout.db_path()).unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        conn.execute_batch(include_str!("../../kith-store/migrations/0001_init.sql")).unwrap();
        conn.execute_batch("INSERT INTO schema_migrations(version,applied_at) VALUES ('0001_init',0); INSERT INTO projects(id,root_path,name,created_at,last_used_at) VALUES ('p','/repo','repo',0,0); INSERT INTO sessions(id,project_id,status,created_at,updated_at) VALUES ('s-idle','p','idle',0,0),('s-run','p','running',0,0),('s-wait','p','waiting_permission',0,0),('s-err','p','error',0,0);").unwrap();
        let store = Store { conn };
        AuditRepository::new(&store.conn)
            .begin(&ToolCallRecord {
                id: "tc-orphan".into(),
                project_id: Some(ProjectId::new("p")),
                session_id: SessionId::new("s-run"),
                subagent: None,
                tool_call_id: ToolCallId::new("c1"),
                tool: "shell".into(),
                action: "shell.exec".into(),
                resource: "sleep 60".into(),
                risk: Risk::Exec,
                summary: "Run: sleep 60".into(),
                decision: AuditDecision::Allow,
                decided_by: ResolvedBy::Human,
                started_at: 100,
                status: ToolCallStatus::Started,
                finished_at: None,
                output_summary: None,
            })
            .unwrap();
        drop(store);
        let handle = open_and_reconcile_store(dir.path()).unwrap();
        let (statuses, calls) = handle
            .call(move |s| {
                let sessions = SessionRepository::new(&s.conn);
                let statuses = ["s-idle", "s-run", "s-wait", "s-err"]
                    .map(|id| sessions.get(&SessionId::new(id)).unwrap().unwrap().status);
                let calls = AuditRepository::new(&s.conn).list_session(&SessionId::new("s-run"), 10)?;
                Ok((statuses, calls))
            })
            .await
            .unwrap();
        assert_eq!(
            statuses,
            [SessionStatus::Idle, SessionStatus::Interrupted, SessionStatus::Interrupted, SessionStatus::Error]
        );
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].id, "tc-orphan");
        assert_eq!(calls[0].status, ToolCallStatus::Abandoned);
        assert!(calls[0].finished_at.is_some());
    }
}
