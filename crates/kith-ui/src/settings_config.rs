//! Pure owner-setting updates used by the settings page.

use kith_protocol::owner::{OwnerConfig, SandboxNetwork};
use kith_protocol::permission::PermissionMode;

/// Apply the settings page fields without dropping the rest of the owner configuration.
#[cfg_attr(not(any(feature = "gpui", feature = "web")), allow(dead_code))]
pub(super) fn updated_config(
    mut config: OwnerConfig,
    model: Option<String>,
    mode: PermissionMode,
    sandbox_enabled: bool,
    sandbox_network: SandboxNetwork,
) -> OwnerConfig {
    config.model.default = model;
    config.permissions.mode = mode;
    config.sandbox.enabled = sandbox_enabled;
    config.sandbox.network = sandbox_network;
    config
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::owner::{ModelPrefs, OwnerPermissions};

    #[test]
    fn saving_settings_updates_model_and_mode_but_keeps_other_fields() {
        let config = OwnerConfig {
            locale: Some("zh-CN".into()),
            color_mode: kith_protocol::owner::ColorMode::Dark,
            model: ModelPrefs { compaction_model: Some("provider/summary".into()), ..Default::default() },
            permissions: OwnerPermissions { mode: PermissionMode::Manual },
            memory: kith_protocol::owner::MemoryPrefs { global: false, ..Default::default() },
            ..OwnerConfig::default()
        };
        let saved =
            updated_config(config, Some("provider/model".into()), PermissionMode::Plan, false, SandboxNetwork::Enabled);
        assert_eq!(saved.locale.as_deref(), Some("zh-CN"));
        assert_eq!(saved.color_mode, kith_protocol::owner::ColorMode::Dark);
        assert!(!saved.memory.global);
        assert_eq!(saved.model.default.as_deref(), Some("provider/model"));
        assert_eq!(saved.model.compaction_model.as_deref(), Some("provider/summary"));
        assert_eq!(saved.permissions.mode, PermissionMode::Plan);
        assert!(!saved.sandbox.enabled);
        assert_eq!(saved.sandbox.network, SandboxNetwork::Enabled);
    }
}
