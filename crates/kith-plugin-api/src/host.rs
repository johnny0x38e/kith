use crate::{Plugin, PluginError, PluginManifest};
use async_trait::async_trait;
use kith_protocol::ids::PluginId;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginState {
    Installed,
    Active,
    Failed,
    Disabled,
}

/// Policy controlling automatic restart of crashed plugins with exponential backoff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestartPolicy {
    /// Maximum consecutive restart attempts before leaving the plugin in [`PluginState::Failed`].
    /// Set to `0` to disable automatic restarts.
    pub max_restarts: u32,
    /// Delay before the first restart attempt.
    pub initial_backoff: Duration,
    /// Upper bound on exponential backoff between attempts.
    pub max_backoff: Duration,
    /// Healthy uptime after which the consecutive restart counter resets to zero.
    pub stable_reset_after: Duration,
}

impl Default for RestartPolicy {
    fn default() -> Self {
        Self {
            max_restarts: 5,
            initial_backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(30),
            stable_reset_after: Duration::from_secs(60),
        }
    }
}

impl RestartPolicy {
    /// Compute the backoff delay for a 1-based restart attempt.
    pub fn delay_for_attempt(&self, attempt: u32) -> Duration {
        let shift = attempt.saturating_sub(1).min(30);
        let mult = 1u32.checked_shl(shift).unwrap_or(u32::MAX);
        self.initial_backoff.saturating_mul(mult).min(self.max_backoff)
    }
}

/// Lifecycle notification emitted by a [`PluginHost`] implementation when plugin state changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum PluginLifecycleEvent {
    Discovered { id: PluginId },
    Activated { id: PluginId, version: String, generation: u64 },
    Reloaded { id: PluginId, version: String, generation: u64 },
    ReloadFailed { id: PluginId, error: String },
    Disabled { id: PluginId },
    Uninstalled { id: PluginId },
    Crashed { id: PluginId, attempt: u32, max_attempts: u32, next_retry_ms: u64, error: String },
    Restarted { id: PluginId, attempt: u32, generation: u64 },
    Failed { id: PluginId, error: String },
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_policy_exponential_backoff_caps_at_max() {
        let policy = RestartPolicy {
            max_restarts: 5,
            initial_backoff: Duration::from_millis(100),
            max_backoff: Duration::from_millis(500),
            stable_reset_after: Duration::from_secs(60),
        };
        assert_eq!(policy.delay_for_attempt(1), Duration::from_millis(100));
        assert_eq!(policy.delay_for_attempt(2), Duration::from_millis(200));
        assert_eq!(policy.delay_for_attempt(3), Duration::from_millis(400));
        assert_eq!(policy.delay_for_attempt(4), Duration::from_millis(500));
        assert_eq!(policy.delay_for_attempt(10), Duration::from_millis(500));
    }
}
