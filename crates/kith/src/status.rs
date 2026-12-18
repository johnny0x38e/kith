use kith::service::{ServiceStatus, inspect};
use kith_client::{Endpoint, HttpSseTransport};
use serde_json::json;
use std::io::IsTerminal as _;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;
use unicode_width::UnicodeWidthStr as _;

pub(super) fn text(locale: &str, key: &str) -> String {
    kith_i18n::I18n::global().t(locale, &format!("cli-info-{key}"))
}

pub(super) fn done(operation: &str, locale: &str) -> ExitCode {
    println!("{}", text(locale, operation));
    ExitCode::SUCCESS
}

pub(super) fn paint(value: &str, code: u8) -> String {
    if std::io::stdout().is_terminal()
        && std::env::var_os("NO_COLOR").is_none()
        && std::env::var("TERM").as_deref() != Ok("dumb")
    {
        format!("\x1b[{code}m{value}\x1b[0m")
    } else {
        value.to_owned()
    }
}

pub(super) fn row(locale: &str, key: &str, value: impl std::fmt::Display) {
    let label = text(locale, key);
    let spaces = " ".repeat(16usize.saturating_sub(label.width()));
    println!("  {}{spaces}  {value}", paint(&label, 90));
}

fn flag(locale: &str, enabled: bool) -> String {
    text(locale, if enabled { "yes" } else { "no" })
}

fn print_service(state: &ServiceStatus, locale: &str) {
    row(locale, "manager", state.manager);
    row(locale, "installed", flag(locale, state.installed));
    row(locale, "running", flag(locale, state.running));
    row(locale, "autostart", flag(locale, state.enabled));
    if let Some(pid) = state.pid {
        row(locale, "pid", pid);
    }
    row(locale, "definition", state.path.display());
    if !state.installed {
        println!("\n{}", text(locale, "install-hint"));
    }
}

pub(super) fn service(home: &Path, json: bool, locale: &str) -> anyhow::Result<ExitCode> {
    let state = inspect(home)?;
    if json {
        println!("{}", serde_json::to_string(&state)?);
    } else {
        println!("kithd\n");
        print_service(&state, locale);
    }
    Ok(if state.running { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

pub(super) async fn auth(client: &HttpSseTransport, locale: &str) -> ExitCode {
    match client.provider_settings().await {
        Ok(settings) => {
            let account = settings.providers.iter().find(|p| p.id == "openai").and_then(|p| p.plan_account.as_deref());
            if let Some(account) = account {
                println!("ChatGPT  {}  {account}", text(locale, "signed-in"));
            } else {
                println!("ChatGPT  {}", text(locale, "signed-out"));
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{}", kith::localize_client_error(locale, &error));
            ExitCode::FAILURE
        }
    }
}

pub(super) async fn show(home: &Path, endpoint: &Endpoint, json: bool, locale: &str) -> ExitCode {
    let client = HttpSseTransport::new(endpoint.clone());
    let local = client.is_local();
    let version = tokio::time::timeout(Duration::from_secs(4), client.version()).await.ok().and_then(Result::ok);
    let reachable = version.is_some();
    let (providers, config) = if reachable {
        tokio::join!(
            tokio::time::timeout(Duration::from_secs(4), client.provider_settings()),
            tokio::time::timeout(Duration::from_secs(4), client.owner_config())
        )
    } else {
        return offline(home, endpoint, local, json, locale);
    };
    let providers = providers.ok().and_then(Result::ok);
    let config = config.ok().and_then(Result::ok);
    let selected = providers.as_ref().and_then(|p| p.providers.iter().find(|p| p.selected));
    let provider = selected.map(|p| p.id.as_str());
    let model =
        providers.as_ref().and_then(|p| p.default.as_deref()).or_else(|| selected.map(|p| p.current_model.as_str()));
    let auth = selected.map(|p| {
        if p.plan_account.is_some() {
            "ChatGPT OAuth"
        } else if p.has_key {
            "API key"
        } else {
            "—"
        }
    });
    let sandbox = config.as_ref().map(|c| c.sandbox.enabled);
    let permission = config.as_ref().map(|c| c.permissions.mode);
    let service = local.then(|| inspect(home).ok()).flatten();
    let pid = local.then(|| kith::daemon::read_pid(home)).flatten().filter(|&pid| kith::daemon::is_pid_alive(pid));
    let manager = match (&service, pid) {
        (Some(s), Some(p)) if s.running && s.pid == Some(p) => Some(s.manager),
        (Some(s), Some(_)) if !s.running => Some("standalone"),
        _ => None,
    };
    let data = kith_paths::data(home);
    let db_size = data.join(kith_paths::DATABASE).metadata().ok().map(|m| m.len());
    let daemon = version.as_ref().map(|v| v.version.as_str());
    let uptime = version.as_ref().and_then(|v| v.uptime_seconds);
    let url = HttpSseTransport::server_origin(&endpoint.base_url).unwrap_or_else(|| "—".into());
    if json {
        println!(
            "{}",
            json!({
                "cli_version":env!("CARGO_PKG_VERSION"), "reachable":true, "endpoint":url,
                "version":daemon, "uptime_seconds":uptime, "local_pid":pid, "managed_by":manager, "service":service,
                "provider":provider, "model":model, "authentication":auth, "sandbox_enabled":sandbox,
                "permission":permission, "local_storage":{"home":home,"data":data,"database_bytes":db_size}
            })
        );
    } else {
        println!("Kith {}\n\nkithd", env!("CARGO_PKG_VERSION"));
        row(locale, "endpoint", url);
        row(locale, "status", paint(&text(locale, "reachable"), 32));
        row(locale, "version", daemon.unwrap_or("—"));
        if let Some(seconds) = uptime {
            row(locale, "uptime", format!("{}h {}m {}s", seconds / 3600, seconds / 60 % 60, seconds % 60));
        }
        if let Some(pid) = pid {
            row(locale, "local-pid", pid);
        }
        if local {
            row(
                locale,
                "manager",
                if manager == Some("standalone") {
                    text(locale, "standalone")
                } else {
                    manager.unwrap_or("—").to_owned()
                },
            );
            row(locale, "autostart", service.map_or_else(|| "—".into(), |s| flag(locale, s.enabled)));
        }
        println!("\n{}", text(locale, "configuration"));
        row(locale, "provider", provider.unwrap_or("—"));
        row(locale, "model", model.unwrap_or("—"));
        row(locale, "auth", auth.unwrap_or("—"));
        row(locale, "sandbox", sandbox.map_or_else(|| "—".into(), |s| flag(locale, s)));
        row(locale, "permission", permission.map_or_else(|| "—".into(), |m| format!("{m:?}")));
        if config.is_none() || providers.is_none() {
            println!("  {}", text(locale, "config-unavailable"));
        }
        println!("\n{}", text(locale, "storage"));
        row(locale, "home", home.display());
        row(locale, "data", data.display());
        if let Some(size) = db_size {
            row(locale, "database", format!("{:.1} MiB", size as f64 / 1_048_576.));
        }
    }
    ExitCode::SUCCESS
}

fn offline(home: &Path, endpoint: &Endpoint, local: bool, json: bool, locale: &str) -> ExitCode {
    let service = local.then(|| inspect(home).ok()).flatten();
    let url = HttpSseTransport::server_origin(&endpoint.base_url).unwrap_or_else(|| "—".into());
    if json {
        println!(
            "{}",
            json!({"cli_version":env!("CARGO_PKG_VERSION"),"reachable":false,"endpoint":url,"service":service})
        );
    } else {
        println!("Kith {}\n", env!("CARGO_PKG_VERSION"));
        row(locale, "endpoint", url);
        row(locale, "status", paint(&text(locale, "unreachable"), 31));
        if let Some(state) = service {
            print_service(&state, locale);
        }
        println!("\n{}", text(locale, "doctor-hint"));
    }
    ExitCode::FAILURE
}
