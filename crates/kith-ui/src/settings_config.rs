//! Settings tabs and their display order.

/// Settings tabs. All tabs but `Projects` hold owner-wide settings; `Projects` lists registered
/// projects and opens per-project settings on demand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(any(feature = "gpui", feature = "web")), allow(dead_code))]
pub(super) enum SettingsTab {
    General,
    Appearance,
    Preview,
    Connection,
    Model,
    Usage,
    Projects,
    Archive,
    Memory,
    Tools,
    Mcp,
    Skills,
    Plugins,
    Permissions,
    Network,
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
            Self::Connection => IconName::Server,
            Self::Model => IconName::Bot,
            Self::Usage => IconName::ChartPie,
            Self::Projects => IconName::Folder,
            Self::Archive => IconName::Archive,
            Self::Memory => IconName::Brain,
            Self::Tools => IconName::Wrench,
            Self::Mcp => IconName::Plug,
            Self::Skills => IconName::Sparkles,
            Self::Plugins => IconName::Puzzle,
            Self::Permissions => IconName::ShieldCheck,
            Self::Network => IconName::Plug,
            Self::Devices => IconName::MonitorSmartphone,
            Self::About => IconName::Info,
        }
    }

    pub(super) fn group_heading(self) -> Option<&'static str> {
        match self {
            Self::General => Some("settings-group-app"),
            Self::Model => Some("settings-group-models"),
            Self::Projects => Some("settings-group-projects"),
            Self::Memory => Some("settings-group-extensions"),
            Self::Permissions => Some("settings-group-security"),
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
    (SettingsTab::Connection, "settings-tab-server"),
    (SettingsTab::Model, "settings-tab-model"),
    (SettingsTab::Usage, "settings-tab-usage"),
    (SettingsTab::Projects, "settings-tab-projects"),
    (SettingsTab::Archive, "settings-tab-archive"),
    (SettingsTab::Memory, "settings-tab-memory"),
    (SettingsTab::Tools, "settings-tab-tools"),
    (SettingsTab::Mcp, "settings-tab-mcp"),
    (SettingsTab::Skills, "settings-tab-skills"),
    (SettingsTab::Plugins, "settings-tab-plugins"),
    (SettingsTab::Permissions, "settings-tab-permissions"),
    (SettingsTab::Network, "settings-tab-network"),
    (SettingsTab::Devices, "settings-tab-devices"),
    (SettingsTab::About, "settings-tab-about"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_groups_match_expected_order() {
        let groups: Vec<_> = SETTINGS_TABS.iter().filter_map(|(tab, _)| tab.group_heading()).collect();
        assert_eq!(
            groups,
            [
                "settings-group-app",
                "settings-group-models",
                "settings-group-projects",
                "settings-group-extensions",
                "settings-group-security",
            ]
        );
        #[cfg(feature = "gpui")]
        {
            let tabs: Vec<_> = SETTINGS_TABS.iter().map(|(tab, _)| *tab).collect();
            let connection = tabs.iter().position(|tab| *tab == SettingsTab::Connection).unwrap();
            let model = tabs.iter().position(|tab| *tab == SettingsTab::Model).unwrap();
            assert!(connection < model, "Services belongs in the upper App section");
        }
        let tabs: Vec<_> = SETTINGS_TABS.iter().map(|(tab, _)| *tab).collect();
        let permissions = tabs.iter().position(|tab| *tab == SettingsTab::Permissions).unwrap();
        assert_eq!(
            &tabs[permissions..permissions + 3],
            &[SettingsTab::Permissions, SettingsTab::Network, SettingsTab::Devices]
        );
        assert!(SettingsTab::Network.group_heading().is_none());
        assert!(SettingsTab::Devices.group_heading().is_none());
        assert_eq!(SETTINGS_TABS.last().map(|(tab, _)| *tab), Some(SettingsTab::About));
        assert!(SettingsTab::About.group_heading().is_none());
    }

    #[test]
    fn extension_tabs_are_grouped_together_and_tab_keys_are_unique() {
        let tabs: Vec<_> = SETTINGS_TABS.iter().map(|(tab, _)| *tab).collect();
        let memory = tabs.iter().position(|tab| *tab == SettingsTab::Memory).unwrap();
        assert_eq!(
            &tabs[memory..memory + 5],
            &[SettingsTab::Memory, SettingsTab::Tools, SettingsTab::Mcp, SettingsTab::Skills, SettingsTab::Plugins]
        );
        let mut keys: Vec<_> = SETTINGS_TABS.iter().map(|(_, key)| *key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), SETTINGS_TABS.len());
    }
}
