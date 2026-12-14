//! kith: CLI front end for `kithd`.

use clap::{Parser, Subcommand, ValueEnum};
use kith::{default_home, resolve_cli_locale, resolve_token};
use kith_client::{Endpoint, HttpSseTransport, WorkMode};
use kith_protocol::ids::{ProjectId, SessionId};
use kith_protocol::permission::PermissionMode;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliMode {
    Plan,
    Manual,
    AcceptEdits,
    Auto,
    DontAsk,
}

impl From<CliMode> for PermissionMode {
    fn from(m: CliMode) -> Self {
        match m {
            CliMode::Plan => PermissionMode::Plan,
            CliMode::Manual => PermissionMode::Manual,
            CliMode::AcceptEdits => PermissionMode::AcceptEdits,
            CliMode::Auto => PermissionMode::Manual,
            CliMode::DontAsk => PermissionMode::DontAsk,
        }
    }
}

#[derive(Parser)]
#[command(name = "kith", version, about = "Kith command line")]
struct Cli {
    /// kithd base URL.
    #[arg(long, global = true, env = "KITH_URL", default_value = "http://127.0.0.1:7433")]
    url: String,
    /// Bearer token (defaults to reading `$KITH_HOME/token`).
    #[arg(long, global = true, env = "KITH_TOKEN")]
    token: Option<String>,
    /// Data directory containing `token` and `kith.db` (defaults to `~/.kith`).
    #[arg(long, global = true, env = "KITH_HOME")]
    home: Option<PathBuf>,
    /// UI language (`en` or `zh-CN`).
    #[arg(long, global = true, env = "KITH_LOCALE")]
    locale: Option<String>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// One-shot run: send PROMPT, stream the answer, handle approvals, exit.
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
        /// Permission mode override for a new session.
        #[arg(long, value_enum)]
        mode: Option<CliMode>,
        /// Work mode (coding or office) for a new session, or a switch for --session.
        #[arg(long)]
        work_mode: Option<WorkMode>,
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
        /// Permission mode override for a new session.
        #[arg(long, value_enum)]
        mode: Option<CliMode>,
        /// Work mode (coding or office) for a new session, or a switch for --session.
        #[arg(long)]
        work_mode: Option<WorkMode>,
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
    /// Daemon lifecycle (`start` / `stop` / `status`).
    Daemon {
        #[command(subcommand)]
        action: DaemonCmd,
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
    /// Manage authentication credentials (owner password and device tokens).
    Auth {
        #[command(subcommand)]
        action: AuthCmd,
    },
    /// Check kithd, port, token, provider API key, and database health.
    Doctor {
        /// Output diagnostic results as JSON.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum DaemonCmd {
    Start {
        /// Optional path to the `kithd` executable.
        #[arg(long)]
        bin: Option<PathBuf>,
    },
    Stop,
    Status,
    /// Install and start `kithd` as a user-level OS service (launchd / systemd --user / Windows Task Scheduler).
    Install {
        /// Optional path to the `kithd` executable.
        #[arg(long)]
        bin: Option<PathBuf>,
    },
    /// Stop and remove the user-level OS service for `kithd`.
    Uninstall,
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
        /// Compute effective state for this work mode (defaults to the project's default).
        #[arg(long)]
        work_mode: Option<WorkMode>,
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
    Reload {
        id: String,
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
    Rename {
        id: String,
        title: String,
    },
    Archive {
        id: String,
    },
    Unarchive {
        id: String,
    },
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
    /// Set or replace the owner login password (Argon2id).
    SetPassword {
        /// Read the password from standard input instead of prompting.
        #[arg(long)]
        password_stdin: bool,
    },
    /// Remove the owner login password (token login remains active).
    ClearPassword,
    /// Manage named remote device tokens.
    Device {
        #[command(subcommand)]
        action: DeviceCmd,
    },
}

#[derive(Subcommand)]
enum DeviceCmd {
    /// Issue a new named device token (printed once).
    Create {
        /// Human-readable device name (e.g. "MacBook" or "iPhone").
        label: String,
        /// Optional lifetime in days.
        #[arg(long)]
        expires_days: Option<u64>,
    },
    /// List issued device tokens.
    List,
    /// Revoke a device token by ID.
    Revoke { id: String },
}

#[derive(Subcommand)]
enum ProjectCmd {
    List,
    /// Show or set the work mode new sessions in a project start in.
    Mode {
        id: String,
        mode: Option<WorkMode>,
    },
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

impl From<ProjectSandboxArg> for kith_protocol::owner::ProjectSandboxSetting {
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

impl From<SandboxNetworkArg> for kith_protocol::owner::SandboxNetwork {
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
    let cli = Cli::parse();
    let home = cli.home.unwrap_or_else(default_home);
    let token = resolve_token(cli.token, &home);
    let ep = Endpoint { base_url: cli.url, token };
    let owner_locale = if cli.locale.as_deref().and_then(kith_protocol::locale::normalize_locale).is_none()
        && !matches!(&cli.cmd, Cmd::Daemon { .. } | Cmd::Doctor { .. })
    {
        HttpSseTransport::new(ep.clone()).owner_config().await.ok().and_then(|config| config.locale)
    } else {
        None
    };
    let locale = resolve_cli_locale(cli.locale.as_deref(), owner_locale.as_deref());
    match cli.cmd {
        Cmd::Run { prompt, session, project, model, cwd, mode, work_mode } => {
            let client = HttpSseTransport::new(ep);
            let opts = kith::run::RunOptions {
                prompt,
                session: session.map(SessionId::new),
                project: project.map(ProjectId::new),
                locale: cli.locale.clone(),
                model,
                cwd,
                mode: mode.map(Into::into),
                work_mode,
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
        Cmd::Chat { session, project, model, cwd, mode, work_mode } => {
            let client = HttpSseTransport::new(ep);
            let opts = kith::chat::ChatOptions {
                session: session.map(SessionId::new),
                project: project.map(ProjectId::new),
                locale: cli.locale.clone(),
                model,
                cwd,
                mode: mode.map(Into::into),
                work_mode,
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
                                let suffix = if session.archived_at.is_some() {
                                    format!(" {}", i18n.t(locale, "cli-session-archived"))
                                } else {
                                    String::new()
                                };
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
            match client.list_projects().await {
                Ok(projects) => {
                    for project in projects {
                        println!("{}	{}", project.id, project.root_path);
                    }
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
        Cmd::Project { action: ProjectCmd::Mode { id, mode } } => {
            let client = HttpSseTransport::new(ep);
            let project_id = ProjectId::new(id);
            let result = match mode {
                Some(mode) => client.set_project_work_mode(&project_id, mode).await.map(Some),
                None => client.list_projects().await.map(|all| all.into_iter().find(|p| p.id == project_id)),
            };
            match result {
                Ok(Some(project)) => {
                    let msg = kith_i18n::I18n::global().t_args(
                        locale,
                        "cli-project-mode",
                        &[
                            ("project", kith_i18n::FluentValue::from(project.id.as_str())),
                            ("mode", kith_i18n::FluentValue::from(project.default_work_mode.as_str())),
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
        Cmd::Daemon { action } => handle_daemon(action, &home, &ep, locale).await,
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
                PluginCmd::List { project, work_mode } => {
                    kith::plugin::PluginAction::List { project: project.map(ProjectId::new), work_mode }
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
        Cmd::Auth { action } => {
            let client = HttpSseTransport::new(ep);
            let i18n = kith_i18n::I18n::global();
            match action {
                AuthCmd::SetPassword { password_stdin } => {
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
                AuthCmd::ClearPassword => match client.clear_owner_password().await {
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
                AuthCmd::Device { action } => match action {
                    DeviceCmd::Create { label, expires_days } => {
                        match client.create_device(label, expires_days).await {
                            Ok(issued) => {
                                println!(
                                    "{}",
                                    i18n.t_args(
                                        locale,
                                        "cli-auth-device-created",
                                        &[
                                            ("id", kith_i18n::FluentValue::from(issued.device.id.as_str())),
                                            ("label", kith_i18n::FluentValue::from(issued.device.label.as_str())),
                                        ],
                                    )
                                );
                                println!("{}", issued.token);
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
                    DeviceCmd::List => match client.list_devices().await {
                        Ok(devices) if devices.is_empty() => {
                            println!("{}", i18n.t(locale, "cli-auth-device-empty"));
                            ExitCode::SUCCESS
                        }
                        Ok(devices) => {
                            for dev in devices {
                                let status = if dev.revoked_at.is_some() {
                                    i18n.t(locale, "cli-auth-device-status-revoked")
                                } else {
                                    i18n.t(locale, "cli-auth-device-active")
                                };
                                println!("{}\t{}\t{status}", dev.id, dev.label);
                            }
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
                    DeviceCmd::Revoke { id } => match client.revoke_device(&id).await {
                        Ok(()) => {
                            println!(
                                "{}",
                                i18n.t_args(
                                    locale,
                                    "cli-auth-device-revoked",
                                    &[("id", kith_i18n::FluentValue::from(id.as_str()))],
                                )
                            );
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
                },
            }
        }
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
    }
}

async fn handle_sandbox(action: Option<SandboxCmd>, home: &std::path::Path, ep: &Endpoint, locale: &str) -> ExitCode {
    let client = HttpSseTransport::new(ep.clone());
    let config = match client.owner_config().await {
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
            config.sandbox.enabled = matches!(value, SandboxSwitchArg::On);
            if let Err(code) = save_sandbox(&client, &config, locale).await {
                return code;
            }
            ("cli-sandbox-set", vec![("enabled", if config.sandbox.enabled { "on" } else { "off" }.to_owned())])
        }
        Some(SandboxCmd::Network { value }) => {
            config.sandbox.network = value.into();
            if let Err(code) = save_sandbox(&client, &config, locale).await {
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
    println!("{}", plan.status_line);
    ExitCode::SUCCESS
}

async fn save_sandbox(
    client: &HttpSseTransport,
    config: &kith_protocol::owner::OwnerConfig,
    locale: &str,
) -> Result<(), ExitCode> {
    match client.save_owner_config(config).await {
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

async fn handle_daemon(action: DaemonCmd, home: &std::path::Path, ep: &Endpoint, locale: &str) -> ExitCode {
    use kith::daemon::{DaemonStatus, StartOutcome, StopOutcome, daemon_start, daemon_status, daemon_stop};
    use kith_i18n::{FluentValue, I18n};
    use std::time::Duration;

    let i18n = I18n::global();
    match action {
        DaemonCmd::Start { bin } => match daemon_start(home, ep, bin.as_deref(), Duration::from_secs(5)).await {
            Ok(StartOutcome::Started { pid, url }) => {
                println!(
                    "{}",
                    i18n.t_args(
                        locale,
                        "cli-daemon-started",
                        &[("pid", FluentValue::from(pid)), ("url", FluentValue::from(url.as_str()))],
                    )
                );
                ExitCode::SUCCESS
            }
            Ok(StartOutcome::AlreadyRunning { url }) => {
                println!(
                    "{}",
                    i18n.t_args(locale, "cli-daemon-already-running", &[("url", FluentValue::from(url.as_str()))])
                );
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!(
                    "{}",
                    i18n.t_args(locale, "cli-error", &[("message", FluentValue::from(err.to_string().as_str()))])
                );
                ExitCode::from(1)
            }
        },
        DaemonCmd::Stop => match daemon_stop(home, Duration::from_secs(5)).await {
            Ok(StopOutcome::Stopped { pid }) => {
                println!("{}", i18n.t_args(locale, "cli-daemon-stopped-ok", &[("pid", FluentValue::from(pid))]));
                ExitCode::SUCCESS
            }
            Ok(StopOutcome::NotRunning) => {
                println!("{}", i18n.t(locale, "cli-daemon-not-running"));
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!(
                    "{}",
                    i18n.t_args(locale, "cli-error", &[("message", FluentValue::from(err.to_string().as_str()))])
                );
                ExitCode::from(1)
            }
        },
        DaemonCmd::Status => match daemon_status(home, ep).await {
            DaemonStatus::Running { pid: Some(pid), version, url } => {
                println!(
                    "{}",
                    i18n.t_args(
                        locale,
                        "cli-daemon-running",
                        &[
                            ("pid", FluentValue::from(pid)),
                            ("version", FluentValue::from(version.as_str())),
                            ("url", FluentValue::from(url.as_str())),
                        ],
                    )
                );
                ExitCode::SUCCESS
            }
            DaemonStatus::Running { pid: None, version, url } => {
                println!(
                    "{}",
                    i18n.t_args(
                        locale,
                        "cli-daemon-running-no-pid",
                        &[("version", FluentValue::from(version.as_str())), ("url", FluentValue::from(url.as_str()))],
                    )
                );
                ExitCode::SUCCESS
            }
            DaemonStatus::Stopped { url, .. } => {
                println!("{}", i18n.t_args(locale, "cli-daemon-stopped", &[("url", FluentValue::from(url.as_str()))]));
                ExitCode::from(1)
            }
        },
        DaemonCmd::Install { bin } => match kith::service::install_user_service(home, ep, bin.as_deref()) {
            Ok(outcome) => {
                let path = outcome.path.to_string_lossy();
                println!(
                    "{}",
                    i18n.t_args(
                        locale,
                        "cli-daemon-installed",
                        &[("backend", FluentValue::from(outcome.backend)), ("path", FluentValue::from(path.as_ref()))],
                    )
                );
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!(
                    "{}",
                    i18n.t_args(locale, "cli-error", &[("message", FluentValue::from(err.to_string().as_str()))])
                );
                ExitCode::from(1)
            }
        },
        DaemonCmd::Uninstall => match kith::service::uninstall_user_service(home) {
            Ok(path) => {
                let path_str = path.to_string_lossy();
                println!(
                    "{}",
                    i18n.t_args(locale, "cli-daemon-uninstalled", &[("path", FluentValue::from(path_str.as_ref()))])
                );
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!(
                    "{}",
                    i18n.t_args(locale, "cli-error", &[("message", FluentValue::from(err.to_string().as_str()))])
                );
                ExitCode::from(1)
            }
        },
    }
}
