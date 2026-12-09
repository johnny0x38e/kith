use crate::{Plugin, PluginError, PluginManifest};
use async_trait::async_trait;
use kith_protocol::ids::PluginId;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginState {
    Installed,
    Active,
    Failed,
    Disabled,
}

/// Owned by kithd. Implementations: static registry (M0/M1), directory-watching loader (M2).
///
/// Hot-plug contract: `enable`/`reload` build the new contribution set first, then swap it into the
/// tool registry atomically (a new `ToolRegistry` generation); turns already running keep their snapshot.
#[async_trait]
pub trait PluginHost: Send + Sync {
    async fn install(&self, plugin: Arc<dyn Plugin>) -> Result<(), PluginError>;
    async fn enable(&self, id: &PluginId) -> Result<(), PluginError>;
    async fn disable(&self, id: &PluginId) -> Result<(), PluginError>;
    async fn reload(&self, id: &PluginId) -> Result<(), PluginError>;
    async fn uninstall(&self, id: &PluginId) -> Result<(), PluginError>;
    async fn list(&self) -> Vec<(PluginManifest, PluginState)>;
}
