//! kith-tools: the `Tool` abstraction shared by built-in tools and plugin-provided tools.

pub mod builtin;
pub mod jobs;
pub mod registry;
pub mod tool;

pub use jobs::{JobSink, JobSlot, ShellJobNotifier, ShellJobs};
pub use kith_sandbox::SandboxRuntime;
pub use registry::ToolRegistry;
pub use tool::{
    ActionAssessment, ReadTracker, TodoStore, Tool, ToolContext, ToolError, ToolOutput, ToolSpec, UserQuestionBroker,
    is_protected_path,
};
