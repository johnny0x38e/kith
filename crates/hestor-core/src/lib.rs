//! hestor-core: everything that makes Hestor an *agent*, with no network server and no UI.
//!
//! hestd embeds this crate; tests and `hest --in-process` can embed it too.

pub mod agent;
pub mod audit;
pub mod compaction;
pub mod permission;
pub mod provider;
pub mod session;
pub mod subagent;

pub use agent::{Agent, AgentConfig, AgentError, EventSink};
pub use session::SessionState;
