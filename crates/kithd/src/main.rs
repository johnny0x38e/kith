//! kithd: the long-running Kith service.
//!
//! Planned routes (docs §2.3):
//!   POST /v1/sessions                         create session
//!   POST /v1/sessions/{id}/messages           send user message (starts a turn)
//!   GET  /v1/sessions/{id}/events             SSE, resumable via Last-Event-ID = seq
//!   POST /v1/sessions/{id}/permissions/{pid}  answer an approval prompt
//!   POST /v1/sessions/{id}/interrupt
//!   /v1/plugins/*, /v1/memory/*, /v1/admin/*

use kithd::auth::{AuthConfig, DEFAULT_LISTEN_ADDR, ListenConfig, ensure_personal_principal, load_or_create_token};
use kithd::routes::{AppState, api_router_with_web};
use kithd::session::{SessionManager, SessionManagerConfig};
use kithd::{PidFileGuard, load_provider_registry, open_and_reconcile_store};
use std::net::SocketAddr;
use std::path::PathBuf;

fn default_home() -> PathBuf {
    if let Ok(p) = std::env::var("KITH_HOME")
        && !p.trim().is_empty()
    {
        return PathBuf::from(p);
    }
    if let Ok(h) = std::env::var("HOME")
        && !h.trim().is_empty()
    {
        return PathBuf::from(h).join(".kith");
    }
    if let Ok(h) = std::env::var("USERPROFILE")
        && !h.trim().is_empty()
    {
        return PathBuf::from(h).join(".kith");
    }
    PathBuf::from(".kith")
}

#[derive(Default)]
struct CliOverrides {
    home: Option<PathBuf>,
    listen: Option<String>,
    web_dir: Option<PathBuf>,
}

fn parse_cli_args<I: IntoIterator<Item = String>>(args: I) -> anyhow::Result<CliOverrides> {
    let mut out = CliOverrides::default();
    let mut iter = args.into_iter().skip(1);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--home" => {
                let val = iter.next().ok_or_else(|| anyhow::anyhow!("--home requires a directory path"))?;
                out.home = Some(PathBuf::from(val));
            }
            "--web-dir" => {
                let val = iter.next().ok_or_else(|| anyhow::anyhow!("--web-dir requires a directory path"))?;
                out.web_dir = Some(PathBuf::from(val));
            }
            "--listen" => {
                let val = iter.next().ok_or_else(|| anyhow::anyhow!("--listen requires a host:port address"))?;
                out.listen = Some(val);
            }
            other => {
                if let Some(val) = other.strip_prefix("--home=") {
                    out.home = Some(PathBuf::from(val));
                } else if let Some(val) = other.strip_prefix("--web-dir=") {
                    out.web_dir = Some(PathBuf::from(val));
                } else if let Some(val) = other.strip_prefix("--listen=") {
                    out.listen = Some(val.to_owned());
                } else {
                    return Err(anyhow::anyhow!("unknown argument `{other}`"));
                }
            }
        }
    }
    Ok(out)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).init();
    let cli = parse_cli_args(std::env::args())?;
    let home = cli.home.unwrap_or_else(default_home);
    let store = open_and_reconcile_store(&home)?;
    let principal = store.call(ensure_personal_principal).await?;
    let token = load_or_create_token(&home)?;
    let providers = load_provider_registry(&home)?;

    tracing::info!(
        default_model = %providers.default_spec(),
        providers = ?providers.provider_ids(),
        "loaded provider registry"
    );

    // Loopback only by default; remote exposure requires explicit opt-in + TLS/reverse proxy + auth.
    let addr: SocketAddr = cli
        .listen
        .or_else(|| std::env::var("KITHD_LISTEN").ok())
        .unwrap_or_else(|| DEFAULT_LISTEN_ADDR.into())
        .parse()?;
    let allow_remote = matches!(std::env::var("KITHD_ALLOW_REMOTE").as_deref(), Ok("1" | "true" | "yes"));
    ListenConfig { addr, allow_remote }.validate().map_err(anyhow::Error::msg)?;

    let mut session_cfg = SessionManagerConfig::with_providers(providers);
    session_cfg.data_layout = Some(kith_store::layout::DataLayout::new(&home));
    let sessions = SessionManager::new(store, session_cfg);
    let web_dir =
        cli.web_dir.or_else(|| std::env::var_os("KITH_WEB_DIR").map(PathBuf::from)).unwrap_or_else(|| home.join("web"));
    let mut auth = AuthConfig::local(token, principal);
    let origins = std::env::var("KITHD_CORS_ORIGINS").unwrap_or_default();
    let origins = origins.split(',').map(str::trim).filter(|value| !value.is_empty()).map(str::to_owned).collect();
    auth.set_allowed_origins(origins).map_err(anyhow::Error::msg)?;
    let app = api_router_with_web(AppState::new(sessions), auth, web_dir);

    let listener = tokio::net::TcpListener::bind(addr).await?;
    let _pid_guard = PidFileGuard::acquire(&home)?;
    tracing::info!(%addr, pid = std::process::id(), "kithd listening");
    axum::serve(listener, app).with_graceful_shutdown(shutdown()).await?;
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
    use kith_protocol::ids::{ProfileId, SessionId, ToolCallId, UserId, WorkspaceId};
    use kith_protocol::model::{Principal, Role, WorkspaceKind};
    use kith_protocol::permission::{PermissionMode, Risk};
    use kith_protocol::profile::{TEMPLATE_DAILY, template_by_id};
    use kith_store::{SessionStatus, Store, layout::DataLayout};

    #[test]
    fn parse_cli_args_accepts_home_and_listen_flags() {
        let parsed = parse_cli_args([
            "kithd".into(),
            "--home".into(),
            "/tmp/kith-home".into(),
            "--listen=127.0.0.1:7999".into(),
            "--web-dir".into(),
            "/tmp/kith-web".into(),
        ])
        .unwrap();
        assert_eq!(parsed.home, Some(PathBuf::from("/tmp/kith-home")));
        assert_eq!(parsed.listen.as_deref(), Some("127.0.0.1:7999"));
        assert_eq!(parsed.web_dir, Some(PathBuf::from("/tmp/kith-web")));

        assert!(parse_cli_args(["kithd".into(), "--bogus".into()]).is_err());
        assert!(parse_cli_args(["kithd".into(), "--home".into()]).is_err());
        assert!(parse_cli_args(["kithd".into(), "--web-dir".into()]).is_err());
    }

    #[tokio::test]
    async fn startup_reconciles_interrupted_sessions_and_abandoned_tool_calls() {
        let dir = tempfile::tempdir().unwrap();
        let layout = DataLayout::new(dir.path());
        let ws = WorkspaceId::new("w1");
        let uid = UserId::new("u1");
        let pid = ProfileId::new("p1");

        // Seed a DB with sessions and an unfinished tool call before kithd starts.
        let p = {
            let store = Store::open(layout.db_path()).unwrap();
            store.create_workspace_with_admin(&ws, WorkspaceKind::Personal, "Me", "en", &uid, "Me", 100).unwrap();
            let boot = Principal {
                workspace_id: ws.clone(),
                user_id: uid.clone(),
                profile_id: ProfileId::new("boot"),
                role: Role::Admin,
            };
            store.create_profile(&boot, &uid, &pid, "daily", &template_by_id(TEMPLATE_DAILY).unwrap(), 100).unwrap();
            let p = store.principal(&ws, &uid, &pid).unwrap();
            for (sid, status) in [
                ("s-idle", SessionStatus::Idle),
                ("s-run", SessionStatus::Running),
                ("s-wait", SessionStatus::WaitingPermission),
                ("s-err", SessionStatus::Error),
            ] {
                let id = SessionId::new(sid);
                store.create_session(&p, &id, None, None, PermissionMode::Manual, None, None, 100).unwrap();
                store.set_session_status(&id, status, 100).unwrap();
            }
            store
                .begin_tool_call(
                    &p,
                    &ToolCallRecord {
                        id: "tc-orphan".into(),
                        workspace_id: ws.clone(),
                        user_id: uid.clone(),
                        profile_id: pid.clone(),
                        session_id: SessionId::new("s-run"),
                        subagent: None,
                        tool_call_id: ToolCallId::new("c1"),
                        tool: "bash".into(),
                        action: "bash.exec".into(),
                        resource: "sleep 60".into(),
                        risk: Risk::Exec,
                        summary: "Run: sleep 60".into(),
                        decision: AuditDecision::Allow,
                        decided_by: ResolvedBy::Human,
                        started_at: 100,
                        status: ToolCallStatus::Started,
                        finished_at: None,
                        output_summary: None,
                    },
                )
                .unwrap();
            p
        };

        let handle = open_and_reconcile_store(dir.path()).unwrap();
        let p_c = p.clone();
        let (statuses, calls) = handle
            .call(move |s| {
                let statuses = [
                    s.get_session(&p_c, &SessionId::new("s-idle"))?.status,
                    s.get_session(&p_c, &SessionId::new("s-run"))?.status,
                    s.get_session(&p_c, &SessionId::new("s-wait"))?.status,
                    s.get_session(&p_c, &SessionId::new("s-err"))?.status,
                ];
                let calls = s.list_tool_calls(&p_c, None, 10)?;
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
