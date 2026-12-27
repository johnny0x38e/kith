//! Built-in coding tools. Intentionally few and sharp (Pi/Claude Code style).

mod ask_user;
mod edit;
mod glob;
mod grep;
mod read;
mod shell;
mod shell_job;
mod todo;
mod web_fetch;
mod web_search;
mod write;

use crate::tool::Tool;
use std::sync::Arc;

pub use ask_user::AskUserTool;
pub use edit::EditTool;
pub use glob::GlobTool;
pub use grep::GrepTool;
pub use read::ReadTool;
pub use shell::{
    CommandAnalysis, PowerShellVersion, ShellDialect, ShellTool, SubCommand, WriteRedirect, analyze_command,
    analyze_powershell_command, analyze_shell_command, analyze_shell_command_for,
};
pub use shell_job::ShellJobTool;
pub use todo::TodoTool;
pub use web_fetch::{WebFetchPolicy, WebFetchTool};
pub use web_search::{SearchBackend, SearchResult, TavilyBackend, WebSearchTool};
pub use write::WriteTool;

pub fn all() -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(ReadTool),
        Arc::new(WriteTool),
        Arc::new(EditTool),
        Arc::new(GlobTool),
        Arc::new(GrepTool),
        Arc::new(ShellTool),
        Arc::new(ShellJobTool),
        Arc::new(WebFetchTool::default()),
        Arc::new(TodoTool),
        Arc::new(AskUserTool),
        // `web_search` is absent here on purpose: it needs a search API key, so `kithd` registers
        // it per session once `TAVILY_API_KEY` resolves (see `kithd/src/session.rs`).
    ]
}
