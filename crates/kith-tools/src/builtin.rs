//! Built-in coding tools. Intentionally few and sharp (Pi/Claude Code style).

mod ask_user;
mod bash;
mod edit;
mod glob;
mod grep;
mod read;
mod todo;
mod web_fetch;
mod write;

use crate::tool::Tool;
use std::sync::Arc;

pub use ask_user::AskUserTool;
pub use bash::{BashTool, CommandAnalysis, SubCommand, WriteRedirect, analyze_command};
pub use edit::EditTool;
pub use glob::GlobTool;
pub use grep::GrepTool;
pub use read::ReadTool;
pub use todo::TodoTool;
pub use web_fetch::{WebFetchPolicy, WebFetchTool};
pub use write::WriteTool;

pub fn all() -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(ReadTool),
        Arc::new(WriteTool),
        Arc::new(EditTool),
        Arc::new(GlobTool),
        Arc::new(GrepTool),
        Arc::new(BashTool),
        Arc::new(WebFetchTool::default()),
        Arc::new(TodoTool),
        Arc::new(AskUserTool),
    ]
}
