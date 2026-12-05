//! hest: CLI front end. Skeleton: argument parsing only; every subcommand is a stub that says which
//! milestone implements it.

use clap::{Parser, Subcommand};
use hestor_client::Endpoint;

#[derive(Parser)]
#[command(name = "hest", version, about = "Hestor command line")]
struct Cli {
    /// hestd base URL.
    #[arg(long, global = true, env = "HEST_URL", default_value = "http://127.0.0.1:7433")]
    url: String,
    /// Bearer token (local installs read it from the token file instead).
    #[arg(long, global = true, env = "HEST_TOKEN")]
    token: Option<String>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// One-shot headless run: send PROMPT, stream the answer, exit. (M0)
    Run { prompt: String },
    /// Interactive chat in the terminal. (M1)
    Chat,
    /// Daemon lifecycle. (M0)
    Daemon {
        #[command(subcommand)]
        action: DaemonCmd,
    },
    /// List / manage plugins. (M1)
    Plugin {
        #[command(subcommand)]
        action: PluginCmd,
    },
}

#[derive(Subcommand)]
enum DaemonCmd {
    Start,
    Stop,
    Status,
}

#[derive(Subcommand)]
enum PluginCmd {
    List,
    Enable { id: String },
    Disable { id: String },
    Reload { id: String },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let ep = Endpoint { base_url: cli.url, token: cli.token };
    match cli.cmd {
        Cmd::Run { prompt } => todo_cmd("run", "M0", &format!("prompt={prompt:?} endpoint={}", ep.base_url)),
        Cmd::Chat => todo_cmd("chat", "M1", ""),
        Cmd::Daemon { action } => todo_cmd(
            match action {
                DaemonCmd::Start => "daemon start",
                DaemonCmd::Stop => "daemon stop",
                DaemonCmd::Status => "daemon status",
            },
            "M0",
            "",
        ),
        Cmd::Plugin { action } => todo_cmd(
            match action {
                PluginCmd::List => "plugin list",
                PluginCmd::Enable { .. } => "plugin enable",
                PluginCmd::Disable { .. } => "plugin disable",
                PluginCmd::Reload { .. } => "plugin reload",
            },
            "M1",
            "",
        ),
    }
}

fn todo_cmd(name: &str, milestone: &str, detail: &str) -> anyhow::Result<()> {
    println!("hest {name}: not implemented yet (planned {milestone}) {detail}");
    Ok(())
}
