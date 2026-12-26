//! kith-plugin-api
//!
//! A plugin is a unit that can be installed / enabled / disabled / reloaded at runtime and contributes
//! tools, hooks and (optionally) a memory provider. *How* it runs (builtin, child process, WASM
//! component) is a [`PluginRuntime`] detail hidden behind the [`Plugin`] trait; see docs §9.

pub mod hooks;
pub mod host;
pub mod manifest;
pub mod memory;
pub mod rpc;

use async_trait::async_trait;
use kith_tools::Tool;
use std::sync::Arc;

pub use hooks::{Hook, HookDecision, HookEvent};
pub use host::{PluginHost, PluginLifecycleEvent, PluginState, RestartPolicy};
pub use manifest::{Capability, PluginManifest, PluginRuntime};
pub use memory::MemoryProvider;

#[derive(Debug, thiserror::Error)]
pub enum PluginError {
    #[error("manifest invalid: {0}")]
    Manifest(String),
    #[error("capability not granted: {0}")]
    CapabilityDenied(String),
    #[error("plugin crashed or unreachable: {0}")]
    Unavailable(String),
    #[error("{0}")]
    Other(String),
}

/// What an activated plugin hands back to the host.
#[derive(Default)]
pub struct Contributions {
    pub tools: Vec<Arc<dyn Tool>>,
    pub hooks: Vec<Arc<dyn Hook>>,
    pub memory: Option<Arc<dyn MemoryProvider>>,
    /// Prompt section for the model, overriding the manifest's `prompt` when set (K-158).
    pub prompt: Option<String>,
}

/// Host services a plugin may call (all gated by granted [`Capability`]s).
#[async_trait]
pub trait HostApi: Send + Sync {
    /// Plugin-private key/value storage (scoped per plugin per workspace).
    async fn kv_get(&self, key: &str) -> Result<Option<Vec<u8>>, PluginError>;
    async fn kv_put(&self, key: &str, value: Vec<u8>) -> Result<(), PluginError>;
    /// Ask the host to start a new agent session (used by e.g. the scheduler plugin).
    async fn spawn_session(&self, prompt: String) -> Result<kith_protocol::ids::SessionId, PluginError>;
}

pub struct PluginContext {
    pub host: Arc<dyn HostApi>,
    /// Capabilities actually granted (subset of what the manifest requested).
    pub granted: Vec<Capability>,
}

#[async_trait]
pub trait Plugin: Send + Sync {
    fn manifest(&self) -> &PluginManifest;

    /// Called on install/enable/reload. Must be idempotent; returns the full contribution set which
    /// replaces any previous one atomically.
    async fn activate(&self, ctx: PluginContext) -> Result<Contributions, PluginError>;

    /// Called on disable/unload/reload. Release resources; in-flight tool calls are drained first.
    async fn deactivate(&self) -> Result<(), PluginError>;

    /// One-line OS sandbox status of the running plugin process (K-180), or `None` when the
    /// runtime is not a child process or has not started one yet.
    fn sandbox_status(&self) -> Option<String> {
        None
    }
}
