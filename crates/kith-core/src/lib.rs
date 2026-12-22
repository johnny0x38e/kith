//! kith-core: everything that makes Kith an *agent*, with no network server and no UI.
//!
//! kithd embeds this crate; tests and `kith --in-process` can embed it too.

pub mod agent;
pub mod audit;
pub mod checkpoint;
pub mod compaction;
pub mod extensions;
pub mod instructions;
pub mod permission;
pub mod plugin_catalog;
pub mod provider;
pub mod redact;
pub mod session;
pub mod subagent;
pub mod turn_files;

pub use agent::{Agent, AgentConfig, AgentError, DEFAULT_MAX_STEPS, EventSink, TokenPricing, render_environment_block};
pub use instructions::{InstructionCache, InstructionEntry, InstructionRefresh};
pub use session::SessionState;
pub use subagent::{MAX_CONCURRENT_SUBAGENTS, SubagentResult, SubagentSpec};
