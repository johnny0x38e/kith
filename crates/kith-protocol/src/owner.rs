//! Owner configuration shared by the service and its clients.

use crate::permission::PermissionMode;
use crate::profile::{ModelPrefs, Persona, RunLimits};
use serde::{Deserialize, Serialize};

/// Settings read when creating a session. The file is the source of truth.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OwnerConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
    #[serde(default)]
    pub persona: Persona,
    #[serde(default)]
    pub model: ModelPrefs,
    #[serde(default)]
    pub limits: RunLimits,
    #[serde(default)]
    pub memory: MemoryPrefs,
    #[serde(default)]
    pub permissions: OwnerPermissions,
}

/// The default permission mode for new sessions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerPermissions {
    #[serde(default)]
    pub mode: PermissionMode,
}

/// Memory settings shared by the global and project layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryPrefs {
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    /// Allow agent proposals to become active without review in either layer.
    #[serde(default)]
    pub auto_adopt: bool,
    #[serde(default = "default_recall_limit")]
    pub recall_limit: u32,
}

fn enabled_by_default() -> bool {
    true
}

fn default_recall_limit() -> u32 {
    8
}

impl Default for MemoryPrefs {
    fn default() -> Self {
        Self { enabled: enabled_by_default(), auto_adopt: false, recall_limit: default_recall_limit() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_settings_default_to_review_and_manual_mode() {
        let config: OwnerConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(config, OwnerConfig::default());
        assert!(config.memory.enabled);
        assert!(!config.memory.auto_adopt);
        assert_eq!(config.memory.recall_limit, 8);
        assert_eq!(config.permissions.mode, PermissionMode::Manual);
    }

    #[test]
    fn owner_settings_round_trip_without_profile_fields() {
        let config = OwnerConfig {
            locale: Some("zh-CN".into()),
            model: ModelPrefs { compaction_model: Some("provider/summary".into()), ..ModelPrefs::default() },
            memory: MemoryPrefs { auto_adopt: true, ..MemoryPrefs::default() },
            permissions: OwnerPermissions { mode: PermissionMode::Plan },
            ..OwnerConfig::default()
        };
        let value = serde_json::to_value(&config).unwrap();
        assert_eq!(serde_json::from_value::<OwnerConfig>(value.clone()).unwrap(), config);
        assert!(value.get("plugins").is_none());
        assert!(value["memory"].get("use_user_memory").is_none());
        assert!(value["memory"].get("use_workspace_memory").is_none());
    }
}
