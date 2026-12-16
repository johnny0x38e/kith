//! Pure owner-setting updates and tab layout used by the settings page.

use kith_protocol::owner::{OwnerConfig, SandboxNetwork};
use kith_protocol::permission::PermissionMode;

/// Settings tabs. All tabs but `Projects` hold owner-wide settings; `Projects` lists registered
/// projects and opens per-project settings on demand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(any(feature = "gpui", feature = "web")), allow(dead_code))]
pub(super) enum SettingsTab {
    General,
    #[cfg(feature = "gpui")]
    Connection,
    Model,
    Usage,
    Permissions,
    Plugins,
    Memory,
    Projects,
    Devices,
    About,
}

/// Tabs in display order with their Fluent label keys.
#[cfg_attr(not(any(feature = "gpui", feature = "web")), allow(dead_code))]
pub(super) const SETTINGS_TABS: &[(SettingsTab, &str)] = &[
    (SettingsTab::General, "settings-tab-general"),
    #[cfg(feature = "gpui")]
    (SettingsTab::Connection, "settings-tab-server"),
    (SettingsTab::Model, "settings-tab-model"),
    (SettingsTab::Usage, "settings-tab-usage"),
    (SettingsTab::Permissions, "settings-tab-permissions"),
    (SettingsTab::Plugins, "settings-tab-plugins"),
    (SettingsTab::Memory, "settings-tab-memory"),
    (SettingsTab::Projects, "settings-tab-projects"),
    (SettingsTab::Devices, "settings-tab-devices"),
    (SettingsTab::About, "settings-tab-about"),
];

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
    fn projects_tab_sits_after_memory_and_tab_keys_are_unique() {
        let tabs: Vec<_> = SETTINGS_TABS.iter().map(|(tab, _)| *tab).collect();
        let memory = tabs.iter().position(|tab| *tab == SettingsTab::Memory);
        let projects = tabs.iter().position(|tab| *tab == SettingsTab::Projects);
        assert_eq!(projects, memory.map(|index| index + 1));
        let mut keys: Vec<_> = SETTINGS_TABS.iter().map(|(_, key)| *key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), SETTINGS_TABS.len());
    }

    #[test]
    fn saving_settings_updates_model_and_mode_but_keeps_other_fields() {
        let config = OwnerConfig {
            locale: Some("zh-CN".into()),
            color_mode: kith_protocol::owner::ColorMode::Dark,
            app_icon: kith_protocol::owner::AppIcon::Perched,
            conversation_width: kith_protocol::owner::ConversationWidth::Full,
            model: ModelPrefs { compaction_model: Some("provider/summary".into()), ..Default::default() },
            permissions: OwnerPermissions { mode: PermissionMode::Manual },
            memory: kith_protocol::owner::MemoryPrefs { global: false, ..Default::default() },
            ..OwnerConfig::default()
        };
        let saved =
            updated_config(config, Some("provider/model".into()), PermissionMode::Plan, false, SandboxNetwork::Enabled);
        assert_eq!(saved.locale.as_deref(), Some("zh-CN"));
        assert_eq!(saved.color_mode, kith_protocol::owner::ColorMode::Dark);
        assert_eq!(saved.app_icon, kith_protocol::owner::AppIcon::Perched);
        assert_eq!(saved.conversation_width, kith_protocol::owner::ConversationWidth::Full);
        assert!(!saved.memory.global);
        assert_eq!(saved.model.default.as_deref(), Some("provider/model"));
        assert_eq!(saved.model.compaction_model.as_deref(), Some("provider/summary"));
        assert_eq!(saved.permissions.mode, PermissionMode::Plan);
        assert!(!saved.sandbox.enabled);
        assert_eq!(saved.sandbox.network, SandboxNetwork::Enabled);
    }
}
