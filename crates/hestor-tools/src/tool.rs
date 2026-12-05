use async_trait::async_trait;
use hestor_protocol::ids::SessionId;
use hestor_protocol::permission::Risk;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use tokio_util::sync::CancellationToken;

/// Static description sent to the model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    /// `snake_case`, unique. Plugin tools are namespaced `plugin_id.tool` by the registry.
    pub name: String,
    pub description: String,
    /// JSON Schema for the input object.
    pub input_schema: Value,
    /// Tools that never mutate anything may run in parallel and in `plan` mode.
    pub read_only: bool,
}

/// What the permission engine needs to know about one concrete invocation.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionAssessment {
    /// Dotted action, e.g. `fs.read`, `fs.write`, `bash.exec`.
    pub action: String,
    /// Path / command / URL, used for rule matching.
    pub resource: String,
    /// Tool's own risk estimate; the permission engine may raise (never lower) it.
    pub risk: Risk,
    pub summary: String,
}

#[derive(Clone)]
pub struct ToolContext {
    pub session_id: SessionId,
    /// Working directory of the session (tools resolve relative paths against it).
    pub cwd: PathBuf,
    pub cancel: CancellationToken,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    pub content: String,
    pub is_error: bool,
}

impl ToolOutput {
    pub fn ok(content: impl Into<String>) -> Self {
        Self { content: content.into(), is_error: false }
    }
    pub fn err(content: impl Into<String>) -> Self {
        Self { content: content.into(), is_error: true }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("cancelled")]
    Cancelled,
    #[error("not implemented: {0}")]
    NotImplemented(&'static str),
}

#[async_trait]
pub trait Tool: Send + Sync {
    fn spec(&self) -> ToolSpec;

    /// Pure, side-effect free classification of `input`; called *before* permission checks.
    fn assess(&self, input: &Value, ctx: &ToolContext) -> Result<ActionAssessment, ToolError>;

    /// Execute. Errors that the model can recover from should be `Ok(ToolOutput::err(..))`;
    /// `Err` is for infrastructure failures.
    async fn call(&self, input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError>;
}

pub(crate) fn str_field<'a>(input: &'a Value, key: &str) -> Result<&'a str, ToolError> {
    input
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::InvalidInput(format!("missing string field `{key}`")))
}

pub(crate) fn resolve(ctx: &ToolContext, p: &str) -> PathBuf {
    let p = PathBuf::from(p);
    if p.is_absolute() { p } else { ctx.cwd.join(p) }
}
