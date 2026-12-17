//! Settings tabs and their display order.

/// Settings tabs. All tabs but `Projects` hold owner-wide settings; `Projects` lists registered
/// projects and opens per-project settings on demand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(any(feature = "gpui", feature = "web")), allow(dead_code))]
pub(super) enum SettingsTab {
    General,
    Appearance,
    Preview,
    Model,
    Usage,
    Permissions,
    Plugins,
    Memory,
    Projects,
    #[cfg(feature = "gpui")]
    Connection,
    Devices,
    About,
}

#[cfg(any(feature = "gpui", feature = "web", test))]
impl SettingsTab {
    #[cfg(any(feature = "gpui", feature = "web"))]
    pub(super) fn icon(self) -> gpui_kit::assets::IconName {
        use gpui_kit::assets::IconName;
        match self {
            Self::General => IconName::SlidersHorizontal,
            Self::Appearance => IconName::Palette,
            Self::Preview => IconName::PanelsTopLeft,
            Self::Model => IconName::Bot,
            Self::Usage => IconName::ChartPie,
            Self::Permissions => IconName::ShieldCheck,
            Self::Plugins => IconName::Puzzle,
            Self::Memory => IconName::Brain,
            Self::Projects => IconName::Folder,
            #[cfg(feature = "gpui")]
            Self::Connection => IconName::Server,
            Self::Devices => IconName::MonitorSmartphone,
            Self::About => IconName::Info,
        }
    }

    pub(super) fn group_heading(self) -> Option<&'static str> {
        match self {
            Self::General => Some("settings-group-preferences"),
            Self::Model => Some("settings-group-workspace"),
            #[cfg(feature = "gpui")]
            Self::Connection => Some("settings-group-system"),
            #[cfg(not(feature = "gpui"))]
            Self::Devices => Some("settings-group-system"),
            _ => None,
        }
    }
}

/// Tabs in display order with their Fluent label keys.
#[cfg_attr(not(any(feature = "gpui", feature = "web")), allow(dead_code))]
pub(super) const SETTINGS_TABS: &[(SettingsTab, &str)] = &[
    (SettingsTab::General, "settings-tab-general"),
    (SettingsTab::Appearance, "settings-appearance"),
    (SettingsTab::Preview, "settings-tab-preview"),
    (SettingsTab::Model, "settings-tab-model"),
    (SettingsTab::Usage, "settings-tab-usage"),
    (SettingsTab::Permissions, "settings-tab-permissions"),
    (SettingsTab::Plugins, "settings-tab-plugins"),
    (SettingsTab::Memory, "settings-tab-memory"),
    (SettingsTab::Projects, "settings-tab-projects"),
    #[cfg(feature = "gpui")]
    (SettingsTab::Connection, "settings-tab-server"),
    (SettingsTab::Devices, "settings-tab-devices"),
    (SettingsTab::About, "settings-tab-about"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_groups_start_with_preferences_workspace_and_system() {
        let groups: Vec<_> = SETTINGS_TABS.iter().filter_map(|(tab, _)| tab.group_heading()).collect();
        assert_eq!(groups, ["settings-group-preferences", "settings-group-workspace", "settings-group-system"]);
    }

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
