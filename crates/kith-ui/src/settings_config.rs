//! Settings tabs and their display order.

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

#[cfg(test)]
mod tests {
    use super::*;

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
}
