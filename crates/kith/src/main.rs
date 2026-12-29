//! kith: CLI front end for `kithd`.

mod device;
mod help;
mod status;

use clap::{Args, Subcommand, ValueEnum};
use device::DeviceCmd;
use kith::{resolve_cli_locale, resolve_token};
use kith_client::{Endpoint, HttpSseTransport};
use kith_protocol::ids::{ProjectId, SessionId};
use kith_protocol::permission::PermissionMode;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliMode {
    Ask,
    Auto,
    #[value(name = "beast")]
    Beast,
}

impl From<CliMode> for PermissionMode {
    fn from(m: CliMode) -> Self {
        match m {
            CliMode::Ask => PermissionMode::Ask,
            CliMode::Auto => PermissionMode::Auto,
            CliMode::Beast => PermissionMode::Beast,
        }
    }
}

#[derive(clap::Parser)]
#[command(
    name = "kith",
    version,
    about = "Run coding tasks, manage sessions and connect to kithd",
    arg_required_else_help = true
)]
struct Cli {
    /// kithd base URL.
    #[arg(long, global = true, hide_env_values = true, env = "KITH_URL", default_value = "http://127.0.0.1:9495")]
    url: String,
    /// Bearer token (defaults to reading `$KITH_HOME/credentials/token`).
    #[arg(long, global = true, hide_env_values = true, env = "KITH_TOKEN")]
    token: Option<String>,
    /// User configuration and credentials directory (defaults to `~/.kith`).
    #[arg(long, global = true, hide_env_values = true, env = "KITH_HOME")]
    home: Option<PathBuf>,
    /// UI language (`en` or `zh-CN`).
    #[arg(long, global = true, hide_env_values = true, env = "KITH_LOCALE")]
    locale: Option<String>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show daemon availability, model settings and local storage.
    Status {
        /// Print machine-readable status.
        #[arg(long)]
        json: bool,
    },
    /// Print the installed CLI version without contacting kithd.
    Version,
    /// Run one prompt, stream the answer and exit.
    Run {
        prompt: String,
        /// Continue an existing session id instead of creating a new one.
        #[arg(long)]
        session: Option<String>,
        /// Create a session in a registered project (project ID).
        #[arg(long)]
        project: Option<String>,
        /// Model spec (`provider/model` or bare model id).
        #[arg(long)]
        model: Option<String>,
        /// Working directory for tool execution (defaults to current directory).
        #[arg(long)]
        cwd: Option<String>,
        /// Use the default workspace directory under KITH_HOME without registering a project.
        #[arg(long, conflicts_with_all = ["project", "cwd", "session"])]
        no_project: bool,
        /// Permission mode override for a new session.
        #[arg(long, value_enum)]
        mode: Option<CliMode>,
    },
    /// Interactive chat in the terminal.
    Chat {
        /// Continue an existing session id instead of creating a new one.
        #[arg(long)]
        session: Option<String>,
        /// Create a session in a registered project (project ID).
        #[arg(long)]
        project: Option<String>,
        /// Model spec (`provider/model` or bare model id).
        #[arg(long)]
        model: Option<String>,
        /// Working directory for tool execution (defaults to current directory).
        #[arg(long)]
        cwd: Option<String>,
        /// Use the default workspace directory under KITH_HOME without registering a project.
        #[arg(long, conflicts_with_all = ["project", "cwd", "session"])]
        no_project: bool,
        /// Permission mode override for a new session.
        #[arg(long, value_enum)]
        mode: Option<CliMode>,
    },
    /// List or manage sessions.
    Session {
        #[command(subcommand)]
        action: SessionCmd,
    },
    /// Show token and cost totals.
    Usage {
        /// Restrict the session total to this session.
        #[arg(long)]
        session: Option<String>,
        /// Restrict the project total to this project.
        #[arg(long)]
        project: Option<String>,
    },
    /// List registered projects.
    Project {
        #[command(subcommand)]
        action: ProjectCmd,
    },
    /// Show or change the OS sandbox for shell commands.
    Sandbox {
        #[command(subcommand)]
        action: Option<SandboxCmd>,
    },
    /// Install, control and inspect the local user service.
    Service {
        #[command(subcommand)]
        action: ServiceCmd,
    },
    /// Turn global memory on or off. `--project` changes the project for this directory.
    Memory {
        #[command(subcommand)]
        action: MemoryCmd,
    },
    /// List / manage plugins.
    Plugin {
        #[command(subcommand)]
        action: PluginCmd,
    },
    /// List and toggle skills.
    Skill {
        #[command(subcommand)]
        action: SkillCmd,
    },
    /// Issue, list and revoke remote device tokens.
    Device {
        #[command(subcommand)]
        action: DeviceCmd,
    },
    /// Open this service in a browser or create a shareable login link.
    Web {
        /// Create a remote login link for this address instead of opening the browser.
        #[arg(long)]
        share: Option<String>,
        /// Print the sign-in link instead of opening it.
        #[arg(long)]
        no_browser: bool,
        /// Print the link and a QR code in the terminal.
        #[arg(long, requires = "share")]
        qr: bool,
    },
    /// Set or clear the owner password for Web sign-in.
    Password {
        #[command(subcommand)]
        action: PasswordCmd,
    },
    /// Manage the ChatGPT account connected to kithd.
    Auth {
        #[command(subcommand)]
        action: AuthCmd,
    },
    /// Print the resolved user and application directories without contacting kithd.
    Paths {
        /// Print the paths as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Check kithd, port, token, provider API key, and database health.
    Doctor {
        /// Output diagnostic results as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Check for updates and upgrade a Kith Server installation.
    Upgrade {
        /// Only check for updates without installing.
        #[arg(long)]
        check: bool,
        /// Release channel (`stable` or `prerelease`).
        #[arg(long, value_enum)]
        channel: Option<CliUpdateChannel>,
        /// Skip the confirmation prompt.
        #[arg(short = 'y', long)]
        yes: bool,
        /// Print machine-readable JSON output for the update check.
        #[arg(long)]
        json: bool,
        /// Override the Kith Server installation directory.
        #[arg(long)]
        dest: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliUpdateChannel {
    Stable,
    Prerelease,
}

impl From<CliUpdateChannel> for kith_client::update::UpdateChannel {
    fn from(channel: CliUpdateChannel) -> Self {
        match channel {
            CliUpdateChannel::Stable => Self::Stable,
            CliUpdateChannel::Prerelease => Self::Prerelease,
        }
    }
}

#[derive(Subcommand)]
enum ServiceCmd {
    /// Install or update the service definition. Add --enable and --now to run at login and start now.
    Install {
        #[command(flatten)]
        args: ServiceArgs,
        /// Start automatically at login.
        #[arg(long)]
        enable: bool,
        /// Start now, or restart after updating the definition.
        #[arg(long)]
        now: bool,
    },
    /// Run kithd in the foreground without installing a service.
    Run(ServiceArgs),
    /// Start the installed service without changing login behavior.
    Start,
    /// Stop the service until its next start or login.
    Stop,
    /// Restart using the installed configuration.
    Restart,
    /// Start at future logins without starting now.
    Enable,
    /// Turn off login startup without stopping a running service.
    Disable,
    /// Inspect the local service manager, even if the API is unreachable.
    Status {
        /// Print machine-readable service status.
        #[arg(long)]
        json: bool,
    },
    /// Show recent kithd log lines and optionally follow new output.
    Logs {
        /// Print new lines as they are written.
        #[arg(short, long)]
        follow: bool,
        /// Number of recent lines to print.
        #[arg(short = 'n', long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(0..=10000))]
        lines: u32,
    },
    /// Stop and remove the service. Keep user files and application data.
    Uninstall,
}

#[derive(Args, Debug, Clone, Default)]
struct ServiceArgs {
    #[command(flatten)]
    options: ServiceOptionsArgs,
    /// Optional path to the `kithd` executable.
    #[arg(long)]
    bin: Option<PathBuf>,
}

#[derive(Args, Debug, Clone, Default)]
struct ServiceOptionsArgs {
    /// Address to listen on (defaults to 0.0.0.0:9495 with --allow-remote, otherwise --url).
    #[arg(long)]
    listen: Option<String>,
    /// Allow binding a non-loopback address (defaults --listen to 0.0.0.0:9495 and loads
    /// <home>/tls/cert.pem + key.pem when present).
    #[arg(long)]
    allow_remote: bool,
    /// Allow plaintext HTTP on a non-loopback address.
    #[arg(long)]
    allow_insecure_http: bool,
    /// PEM certificate chain for built-in TLS (default: <home>/tls/cert.pem in remote mode).
    #[arg(long)]
    tls_cert: Option<PathBuf>,
    /// PEM private key for built-in TLS (default: <home>/tls/key.pem in remote mode).
    #[arg(long)]
    tls_key: Option<PathBuf>,
    /// Extra server hostnames accepted in the HTTP Host header (comma-separated, repeatable;
    /// IP access is allowed automatically with --allow-remote).
    #[arg(long, value_delimiter = ',')]
    allowed_hosts: Vec<String>,
    /// Directory containing the Web client assets.
    #[arg(long)]
    web_dir: Option<PathBuf>,
}

impl ServiceOptionsArgs {
    fn into_service_options(self) -> kith::service::ServiceOptions {
        kith::service::ServiceOptions {
            listen: self.listen,
            allow_remote: self.allow_remote,
            allow_insecure_http: self.allow_insecure_http,
            tls_cert: self.tls_cert,
            tls_key: self.tls_key,
            allowed_hosts: self.allowed_hosts,
            web_dir: self.web_dir,
        }
    }
}

#[derive(Subcommand)]
enum MemoryCmd {
    /// Turn memory on.
    On {
        /// Change the project for the current directory instead of the global switch.
        #[arg(long)]
        project: bool,
    },
    /// Turn memory off.
    Off {
        /// Change the project for the current directory instead of the global switch.
        #[arg(long)]
        project: bool,
    },
}

#[derive(Subcommand)]
enum PluginCmd {
    /// List plugins with global / project overrides and the effective state.
    List {
        /// Compute effective state for this project (project ID).
        #[arg(long)]
        project: Option<String>,
    },
    /// Turn a plugin on globally (and start it), or in one project with --project.
    Enable {
        id: String,
        #[arg(long)]
        project: Option<String>,
    },
    /// Turn a plugin off globally (and stop it), or in one project with --project.
    Disable {
        id: String,
        #[arg(long)]
        project: Option<String>,
    },
    /// Clear the global override, or the project override with --project.
    Reset {
        id: String,
        #[arg(long)]
        project: Option<String>,
    },
    /// Reload an installed plugin.
    Reload { id: String },
}

#[derive(Subcommand)]
enum SkillCmd {
    List {
        #[arg(long)]
        project: Option<String>,
    },
    Enable {
        name: String,
        #[arg(long)]
        project: Option<String>,
    },
    Disable {
        name: String,
        #[arg(long)]
        project: Option<String>,
    },
    Reset {
        name: String,
        #[arg(long)]
        project: Option<String>,
    },
}

#[derive(Subcommand)]
enum SessionCmd {
    /// List top-level sessions.
    List {
        /// Include archived sessions.
        #[arg(long)]
        archived: bool,
        /// Filter by project id.
        #[arg(long)]
        project: Option<String>,
    },
    /// Change a session title.
    Rename { id: String, title: String },
    /// Pin a session.
    Pin { id: String },
    /// Unpin a session.
    Unpin { id: String },
    /// Archive a session.
    Archive { id: String },
    /// Restore an archived session.
    Unarchive { id: String },
    /// Permanently delete a session.
    Delete {
        id: String,
        /// Confirm permanent deletion.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum AuthCmd {
    /// Connect this daemon to your ChatGPT plan.
    Login {
        /// Print the sign-in link without opening the browser.
        #[arg(long)]
        no_browser: bool,
    },
    /// Revoke the ChatGPT session and clear local credentials.
    Logout,
    /// Show ChatGPT sign-in status without printing credentials.
    Status,
}

#[derive(Subcommand)]
enum PasswordCmd {
    /// Set or replace the owner password.
    Set {
        /// Read one line from standard input without a prompt.
        #[arg(long)]
        password_stdin: bool,
    },
    /// Remove the owner password. Token login remains available.
    Clear,
}

#[derive(Subcommand)]
enum ProjectCmd {
    /// List registered projects with their IDs and paths.
    List,
    /// Pin a project.
    Pin { id: String },
    /// Unpin a project.
    Unpin { id: String },
    /// Show or set this project's sandbox override.
    Sandbox {
        id: String,
        /// `on`, `off`, or `inherit`. Omit to show the current override.
        setting: Option<ProjectSandboxArg>,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ProjectSandboxArg {
    On,
    Off,
    Inherit,
}

impl From<ProjectSandboxArg> for kith_protocol::config::ProjectSandboxSetting {
    fn from(value: ProjectSandboxArg) -> Self {
        match value {
            ProjectSandboxArg::On => Self::On,
            ProjectSandboxArg::Off => Self::Off,
            ProjectSandboxArg::Inherit => Self::Inherit,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum SandboxNetworkArg {
    Restricted,
    Enabled,
}

impl From<SandboxNetworkArg> for kith_protocol::config::SandboxNetwork {
    fn from(value: SandboxNetworkArg) -> Self {
        match value {
            SandboxNetworkArg::Restricted => Self::Restricted,
            SandboxNetworkArg::Enabled => Self::Enabled,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum SandboxSwitchArg {
    On,
    Off,
}

#[derive(Subcommand, Debug)]
enum SandboxCmd {
    /// Turn the global sandbox on or off.
    Set { value: SandboxSwitchArg },
    /// Set whether sandboxed commands may use the network.
    Network { value: SandboxNetworkArg },
}

#[tokio::main]
async fn main() -> ExitCode {
    if kith_sandbox::args_request_helper() {
        std::process::exit(kith_sandbox::run_helper());
    }
    let cli = help::parse();
    if matches!(cli.cmd, Cmd::Version) {
        println!("kith {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let roots = kith_paths::init(cli.home.filter(|path| !path.as_os_str().is_empty()), None);
    let home = roots.home.clone();
    if let Cmd::Paths { json } = &cli.cmd {
        let paths = [
            ("home", home.clone()),
            ("data", roots.data.clone()),
            ("credentials", kith_paths::credentials(&home)),
            ("database", roots.data.join(kith_paths::DATABASE)),
            ("state", roots.data.join("state")),
            ("cache", roots.data.join("cache")),
            ("logs", roots.data.join("logs")),
            ("run", roots.data.join("run")),
        ];
        if *json {
            let map: std::collections::BTreeMap<_, _> =
                paths.iter().map(|(name, path)| (*name, path.to_string_lossy())).collect();
            println!("{}", serde_json::json!(map));
        } else {
            for (name, path) in paths {
                println!("{name}: {}", path.display());
            }
        }
        return ExitCode::SUCCESS;
    }
    let locale = resolve_cli_locale(cli.locale.as_deref());
    let token = resolve_token(cli.token, &home);
    let ep = Endpoint { base_url: cli.url, token };
    match cli.cmd {
        Cmd::Run { prompt, session, project, model, cwd, no_project, mode } => {
            let client = HttpSseTransport::new(ep);
            let opts = kith::run::RunOptions {
                prompt,
                session: session.map(SessionId::new),
                project: project.map(ProjectId::new),
                model,
                cwd,
                no_project,
                mode: mode.map(Into::into),
            };
            let stdin = std::io::stdin();
            let mut reader = stdin.lock();
            let mut stdout = std::io::stdout();
            let mut stderr = std::io::stderr();
            match kith::run::execute_run(&client, opts, locale, &mut reader, &mut stdout, &mut stderr).await {
                Ok(code) => ExitCode::from(code),
                Err(err) => {
                    let rendered = kith::localize_anyhow_error(locale, &err);
                    let msg = kith_i18n::I18n::global().t_args(
                        locale,
                        "cli-error",
                        &[("message", kith_i18n::FluentValue::from(rendered.as_str()))],
                    );
                    eprintln!("{msg}");
                    ExitCode::from(1)
                }
            }
        }
        Cmd::Chat { session, project, model, cwd, no_project, mode } => {
            let client = HttpSseTransport::new(ep);
            let opts = kith::chat::ChatOptions {
                session: session.map(SessionId::new),
                project: project.map(ProjectId::new),
                model,
                cwd,
                no_project,
                mode: mode.map(Into::into),
            };
            let mut reader = tokio::io::BufReader::new(tokio::io::stdin());
            let mut stdout = std::io::stdout();
            let mut stderr = std::io::stderr();
            match kith::chat::execute_chat(&client, opts, locale, &mut reader, &mut stdout, &mut stderr).await {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    let rendered = kith::localize_anyhow_error(locale, &err);
                    let msg = kith_i18n::I18n::global().t_args(
                        locale,
                        "cli-error",
                        &[("message", kith_i18n::FluentValue::from(rendered.as_str()))],
                    );
                    eprintln!("{msg}");
                    ExitCode::from(1)
                }
            }
        }
        Cmd::Session { action } => {
            let client = HttpSseTransport::new(ep);
            let i18n = kith_i18n::I18n::global();
            let result = match action {
                SessionCmd::List { archived, project } => {
                    let project = project.map(ProjectId::new);
                    match client.list_sessions_with_archived(project.as_ref(), archived, Some(200)).await {
                        Ok(sessions) => {
                            for session in sessions {
                                let title = session.title.unwrap_or_else(|| i18n.t(locale, "session-untitled"));
                                let mut suffix = String::new();
                                if session.pinned_at.is_some() {
                                    suffix.push(' ');
                                    suffix.push_str(&i18n.t(locale, "cli-session-pinned"));
                                }
                                if session.archived_at.is_some() {
                                    suffix.push(' ');
                                    suffix.push_str(&i18n.t(locale, "cli-session-archived"));
                                }
                                println!("{}\t{title}{suffix}", session.id);
                            }
                            Ok(())
                        }
                        Err(err) => Err(err),
                    }
                }
                SessionCmd::Rename { id, title } => {
                    let id = SessionId::new(id);
                    client.rename_session(&id, &title).await.map(|()| {
                        println!("{}", i18n.t(locale, "cli-session-renamed"));
                    })
                }
                SessionCmd::Pin { id } => {
                    let id = SessionId::new(id);
                    client.set_session_pinned(&id, true).await.map(|()| {
                        println!("{}", i18n.t(locale, "cli-session-pinned-done"));
                    })
                }
                SessionCmd::Unpin { id } => {
                    let id = SessionId::new(id);
                    client.set_session_pinned(&id, false).await.map(|()| {
                        println!("{}", i18n.t(locale, "cli-session-unpinned"));
                    })
                }
                SessionCmd::Archive { id } => {
                    let id = SessionId::new(id);
                    client.set_session_archived(&id, true).await.map(|()| {
                        println!("{}", i18n.t(locale, "cli-session-archived-done"));
                    })
                }
                SessionCmd::Unarchive { id } => {
                    let id = SessionId::new(id);
                    client.set_session_archived(&id, false).await.map(|()| {
                        println!("{}", i18n.t(locale, "cli-session-unarchived"));
                    })
                }
                SessionCmd::Delete { id, yes } => {
                    if !yes {
                        eprintln!("{}", i18n.t(locale, "cli-session-delete-confirm"));
                        return ExitCode::from(1);
                    }
                    let id = SessionId::new(id);
                    client.delete_session(&id).await.map(|()| {
                        println!("{}", i18n.t(locale, "cli-session-deleted"));
                    })
                }
            };
            match result {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    let rendered = kith::localize_client_error(locale, &err);
                    let msg = i18n.t_args(
                        locale,
                        "cli-error",
                        &[("message", kith_i18n::FluentValue::from(rendered.as_str()))],
                    );
                    eprintln!("{msg}");
                    ExitCode::from(1)
                }
            }
        }
        Cmd::Usage { session, project } => {
            let client = HttpSseTransport::new(ep);
            let session_id = session.map(SessionId::new);
            let project_id = project.map(ProjectId::new);
            match client.usage_report(session_id.as_ref(), project_id.as_ref()).await {
                Ok(report) => {
                    let i18n = kith_i18n::I18n::global();
                    let print = |summary: Option<kith_protocol::usage::UsageSummary>, scope: &str| {
                        if let Some(summary) = summary {
                            println!(
                                "{}",
                                i18n.t_args(
                                    locale,
                                    "cli-usage-line",
                                    &[
                                        ("scope", kith_i18n::FluentValue::from(scope)),
                                        ("input", kith_i18n::FluentValue::from(summary.usage.input_tokens)),
                                        ("output", kith_i18n::FluentValue::from(summary.usage.output_tokens)),
                                        (
                                            "cost",
                                            kith_i18n::FluentValue::from(format!("{:.4}", summary.cost_usd).as_str()),
                                        ),
                                        (
                                            "cache",
                                            kith_i18n::FluentValue::from(
                                                summary
                                                    .usage
                                                    .cache_hit_percent()
                                                    .map(|percent| format!("{percent}%"))
                                                    .unwrap_or_else(|| "—".into())
                                                    .as_str(),
                                            ),
                                        ),
                                    ],
                                )
                            );
                        }
                    };
                    print(report.session, i18n.t(locale, "cli-usage-session").as_str());
                    print(report.project, i18n.t(locale, "cli-usage-project").as_str());
                    print(report.overall, i18n.t(locale, "cli-usage-overall").as_str());
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    let rendered = kith::localize_client_error(locale, &err);
                    let msg = kith_i18n::I18n::global().t_args(
                        locale,
                        "cli-error",
                        &[("message", kith_i18n::FluentValue::from(rendered.as_str()))],
                    );
                    eprintln!("{msg}");
                    ExitCode::from(1)
                }
            }
        }
        Cmd::Project { action: ProjectCmd::List } => {
            let client = HttpSseTransport::new(ep);
            let i18n = kith_i18n::I18n::global();
            match client.list_projects().await {
                Ok(projects) => {
                    for project in projects {
                        let suffix = if project.pinned_at.is_some() {
                            format!(" {}", i18n.t(locale, "cli-project-pinned"))
                        } else {
                            String::new()
                        };
                        println!("{}\t{}{suffix}", project.id, project.root_path);
                    }
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    let rendered = kith::localize_client_error(locale, &err);
                    let msg = i18n.t_args(
                        locale,
                        "cli-error",
                        &[("message", kith_i18n::FluentValue::from(rendered.as_str()))],
                    );
                    eprintln!("{msg}");
                    ExitCode::from(1)
                }
            }
        }
        Cmd::Project { action: action @ (ProjectCmd::Pin { .. } | ProjectCmd::Unpin { .. }) } => {
            let client = HttpSseTransport::new(ep);
            let i18n = kith_i18n::I18n::global();
            let (id, pinned) = match action {
                ProjectCmd::Pin { id } => (id, true),
                ProjectCmd::Unpin { id } => (id, false),
                ProjectCmd::List | ProjectCmd::Sandbox { .. } => unreachable!(),
            };
            let project_id = ProjectId::new(id);
            match client.set_project_pinned(&project_id, pinned).await {
                Ok(_) => {
                    let key = if pinned { "cli-project-pinned-done" } else { "cli-project-unpinned" };
                    println!("{}", i18n.t(locale, key));
                    ExitCode::SUCCESS
                }
                Err(kith_client::ClientError::NotFound(_)) => {
                    let msg = i18n.t_args(
                        locale,
                        "cli-project-not-found",
                        &[("project", kith_i18n::FluentValue::from(project_id.as_str()))],
                    );
                    eprintln!("{msg}");
                    ExitCode::from(1)
                }
                Err(err) => {
                    let rendered = kith::localize_client_error(locale, &err);
                    let msg = i18n.t_args(
                        locale,
                        "cli-error",
                        &[("message", kith_i18n::FluentValue::from(rendered.as_str()))],
                    );
                    eprintln!("{msg}");
                    ExitCode::from(1)
                }
            }
        }
        Cmd::Project { action: ProjectCmd::Sandbox { id, setting } } => {
            let client = HttpSseTransport::new(ep);
            let project_id = ProjectId::new(id);
            let result = match setting {
                Some(setting) => client.set_project_sandbox(&project_id, setting.into()).await.map(Some),
                None => client.list_projects().await.map(|all| all.into_iter().find(|p| p.id == project_id)),
            };
            match result {
                Ok(Some(project)) => {
                    let label = match project.sandbox {
                        None => "inherit",
                        Some(true) => "on",
                        Some(false) => "off",
                    };
                    let msg = kith_i18n::I18n::global().t_args(
                        locale,
                        "cli-project-sandbox",
                        &[
                            ("project", kith_i18n::FluentValue::from(project.id.as_str())),
                            ("setting", kith_i18n::FluentValue::from(label)),
                        ],
                    );
                    println!("{msg}");
                    ExitCode::SUCCESS
                }
                Ok(None) => {
                    let msg = kith_i18n::I18n::global().t_args(
                        locale,
                        "cli-project-not-found",
                        &[("project", kith_i18n::FluentValue::from(project_id.as_str()))],
                    );
                    eprintln!("{msg}");
                    ExitCode::from(1)
                }
                Err(err) => {
                    let rendered = kith::localize_client_error(locale, &err);
                    let msg = kith_i18n::I18n::global().t_args(
                        locale,
                        "cli-error",
                        &[("message", kith_i18n::FluentValue::from(rendered.as_str()))],
                    );
                    eprintln!("{msg}");
                    ExitCode::from(1)
                }
            }
        }
        Cmd::Sandbox { action } => handle_sandbox(action, &home, &ep, locale).await,
        Cmd::Service { action } => handle_service(action, &home, &ep, locale).await,
        Cmd::Memory { action } => {
            let client = HttpSseTransport::new(ep);
            let (enabled, project) = match action {
                MemoryCmd::On { project } => (true, project),
                MemoryCmd::Off { project } => (false, project),
            };
            match kith::memory_cmd::set_memory(&client, enabled, project, locale).await {
                Ok(message) => {
                    println!("{message}");
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("{}", kith::localize_anyhow_error(locale, &err));
                    ExitCode::from(1)
                }
            }
        }
        Cmd::Plugin { action } => {
            let client = HttpSseTransport::new(ep);
            let mapped = match action {
                PluginCmd::List { project } => {
                    kith::plugin::PluginAction::List { project: project.map(ProjectId::new) }
                }
                PluginCmd::Enable { id, project } => {
                    kith::plugin::PluginAction::Enable { id, project: project.map(ProjectId::new) }
                }
                PluginCmd::Disable { id, project } => {
                    kith::plugin::PluginAction::Disable { id, project: project.map(ProjectId::new) }
                }
                PluginCmd::Reset { id, project } => {
                    kith::plugin::PluginAction::Reset { id, project: project.map(ProjectId::new) }
                }
                PluginCmd::Reload { id } => kith::plugin::PluginAction::Reload(id),
            };
            let mut stdout = std::io::stdout();
            match kith::plugin::execute_plugin(&client, mapped, locale, &mut stdout).await {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    let rendered = kith::localize_anyhow_error(locale, &err);
                    let msg = kith_i18n::I18n::global().t_args(
                        locale,
                        "cli-error",
                        &[("message", kith_i18n::FluentValue::from(rendered.as_str()))],
                    );
                    eprintln!("{msg}");
                    ExitCode::from(1)
                }
            }
        }
        Cmd::Skill { action } => {
            let client = HttpSseTransport::new(ep);
            let mapped = match action {
                SkillCmd::List { project } => kith::skill::SkillAction::List { project: project.map(ProjectId::new) },
                SkillCmd::Enable { name, project } => {
                    kith::skill::SkillAction::Enable { name, project: project.map(ProjectId::new) }
                }
                SkillCmd::Disable { name, project } => {
                    kith::skill::SkillAction::Disable { name, project: project.map(ProjectId::new) }
                }
                SkillCmd::Reset { name, project } => {
                    kith::skill::SkillAction::Reset { name, project: project.map(ProjectId::new) }
                }
            };
            let mut stdout = std::io::stdout();
            match kith::skill::execute_skill(&client, mapped, &mut stdout).await {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    eprintln!("{}", kith::localize_anyhow_error(locale, &err));
                    ExitCode::from(1)
                }
            }
        }
        Cmd::Web { share, no_browser, qr } => {
            let sharing = share.is_some();
            let origin = share.unwrap_or_else(|| ep.base_url.clone());
            let client = HttpSseTransport::new(ep);
            match client.issue_login_code(&origin, sharing).await {
                Ok(link) => {
                    if sharing || no_browser || qr {
                        println!("{}", link.url);
                        if qr {
                            match kith_client::login_qr(&link.url) {
                                Ok(matrix) => {
                                    use std::io::IsTerminal as _;
                                    let color =
                                        std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
                                    for row in matrix {
                                        let line: String = row
                                            .into_iter()
                                            .map(|dark| match (color, dark) {
                                                (true, true) => "\x1b[40m  ",
                                                (true, false) => "\x1b[47m  ",
                                                (false, true) => "██",
                                                (false, false) => "  ",
                                            })
                                            .collect();
                                        println!("{line}{}", if color { "\x1b[0m" } else { "" });
                                    }
                                }
                                Err(err) => {
                                    eprintln!("{}", kith::localize_anyhow_error(locale, &err.into()));
                                    return ExitCode::FAILURE;
                                }
                            }
                        }
                    } else if let Err(err) = open::that(&link.url) {
                        eprintln!("{err}");
                        return ExitCode::FAILURE;
                    }
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("{}", kith::localize_anyhow_error(locale, &err.into()));
                    ExitCode::FAILURE
                }
            }
        }
        Cmd::Password { action } => {
            let client = HttpSseTransport::new(ep);
            let i18n = kith_i18n::I18n::global();
            match action {
                PasswordCmd::Set { password_stdin } => {
                    use std::io::{BufRead, Write};
                    if !password_stdin {
                        eprint!("{} ", i18n.t(locale, "cli-auth-password-prompt"));
                        let _ = std::io::stderr().flush();
                    }
                    let mut line = String::new();
                    if let Err(err) = std::io::stdin().lock().read_line(&mut line) {
                        eprintln!(
                            "{}",
                            i18n.t_args(
                                locale,
                                "cli-error",
                                &[("message", kith_i18n::FluentValue::from(err.to_string().as_str()))],
                            )
                        );
                        return ExitCode::from(1);
                    }
                    let password = line.trim_end_matches(['\r', '\n']);
                    match client.set_owner_password(password).await {
                        Ok(()) => {
                            println!("{}", i18n.t(locale, "cli-auth-password-set"));
                            ExitCode::SUCCESS
                        }
                        Err(err) => {
                            let rendered = kith::localize_client_error(locale, &err);
                            eprintln!(
                                "{}",
                                i18n.t_args(
                                    locale,
                                    "cli-error",
                                    &[("message", kith_i18n::FluentValue::from(rendered.as_str()))],
                                )
                            );
                            ExitCode::from(1)
                        }
                    }
                }
                PasswordCmd::Clear => match client.clear_owner_password().await {
                    Ok(()) => {
                        println!("{}", i18n.t(locale, "cli-auth-password-cleared"));
                        ExitCode::SUCCESS
                    }
                    Err(err) => {
                        let rendered = kith::localize_client_error(locale, &err);
                        eprintln!(
                            "{}",
                            i18n.t_args(
                                locale,
                                "cli-error",
                                &[("message", kith_i18n::FluentValue::from(rendered.as_str()))],
                            )
                        );
                        ExitCode::from(1)
                    }
                },
            }
        }
        Cmd::Auth { action } => {
            let client = HttpSseTransport::new(ep);
            let i18n = kith_i18n::I18n::global();
            match action {
                AuthCmd::Login { no_browser } => {
                    let result = async {
                        let start = client.start_chatgpt_login().await?;
                        if no_browser || open::that(&start.url).is_err() {
                            let port = start.port;
                            println!(
                                "{}\nssh -N -L {port}:127.0.0.1:{port} <host>\n{}",
                                i18n.t(locale, "cli-plan-link"),
                                start.url
                            );
                        } else {
                            println!("{}", i18n.t(locale, "cli-plan-wait"));
                        }
                        client.finish_chatgpt_login(&start.id).await
                    }
                    .await;
                    match result {
                        Ok(_) => {
                            println!("{}", i18n.t(locale, "plan-active"));
                            ExitCode::SUCCESS
                        }
                        Err(e) => {
                            eprintln!("{}", kith::localize_client_error(locale, &e));
                            ExitCode::from(1)
                        }
                    }
                }
                AuthCmd::Logout => match client.logout_chatgpt().await {
                    Ok(true) => {
                        println!("{}", i18n.t(locale, "plan-signed-out"));
                        ExitCode::SUCCESS
                    }
                    Ok(false) => {
                        eprintln!("{}", i18n.t(locale, "plan-revoke-failed"));
                        ExitCode::from(1)
                    }
                    Err(e) => {
                        eprintln!("{}", kith::localize_client_error(locale, &e));
                        ExitCode::from(1)
                    }
                },
                AuthCmd::Status => status::auth(&client, locale).await,
            }
        }
        Cmd::Device { action } => device::execute(action, &HttpSseTransport::new(ep), locale).await,
        Cmd::Status { json } => status::show(&home, &ep, json, locale).await,
        Cmd::Version => ExitCode::SUCCESS,
        Cmd::Paths { .. } => ExitCode::SUCCESS,
        Cmd::Doctor { json } => {
            let report = kith::doctor::run_doctor(&home, &ep).await;
            if json {
                match serde_json::to_string_pretty(&report) {
                    Ok(rendered) => println!("{rendered}"),
                    Err(err) => {
                        eprintln!("{err}");
                        return ExitCode::from(1);
                    }
                }
            } else {
                print!("{}", report.format_text());
            }
            if report.has_failures() { ExitCode::from(1) } else { ExitCode::SUCCESS }
        }
        Cmd::Upgrade { check, channel, yes, json, dest } => {
            kith::upgrade::run_upgrade(
                &home,
                kith::upgrade::UpgradeOptions { check, channel: channel.map(Into::into), yes, json, dest },
                locale,
            )
            .await
        }
    }
}

async fn handle_sandbox(action: Option<SandboxCmd>, home: &std::path::Path, ep: &Endpoint, locale: &str) -> ExitCode {
    let client = HttpSseTransport::new(ep.clone());
    let config = match client.config().await {
        Ok(config) => config,
        Err(err) => {
            let rendered = kith::localize_client_error(locale, &err);
            let msg = kith_i18n::I18n::global().t_args(
                locale,
                "cli-error",
                &[("message", kith_i18n::FluentValue::from(rendered.as_str()))],
            );
            eprintln!("{msg}");
            return ExitCode::from(1);
        }
    };
    let mut config = config;
    let (key, args): (&str, Vec<(&str, String)>) = match action {
        None => (
            "cli-sandbox-status",
            vec![
                ("enabled", if config.sandbox.enabled { "on" } else { "off" }.to_owned()),
                ("network", config.sandbox.network.as_str().to_owned()),
            ],
        ),
        Some(SandboxCmd::Set { value }) => {
            let previous = config.clone();
            config.sandbox.enabled = matches!(value, SandboxSwitchArg::On);
            if let Err(code) = save_sandbox(&client, &previous, &config, locale).await {
                return code;
            }
            ("cli-sandbox-set", vec![("enabled", if config.sandbox.enabled { "on" } else { "off" }.to_owned())])
        }
        Some(SandboxCmd::Network { value }) => {
            let previous = config.clone();
            config.sandbox.network = value.into();
            if let Err(code) = save_sandbox(&client, &previous, &config, locale).await {
                return code;
            }
            ("cli-sandbox-network", vec![("network", config.sandbox.network.as_str().to_owned())])
        }
    };
    let fluent: Vec<(&str, kith_i18n::FluentValue)> =
        args.iter().map(|(name, value)| (*name, kith_i18n::FluentValue::from(value.as_str()))).collect();
    println!("{}", kith_i18n::I18n::global().t_args(locale, key, &fluent));
    let cwd = std::env::current_dir().unwrap_or_else(|_| home.to_path_buf());
    let runtime = kith_sandbox::SandboxRuntime::from_prefs(
        config.sandbox,
        None,
        kith_sandbox::discover_helper(),
        Some(home.to_path_buf()),
    );
    let plan = kith_sandbox::plan_shell(
        &runtime,
        &cwd,
        &cwd,
        std::ffi::OsStr::new("sh"),
        &[std::ffi::OsString::from("-c"), std::ffi::OsString::from("true")],
    );
    match plan {
        Ok(plan) => {
            println!("{}", plan.status_line);
            ExitCode::SUCCESS
        }
        Err(reason) => {
            eprintln!("{reason}");
            ExitCode::FAILURE
        }
    }
}

async fn save_sandbox(
    client: &HttpSseTransport,
    previous: &kith_protocol::config::Config,
    config: &kith_protocol::config::Config,
    locale: &str,
) -> Result<(), ExitCode> {
    let request = kith_protocol::config::SaveConfigRequest { previous: previous.clone(), config: config.clone() };
    match client.save_config(&request).await {
        Ok(_) => Ok(()),
        Err(err) => {
            let rendered = kith::localize_client_error(locale, &err);
            let msg = kith_i18n::I18n::global().t_args(
                locale,
                "cli-error",
                &[("message", kith_i18n::FluentValue::from(rendered.as_str()))],
            );
            eprintln!("{msg}");
            Err(ExitCode::from(1))
        }
    }
}

async fn handle_service(action: ServiceCmd, home: &std::path::Path, ep: &Endpoint, locale: &str) -> ExitCode {
    use kith::service::{self, Operation};
    let result = match action {
        ServiceCmd::Run(args) => {
            let options = args.options.into_service_options();
            service::run_foreground(home, ep, args.bin.as_deref(), &options)
                .await
                .map(|code| ExitCode::from(u8::try_from(code).unwrap_or(1)))
        }
        ServiceCmd::Status { json } => status::service(home, json, locale),
        ServiceCmd::Logs { follow, lines } => service::logs(home, lines as usize, follow).map(|()| ExitCode::SUCCESS),
        ServiceCmd::Install { args, enable, now } => {
            let options = args.options.into_service_options();
            service::install(home, ep, args.bin.as_deref(), &options, enable, now)
                .map(|()| status::done("install", locale))
        }
        ServiceCmd::Uninstall => service::uninstall_user_service(home).map(|_| status::done("uninstall", locale)),
        ServiceCmd::Start => service::control(home, Operation::Start).map(|()| status::done("start", locale)),
        ServiceCmd::Stop => service::control(home, Operation::Stop).map(|()| status::done("stop", locale)),
        ServiceCmd::Restart => service::control(home, Operation::Restart).map(|()| status::done("restart", locale)),
        ServiceCmd::Enable => service::control(home, Operation::Enable).map(|()| status::done("enable", locale)),
        ServiceCmd::Disable => service::control(home, Operation::Disable).map(|()| status::done("disable", locale)),
    };
    result.unwrap_or_else(|error| {
        eprintln!("{error}");
        ExitCode::FAILURE
    })
}
