pub(super) mod dialogs;
pub(super) mod mcp;
mod rules;

use super::app::AppView;
use super::chat::{PERMISSION_MODES, mode_desc_key, mode_key, permission_mode_menu};
use super::i18n::{t, t_args};
use super::live::UiCmd;
use super::session_actions::session_label;
use super::settings_config::{SETTINGS_TABS, SettingsTab};
use super::tooltip::CaptionTooltipExt as _;
use crate::theme::{KithTextStyle as _, KithTheme as _, KithTokens, tokens};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, Theme, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_client::SessionSummary;
use kith_protocol::config::{
    AccentColor, AppIcon, ConversationWidth, DiffChangeStyle, DiffLayout, DisplayPrefs, EditorTheme, PreviewLayout,
    SandboxNetwork,
};
use kith_protocol::permission::{PermissionMode, RuleScope};
use kith_protocol::usage::UsageSummary;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ProjectDetailTab {
    General,
    Memory,
    Permissions,
    Plugins,
    Skills,
    Mcp,
}

pub(super) struct SettingsPage {
    pub(super) editor_failure: Option<String>,
    pub(super) errors: super::error_ui::FieldErrors,
    editor_dialog: Option<(dialogs::SettingsEditor, gpui_kit::component::dialog::DialogId)>,
    pub(super) connection: super::connection::ConnectionForm,
    pub(super) tab: SettingsTab,
    /// Project shown in the Projects tab; `None` shows the project list overview.
    pub(super) project_id: Option<kith_protocol::ids::ProjectId>,
    pub(super) project_tab: ProjectDetailTab,
    expanded_skills: HashSet<String>,
    pub(super) mcp: mcp::McpState,
    pub(super) models: super::model_settings::ModelSettingsState,
    pub(super) rule_editor: Option<rules::RuleEditor>,
    pub(super) memory_saving: bool,
    /// Memory list order; newest updated first unless the user switches to oldest first.
    memory_oldest_first: bool,
    pub(super) device_label: Entity<InputState>,
    pub(super) device_result: Option<kith_protocol::auth::IssuedDeviceToken>,
    pub(super) login_link: Option<kith_protocol::auth::IssuedLoginCode>,
    pub(super) login_link_pending: Option<u64>,
    pub(super) tailscale_pending: bool,
    /// Shows proxy, link-local, and Tailscale IPv6 addresses in the LAN card.
    pub(super) show_other_remote_urls: bool,
    pub(super) owner_password: Entity<InputState>,
    pub(super) search_api_key: Entity<InputState>,
    pub(super) web_fetch_domains: Entity<TextareaState>,
    pub(super) web_fetch_status: Option<String>,
    pub(super) proxy_url: Entity<InputState>,
    pub(super) archive_search: Entity<InputState>,
    /// `None` shows every project. `Some(None)` shows sessions with no project.
    pub(super) archive_filter: Option<Option<kith_protocol::ids::ProjectId>>,
}

fn is_visible_plugin(plugin: &kith_client::PluginSummary) -> bool {
    plugin.id != kith_protocol::plugins::MEMORY && !matches!(plugin.runtime.as_str(), "mcp_stdio" | "mcp_http")
}

fn web_search_key_placeholder(settings: &kith_protocol::config::WebSearchSettings) -> SharedString {
    if settings.key_from_env || settings.has_stored_key { t("settings-web-search-keep-key") } else { "tvly-…".into() }
}

/// Log severity parsed from a `tracing` text line for the developer-mode viewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl LogLevel {
    fn label(self) -> &'static str {
        match self {
            LogLevel::Error => "ERROR",
            LogLevel::Warn => "WARN",
            LogLevel::Info => "INFO",
            LogLevel::Debug => "DEBUG",
            LogLevel::Trace => "TRACE",
        }
    }
}

/// One parsed daemon log line: `time`, `level`, and the rest (`target: message fields`).
struct ParsedLogLine<'a> {
    time: &'a str,
    level: LogLevel,
    message: &'a str,
}

/// Short display form for the viewer: `2026-12-28T19:46:04.058+08:00` -> `12-28 19:46:04`.
/// The log file keeps the full RFC 3339 stamp; only the desktop column is shortened
/// (year, milliseconds and offset are not needed to scan recent lines).
fn short_log_time(time: &str) -> String {
    let Some((date, clock)) = time.split_once('T') else {
        return time.to_owned();
    };
    let month_day = date.get(5..).unwrap_or(date);
    let seconds = clock.get(..8).unwrap_or(clock);
    format!("{month_day} {seconds}")
}

/// Parse a `tracing` fmt line (`2026-12-28T01:44:04.123+08:00  INFO target: message`).
/// Returns `None` for continuation lines and anything that does not start with a
/// timestamp followed by a known level word.
fn parse_log_line(line: &str) -> Option<ParsedLogLine<'_>> {
    let (time, rest) = line.split_once(' ')?;
    if time.is_empty() || !time.contains('T') {
        return None;
    }
    let rest = rest.trim_start();
    let (word, message) = rest.split_once(char::is_whitespace)?;
    let level = match word {
        "ERROR" => LogLevel::Error,
        "WARN" => LogLevel::Warn,
        "INFO" => LogLevel::Info,
        "DEBUG" => LogLevel::Debug,
        "TRACE" => LogLevel::Trace,
        _ => return None,
    };
    Some(ParsedLogLine { time, level, message: message.trim_start() })
}

pub(super) fn usage_line(scope: &str, summary: &UsageSummary) -> gpui_kit::SharedString {
    t_args(
        "settings-usage-line",
        &[
            ("scope", kith_i18n::FluentValue::from(scope)),
            ("input", kith_i18n::FluentValue::from(summary.usage.input_tokens)),
            ("output", kith_i18n::FluentValue::from(summary.usage.output_tokens)),
            ("cost", kith_i18n::FluentValue::from(format!("{:.4}", summary.cost_usd).as_str())),
            ("cache", kith_i18n::FluentValue::from(super::context_usage::cache_hit_label(&summary.usage).as_str())),
        ],
    )
}

impl AppView {
    pub(super) fn show_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.artifacts_page = None;
        self.artifacts_search_sub = None;
        self.open_settings_at(SettingsTab::General, None, window, cx);
        self.mobile.open_settings_list();
    }

    /// Open settings at `tab`. With `SettingsTab::Projects`, `Some(project)` jumps straight to
    /// that project's detail page while `None` opens the project list overview.
    pub(super) fn open_settings_at(
        &mut self,
        tab: SettingsTab,
        project: Option<kith_protocol::ids::ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mobile.dismiss_overlay();
        self.mobile.open_settings_detail();
        let newly_opened = self.settings.is_none();
        if newly_opened {
            if window.has_active_dialog(cx) {
                window.close_dialog(cx);
            }
            self.init_settings_page(window, cx);
        }
        if let Some(page) = &mut self.settings
            && tab == SettingsTab::Projects
        {
            page.project_id = project.filter(|id| self.projects.iter().any(|p| &p.id == id));
            page.project_tab = ProjectDetailTab::General;
        }
        self.select_settings_tab(tab, cx);
        if newly_opened {
            self.settings_focus.focus(window, cx);
        }
    }

    /// Switch tabs from the Settings navigation bar, returning Projects to its list overview.
    pub(super) fn switch_settings_tab(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        if let Some(page) = &mut self.settings
            && tab == SettingsTab::Projects
        {
            page.project_id = None;
            page.project_tab = ProjectDetailTab::General;
        }
        self.select_settings_tab(tab, cx);
    }

    /// Switch tabs and load what the new tab lists.
    fn select_settings_tab(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        let can_manage_services = self.can_manage_services();
        let Some(page) = &mut self.settings else { return };
        page.expanded_skills.clear();
        page.login_link = None;
        page.login_link_pending = None;
        page.tab = tab;
        match tab {
            SettingsTab::Memory => {
                self.editing_memory = None;
                let _ = self.cmd_tx.unbounded_send(UiCmd::ListMemories {
                    scope: kith_protocol::memory::MemoryScope::Global,
                    project: None,
                });
            }
            SettingsTab::Tools => {
                if let Some(page) = &mut self.settings {
                    page.web_fetch_status = None;
                }
                let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshWebSearch);
            }
            SettingsTab::Plugins => {
                let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshPlugins { project: None });
            }
            SettingsTab::Permissions => {
                let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshPlugins { project: None });
            }
            SettingsTab::Mcp => {
                page.mcp.reset();
                let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshPlugins { project: None });
                let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshMcp);
            }
            SettingsTab::Skills => {
                let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshSkills { project: None });
            }
            SettingsTab::Projects => self.refresh_project_settings(),
            SettingsTab::Archive => {
                let _ = self.cmd_tx.unbounded_send(UiCmd::ListArchivedSessions);
            }
            SettingsTab::Connection => {
                if !can_manage_services {
                    page.tab = SettingsTab::General;
                } else {
                    #[cfg(not(feature = "gpui"))]
                    let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshServices);
                }
            }
            SettingsTab::Devices if !self.is_saved_remote_service() => {
                let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshDevices);
                let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshRemote);
                let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshAuthMethods);
            }
            SettingsTab::Logs => {
                let _ = self.cmd_tx.unbounded_send(UiCmd::RecentLogs(200));
            }
            _ => {}
        }
        cx.notify();
    }

    /// Re-fetch the daemon's recent log lines for the developer-mode log viewer.
    pub(super) fn refresh_recent_logs(&mut self, cx: &mut Context<Self>) {
        let _ = self.cmd_tx.unbounded_send(UiCmd::RecentLogs(200));
        cx.notify();
    }

    /// Reload plugin overrides and project memories for the project picked in the Projects tab.
    fn refresh_project_settings(&mut self) {
        let Some(project) = self.settings.as_ref().and_then(|page| page.project_id.clone()) else { return };
        let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshPlugins { project: Some(project.clone()) });
        let _ = self.cmd_tx.unbounded_send(UiCmd::ListMemories {
            scope: kith_protocol::memory::MemoryScope::Project,
            project: Some(project.clone()),
        });
        let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshSkills { project: Some(project) });
    }

    fn init_settings_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let device_label = cx.new(|cx| InputState::new(window, cx).placeholder(t("settings-device-label-placeholder")));
        let owner_password =
            cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(t("settings-password-placeholder")));
        let search_placeholder = web_search_key_placeholder(&self.web_search);
        let search_api_key = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(search_placeholder));
        let archive_search = cx.new(|cx| InputState::new(window, cx).placeholder(t("settings-archive-search")));
        let initial_domains = self.config.web_fetch.allowed_domains.join("\n");
        let web_fetch_domains = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).auto_grow(2, 5).placeholder("docs.rs, *.rust-lang.org");
            if !initial_domains.is_empty() {
                state.set_value(&initial_domains, window, cx);
            }
            state
        });
        let initial_proxy = self.config.proxy_url.clone().unwrap_or_default();
        let proxy_url = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("http://127.0.0.1:7890");
            if !initial_proxy.is_empty() {
                state.set_value(&initial_proxy, window, cx);
            }
            state
        });
        let models = super::model_settings::ModelSettingsState::new(window, cx);
        self.settings = Some(SettingsPage {
            editor_dialog: None,
            editor_failure: None,
            errors: Default::default(),
            connection: super::connection::ConnectionForm::new(window, cx),
            tab: SettingsTab::General,
            project_id: None,
            project_tab: ProjectDetailTab::General,
            expanded_skills: HashSet::new(),
            mcp: mcp::McpState::new(window, cx),
            models,
            device_label,
            device_result: None,
            login_link: None,
            login_link_pending: None,
            tailscale_pending: false,
            show_other_remote_urls: false,
            owner_password,
            search_api_key,
            web_fetch_domains,
            web_fetch_status: None,
            proxy_url,
            rule_editor: None,
            memory_saving: false,
            memory_oldest_first: false,
            archive_search,
            archive_filter: None,
        });
        let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshRules);
        let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshVersion);
        let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshWebSearch);
        self.refresh_plugins();
        let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshSkills { project: None });
    }

    fn save_web_search_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.settings else { return };
        let key = page.search_api_key.read(cx).value().trim().to_owned();
        if key.is_empty() {
            if !(self.web_search.key_from_env || self.web_search.has_stored_key) {
                page.errors.report(&page.search_api_key, t("settings-api-key-enter"), window, cx);
            }
            cx.notify();
            return;
        }
        let req = kith_protocol::config::SaveWebSearchRequest { api_key: Some(key), clear_api_key: false };
        if self.cmd_tx.unbounded_send(UiCmd::SaveWebSearch(req)).is_err() {
            super::error_ui::push_error(t("settings-link-closed"), window, cx);
        }
        cx.notify();
    }

    pub(super) fn refresh_web_search_placeholder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = web_search_key_placeholder(&self.web_search);
        if let Some(page) = &self.settings {
            page.search_api_key.update(cx, |state, cx| state.set_placeholder(placeholder, window, cx));
        }
    }

    fn clear_web_search_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let req = kith_protocol::config::SaveWebSearchRequest { api_key: None, clear_api_key: true };
        if self.cmd_tx.unbounded_send(UiCmd::SaveWebSearch(req)).is_err() {
            super::error_ui::push_error(t("settings-link-closed"), window, cx);
        }
        cx.notify();
    }

    fn save_proxy_url(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.settings.as_mut() else { return };
        let input = page.proxy_url.clone();
        let value = input.read(cx).value().trim().to_owned();
        input.update(cx, |state, cx| state.set_value(&value, window, cx));
        let mut config = self.config.clone();
        config.proxy_url = (!value.is_empty()).then_some(value);
        let cmd = UiCmd::SaveConfig {
            previous: Box::new(self.config_base.clone()),
            config: Box::new(config),
            dismiss: false,
        };
        if self.cmd_tx.unbounded_send(cmd).is_err() {
            super::error_ui::push_error(t("settings-link-closed"), window, cx);
        }
        cx.notify();
    }

    fn save_web_fetch_domains(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.settings.as_ref().map(|page| page.web_fetch_domains.clone()) else { return };
        let domains = parse_allowed_domains(input.read(cx).value().as_ref());
        let formatted = domains.join("\n");
        input.update(cx, |state, cx| state.set_value(&formatted, window, cx));
        self.config.web_fetch.allowed_domains = domains;
        if let Some(page) = &mut self.settings {
            page.web_fetch_status = Some(t("settings-web-fetch-saved").to_string());
        }
        self.save_config(false, window, cx);
        self.close_settings_editor(dialogs::SettingsEditor::WebFetchDomains, window, cx);
        cx.notify();
    }

    fn open_web_fetch_domains_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        {
            let domains = self.config.web_fetch.allowed_domains.join("\n");
            if let Some(page) = &self.settings {
                page.web_fetch_domains.update(cx, |state, cx| state.set_value(&domains, window, cx));
            }
        }
        self.open_settings_editor(
            dialogs::SettingsEditor::WebFetchDomains,
            t("settings-web-fetch-domains"),
            |this, cx| {
                let Some(page) = &this.settings else { return div().into_any_element() };
                let theme = cx.theme().clone();
                let body = settings_dialog_field(
                    &theme,
                    t("settings-web-fetch-domains"),
                    Some(t("settings-web-fetch-domains-hint")),
                    crate::focus::blur_on_outside_press(
                        &page.web_fetch_domains,
                        Textarea::new(&page.web_fetch_domains).rounded(px(tokens::CONTROL_RADIUS)),
                    ),
                );
                let mut actions = super::session_actions::dialog_actions();
                if !this.config.web_fetch.allowed_domains.is_empty() {
                    // Clear stays inside the dialog so the user can still type a new list.
                    actions = actions.child(
                        super::session_actions::dialog_action_button(Button::new("clear-web-fetch-domains"))
                            .ghost()
                            .label(t("settings-web-fetch-clear"))
                            .on_click(cx.listener(|view, _, window, cx| {
                                if let Some(page) = &view.settings {
                                    page.web_fetch_domains.update(cx, |state, cx| state.set_value("", window, cx));
                                }
                            })),
                    );
                }
                let actions =
                    actions.child(dialogs::cancel_button("web-fetch-domains-cancel", t("memory-cancel"), false)).child(
                        super::session_actions::dialog_action_button(Button::new("save-web-fetch-domains"))
                            .primary()
                            .label(t("settings-provider-save"))
                            .on_click(cx.listener(|view, _, window, cx| view.save_web_fetch_domains(window, cx))),
                    );
                super::session_actions::dialog_form(body, actions)
            },
            |_| true,
            window,
            cx,
        );
    }

    fn create_device_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.settings else { return };
        let label = page.device_label.read(cx).value().trim().to_owned();
        if label.is_empty() {
            page.errors.report(&page.device_label, t("settings-device-label-required"), window, cx);
        } else if self.cmd_tx.unbounded_send(UiCmd::CreateDevice { label }).is_err() {
            super::error_ui::push_error(t("settings-link-closed"), window, cx);
        }
        cx.notify();
    }

    fn change_language(&mut self, locale: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let connecting = self.link == t("link-connecting").as_ref();
        self.ui_prefs.locale = locale.map(str::to_owned);
        super::i18n::apply_saved_locale(self.ui_prefs.locale.as_deref());
        self.sync_composer_placeholder(window, cx);
        if connecting {
            self.link = t("link-connecting").to_string();
        }
        self.save_ui_prefs(window, cx);
        cx.notify();
    }

    fn set_memory_write_mode(
        &mut self,
        mode: kith_protocol::memory::MemoryWriteMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.config.memory.write_mode = mode;
        self.save_config(false, window, cx);
        cx.notify();
    }

    fn set_global_memory(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.config.memory.global = enabled;
        self.save_config(false, window, cx);
        let _ = self
            .cmd_tx
            .unbounded_send(UiCmd::ListMemories { scope: kith_protocol::memory::MemoryScope::Global, project: None });
        cx.notify();
    }

    pub(super) fn render_settings_page(
        &self,
        page: &SettingsPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let radii = gpui_kit::component::window_corner_radii(window, cx);
        let narrow = f32::from(window.viewport_size().width) < tokens::SETTINGS_NARROW_BREAKPOINT;
        let title = tab_label(page.tab);
        let cards = self.settings_cards(page, &theme, &kit, cx);
        let mut content = v_flex()
            .id("settings-content")
            .test_support()
            .w_full()
            .max_w(px(tokens::SETTINGS_PAGE_MAX_WIDTH + 2. * tokens::SETTINGS_CONTENT_INSET))
            .mx_auto()
            .px(px(tokens::SETTINGS_CONTENT_INSET))
            .pt(px(tokens::SPACE_4))
            .pb(px(tokens::SPACE_6))
            .gap(px(tokens::SPACE_4));
        for card in cards {
            content = content.child(card);
        }
        if let Some(link) = self.link_notice(cx) {
            content = content.child(link);
        }
        let body = if narrow {
            let workspace_bg = self.workspace_surface_color(&theme);
            let service_label = self.settings_current_service_label();
            let can_manage_services = self.can_manage_services();
            let tab_choices: Vec<(SettingsTab, Option<&'static str>, SettingsChoice)> = SETTINGS_TABS
                .iter()
                .copied()
                .filter(|(tab, _)| {
                    (*tab != SettingsTab::Connection || can_manage_services)
                        && (*tab != SettingsTab::Logs || self.ui_prefs.developer_mode)
                })
                .map(|(tab, key)| {
                    let handler = cx.listener(move |this, _, _, cx| this.switch_settings_tab(tab, cx));
                    (tab, tab.group_heading(), choice(t(key), page.tab == tab, handler))
                })
                .collect();
            let top_content = h_flex()
                .w_full()
                .h_full()
                .px(px(tokens::SPACE_2))
                .gap(px(tokens::SPACE_2))
                .items_center()
                .child(
                    Button::new("settings-back")
                        .ghost()
                        .h(px(tokens::SIDEBAR_ROW_HEIGHT))
                        .w(px(tokens::SIDEBAR_ROW_HEIGHT))
                        .rounded(px(tokens::RADIUS_PILL))
                        .icon(IconName::ChevronLeft)
                        .caption_tooltip(t("settings-close"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.settings = None;
                            cx.notify();
                        })),
                )
                .child(div().flex_1().min_w_0().child(settings_tab_menu_button(
                    "nav-tab-menu",
                    title.clone(),
                    service_label,
                    tab_choices,
                    &kit,
                )))
                .child(
                    Button::new("settings-close-narrow")
                        .ghost()
                        .h(px(tokens::SIDEBAR_ROW_HEIGHT))
                        .w(px(tokens::SIDEBAR_ROW_HEIGHT))
                        .rounded(px(tokens::RADIUS_PILL))
                        .icon(IconName::Close)
                        .caption_tooltip(t("settings-close"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.settings = None;
                            cx.notify();
                        })),
                );
            v_flex()
                .size_full()
                .min_h_0()
                .rounded_bl(radii.bottom_left)
                .rounded_br(radii.bottom_right)
                .overflow_hidden()
                .bg(workspace_bg)
                .child(super::chrome::column_bar(
                    div().id("settings-top-bar"),
                    workspace_bg,
                    true,
                    true,
                    window,
                    top_content,
                ))
                .child(div().flex_1().min_h_0().overflow_y_scrollbar().id("settings-scroll-narrow").child(content))
                .into_any_element()
        } else {
            let rail_header = h_flex()
                .w_full()
                .h_full()
                .px(px(tokens::SPACE_2))
                .gap(px(tokens::SPACE_1))
                .items_center()
                .child(
                    Button::new("settings-back-wide")
                        .ghost()
                        .h(px(tokens::SETTINGS_CONTROL_HEIGHT))
                        .w(px(tokens::SETTINGS_CONTROL_HEIGHT))
                        .rounded(px(tokens::RADIUS_PILL))
                        .icon(IconName::ChevronLeft)
                        .caption_tooltip(t("settings-close"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.settings = None;
                            cx.notify();
                        })),
                )
                .child(div().text_title().truncate().child(t("sidebar-settings")));
            let content_header = h_flex()
                .w_full()
                .h_full()
                .pl(px(tokens::SETTINGS_CONTENT_INSET))
                .pr(px(tokens::SPACE_2 + 2.))
                .items_center()
                .justify_between()
                .child(div().id("settings-title").test_support().text_title().child(title))
                .child(
                    Button::new("settings-close")
                        .ghost()
                        .h(px(tokens::SETTINGS_CONTROL_HEIGHT))
                        .w(px(tokens::SETTINGS_CONTROL_HEIGHT))
                        .rounded(px(tokens::RADIUS_PILL))
                        .icon(IconName::Close)
                        .caption_tooltip(t("settings-close"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.settings = None;
                            cx.notify();
                        })),
                );
            let sidebar_bg = self.sidebar_surface_color(&theme);
            let workspace_bg = self.workspace_surface_color(&theme);
            let rail_bar_bg = if self.has_wallpaper() || self.sidebar_blur_active() {
                gpui_kit::transparent_black()
            } else {
                theme.sidebar
            };
            let mut right = v_flex()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .h_full()
                .bg(workspace_bg)
                .rounded_br(radii.bottom_right)
                .child(super::chrome::column_bar(
                    div().id("settings-content-bar"),
                    workspace_bg,
                    false,
                    true,
                    window,
                    content_header,
                ))
                .child(div().flex_1().min_h_0().overflow_y_scrollbar().id("settings-scroll").child(content));
            if super::chrome::SEPARATE_BAR {
                right = right.rounded_tl(px(tokens::WORKSPACE_RADIUS)).overflow_hidden();
            }
            h_flex()
                .size_full()
                .min_h_0()
                .child(
                    v_flex()
                        .w(px(tokens::SETTINGS_RAIL_WIDTH))
                        .h_full()
                        .flex_none()
                        .rounded_bl(radii.bottom_left)
                        .bg(sidebar_bg)
                        .when(!super::chrome::SEPARATE_BAR, |rail| rail.border_r_1().border_color(theme.border))
                        .child(super::chrome::column_bar(
                            div().id("settings-rail-bar"),
                            rail_bar_bg,
                            true,
                            false,
                            window,
                            rail_header,
                        ))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scrollbar()
                                .id("settings-nav")
                                .px(px(tokens::SPACE_2))
                                .pt(px(tokens::SPACE_4))
                                .pb(px(tokens::SPACE_1))
                                .gap(px(tokens::SPACE_0_5))
                                .children(
                                    SETTINGS_TABS
                                        .iter()
                                        .copied()
                                        .filter(|(tab, _)| {
                                            (*tab != SettingsTab::Connection || self.can_manage_services())
                                                && (*tab != SettingsTab::Logs || self.ui_prefs.developer_mode)
                                        })
                                        .map(|(tab, key)| {
                                            self.settings_nav_item(tab, key, page.tab == tab, &theme, cx)
                                        }),
                                ),
                        ),
                )
                .child(right)
                .into_any_element()
        };
        div()
            .id("settings-page")
            .test_support()
            .size_full()
            .min_h_0()
            .track_focus(&self.settings_focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && this.settings.is_some() && !window.has_active_dialog(cx) {
                    this.settings = None;
                    cx.notify();
                }
            }))
            .child(body)
            .into_any_element()
    }

    pub(super) fn settings_current_service_label(&self) -> SharedString {
        let service = self.current_service_row().label;
        t_args("settings-devices-current-service", &[("service", kith_i18n::FluentValue::from(service.as_str()))])
    }

    fn settings_service_card(&self, active_tab: SettingsTab, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let kit = theme.kit();
        let current = self.current_service_row();
        let dot = super::sidebar::service_card_dot(&current, &kit);
        let service_name = current.label;
        let os_id = current.os_id;
        let menu_rows = self.service_menu_rows();

        let avatar_bg = if theme.is_dark() { kit.layer_01 } else { theme.background };
        let avatar_icon = super::os_icon::os_icon(&os_id, 13., theme.foreground);
        let avatar = div()
            .relative()
            .flex_none()
            .size(px(24.))
            .rounded_full()
            .bg(avatar_bg)
            .border_1()
            .border_color(kit.border_muted)
            .flex()
            .items_center()
            .justify_center()
            .child(avatar_icon)
            .child(
                div()
                    .absolute()
                    .right(px(-1.))
                    .bottom(px(-1.))
                    .size(px(7.))
                    .rounded_full()
                    .border_1()
                    .border_color(theme.sidebar)
                    .bg(dot),
            );

        let body = h_flex().w_full().items_center().gap(px(tokens::SPACE_2)).child(avatar).child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(1.))
                .child(
                    div()
                        .text_size(px(11.))
                        .line_height(px(14.))
                        .text_color(kit.text_muted)
                        .child(t("settings-service-scope")),
                )
                .child(
                    div()
                        .text_ui_small()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .truncate()
                        .child(service_name),
                ),
        );

        if menu_rows.len() > 1 {
            let view = cx.entity().downgrade();
            #[cfg(feature = "gpui")]
            let current_id = self.server.id.clone();
            #[cfg(not(feature = "gpui"))]
            let current_id = self.web_active_service.clone();
            return Button::new("settings-service-divider")
                .ghost()
                .w_full()
                .h(px(46.))
                .justify_start()
                .px(px(tokens::SPACE_3))
                .rounded(px(tokens::CONTROL_RADIUS))
                .child(
                    body.child(
                        Icon::new(IconName::ChevronDown)
                            .size(px(tokens::ICON_SIZE_SMALL))
                            .flex_none()
                            .text_color(kit.text_muted),
                    ),
                )
                .dropdown_menu_with_anchor(Anchor::TopLeft, move |menu, _, _| {
                    let mut menu = menu;
                    for row in &menu_rows {
                        let id = row.id.clone();
                        let selected = row.id.as_deref() == current_id.as_deref();
                        let view = view.clone();
                        menu = menu.item(PopupMenuItem::new(row.label.clone()).checked(selected).on_click(
                            move |_, window, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.switch_server(id.clone(), window, cx);
                                    this.open_settings_at(active_tab, None, window, cx);
                                });
                            },
                        ));
                    }
                    menu
                })
                .into_any_element();
        }

        body.id("settings-service-divider")
            .test_support()
            .h(px(46.))
            .px(px(tokens::SPACE_3))
            .rounded(px(tokens::CONTROL_RADIUS))
            .into_any_element()
    }

    fn settings_nav_item(
        &self,
        tab: SettingsTab,
        key: &str,
        active: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_tab = self.settings.as_ref().map_or(tab, |page| page.tab);
        let item = h_flex()
            .id(("settings-nav", tab as usize))
            .test_support()
            .flex_none()
            .h(px(tokens::SIDEBAR_ROW_HEIGHT))
            .w_full()
            .items_center()
            .gap(px(tokens::SPACE_2))
            .rounded(px(tokens::CONTROL_RADIUS))
            .px(px(tokens::SPACE_3))
            .cursor_pointer()
            .text_ui_small()
            .text_color(theme.foreground)
            .when(active, |row| row.font_weight(FontWeight::SEMIBOLD).bg(theme.sidebar_accent))
            .when(!active, |row| row.hover(|style| style.bg(theme.sidebar_accent.opacity(0.65))))
            .child(Icon::new(tab.icon()).size(px(tokens::ICON_SIZE_SMALL)).text_color(if active {
                theme.foreground
            } else {
                theme.kit().text_muted
            }))
            .child(t(key))
            .when(
                {
                    #[cfg(feature = "gpui")]
                    {
                        tab == SettingsTab::About && self.visible_update().is_some()
                    }
                    #[cfg(not(feature = "gpui"))]
                    {
                        false
                    }
                },
                |row| {
                    row.child(
                        div()
                            .id("settings-about-update-dot")
                            .test_support()
                            .size(px(5.))
                            .rounded_full()
                            .bg(theme.primary),
                    )
                },
            )
            .on_click(cx.listener(move |this, _, _, cx| this.switch_settings_tab(tab, cx)));
        if tab == SettingsTab::About {
            return v_flex()
                .flex_none()
                .w_full()
                .pt(px(tokens::SPACE_3))
                .gap(px(tokens::SPACE_2))
                .child(div().w_full().h(px(1.)).bg(theme.border))
                .child(item)
                .into_any_element();
        }
        let Some(group) = tab.group_heading() else { return item.into_any_element() };
        let mut section = v_flex()
            .flex_none()
            .w_full()
            .gap(px(tokens::SPACE_1))
            .when(!matches!(tab, SettingsTab::General | SettingsTab::Model), |group| group.pt(px(tokens::SPACE_4)));
        if tab == SettingsTab::Model {
            section = section.child(
                v_flex()
                    .flex_none()
                    .w_full()
                    .pt(px(tokens::SPACE_3))
                    .pb(px(tokens::SPACE_2))
                    .gap(px(tokens::SPACE_3))
                    .child(div().w_full().h(px(1.)).bg(theme.border))
                    .child(self.settings_service_card(active_tab, theme, cx)),
            );
        }
        section
            .child(
                div()
                    .px(px(tokens::SPACE_3))
                    .text_caption()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.kit().text_muted)
                    .child(t(group)),
            )
            .child(item)
            .into_any_element()
    }

    pub(super) fn settings_cards(
        &self,
        page: &SettingsPage,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        match page.tab {
            SettingsTab::General => self.general_cards(theme, kit, cx),
            SettingsTab::Appearance => {
                let mut cards = self.appearance_cards(theme, kit, cx);
                cards.extend(self.preview_cards(theme, kit, cx));
                cards
            }
            SettingsTab::Model => self.model_cards(&page.models, theme, kit, cx),
            SettingsTab::Usage => self.usage_cards(theme, kit),
            SettingsTab::Permissions => self.permission_cards(theme, kit, cx),
            SettingsTab::Network => self.network_cards(page, theme, kit, cx),
            SettingsTab::Projects => self.project_cards(page, theme, kit, cx),
            SettingsTab::Archive => self.archive_cards(page, theme, kit, cx),
            SettingsTab::Memory => self.memory_cards(None, theme, kit, cx),
            SettingsTab::Tools => self.tools_cards(page, theme, kit, cx),
            SettingsTab::Mcp => self.mcp_cards(None, theme, kit, cx),
            SettingsTab::Skills => self.global_skills_cards(theme, kit, cx),
            SettingsTab::Plugins => self.plugin_cards(None, theme, kit, cx),
            SettingsTab::Devices => self.device_cards(page, theme, kit, cx),
            SettingsTab::Logs => self.logs_cards(theme, kit, cx),
            SettingsTab::About => self.about_cards(page, theme, kit, cx),
            SettingsTab::Connection => vec![self.connection_panel(&page.connection, cx)],
        }
    }

    fn size_control(&self, code: bool, cx: &mut Context<Self>) -> AnyElement {
        let display = self.ui_prefs.display;
        let (id, current, range) = if code {
            ("setting-code-size", display.code_font_size, DisplayPrefs::CODE_RANGE)
        } else {
            ("setting-ui-size", display.ui_font_size, DisplayPrefs::UI_RANGE)
        };
        let choices = range
            .map(|value| {
                choice(
                    format!("{value} px"),
                    current == value,
                    cx.listener(move |this, _, window, cx| {
                        if code {
                            this.ui_prefs.display.code_font_size = value;
                        } else {
                            this.ui_prefs.display.ui_font_size = value;
                        }
                        crate::theme::apply_sizes(this.ui_prefs.display, cx);
                        this.save_ui_prefs(window, cx);
                        cx.notify();
                    }),
                )
            })
            .collect();
        h_flex()
            .gap_3()
            .items_center()
            .child(if code { div().text_code(cx.theme()).child("Aa 01") } else { div().text_ui().child("Aa 01") })
            .child(settings_choice_button(id, format!("{current} px"), choices, &cx.theme().kit()))
            .into_any_element()
    }

    fn accent_picker(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let dark = theme.is_dark();
        let mut choices = h_flex().flex_wrap().justify_end().items_center().gap(px(tokens::SPACE_2));
        for accent in AccentColor::ALL {
            let selected = self.ui_prefs.accent_color == accent;
            let label = t(accent_key(accent));
            let swatch = crate::theme::accent_swatch(accent, dark);
            choices = choices.child(
                Button::new(("accent-choice", accent as usize))
                    .ghost()
                    .size(px(28.))
                    .p_0()
                    .rounded(px(tokens::RADIUS_PILL))
                    .border_2()
                    .border_color(if selected { theme.foreground } else { theme.border })
                    .toggled(selected)
                    .accessibility_label(label.clone())
                    .caption_tooltip(label)
                    .child(div().size(px(16.)).rounded_full().bg(swatch))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.ui_prefs.accent_color != accent {
                            this.set_accent_color(accent, window, cx);
                        }
                    })),
            );
        }
        choices.into_any_element()
    }

    fn icon_picker(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mut choices = h_flex().gap(px(tokens::SPACE_2));
        for (icon, label) in
            [(AppIcon::Flying, t("settings-icon-flying")), (AppIcon::Perched, t("settings-icon-perched"))]
        {
            let selected = self.ui_prefs.app_icon == icon;
            choices = choices.child(
                Button::new(("icon-choice", icon as usize))
                    .ghost()
                    .size(px(54.))
                    .p_0()
                    .rounded(px(tokens::CARD_RADIUS))
                    .border_2()
                    .border_color(if selected { theme.primary } else { theme.border })
                    .toggled(selected)
                    .accessibility_label(label.clone())
                    .caption_tooltip(label)
                    .child(super::app_icon::preview(icon, 42.))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.ui_prefs.app_icon != icon {
                            this.ui_prefs.app_icon = icon;
                            super::app_icon::apply(icon, window);
                            this.save_ui_prefs(window, cx);
                            cx.notify();
                        }
                    })),
            );
        }
        choices.into_any_element()
    }

    fn general_cards(&self, theme: &Theme, kit: &KithTokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        use kith_protocol::command::BusyMode;
        let modes =
            [(BusyMode::Steer, "queue-steer"), (BusyMode::FollowUp, "queue-follow"), (BusyMode::SendNow, "queue-now")]
                .into_iter()
                .map(|(mode, key)| {
                    choice(
                        t(key),
                        self.ui_prefs.busy_mode == mode,
                        cx.listener(move |this, _, window, cx| {
                            this.ui_prefs.busy_mode = mode;
                            this.save_ui_prefs(window, cx);
                            cx.notify();
                        }),
                    )
                })
                .collect();
        let saved_locale = self.ui_prefs.locale.clone();
        let languages = vec![
            choice(
                t("settings-language-system"),
                saved_locale.is_none(),
                cx.listener(|this, _, window, cx| this.change_language(None, window, cx)),
            ),
            choice(
                "English",
                saved_locale.as_deref() == Some("en"),
                cx.listener(|this, _, window, cx| this.change_language(Some("en"), window, cx)),
            ),
            choice(
                "简体中文",
                saved_locale.as_deref() == Some("zh-CN"),
                cx.listener(|this, _, window, cx| this.change_language(Some("zh-CN"), window, cx)),
            ),
        ];
        let detail = self.ui_prefs.conversation_detail;
        let detail_choices = vec![
            choice(
                t("settings-conversation-concise"),
                detail == super::ui_prefs::ConversationDetail::Concise,
                cx.listener(|this, _, window, cx| {
                    this.ui_prefs.conversation_detail = super::ui_prefs::ConversationDetail::Concise;
                    this.stream_groups_open.clear();
                    this.thinking_open.clear();
                    this.work_scrolls.clear();
                    this.work_groups_open.clear();
                    this.work_scroll_detached.clear();
                    this.save_ui_prefs(window, cx);
                    cx.notify();
                }),
            ),
            choice(
                t("settings-conversation-detailed"),
                detail == super::ui_prefs::ConversationDetail::Detailed,
                cx.listener(|this, _, window, cx| {
                    this.ui_prefs.conversation_detail = super::ui_prefs::ConversationDetail::Detailed;
                    this.stream_groups_open.clear();
                    this.thinking_open.clear();
                    this.work_scrolls.clear();
                    this.work_groups_open.clear();
                    this.work_scroll_detached.clear();
                    this.save_ui_prefs(window, cx);
                    cx.notify();
                }),
            ),
        ];
        let general_rows = vec![settings_row(
            theme,
            t("settings-language"),
            None,
            settings_choice_button(
                "setting-language",
                match saved_locale.as_deref() {
                    Some("en") => "English".into(),
                    Some("zh-CN") => "简体中文".into(),
                    _ => t("settings-language-system"),
                },
                languages,
                kit,
            ),
        )];
        #[cfg(feature = "gpui")]
        let notification_choices = {
            let current = self.ui_prefs.turn_finish_notify;
            let make = |value, key| {
                choice(
                    t(key),
                    current == value,
                    cx.listener(move |this, _, window, cx| {
                        this.ui_prefs.turn_finish_notify = value;
                        this.save_ui_prefs(window, cx);
                        cx.notify();
                    }),
                )
            };
            vec![
                make(super::ui_prefs::TurnFinishNotify::Never, "settings-notifications-never"),
                make(super::ui_prefs::TurnFinishNotify::UnfocusedOnly, "settings-notifications-unfocused"),
                make(super::ui_prefs::TurnFinishNotify::Always, "settings-notifications-always"),
            ]
        };
        #[cfg(feature = "gpui")]
        let general_rows = {
            let mut rows = general_rows;
            rows.push(settings_row(
                theme,
                t("settings-notifications"),
                Some(t("settings-notifications-hint")),
                settings_choice_button(
                    "setting-notifications",
                    t(match self.ui_prefs.turn_finish_notify {
                        super::ui_prefs::TurnFinishNotify::Never => "settings-notifications-never",
                        super::ui_prefs::TurnFinishNotify::UnfocusedOnly => "settings-notifications-unfocused",
                        super::ui_prefs::TurnFinishNotify::Always => "settings-notifications-always",
                    }),
                    notification_choices,
                    kit,
                ),
            ));
            rows.push(settings_row(
                theme,
                t("settings-notification-approval"),
                Some(t("settings-notification-approval-hint")),
                settings_switch(
                    "setting-notification-approval",
                    self.ui_prefs.notify_approval,
                    cx,
                    |this, value, window, cx| {
                        this.ui_prefs.notify_approval = value;
                        this.save_ui_prefs(window, cx);
                        cx.notify();
                    },
                ),
            ));
            rows.push(settings_row(
                theme,
                t("settings-notification-question"),
                Some(t("settings-notification-question-hint")),
                settings_switch(
                    "setting-notification-question",
                    self.ui_prefs.notify_question,
                    cx,
                    |this, value, window, cx| {
                        this.ui_prefs.notify_question = value;
                        this.save_ui_prefs(window, cx);
                        cx.notify();
                    },
                ),
            ));
            rows.push(settings_row(
                theme,
                t("settings-developer-mode"),
                Some(t("settings-developer-mode-hint")),
                settings_switch(
                    "setting-developer-mode",
                    self.ui_prefs.developer_mode,
                    cx,
                    |this, value, window, cx| {
                        this.ui_prefs.developer_mode = value;
                        this.save_ui_prefs(window, cx);
                        cx.notify();
                    },
                ),
            ));
            rows
        };
        let cards = vec![
            settings_card(theme, kit, t("settings-tab-general"), general_rows),
            settings_card(
                theme,
                kit,
                t("settings-conversation"),
                vec![
                    settings_row(
                        theme,
                        t("settings-conversation-detail"),
                        None,
                        settings_segmented_control("setting-conversation-detail", kit, detail_choices),
                    ),
                    settings_row(
                        theme,
                        t("settings-busy-mode"),
                        Some(t("settings-busy-mode-hint")),
                        settings_choice_button(
                            "setting-busy-mode",
                            t(match self.ui_prefs.busy_mode {
                                BusyMode::Steer => "queue-steer",
                                BusyMode::FollowUp => "queue-follow",
                                BusyMode::SendNow => "queue-now",
                            }),
                            modes,
                            kit,
                        ),
                    ),
                ],
            ),
        ];
        #[cfg(target_family = "wasm")]
        let cards = {
            let mut cards = cards;
            cards.push(settings_card(
                theme,
                kit,
                t("settings-account"),
                vec![settings_row(
                    theme,
                    t("settings-logout"),
                    None,
                    action_button(Button::new("logout"))
                        .label(t("settings-logout"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.cmd_tx.unbounded_send(UiCmd::Logout).is_err() {
                                this.link = t("settings-link-closed").to_string();
                                cx.notify();
                            }
                        }))
                        .into_any_element(),
                )],
            ));
            cards
        };
        cards
    }

    fn network_cards(
        &self,
        page: &SettingsPage,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        vec![settings_card_with_header(
            theme,
            kit,
            h_flex()
                .items_center()
                .gap(px(tokens::SPACE_1))
                .child(t("settings-proxy"))
                .child(settings_hint(t("settings-proxy-hint"), theme)),
            None,
            vec![
                h_flex()
                    .w_full()
                    .items_center()
                    .py(px(tokens::SETTINGS_ROW_PAD_Y))
                    .gap(px(tokens::SPACE_2))
                    .child(div().flex_1().min_w_0().child(page.errors.input(
                        &page.proxy_url,
                        Input::new(&page.proxy_url).id("settings-proxy-input"),
                        theme,
                    )))
                    .child(
                        action_button(Button::new("save-proxy-url"))
                            .primary()
                            .label(t("settings-provider-save"))
                            .on_click(cx.listener(|this, _, window, cx| this.save_proxy_url(window, cx))),
                    )
                    .into_any_element(),
            ],
        )]
    }

    fn appearance_cards(&self, theme: &Theme, kit: &KithTokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let color = self.ui_prefs.color_mode;
        let colors = vec![
            choice(
                t("settings-color-system"),
                color == kith_protocol::config::ColorMode::System,
                cx.listener(|this, _, window, cx| {
                    this.set_color_mode(kith_protocol::config::ColorMode::System, window, cx)
                }),
            ),
            choice(
                t("settings-color-light"),
                color == kith_protocol::config::ColorMode::Light,
                cx.listener(|this, _, window, cx| {
                    this.set_color_mode(kith_protocol::config::ColorMode::Light, window, cx)
                }),
            ),
            choice(
                t("settings-color-dark"),
                color == kith_protocol::config::ColorMode::Dark,
                cx.listener(|this, _, window, cx| {
                    this.set_color_mode(kith_protocol::config::ColorMode::Dark, window, cx)
                }),
            ),
        ];
        let editor_theme = self.ui_prefs.display.editor_theme;
        let editor_label = editor_theme_label(editor_theme);
        let editor_themes = EditorTheme::ALL
            .into_iter()
            .map(|value| {
                choice(
                    editor_theme_label(value),
                    editor_theme == value,
                    cx.listener(move |this, _, window, cx| {
                        if this.ui_prefs.display.editor_theme != value {
                            this.set_editor_theme(value, window, cx);
                        }
                    }),
                )
            })
            .collect();
        vec![
            settings_card(
                theme,
                kit,
                t("settings-theme"),
                vec![
                    settings_row(
                        theme,
                        t("settings-color"),
                        None,
                        settings_choice_button(
                            "setting-color",
                            t(match color {
                                kith_protocol::config::ColorMode::System => "settings-color-system",
                                kith_protocol::config::ColorMode::Light => "settings-color-light",
                                kith_protocol::config::ColorMode::Dark => "settings-color-dark",
                            }),
                            colors,
                            kit,
                        ),
                    ),
                    h_flex()
                        .w_full()
                        .min_h(px(tokens::SETTINGS_ROW_HEIGHT))
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_x(px(tokens::SPACE_4))
                        .gap_y(px(tokens::SPACE_2))
                        .py(px(tokens::SETTINGS_ROW_PAD_Y))
                        .child(div().text_ui_medium().child(t("settings-accent-color")))
                        .child(self.accent_picker(theme, cx))
                        .into_any_element(),
                    settings_row(theme, t("settings-app-icon"), None, self.icon_picker(theme, cx)),
                ],
            ),
            settings_card(
                theme,
                kit,
                t("settings-fonts-code"),
                vec![
                    settings_row(theme, t("settings-ui-size"), None, self.size_control(false, cx)),
                    settings_row(theme, t("settings-code-size"), None, self.size_control(true, cx)),
                    settings_row(
                        theme,
                        t("settings-editor-theme"),
                        None,
                        settings_choice_button("setting-editor-theme", editor_label, editor_themes, kit),
                    ),
                ],
            ),
            self.background_card(theme, kit, cx),
        ]
    }

    fn background_card(&self, theme: &Theme, kit: &KithTokens, cx: &mut Context<Self>) -> AnyElement {
        let opacity_label = |value: u8| -> SharedString {
            if value >= 100 { t("settings-sidebar-opacity-opaque") } else { format!("{value}%").into() }
        };
        let sidebar_opacity = self.ui_prefs.sidebar_opacity;
        let opacity_choices = super::ui_prefs::SIDEBAR_OPACITY_PRESETS
            .into_iter()
            .map(|value| {
                choice(
                    opacity_label(value),
                    sidebar_opacity == value,
                    cx.listener(move |this, _, window, cx| this.set_sidebar_opacity(value, window, cx)),
                )
            })
            .collect();
        let has_wallpaper = self.has_wallpaper();
        let wallpaper_actions = h_flex()
            .items_center()
            .gap(px(tokens::SPACE_2))
            .child(
                Button::new("setting-wallpaper-pick")
                    .outline()
                    .small()
                    .label(t(if has_wallpaper { "settings-wallpaper-change" } else { "settings-wallpaper-pick" }))
                    .on_click(cx.listener(|this, _, window, cx| this.pick_wallpaper(window, cx))),
            )
            .when(has_wallpaper, |row| {
                row.child(
                    Button::new("setting-wallpaper-clear")
                        .ghost()
                        .small()
                        .label(t("settings-wallpaper-clear"))
                        .on_click(cx.listener(|this, _, window, cx| this.clear_wallpaper(window, cx))),
                )
            })
            .into_any_element();
        let mut rows = vec![
            settings_row(
                theme,
                t("settings-sidebar-opacity"),
                Some(t("settings-sidebar-opacity-hint")),
                settings_choice_button("setting-sidebar-opacity", opacity_label(sidebar_opacity), opacity_choices, kit),
            ),
            settings_row(theme, t("settings-wallpaper"), None, wallpaper_actions),
        ];
        if has_wallpaper {
            let overlay = self.ui_prefs.background_overlay_opacity;
            let overlay_choices = super::ui_prefs::BACKGROUND_OVERLAY_PRESETS
                .into_iter()
                .map(|value| {
                    choice(
                        format!("{value}%"),
                        overlay == value,
                        cx.listener(move |this, _, window, cx| this.set_background_overlay_opacity(value, window, cx)),
                    )
                })
                .collect();
            rows.push(settings_row(
                theme,
                t("settings-wallpaper-overlay"),
                None,
                settings_choice_button("setting-wallpaper-overlay", format!("{overlay}%"), overlay_choices, kit),
            ));
        }
        settings_card(theme, kit, t("settings-background"), rows)
    }

    fn save_display_prefs(&mut self, display: DisplayPrefs, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_display_prefs(display, cx);
        self.save_ui_prefs(window, cx);
        cx.notify();
    }

    fn preview_cards(&self, theme: &Theme, kit: &KithTokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let display = self.ui_prefs.display;
        let width = self.ui_prefs.conversation_width;
        let widths = vec![
            choice(
                t("settings-conversation-standard"),
                width == ConversationWidth::Standard,
                cx.listener(|this, _, window, cx| this.set_conversation_width(ConversationWidth::Standard, window, cx)),
            ),
            choice(
                t("settings-conversation-full"),
                width == ConversationWidth::Full,
                cx.listener(|this, _, window, cx| this.set_conversation_width(ConversationWidth::Full, window, cx)),
            ),
        ];
        let layouts = [(PreviewLayout::Full, "preview-full"), (PreviewLayout::Split, "preview-split")]
            .into_iter()
            .map(|(preview_layout, label)| {
                choice(
                    t(label),
                    display.preview_layout == preview_layout,
                    cx.listener(move |this, _, window, cx| {
                        this.save_display_prefs(DisplayPrefs { preview_layout, ..this.ui_prefs.display }, window, cx);
                    }),
                )
            })
            .collect();
        let diff_layouts = [(DiffLayout::Unified, "diff-mode-unified"), (DiffLayout::Split, "diff-mode-split")]
            .into_iter()
            .map(|(diff_layout, label)| {
                choice(
                    t(label),
                    display.diff_layout == diff_layout,
                    cx.listener(move |this, _, window, cx| {
                        this.save_display_prefs(DisplayPrefs { diff_layout, ..this.ui_prefs.display }, window, cx);
                    }),
                )
            })
            .collect();
        let diff_styles = [
            (DiffChangeStyle::Both, "settings-diff-both"),
            (DiffChangeStyle::Color, "settings-diff-color"),
            (DiffChangeStyle::Signs, "settings-diff-signs"),
        ]
        .into_iter()
        .map(|(style, label)| {
            choice(
                t(label),
                display.diff_changes == style,
                cx.listener(move |this, _, window, cx| {
                    let prefs = DisplayPrefs { diff_changes: style, ..this.ui_prefs.display };
                    this.save_display_prefs(prefs, window, cx);
                }),
            )
        })
        .collect();
        let markdown_modes = [
            (super::ui_prefs::MarkdownPreviewMode::Preview, "files-preview-rendered"),
            (super::ui_prefs::MarkdownPreviewMode::Source, "files-preview-source"),
        ]
        .into_iter()
        .map(|(mode, label)| {
            choice(
                t(label),
                self.ui_prefs.markdown_default_mode == mode,
                cx.listener(move |this, _, window, cx| {
                    this.ui_prefs.markdown_default_mode = mode;
                    this.save_ui_prefs(window, cx);
                    cx.notify();
                }),
            )
        })
        .collect();
        let current_md_width = self.ui_prefs.markdown_preview_width;
        let current_md_width_label =
            current_md_width.map_or_else(|| t("settings-markdown-width-full"), |w| format!("{w} px").into());
        let mut md_width_choices: Vec<SettingsChoice> = super::ui_prefs::MARKDOWN_PREVIEW_WIDTH_PRESETS
            .into_iter()
            .map(|width| {
                choice(
                    format!("{width} px"),
                    current_md_width == Some(width),
                    cx.listener(move |this, _, window, cx| {
                        this.ui_prefs.markdown_preview_width = Some(width);
                        this.save_ui_prefs(window, cx);
                        cx.notify();
                    }),
                )
            })
            .collect();
        md_width_choices.push(choice(
            t("settings-markdown-width-full"),
            current_md_width.is_none(),
            cx.listener(|this, _, window, cx| {
                this.ui_prefs.markdown_preview_width = None;
                this.save_ui_prefs(window, cx);
                cx.notify();
            }),
        ));
        let mermaid_theme = self.ui_prefs.mermaid_theme;
        let mermaid_theme_label_text = mermaid_theme_label(mermaid_theme);
        let mermaid_theme_choices = super::ui_prefs::MermaidTheme::ALL
            .into_iter()
            .map(|value| {
                choice(
                    mermaid_theme_label(value),
                    mermaid_theme == value,
                    cx.listener(move |this, _, window, cx| {
                        if this.ui_prefs.mermaid_theme != value {
                            this.ui_prefs.mermaid_theme = value;
                            super::markdown_preview::set_mermaid_prefs(value, this.ui_prefs.mermaid_edge_style, cx);
                            this.save_ui_prefs(window, cx);
                            cx.notify();
                        }
                    }),
                )
            })
            .collect();
        let mermaid_edge_style = self.ui_prefs.mermaid_edge_style;
        let mermaid_edge_choices = super::ui_prefs::MermaidEdgeStyle::ALL
            .into_iter()
            .map(|style| {
                choice(
                    t(mermaid_edge_label_key(style)),
                    mermaid_edge_style == style,
                    cx.listener(move |this, _, window, cx| {
                        if this.ui_prefs.mermaid_edge_style != style {
                            this.ui_prefs.mermaid_edge_style = style;
                            super::markdown_preview::set_mermaid_prefs(this.ui_prefs.mermaid_theme, style, cx);
                            this.save_ui_prefs(window, cx);
                            cx.notify();
                        }
                    }),
                )
            })
            .collect();
        vec![
            settings_card(
                theme,
                kit,
                t("settings-layout"),
                vec![
                    settings_row(
                        theme,
                        t("settings-conversation-width"),
                        None,
                        settings_segmented_control("setting-width", kit, widths),
                    ),
                    settings_row(
                        theme,
                        t("settings-preview-layout"),
                        Some(t("settings-preview-hint")),
                        settings_segmented_control("setting-preview", kit, layouts),
                    ),
                ],
            ),
            settings_card(
                theme,
                kit,
                t("settings-markdown-preview"),
                vec![
                    settings_row(
                        theme,
                        t("settings-markdown-default-mode"),
                        None,
                        settings_segmented_control("setting-markdown-mode", kit, markdown_modes),
                    ),
                    settings_row(
                        theme,
                        t("settings-markdown-width"),
                        None,
                        settings_choice_button("setting-markdown-width", current_md_width_label, md_width_choices, kit),
                    ),
                    settings_row(
                        theme,
                        t("settings-markdown-mermaid-theme"),
                        None,
                        settings_choice_button(
                            "setting-mermaid-theme",
                            mermaid_theme_label_text,
                            mermaid_theme_choices,
                            kit,
                        ),
                    ),
                    settings_row(
                        theme,
                        t("settings-markdown-mermaid-edge"),
                        None,
                        settings_choice_button(
                            "setting-mermaid-edge",
                            t(mermaid_edge_label_key(mermaid_edge_style)),
                            mermaid_edge_choices,
                            kit,
                        ),
                    ),
                ],
            ),
            settings_card(
                theme,
                kit,
                t("settings-code-diff"),
                vec![
                    settings_row(
                        theme,
                        t("settings-diff-layout"),
                        None,
                        settings_segmented_control("setting-diff-layout", kit, diff_layouts),
                    ),
                    settings_row(
                        theme,
                        t("diff-soft-wrap"),
                        None,
                        settings_switch("setting-diff-wrap", display.diff_soft_wrap, cx, |this, value, window, cx| {
                            let prefs = DisplayPrefs { diff_soft_wrap: value, ..this.ui_prefs.display };
                            this.save_display_prefs(prefs, window, cx);
                        }),
                    ),
                    settings_row(
                        theme,
                        t("settings-diff-changes"),
                        None,
                        settings_choice_button(
                            "setting-diff-changes",
                            t(match display.diff_changes {
                                DiffChangeStyle::Both => "settings-diff-both",
                                DiffChangeStyle::Color => "settings-diff-color",
                                DiffChangeStyle::Signs => "settings-diff-signs",
                            }),
                            diff_styles,
                            kit,
                        ),
                    ),
                ],
            ),
        ]
    }

    fn permission_cards(&self, theme: &Theme, kit: &KithTokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let view = cx.entity().downgrade();
        let default_select: super::chat::PermissionModeSelectHandler = Rc::new(move |mode, _, window, cx| {
            let _ = view.update(cx, |this, cx| {
                this.config.permissions.mode = mode;
                this.save_config(false, window, cx);
                cx.notify();
            });
        });
        let beast = self.config.permissions.mode == PermissionMode::Beast;
        let networks = vec![
            choice(
                t("settings-sandbox-network-restricted"),
                self.config.sandbox.network == SandboxNetwork::Restricted,
                cx.listener(|this, _, window, cx| {
                    this.config.sandbox.network = SandboxNetwork::Restricted;
                    this.save_config(false, window, cx);
                    cx.notify();
                }),
            ),
            choice(
                t("settings-sandbox-network-enabled"),
                self.config.sandbox.network == SandboxNetwork::Enabled,
                cx.listener(|this, _, window, cx| {
                    this.config.sandbox.network = SandboxNetwork::Enabled;
                    this.save_config(false, window, cx);
                    cx.notify();
                }),
            ),
        ];
        let sandbox = if beast {
            Switch::new("setting-sandbox").checked(false).disabled(true).into_any_element()
        } else {
            settings_switch("setting-sandbox", self.config.sandbox.enabled, cx, |this, value, window, cx| {
                this.config.sandbox.enabled = value;
                this.save_config(false, window, cx);
                cx.notify();
            })
        };
        let sandbox_row = |row: AnyElement| {
            if beast { div().w_full().opacity(0.55).child(row).into_any_element() } else { row }
        };
        let sandbox_setting = if beast {
            settings_detail_row(theme, t("settings-sandbox"), Some(t("mode-beast-sandbox-off")), sandbox)
        } else {
            settings_row(theme, t("settings-sandbox"), Some(t("settings-sandbox-hint")), sandbox)
        };
        let permission_rows = vec![
            settings_mode_row(theme, self.config.permissions.mode, default_select),
            sandbox_row(sandbox_setting),
            sandbox_row(settings_row(
                theme,
                t("settings-sandbox-network"),
                None,
                segmented_control("setting-sandbox-network", kit, networks, beast),
            )),
        ];
        vec![settings_card(theme, kit, t("settings-tab-permissions"), permission_rows), self.rules_card(theme, kit, cx)]
    }

    fn memory_cards(
        &self,
        project: Option<kith_protocol::ids::ProjectId>,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let scope = if project.is_some() {
            kith_protocol::memory::MemoryScope::Project
        } else {
            kith_protocol::memory::MemoryScope::Global
        };
        let mut rows = Vec::new();
        if project.is_none() {
            rows.push(settings_row(
                theme,
                t("settings-memory-global"),
                None,
                settings_switch("setting-global-memory", self.config.memory.global, cx, |this, value, window, cx| {
                    this.set_global_memory(value, window, cx);
                }),
            ));
            let mode = self.config.memory.write_mode;
            rows.push(settings_row(
                theme,
                t("settings-memory-write-mode"),
                Some(t("settings-memory-write-mode-hint")),
                settings_segmented_control(
                    "setting-memory-write-mode",
                    kit,
                    vec![
                        choice(
                            t("settings-memory-write-ask"),
                            mode == kith_protocol::memory::MemoryWriteMode::Ask,
                            cx.listener(|this, _, window, cx| {
                                this.set_memory_write_mode(kith_protocol::memory::MemoryWriteMode::Ask, window, cx);
                            }),
                        ),
                        choice(
                            t("settings-memory-write-auto"),
                            mode == kith_protocol::memory::MemoryWriteMode::Auto,
                            cx.listener(|this, _, window, cx| {
                                this.set_memory_write_mode(kith_protocol::memory::MemoryWriteMode::Auto, window, cx);
                            }),
                        ),
                        choice(
                            t("settings-memory-write-off"),
                            mode == kith_protocol::memory::MemoryWriteMode::Off,
                            cx.listener(|this, _, window, cx| {
                                this.set_memory_write_mode(kith_protocol::memory::MemoryWriteMode::Off, window, cx);
                            }),
                        ),
                    ],
                ),
            ));
        }
        if self.listed_memories.is_empty() {
            rows.push(settings_empty_row(IconName::Inbox, t("settings-memory-empty")));
        }
        let oldest_first = self.settings.as_ref().is_some_and(|page| page.memory_oldest_first);
        let mut memories: Vec<_> = self.listed_memories.iter().collect();
        // Sort a view of the list only; ties fall back to the id so the order stays stable.
        memories.sort_by(|a, b| {
            let order = a.updated_at.cmp(&b.updated_at).then_with(|| a.id.cmp(&b.id));
            if oldest_first { order } else { order.reverse() }
        });
        for (index, item) in memories.into_iter().enumerate() {
            let id = item.id.clone();
            let content = item.content.clone();
            let edit_id = id.clone();
            let edit_content = content.clone();
            let edit_project = project.clone();
            let delete_project = project.clone();
            let delete_description = kith_protocol::history::summary_excerpt(&content, 180);
            // updated_at is Unix milliseconds.
            let updated = super::time_fmt::format_archive_time(item.updated_at);
            let updated_full: SharedString = super::time_fmt::format_datetime_hms(item.updated_at).into();
            let controls = h_flex()
                .items_center()
                .gap(px(tokens::SPACE_1))
                .when(!updated.is_empty(), |controls| {
                    controls.child(
                        div()
                            .id(SharedString::from(format!("memory-updated-{}", item.id)))
                            .flex_none()
                            .text_caption()
                            .text_color(kit.text_faint)
                            .tooltip(move |window, cx| {
                                super::tooltip::caption_tooltip(updated_full.clone(), window, cx)
                            })
                            .child(updated),
                    )
                })
                .child(
                    settings_icon_button(("memory-edit", index), gpui_kit::assets::IconName::Pencil, t("memory-edit"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_memory_editor(
                                edit_id.clone(),
                                &edit_content,
                                scope,
                                edit_project.clone(),
                                window,
                                cx,
                            );
                        })),
                )
                .child(
                    settings_icon_button(
                        ("memory-delete", index),
                        gpui_kit::assets::IconName::Trash,
                        t("settings-memory-delete"),
                    )
                    .on_click(cx.listener(move |_, _, window, cx| {
                        let id = id.clone();
                        let project = delete_project.clone();
                        dialogs::confirm_delete(
                            t("settings-memory-delete-title"),
                            delete_description.clone().into(),
                            window,
                            cx,
                            move |this, window, cx| {
                                if this
                                    .cmd_tx
                                    .unbounded_send(UiCmd::DeleteMemory {
                                        id: id.clone(),
                                        scope,
                                        project: project.clone(),
                                    })
                                    .is_err()
                                {
                                    super::error_ui::push_error(t("settings-link-closed"), window, cx);
                                    return false;
                                }
                                true
                            },
                        );
                    })),
                );
            // One fixed-height line; newlines would otherwise wrap the row.
            let line = content.split_whitespace().collect::<Vec<_>>().join(" ");
            rows.push(
                h_flex()
                    .id(SharedString::from(format!("memory-row-{}", item.id)))
                    .test_support()
                    .w_full()
                    .h(px(tokens::SETTINGS_ROW_HEIGHT))
                    .items_center()
                    .justify_between()
                    .gap(px(tokens::SPACE_4))
                    .overflow_hidden()
                    .child(div().flex_1().min_w_0().truncate().text_ui_medium().child(line))
                    .child(div().flex_none().child(controls))
                    .into_any_element(),
            );
        }
        let title = if project.is_some() { t("settings-memory-project") } else { t("settings-memory-global") };
        // listed_memories is the full scope list; list_scope has no limit.
        let count = (!self.listed_memories.is_empty()).then(|| {
            let count = t_args(
                "settings-memory-count",
                &[("count", kith_i18n::FluentValue::from(self.listed_memories.len() as u32))],
            );
            div().text_caption().text_color(kit.text_faint).child(count).into_any_element()
        });
        let sort = (self.listed_memories.len() >= 2).then(|| {
            let (icon, tip) = if oldest_first {
                (gpui_kit::assets::IconName::SortAscending, t("settings-memory-sort-newest"))
            } else {
                (gpui_kit::assets::IconName::SortDescending, t("settings-memory-sort-oldest"))
            };
            settings_icon_button("memory-sort", icon, tip)
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(page) = &mut this.settings {
                        page.memory_oldest_first = !page.memory_oldest_first;
                        cx.notify();
                    }
                }))
                .into_any_element()
        });
        let header_action = match (count, sort) {
            (Some(count), Some(sort)) => {
                Some(h_flex().items_center().gap(px(tokens::SPACE_2)).child(count).child(sort).into_any_element())
            }
            (count, sort) => count.or(sort),
        };
        vec![settings_card_with_header(theme, kit, title, header_action, rows)]
    }

    fn open_memory_editor(
        &mut self,
        id: String,
        content: &str,
        scope: kith_protocol::memory::MemoryScope,
        project: Option<kith_protocol::ids::ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editing_memory = Some(id.clone());
        self.memory_edit.update(cx, |state, cx| state.set_value(content, window, cx));
        self.open_settings_editor(
            dialogs::SettingsEditor::Memory,
            t("settings-memory-edit-title"),
            move |this, cx| {
                let saving = this.settings.as_ref().is_some_and(|page| page.memory_saving);
                let id = id.clone();
                let project = project.clone();
                let body = v_flex()
                    .id("memory-editor-dialog")
                    .test_support()
                    .w_full()
                    .child(crate::focus::blur_on_outside_press(
                        &this.memory_edit,
                        Textarea::new(&this.memory_edit)
                            .rounded(px(tokens::CARD_RADIUS))
                            .max_h(px(440.))
                            .disabled(saving),
                    ))
                    .when_some(this.settings.as_ref(), |body, page| {
                        body.children(page.errors.note(&this.memory_edit, cx.theme())).when_some(
                            page.editor_failure.clone(),
                            |body, error| {
                                body.child(super::error_ui::error_inline_note("memory-error", error.into(), cx.theme()))
                            },
                        )
                    });
                let actions = super::session_actions::dialog_actions()
                    .child(dialogs::cancel_button("memory-cancel", t("memory-cancel"), saving))
                    .child(
                        super::session_actions::dialog_action_button(Button::new("memory-save"))
                            .primary()
                            .label(t("memory-save"))
                            .disabled(saving)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                let Some(page) = &mut view.settings else { return };
                                if page.memory_saving {
                                    return;
                                }
                                let content = view.memory_edit.read(cx).value().trim().to_owned();
                                if content.is_empty() {
                                    page.errors.report(
                                        &view.memory_edit,
                                        t("settings-memory-content-required"),
                                        window,
                                        cx,
                                    );
                                    return;
                                }
                                let cmd =
                                    UiCmd::UpdateMemory { id: id.clone(), content, scope, project: project.clone() };
                                if view.cmd_tx.unbounded_send(cmd).is_err() {
                                    super::error_ui::push_error(t("settings-link-closed"), window, cx);
                                    return;
                                }
                                page.editor_failure = None;
                                page.memory_saving = true;
                                cx.notify();
                            })),
                    );
                super::session_actions::dialog_form(body, actions)
            },
            |view| {
                if view.settings.as_ref().is_some_and(|page| page.memory_saving) {
                    return false;
                }
                view.editing_memory = None;
                true
            },
            window,
            cx,
        );
        self.memory_edit.focus_handle(cx).focus(window, cx);
    }

    /// One styled log line for the developer-mode viewer: faint mono timestamp, bold
    /// level-colored level, mono message. Unparsable lines fall back to plain body text.
    fn log_line_row(theme: &Theme, kit: &KithTokens, line: &str) -> AnyElement {
        let parsed = parse_log_line(line);
        let (time_text, level_text, level_color, message) = match &parsed {
            Some(parts) => {
                let color = match parts.level {
                    LogLevel::Error => theme.danger,
                    LogLevel::Warn => theme.warning_foreground,
                    LogLevel::Info => theme.success_foreground,
                    LogLevel::Debug | LogLevel::Trace => kit.text_faint,
                };
                (short_log_time(parts.time), parts.level.label().to_owned(), color, parts.message.to_owned())
            }
            None => (String::new(), String::new(), kit.text_faint, line.to_owned()),
        };
        let mut row = h_flex().w_full().min_w_0().gap(px(tokens::SPACE_2));
        if parsed.is_some() {
            row = row.child(
                div().flex_none().text_code(theme).text_color(kit.text_faint).child(SharedString::from(time_text)),
            );
            row = row.child(
                div()
                    .flex_none()
                    .min_w(px(56.))
                    .text_code(theme)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(level_color)
                    .child(SharedString::from(level_text)),
            );
        }
        row.child(
            div()
                .flex_1()
                .min_w_0()
                .text_code(theme)
                .text_color(theme.foreground)
                .child(super::error_ui::selectable("log-line", message)),
        )
        .into_any_element()
    }

    /// Developer-mode daemon log viewer (K-281): trailing lines from `GET /v1/logs`,
    /// newest first so the latest entry is visible without scrolling to the end.
    fn logs_cards(&self, theme: &Theme, kit: &KithTokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let refresh = action_button(Button::new("refresh-logs")).label(t("settings-logs-refresh")).on_click(
            cx.listener(|this, _, _, cx| {
                this.refresh_recent_logs(cx);
            }),
        );
        let header_detail = match (&self.recent_log_path, &self.recent_log_error) {
            (Some(path), _) => Some(SharedString::from(path.clone())),
            (None, Some(message)) => Some(SharedString::from(message.clone())),
            (None, None) => None,
        };
        let mut rows =
            vec![settings_row(theme, self.settings_current_service_label(), header_detail, refresh.into_any_element())];
        if self.recent_log_lines.is_empty() {
            let empty = if self.recent_log_error.is_some() {
                t("settings-logs-error")
            } else if self.recent_log_path.is_some() {
                t("settings-logs-empty")
            } else {
                t("settings-logs-not-loaded")
            };
            rows.push(settings_detail_row(theme, t("settings-logs-title"), Some(empty), div().into_any_element()));
        } else {
            for line in self.recent_log_lines.iter().rev() {
                rows.push(Self::log_line_row(theme, kit, line));
            }
        }
        vec![settings_card(theme, kit, t("settings-tab-logs"), rows)]
    }

    fn device_cards(
        &self,
        page: &SettingsPage,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let saved_remote = self.is_saved_remote_service();
        if saved_remote || self.devices_forbidden {
            let detail = if saved_remote {
                t("settings-devices-remote-only-hint")
            } else {
                t("settings-devices-local-credential-hint")
            };
            let control = if saved_remote {
                #[cfg(feature = "gpui")]
                let local_name = self.service_label(super::live::LOCAL_SERVICE);
                #[cfg(not(feature = "gpui"))]
                let local_name = self.web_local_service_label();
                let label = t_args(
                    "settings-devices-switch-local",
                    &[("device", kith_i18n::FluentValue::from(local_name.as_str()))],
                );
                action_button(Button::new("switch-to-local-service"))
                    .primary()
                    .label(label)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.switch_server(None, window, cx);
                        this.open_settings_at(SettingsTab::Devices, None, window, cx);
                    }))
                    .into_any_element()
            } else {
                div().into_any_element()
            };
            return vec![settings_card(
                theme,
                kit,
                t("settings-devices-local-only-title"),
                vec![settings_detail_row(theme, self.settings_current_service_label(), Some(detail), control)],
            )];
        }
        let mut rows = vec![settings_row(
            theme,
            t("settings-device-label-placeholder"),
            None,
            h_flex()
                .gap(px(tokens::SPACE_1))
                .items_center()
                .child(
                    div()
                        .child(page.errors.input(&page.device_label, Input::new(&page.device_label), theme))
                        .w(px(tokens::SETTINGS_CONTROL_WIDTH)),
                )
                .child(
                    action_button(Button::new("create-device"))
                        .primary()
                        .label(t("settings-device-create"))
                        .on_click(cx.listener(|this, _, window, cx| this.create_device_token(window, cx))),
                )
                .into_any_element(),
        )];
        if let Some(issued) = &page.device_result {
            let copy = t("settings-device-copy");
            rows.push(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(tokens::SPACE_3))
                    .py(px(tokens::SPACE_2))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(tokens::SPACE_1))
                            .text_ui_small()
                            .child(t("settings-device-created"))
                            .child(div().truncate().child(issued.token.clone())),
                    )
                    .child(crate::tooltip::clipboard_caption_tooltip(
                        Clipboard::new(SharedString::from(format!("copy-token-{}", issued.device.id)))
                            .small()
                            .value(issued.token.clone()),
                        SharedString::from(format!("copy-token-tip-{}", issued.device.id)),
                        copy,
                    ))
                    .into_any_element(),
            );
        }
        if self.devices.is_empty() {
            rows.push(settings_empty_row(IconName::Inbox, t("settings-devices-empty")));
        }
        for (index, device) in self.devices.iter().enumerate() {
            let id = device.id.clone();
            let revoked = device.revoked_at.is_some();
            let suffix = if revoked { format!(" · {}", t("settings-device-revoked")) } else { String::new() };
            rows.push(settings_row(
                theme,
                SharedString::from(format!("{} · {}{suffix}", device.label, device.id)),
                None,
                if revoked {
                    div().into_any_element()
                } else {
                    settings_icon_button(
                        ("revoke-device", index),
                        gpui_kit::assets::IconName::Ban,
                        t("settings-device-revoke"),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.cmd_tx.unbounded_send(UiCmd::RevokeDevice(id.clone())).is_err() {
                            super::error_ui::push_error(t("settings-link-closed"), window, cx);
                            cx.notify();
                        }
                    }))
                    .into_any_element()
                },
            ));
        }
        let mut cards = self.remote_access_cards(theme, kit, cx);
        cards.push(self.owner_password_card(page, theme, kit, cx));
        cards.push(settings_card(theme, kit, t("settings-devices"), rows));
        cards
    }

    fn owner_password_card(
        &self,
        page: &SettingsPage,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let enabled = self.owner_password_enabled.unwrap_or(false);
        let label = h_flex()
            .items_center()
            .gap(px(tokens::SPACE_2))
            .child(t("settings-password-label"))
            .child(settings_status_dot("owner-password-status", enabled, kit));
        let mut controls = h_flex()
            .gap(px(tokens::SPACE_1))
            .items_center()
            .child(
                div()
                    .child(page.errors.input(&page.owner_password, Input::new(&page.owner_password), theme))
                    .w(px(tokens::SETTINGS_CONTROL_WIDTH)),
            )
            .child(
                action_button(Button::new("save-owner-password"))
                    .primary()
                    .label(if enabled { t("settings-password-update") } else { t("settings-password-set") })
                    .on_click(cx.listener(|this, _, window, cx| this.save_owner_password(window, cx))),
            );
        if enabled {
            controls = controls.child(
                action_button(Button::new("clear-owner-password"))
                    .ghost()
                    .label(t("settings-password-clear"))
                    .on_click(cx.listener(|this, _, window, cx| this.clear_owner_password(window, cx))),
            );
        }
        let rows = vec![settings_row(theme, label, Some(t("settings-password-hint")), controls.into_any_element())];
        settings_card(theme, kit, t("settings-password-card"), rows)
    }

    fn save_owner_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.settings else { return };
        let password = page.owner_password.read(cx).value().to_string();
        if password.chars().count() < 8 {
            page.errors.report(&page.owner_password, t("settings-password-too-short"), window, cx);
            cx.notify();
            return;
        }
        if self.cmd_tx.unbounded_send(UiCmd::SetOwnerPassword(password)).is_err() {
            super::error_ui::push_error(t("settings-link-closed"), window, cx);
        }
        cx.notify();
    }

    fn clear_owner_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cmd_tx.unbounded_send(UiCmd::ClearOwnerPassword).is_err() {
            super::error_ui::push_error(t("settings-link-closed"), window, cx);
        }
        cx.notify();
    }

    fn about_cards(
        &self,
        page: &SettingsPage,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let app_label =
            if cfg!(target_family = "wasm") { t("settings-about-app-web") } else { t("settings-about-app-desktop") };
        let app_version = env!("CARGO_PKG_VERSION");
        let daemon_version =
            self.daemon_version.clone().unwrap_or_else(|| t("settings-about-version-unknown").to_string());
        let connection =
            if self.link.is_empty() { t("settings-about-connected").to_string() } else { self.link.clone() };
        let about_card = settings_card(
            theme,
            kit,
            t("settings-tab-about"),
            vec![
                settings_detail_row(
                    theme,
                    app_label,
                    Some(app_version.into()),
                    super::app_icon::preview(self.ui_prefs.app_icon, 40.).into_any_element(),
                ),
                settings_detail_row(
                    theme,
                    t("settings-about-daemon"),
                    Some(daemon_version.into()),
                    div().into_any_element(),
                ),
                settings_detail_row(
                    theme,
                    t("settings-about-connection-status"),
                    Some(connection.into()),
                    div().into_any_element(),
                ),
            ],
        );
        #[cfg(all(feature = "gpui", target_os = "macos"))]
        {
            vec![about_card, self.updates_card(theme, kit, cx), self.macos_cli_card(page, theme, kit, cx)]
        }
        #[cfg(all(feature = "gpui", not(target_os = "macos")))]
        {
            let _ = page;
            vec![about_card, self.updates_card(theme, kit, cx)]
        }
        #[cfg(not(feature = "gpui"))]
        {
            let _ = (page, cx);
            vec![about_card]
        }
    }

    #[cfg(feature = "gpui")]
    fn updates_card(&self, theme: &Theme, kit: &KithTokens, cx: &mut Context<Self>) -> AnyElement {
        use super::updater_ui::UpdateUiState;
        use kith_client::update::{UpdateChannel, format_bytes};

        let active_sessions = self.local_active_sessions_count();
        let (status_text, status_controls): (SharedString, AnyElement) = match &self.update_state {
            UpdateUiState::Idle => (
                t("settings-update-idle"),
                action_button(Button::new("update-check"))
                    .label(t("settings-update-check"))
                    .on_click(cx.listener(|this, _, _, cx| this.trigger_update_check(true, cx)))
                    .into_any_element(),
            ),
            UpdateUiState::Checking => (
                t("settings-update-checking"),
                action_button(Button::new("update-check"))
                    .disabled(true)
                    .label(t("settings-update-checking"))
                    .into_any_element(),
            ),
            UpdateUiState::UpToDate => (
                t_args("settings-update-up-to-date", &[("version", env!("CARGO_PKG_VERSION").into())]),
                action_button(Button::new("update-check"))
                    .label(t("settings-update-check"))
                    .on_click(cx.listener(|this, _, _, cx| this.trigger_update_check(true, cx)))
                    .into_any_element(),
            ),
            UpdateUiState::Available(info) => {
                let install_info = info.clone();
                let skip_version = info.version.clone();
                let release_url = info.release_url.clone();
                let install_label = if cfg!(target_os = "linux") {
                    t("settings-update-download")
                } else {
                    t("settings-update-install")
                };
                let install_disabled = info.asset.is_none() || (!cfg!(target_os = "linux") && active_sessions > 0);
                let controls = h_flex()
                    .gap(px(tokens::SPACE_1))
                    .items_center()
                    .child(
                        action_button(Button::new("update-notes-link"))
                            .ghost()
                            .label(t("settings-update-notes-link"))
                            .on_click(move |_, _, cx| cx.open_url(&release_url)),
                    )
                    .child(action_button(Button::new("update-skip")).ghost().label(t("settings-update-skip")).on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.skip_update(skip_version.clone(), window, cx);
                        }),
                    ))
                    .child(
                        action_button(Button::new("update-install"))
                            .primary()
                            .disabled(install_disabled)
                            .label(install_label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.trigger_update_install(install_info.clone(), window, cx);
                            })),
                    )
                    .into_any_element();
                let channel_name = match info.channel {
                    UpdateChannel::Stable => t("settings-update-channel-stable"),
                    UpdateChannel::Prerelease => t("settings-update-channel-prerelease"),
                };
                (
                    t_args(
                        "settings-update-available",
                        &[("version", info.version.clone().into()), ("channel", channel_name.as_ref().into())],
                    ),
                    controls,
                )
            }
            UpdateUiState::Downloading { info, downloaded, total } => {
                let text = match total {
                    Some(total) if *total > 0 => {
                        let pct = (downloaded.saturating_mul(100) / total).min(100);
                        t_args(
                            "settings-update-downloading",
                            &[
                                ("version", info.version.clone().into()),
                                ("percent", (pct as i64).into()),
                                ("downloaded", format_bytes(*downloaded).into()),
                                ("total", format_bytes(*total).into()),
                            ],
                        )
                    }
                    _ => t_args(
                        "settings-update-downloading-unknown",
                        &[("version", info.version.clone().into()), ("downloaded", format_bytes(*downloaded).into())],
                    ),
                };
                (text, div().into_any_element())
            }
            UpdateUiState::Installing { info } => (
                t_args("settings-update-installing", &[("version", info.version.clone().into())]),
                div().into_any_element(),
            ),
            UpdateUiState::ManualReady { info, path, command } => {
                let open_dir = path.parent().unwrap_or(path.as_path()).to_path_buf();
                let mut controls = h_flex().gap(px(tokens::SPACE_1)).items_center();
                if let Some(cmd) = command.clone() {
                    controls = controls.child(crate::tooltip::clipboard_caption_tooltip(
                        Clipboard::new("update-copy-command").small().value(cmd),
                        "update-copy-command-tip",
                        t("settings-update-copy-command"),
                    ));
                }
                controls = controls.child(
                    action_button(Button::new("update-open-folder")).label(t("settings-update-open-folder")).on_click(
                        move |_, _, _| {
                            let _ = open::that(&open_dir);
                        },
                    ),
                );
                let detail = match command {
                    Some(cmd) => format!("{}\n{cmd}", path.display()),
                    None => path.display().to_string(),
                };
                (
                    t_args(
                        "settings-update-manual-ready",
                        &[("version", info.version.clone().into()), ("path", detail.into())],
                    ),
                    controls.into_any_element(),
                )
            }
            UpdateUiState::Error { message, info } => {
                let retry_info = info.clone();
                let controls = if let Some(info) = retry_info {
                    h_flex()
                        .gap(px(tokens::SPACE_1))
                        .items_center()
                        .child(
                            action_button(Button::new("update-check"))
                                .ghost()
                                .label(t("settings-update-check"))
                                .on_click(cx.listener(|this, _, _, cx| this.trigger_update_check(true, cx))),
                        )
                        .child(
                            action_button(Button::new("update-retry-install"))
                                .primary()
                                .label(if cfg!(target_os = "linux") {
                                    t("settings-update-download")
                                } else {
                                    t("settings-update-install")
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.trigger_update_install(info.clone(), window, cx);
                                })),
                        )
                        .into_any_element()
                } else {
                    action_button(Button::new("update-check"))
                        .label(t("settings-update-check"))
                        .on_click(cx.listener(|this, _, _, cx| this.trigger_update_check(true, cx)))
                        .into_any_element()
                };
                (message.clone().into(), controls)
            }
        };

        let mut rows =
            vec![settings_detail_row(theme, t("settings-update-status"), Some(status_text), status_controls)];

        if let UpdateUiState::Available(info) = &self.update_state {
            if info.breaking_schema {
                rows.push(
                    h_flex()
                        .w_full()
                        .py(px(tokens::SPACE_2))
                        .gap(px(tokens::SPACE_2))
                        .items_start()
                        .child(
                            Icon::new(IconName::CircleAlert)
                                .size(px(tokens::ICON_SIZE_SMALL))
                                .text_color(theme.warning_foreground),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_caption()
                                .text_color(theme.foreground)
                                .whitespace_normal()
                                .child(t("settings-update-breaking-warning")),
                        )
                        .into_any_element(),
                );
            }
            if !cfg!(target_os = "linux") && active_sessions > 0 {
                rows.push(
                    h_flex()
                        .w_full()
                        .py(px(tokens::SPACE_2))
                        .gap(px(tokens::SPACE_2))
                        .items_start()
                        .child(
                            Icon::new(IconName::Info)
                                .size(px(tokens::ICON_SIZE_SMALL))
                                .text_color(theme.kit().text_muted),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_caption()
                                .text_color(theme.kit().text_muted)
                                .whitespace_normal()
                                .child(t_args(
                                    "settings-update-active-sessions-warning",
                                    &[("count", (active_sessions as i64).into())],
                                )),
                        )
                        .into_any_element(),
                );
            }
            if !info.notes.trim().is_empty() {
                rows.push(
                    div()
                        .id("update-notes-preview")
                        .w_full()
                        .py(px(tokens::SPACE_2))
                        .child(
                            div()
                                .w_full()
                                .max_h(px(140.))
                                .overflow_y_scrollbar()
                                .p(px(tokens::SPACE_2))
                                .rounded(px(tokens::CONTROL_RADIUS))
                                .bg(theme.background)
                                .border_1()
                                .border_color(kit.border_muted)
                                .text_caption()
                                .text_color(theme.kit().text_muted)
                                .whitespace_normal()
                                .child(info.notes.clone()),
                        )
                        .into_any_element(),
                );
            }
        }

        let current_channel = self.ui_prefs.effective_update_channel();
        let channel_label = |channel: UpdateChannel| match channel {
            UpdateChannel::Stable => t("settings-update-channel-stable"),
            UpdateChannel::Prerelease => t("settings-update-channel-prerelease"),
        };
        let channel_choices = [UpdateChannel::Stable, UpdateChannel::Prerelease]
            .into_iter()
            .map(|channel| {
                choice(
                    channel_label(channel),
                    current_channel == channel,
                    cx.listener(move |this, _, window, cx| {
                        this.ui_prefs.update_channel = Some(channel);
                        this.ui_prefs.update_etag = None;
                        this.ui_prefs.skipped_update_version = None;
                        this.save_ui_prefs(window, cx);
                        this.trigger_update_check(true, cx);
                    }),
                )
            })
            .collect();
        rows.push(settings_row(
            theme,
            t("settings-update-channel"),
            Some(t("settings-update-channel-hint")),
            settings_choice_button("update-channel", channel_label(current_channel), channel_choices, kit),
        ));

        rows.push(settings_row(
            theme,
            t("settings-update-auto-check"),
            Some(t("settings-update-auto-check-hint")),
            settings_switch("update-auto-check", self.ui_prefs.auto_check_updates, cx, |this, value, window, cx| {
                this.ui_prefs.auto_check_updates = value;
                this.save_ui_prefs(window, cx);
                cx.notify();
            }),
        ));

        settings_card(theme, kit, t("settings-update-card"), rows)
    }

    #[cfg(target_os = "macos")]
    fn macos_cli_card(
        &self,
        page: &SettingsPage,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(source) = super::macos_cli::current_bundled_cli_path() else {
            return settings_card(
                theme,
                kit,
                t("settings-macos-cli-title"),
                vec![settings_detail_row(
                    theme,
                    t("settings-macos-cli-title"),
                    Some(t("settings-macos-cli-unavailable")),
                    div().into_any_element(),
                )],
            );
        };
        let rows = vec![
            macos_cli_target_row(
                theme,
                &source,
                super::macos_cli::CliTarget::UsrLocal,
                "install-cli-usr-local",
                "/usr/local/bin/kith",
                t("settings-macos-cli-path-hint"),
                cx,
            ),
            macos_cli_target_row(
                theme,
                &source,
                super::macos_cli::CliTarget::HomeLocal,
                "install-cli-home-local",
                "~/.local/bin/kith",
                t("settings-macos-cli-home-hint"),
                cx,
            ),
        ];
        let _ = page;
        settings_card_with_header(
            theme,
            kit,
            t("settings-macos-cli-title"),
            Some(
                div()
                    .text_caption()
                    .text_color(theme.kit().text_faint)
                    .child(t("settings-macos-cli-hint"))
                    .into_any_element(),
            ),
            rows,
        )
    }

    fn global_skills_cards(&self, theme: &Theme, kit: &KithTokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        for (index, skill) in self.skills.iter().enumerate() {
            let name = skill.skill.name.clone();
            rows.push(self.skill_row(
                theme,
                &skill.skill.name,
                &skill.skill.description,
                settings_switch(format!("skill-global-{index}"), skill.effective, cx, move |this, value, _, _| {
                    // Skills default to on: turning the switch back on clears the override.
                    let enabled = (!value).then_some(false);
                    let _ = this.cmd_tx.unbounded_send(UiCmd::SetSkillGlobal { name: name.clone(), enabled });
                }),
                cx,
            ));
        }
        if rows.is_empty() {
            rows.push(settings_empty_row(IconName::Inbox, t("settings-skills-placeholder")));
        }
        vec![settings_card_with_header(
            theme,
            kit,
            t("settings-tab-skills"),
            skills_count_header(kit, &self.skills),
            rows,
        )]
    }

    fn web_search_card(
        &self,
        page: &SettingsPage,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let configured = self.web_search.key_from_env || self.web_search.has_stored_key;
        let label = h_flex()
            .items_center()
            .gap(px(tokens::SPACE_2))
            .child(t("settings-web-search-key"))
            .child(settings_status_dot("web-search-key-status", configured, kit));
        let mut search_controls = h_flex()
            .gap(px(tokens::SPACE_1))
            .items_center()
            .child(
                div()
                    .child(page.errors.input(&page.search_api_key, Input::new(&page.search_api_key), theme))
                    .w(px(tokens::SETTINGS_CONTROL_WIDTH)),
            )
            .child(
                action_button(Button::new("save-web-search-key"))
                    .primary()
                    .label(t("settings-provider-save"))
                    .on_click(cx.listener(|this, _, window, cx| this.save_web_search_key(window, cx))),
            );
        if self.web_search.has_stored_key {
            search_controls = search_controls.child(
                action_button(Button::new("clear-web-search-key"))
                    .ghost()
                    .label(t("settings-provider-clear-key"))
                    .on_click(cx.listener(|this, _, window, cx| this.clear_web_search_key(window, cx))),
            );
        }
        let search_rows = vec![settings_row(theme, label, None, search_controls.into_any_element())];
        settings_card(theme, kit, t("settings-web-search"), search_rows)
    }

    fn web_fetch_card(
        &self,
        page: &SettingsPage,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let enabled = self.config.web_fetch.allowlist_enabled;
        let mut rows = vec![settings_row(
            theme,
            t("settings-web-fetch-allowlist"),
            Some(t("settings-web-fetch-allowlist-hint")),
            settings_switch("setting-web-fetch-allowlist", enabled, cx, |this, value, window, cx| {
                this.config.web_fetch.allowlist_enabled = value;
                if let Some(page) = &mut this.settings {
                    page.web_fetch_status = None;
                }
                this.save_config(false, window, cx);
                cx.notify();
            }),
        )];
        if enabled {
            let domains = if self.config.web_fetch.allowed_domains.is_empty() {
                t("settings-web-fetch-none")
            } else {
                let joined: Vec<String> = self.config.web_fetch.allowed_domains.iter().take(3).cloned().collect();
                let mut text = joined.join(", ");
                let extra = self.config.web_fetch.allowed_domains.len().saturating_sub(3);
                if extra > 0 {
                    text.push_str(t_args("settings-web-fetch-more", &[("count", (extra as u32).into())]).as_ref());
                }
                SharedString::from(text)
            };
            rows.push(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(px(tokens::SPACE_3))
                    .py(px(tokens::SPACE_3))
                    .px(px(tokens::SPACE_4))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap(px(tokens::SPACE_2))
                            .child(
                                div()
                                    .flex_none()
                                    .text_ui()
                                    .text_color(theme.foreground)
                                    .child(t("settings-web-fetch-domains")),
                            )
                            .child(settings_hint(t("settings-web-fetch-domains-hint"), theme))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_ui_small()
                                    .text_color(kit.text_muted)
                                    .child(domains),
                            ),
                    )
                    .child(
                        action_button(Button::new("edit-web-fetch-domains"))
                            .ghost()
                            .label(t("settings-web-fetch-edit"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.open_web_fetch_domains_editor(window, cx)),
                            ),
                    )
                    .into_any_element(),
            );
            if let Some(status) = &page.web_fetch_status {
                rows.push(
                    div()
                        .py(px(tokens::SPACE_2))
                        .px(px(tokens::SPACE_4))
                        .text_ui_small()
                        .text_color(theme.kit().text_muted)
                        .child(status.clone())
                        .into_any_element(),
                );
            }
        }
        settings_card(theme, kit, t("settings-web-fetch"), rows)
    }

    fn tools_cards(
        &self,
        page: &SettingsPage,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        vec![self.web_search_card(page, theme, kit, cx), self.web_fetch_card(page, theme, kit, cx)]
    }

    fn plugin_cards(
        &self,
        project: Option<kith_protocol::ids::ProjectId>,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        let mut total = 0;
        let mut enabled = 0;
        for (index, plugin) in self.plugins.iter().enumerate() {
            if !is_visible_plugin(plugin) {
                continue;
            }
            total += 1;
            enabled += usize::from(plugin.effective.unwrap_or(false));
            let mut control = h_flex().gap(px(tokens::SPACE_2)).items_center();
            if !plugin.toggleable {
                control = control
                    .child(div().text_ui_small().text_color(theme.kit().text_muted).child(t("settings-plugin-config")));
            } else if let Some(project_id) = project.clone() {
                let id = plugin.id.clone();
                let inherited = plugin.global.unwrap_or(false);
                control = control.child(settings_switch(
                    format!("plugin-project-{index}"),
                    plugin.effective.unwrap_or(false),
                    cx,
                    move |this, value, _, cx| {
                        // Flipping back to the inherited value clears the override.
                        let enabled = (value != inherited).then_some(value);
                        if this
                            .cmd_tx
                            .unbounded_send(UiCmd::SetProjectPlugin {
                                project: project_id.clone(),
                                id: id.clone(),
                                enabled,
                            })
                            .is_err()
                        {
                            this.link = t("settings-link-closed").to_string();
                            cx.notify();
                        }
                    },
                ));
            } else {
                let id = plugin.id.clone();
                let project = project.clone();
                control = control.child(settings_switch(
                    format!("plugin-global-{index}"),
                    plugin.effective.unwrap_or(false),
                    cx,
                    move |this, value, _, cx| {
                        // Plugins default to off: turning the switch back off clears the override.
                        let enabled = value.then_some(true);
                        if this
                            .cmd_tx
                            .unbounded_send(UiCmd::SetPluginGlobal {
                                id: id.clone(),
                                enabled,
                                project: project.clone(),
                            })
                            .is_err()
                        {
                            this.link = t("settings-link-closed").to_string();
                            cx.notify();
                        }
                    },
                ));
            }
            let row = settings_detail_row(
                theme,
                SharedString::from(plugin.id.clone()),
                Some(
                    if plugin.description.is_empty() {
                        status_label(plugin.effective.unwrap_or(false)).to_string()
                    } else {
                        plugin.description.clone()
                    }
                    .into(),
                ),
                control.into_any_element(),
            );
            if let Some(error) = plugin.error.as_deref().filter(|err| !err.trim().is_empty()) {
                rows.push(
                    v_flex()
                        .w_full()
                        .gap(px(tokens::SPACE_1))
                        .pb(px(tokens::SPACE_2))
                        .child(row)
                        .child(super::error_ui::error_inline_note(
                            format!("plugin-error-{index}"),
                            error.to_owned().into(),
                            theme,
                        ))
                        .into_any_element(),
                );
            } else {
                rows.push(row);
            }
        }
        if rows.is_empty() {
            rows.push(settings_empty_row(IconName::Inbox, t("settings-plugins-empty")));
        }
        vec![settings_card_with_header(
            theme,
            kit,
            t("settings-plugins"),
            settings_count_header("settings-plugins-count", "settings-plugins-count", kit, enabled, total),
            rows,
        )]
    }

    fn archive_cards(
        &self,
        page: &SettingsPage,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let query = page.archive_search.read(cx).value().trim().to_lowercase();
        let filter = page.archive_filter.clone();
        let mut visible: Vec<_> = self
            .archived_sessions
            .iter()
            .filter(|session| match &filter {
                None => true,
                Some(None) => session.project_id.is_none(),
                Some(Some(project)) => session.project_id.as_ref() == Some(project),
            })
            .filter(|session| query.is_empty() || session_label_text(session).to_lowercase().contains(&query))
            .cloned()
            .collect();
        visible.sort_by_key(|session| std::cmp::Reverse(session.archived_at));

        let filter_label = match &filter {
            None => t("settings-archive-all-projects"),
            Some(None) => t("settings-archive-no-project"),
            Some(Some(id)) => self
                .projects
                .iter()
                .find(|project| &project.id == id)
                .map(|project| SharedString::from(project.name.clone()))
                .unwrap_or_else(|| t("settings-archive-all-projects")),
        };
        let view = cx.entity();
        let projects = self.projects.clone();
        let controls = h_flex()
            .w_full()
            .max_w(px(tokens::SETTINGS_CARD_WIDTH))
            .gap(px(tokens::SPACE_2))
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(crate::focus::blur_on_outside_press(&page.archive_search, Input::new(&page.archive_search))),
            )
            .child(dropdown_trigger("archive-project-filter", filter_label, kit).dropdown_menu_with_anchor(
                Anchor::TopRight,
                {
                    let view = view.clone();
                    let filter = filter.clone();
                    move |menu, _, _| {
                        let view_all = view.clone();
                        let view_none = view.clone();
                        let mut menu = menu
                            .item(
                                PopupMenuItem::new(t("settings-archive-all-projects"))
                                    .checked(filter.is_none())
                                    .on_click(move |_, _, cx| {
                                        view_all.update(cx, |this, cx| {
                                            if let Some(page) = &mut this.settings {
                                                page.archive_filter = None;
                                            }
                                            cx.notify();
                                        });
                                    }),
                            )
                            .item(
                                PopupMenuItem::new(t("settings-archive-no-project"))
                                    .checked(matches!(filter, Some(None)))
                                    .on_click({
                                        let view_none = view_none.clone();
                                        move |_, _, cx| {
                                            view_none.update(cx, |this, cx| {
                                                if let Some(page) = &mut this.settings {
                                                    page.archive_filter = Some(None);
                                                }
                                                cx.notify();
                                            });
                                        }
                                    }),
                            );
                        for project in &projects {
                            let view = view.clone();
                            let id = project.id.clone();
                            let selected = matches!(&filter, Some(Some(current)) if current == &id);
                            menu = menu.item(PopupMenuItem::new(project.name.clone()).checked(selected).on_click(
                                move |_, _, cx| {
                                    let id = id.clone();
                                    view.update(cx, |this, cx| {
                                        if let Some(page) = &mut this.settings {
                                            page.archive_filter = Some(Some(id));
                                        }
                                        cx.notify();
                                    });
                                },
                            ));
                        }
                        menu
                    }
                },
            ))
            .into_any_element();

        let mut cards = vec![controls];
        if visible.is_empty() {
            cards.push(settings_card(
                theme,
                kit,
                t("settings-tab-archive"),
                vec![settings_empty_row(IconName::Inbox, t("settings-archive-empty"))],
            ));
            return cards;
        }

        let mut groups: Vec<(Option<kith_protocol::ids::ProjectId>, Vec<SessionSummary>)> = Vec::new();
        for project in &self.projects {
            let rows: Vec<_> =
                visible.iter().filter(|session| session.project_id.as_ref() == Some(&project.id)).cloned().collect();
            if !rows.is_empty() {
                groups.push((Some(project.id.clone()), rows));
            }
        }
        let unassigned: Vec<_> = visible.iter().filter(|session| session.project_id.is_none()).cloned().collect();
        if !unassigned.is_empty() {
            groups.push((None, unassigned));
        }

        for (project_id, rows) in groups {
            let title = match &project_id {
                Some(id) => self
                    .projects
                    .iter()
                    .find(|project| &project.id == id)
                    .map(|project| project.name.clone())
                    .unwrap_or_else(|| t("settings-archive-no-project").to_string()),
                None => t("settings-archive-no-project").to_string(),
            };
            let count = t_args("settings-archive-count", &[("count", kith_i18n::FluentValue::from(rows.len() as u32))]);
            let count = div().text_caption().text_color(kit.text_faint).child(count).into_any_element();
            let mut items = Vec::new();
            for (index, session) in rows.into_iter().enumerate() {
                items.push(self.archive_row(session, index, kit, cx));
            }
            cards.push(settings_card_with_header(theme, kit, title, Some(count), items));
        }
        cards
    }

    fn archive_row(
        &self,
        session: SessionSummary,
        index: usize,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = session_label_text(&session);
        let when = session.archived_at.map(format_archive_time).unwrap_or_default();
        let unarchive_id = session.id.clone();
        let delete_session = session.clone();
        h_flex()
            .id(("archive-row", index))
            .test_support()
            .w_full()
            .min_h(px(tokens::SETTINGS_ROW_TALL_HEIGHT))
            .items_center()
            .justify_between()
            .gap(px(tokens::SPACE_3))
            .py(px(tokens::SETTINGS_ROW_PAD_Y))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(div().text_ui_medium().truncate().child(title))
                    .child(div().text_caption().text_color(kit.text_faint).child(when)),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap(px(tokens::SPACE_1))
                    .child(
                        settings_icon_button(
                            ("archive-unarchive", index),
                            gpui_kit::assets::IconName::ArchiveRestore,
                            t("session-unarchive"),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let _ = this
                                .cmd_tx
                                .unbounded_send(UiCmd::ArchiveSession { id: unarchive_id.clone(), archived: false });
                            cx.notify();
                        })),
                    )
                    .child(
                        settings_icon_button(
                            ("archive-delete", index),
                            gpui_kit::assets::IconName::Trash,
                            t("session-delete"),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.confirm_delete_session(delete_session.clone(), window, cx);
                        })),
                    ),
            )
            .into_any_element()
    }

    fn project_cards(
        &self,
        page: &SettingsPage,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if let Some(project_id) = page.project_id.as_ref()
            && let Some(project) = self.projects.iter().find(|project| &project.id == project_id)
        {
            return self.project_detail_cards(project, page.project_tab, theme, kit, cx);
        }
        self.project_overview_cards(theme, kit, cx)
    }

    fn project_overview_cards(&self, theme: &Theme, kit: &KithTokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        if self.projects.is_empty() {
            rows.push(settings_empty_row(IconName::FolderOpen, t("settings-project-empty")));
        } else {
            for (index, project) in self.projects.iter().enumerate() {
                let id = project.id.clone();
                let summary = project_status_summary(project, self.config.sandbox.enabled);
                rows.push(
                    h_flex()
                        .id(("project-row", index))
                        .test_support()
                        .w_full()
                        .min_h(px(tokens::SETTINGS_ROW_TALL_HEIGHT))
                        .items_center()
                        .justify_between()
                        .gap(px(tokens::SPACE_3))
                        .py(px(tokens::SETTINGS_ROW_PAD_Y))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(page) = &mut this.settings {
                                page.project_id = Some(id.clone());
                                page.project_tab = ProjectDetailTab::General;
                            }
                            this.refresh_project_settings();
                            cx.notify();
                        }))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap(px(tokens::SPACE_3))
                                .child(
                                    Icon::new(IconName::FolderClosed)
                                        .size(px(tokens::ICON_SIZE_SMALL))
                                        .flex_none()
                                        .text_color(theme.kit().text_muted),
                                )
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap(px(2.))
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap(px(tokens::SPACE_2))
                                                .child(div().text_ui_medium().truncate().child(project.name.clone())),
                                        )
                                        .child(
                                            div()
                                                .text_caption()
                                                .text_color(kit.text_faint)
                                                .truncate()
                                                .child(project.root_path.clone()),
                                        ),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_none()
                                .items_center()
                                .gap(px(tokens::SPACE_2))
                                .child(div().text_caption().text_color(kit.text_faint).child(summary))
                                .child(
                                    Icon::new(IconName::ChevronRight)
                                        .size(px(tokens::ICON_SIZE_SMALL))
                                        .text_color(theme.kit().text_muted),
                                ),
                        )
                        .into_any_element(),
                );
            }
        }

        let add_button = action_button(Button::new("settings-add-project"))
            .primary()
            .icon(IconName::Plus)
            .label(t("sidebar-add-project"))
            .on_click(cx.listener(|this, _, window, cx| this.add_project(window, cx)))
            .into_any_element();
        vec![settings_card_with_header(theme, kit, t("settings-tab-projects"), Some(add_button), rows)]
    }

    fn project_detail_cards(
        &self,
        project: &kith_protocol::model::Project,
        active_tab: ProjectDetailTab,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let project_id = project.id.clone();
        let memory_count = self.listed_memories.len();
        let plugin_count = self.plugins.iter().filter(|plugin| is_visible_plugin(plugin)).count();
        let skill_count = self.skills.iter().filter(|skill| skill.effective).count();
        let mcp_count = self
            .plugins
            .iter()
            .filter(|plugin| {
                matches!(plugin.runtime.as_str(), "mcp_stdio" | "mcp_http") && plugin.effective == Some(true)
            })
            .count();

        let tab_label = |label: SharedString, count: usize| -> SharedString {
            if count > 0 { format!("{label} · {count}").into() } else { label }
        };
        let rule_count = self
            .rules
            .iter()
            .filter(|rule| {
                rule.scope == kith_protocol::permission::RuleScope::Project
                    && rule.scope_id.as_deref() == Some(project_id.as_str())
            })
            .count();
        let detail_tabs = [
            (ProjectDetailTab::General, t("settings-tab-general")),
            (ProjectDetailTab::Memory, tab_label(t("settings-tab-memory"), memory_count)),
            (ProjectDetailTab::Permissions, tab_label(t("settings-tab-permissions"), rule_count)),
            (ProjectDetailTab::Plugins, tab_label(t("settings-plugins"), plugin_count)),
            (ProjectDetailTab::Skills, tab_label(t("settings-skills"), skill_count)),
            (ProjectDetailTab::Mcp, tab_label(t("settings-tab-mcp"), mcp_count)),
        ];
        let mut tab_strip = segment_bar(kit);
        for (tab, label) in detail_tabs {
            let selected = active_tab == tab;
            tab_strip = tab_strip.child(segment_button(("project-tab", tab as usize), label, selected, kit).on_click(
                cx.listener(move |this, _, _, cx| {
                    if let Some(page) = &mut this.settings {
                        let changed = page.project_tab != tab;
                        if changed {
                            page.expanded_skills.clear();
                        }
                        page.project_tab = tab;
                    }
                    cx.notify();
                }),
            ));
        }

        let header = v_flex()
            .w_full()
            .max_w(px(tokens::SETTINGS_CARD_WIDTH))
            .gap(px(tokens::SPACE_2))
            .child(
                v_flex()
                    .w_full()
                    .gap(px(tokens::SPACE_1))
                    .child(
                        h_flex().w_full().items_center().justify_between().gap(px(tokens::SPACE_3)).child(
                            h_flex()
                                .min_w_0()
                                .items_center()
                                .gap(px(tokens::SPACE_2))
                                .child(
                                    action_button(Button::new("projects-back-overview"))
                                        .ghost()
                                        .icon(IconName::ChevronLeft)
                                        .label(t("settings-tab-projects"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(page) = &mut this.settings {
                                                page.project_id = None;
                                                page.project_tab = ProjectDetailTab::General;
                                            }
                                            cx.notify();
                                        })),
                                )
                                .child(div().text_ui().text_color(theme.kit().text_muted).child("/"))
                                .child(div().text_ui_medium().truncate().child(project.name.clone())),
                        ),
                    )
                    .child(
                        div()
                            .px(px(tokens::SPACE_2))
                            .text_caption()
                            .text_color(kit.text_faint)
                            .truncate()
                            .child(project.root_path.clone()),
                    ),
            )
            .child(h_flex().w_full().child(tab_strip))
            .into_any_element();

        let mut cards = vec![header];
        match active_tab {
            ProjectDetailTab::General => {
                let sandbox_enabled = project.sandbox.unwrap_or(self.config.sandbox.enabled);
                let use_global = project.use_global_memory.unwrap_or(self.config.memory.global);

                let rows = vec![
                    settings_row(
                        theme,
                        t("settings-sandbox-project"),
                        None,
                        settings_switch("setting-project-sandbox", sandbox_enabled, cx, {
                            let id = project.id.clone();
                            move |this, value, _, cx| {
                                if this
                                    .cmd_tx
                                    .unbounded_send(UiCmd::SetProjectSandbox {
                                        project: id.clone(),
                                        enabled: Some(value),
                                    })
                                    .is_err()
                                {
                                    this.link = t("settings-link-closed").to_string();
                                    cx.notify();
                                }
                            }
                        }),
                    ),
                    settings_row(
                        theme,
                        t("settings-memory-project"),
                        None,
                        settings_switch("setting-project-memory", project.memory_enabled, cx, {
                            let id = project.id.clone();
                            move |this, value, _, cx| {
                                if this
                                    .cmd_tx
                                    .unbounded_send(UiCmd::SetProjectMemory { project: id.clone(), enabled: value })
                                    .is_err()
                                {
                                    this.link = t("settings-link-closed").to_string();
                                    cx.notify();
                                }
                            }
                        }),
                    ),
                    settings_row(
                        theme,
                        t("settings-memory-use-global"),
                        None,
                        settings_switch("setting-project-use-global", use_global, cx, {
                            let id = project.id.clone();
                            move |this, value, _, cx| {
                                let setting = if value {
                                    kith_protocol::config::ProjectSandboxSetting::On
                                } else {
                                    kith_protocol::config::ProjectSandboxSetting::Off
                                };
                                if this
                                    .cmd_tx
                                    .unbounded_send(UiCmd::SetProjectUseGlobal { project: id.clone(), setting })
                                    .is_err()
                                {
                                    this.link = t("settings-link-closed").to_string();
                                    cx.notify();
                                }
                            }
                        }),
                    ),
                    settings_row(
                        theme,
                        t("project-delete"),
                        Some(t("project-delete-hint")),
                        action_button(Button::new("setting-project-delete"))
                            .danger()
                            .label(t("project-delete"))
                            .on_click(cx.listener({
                                let project = project.clone();
                                move |this, _, window, cx| {
                                    this.confirm_delete_project(project.clone(), window, cx);
                                }
                            }))
                            .into_any_element(),
                    ),
                ];
                cards.push(settings_card(theme, kit, t("settings-tab-general"), rows));
            }
            ProjectDetailTab::Memory => {
                cards.extend(self.memory_cards(Some(project_id), theme, kit, cx));
            }
            ProjectDetailTab::Permissions => {
                cards.push(self.project_rules_card(&project_id, theme, kit, cx));
            }
            ProjectDetailTab::Plugins => {
                cards.extend(self.plugin_cards(Some(project_id), theme, kit, cx));
            }
            ProjectDetailTab::Skills => {
                cards.push(self.skill_card(project_id.clone(), theme, kit, cx));
            }
            ProjectDetailTab::Mcp => {
                cards.extend(self.mcp_cards(Some(project_id), theme, kit, cx));
            }
        }
        cards
    }

    fn skill_card(
        &self,
        project: kith_protocol::ids::ProjectId,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut rows = Vec::new();
        if self.skills.is_empty() {
            rows.push(settings_empty_row(IconName::Inbox, t("settings-skills-empty")));
        } else {
            for (index, skill) in self.skills.iter().enumerate() {
                let name = skill.skill.name.clone();
                let inherited = skill.global.unwrap_or(true);
                let project = project.clone();
                rows.push(self.skill_row(
                    theme,
                    &skill.skill.name,
                    &skill.skill.description,
                    settings_switch(format!("project-skill-{index}"), skill.effective, cx, move |this, value, _, _| {
                        // Flipping back to the inherited value clears the override.
                        let enabled = (value != inherited).then_some(value);
                        let _ = this.cmd_tx.unbounded_send(UiCmd::SetProjectSkill {
                            project: project.clone(),
                            name: name.clone(),
                            enabled,
                        });
                    }),
                    cx,
                ));
            }
        }
        settings_card_with_header(theme, kit, t("settings-skills"), skills_count_header(kit, &self.skills), rows)
    }

    fn skill_row(
        &self,
        theme: &Theme,
        name: &str,
        description: &str,
        control: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let expanded = self.settings.as_ref().is_some_and(|page| page.expanded_skills.contains(name));
        let name = name.to_owned();
        let toggle_name = name.clone();
        v_flex()
            .w_full()
            .child(
                h_flex()
                    .w_full()
                    .min_h(px(tokens::SETTINGS_ROW_HEIGHT))
                    .items_center()
                    .gap(px(tokens::SPACE_4))
                    .child(
                        h_flex()
                            .id(SharedString::from(format!("skill-expand-{name}")))
                            .test_support()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap(px(tokens::SPACE_2))
                            .py(px(tokens::SETTINGS_ROW_PAD_Y))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(page) = &mut this.settings {
                                    if !page.expanded_skills.remove(&toggle_name) {
                                        page.expanded_skills.insert(toggle_name.clone());
                                    }
                                    cx.notify();
                                }
                            }))
                            .child(
                                Icon::new(if expanded { IconName::ChevronDown } else { IconName::ChevronRight })
                                    .size(px(tokens::ICON_SIZE_SMALL))
                                    .text_color(theme.kit().text_faint),
                            )
                            .child(div().min_w_0().text_ui_medium().child(name.clone())),
                    )
                    .child(div().flex_none().child(control)),
            )
            .when(expanded, |row| {
                row.child(
                    div()
                        .id(SharedString::from(format!("skill-description-{name}")))
                        .test_support()
                        .pb(px(tokens::SETTINGS_ROW_PAD_Y))
                        .text_caption()
                        .text_color(theme.kit().text_faint)
                        .child(description.to_owned()),
                )
            })
            .into_any_element()
    }
}

pub(super) type SettingsChoice = (SharedString, bool, Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>);

pub(super) fn choice(
    label: impl Into<SharedString>,
    selected: bool,
    handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> SettingsChoice {
    (label.into(), selected, Rc::new(handler))
}

#[cfg(target_os = "macos")]
fn macos_cli_target_row(
    theme: &Theme,
    source: &std::path::Path,
    target: super::macos_cli::CliTarget,
    id: &'static str,
    label: &'static str,
    path_hint: SharedString,
    cx: &mut Context<AppView>,
) -> AnyElement {
    let Some(link_path) = target.path() else {
        return settings_detail_row(theme, label, Some(t("settings-macos-cli-status-none")), div().into_any_element());
    };
    let status = super::macos_cli::inspect_link(&link_path, source);
    let blocked = status == super::macos_cli::CliLinkStatus::BlockedByFile;
    let status_text = match &status {
        super::macos_cli::CliLinkStatus::LinkedToSource => t("settings-macos-cli-status-linked"),
        super::macos_cli::CliLinkStatus::LinkedElsewhere(_) => t("settings-macos-cli-status-other"),
        super::macos_cli::CliLinkStatus::BlockedByFile => t("settings-macos-cli-status-blocked"),
        super::macos_cli::CliLinkStatus::NotInstalled => t("settings-macos-cli-status-none"),
    };
    let detail = format!("{} · {status_text} · {path_hint}", link_path.display());
    let btn_label = if status == super::macos_cli::CliLinkStatus::LinkedToSource {
        t("settings-macos-cli-reinstall")
    } else {
        t("settings-macos-cli-install")
    };
    let button = action_button(Button::new(id).label(btn_label).disabled(blocked)).on_click(cx.listener(
        move |_this, _, window, cx| {
            match super::macos_cli::install(target) {
                Ok(path) => {
                    super::error_ui::push_success_toast(
                        t_args(
                            "settings-macos-cli-installed",
                            &[("path", kith_i18n::FluentValue::from(path.display().to_string().as_str()))],
                        ),
                        None,
                        window,
                        cx,
                    );
                }
                Err(super::macos_cli::InstallError::Cancelled) => {
                    super::error_ui::push_success_toast(t("settings-macos-cli-cancelled"), None, window, cx);
                }
                Err(super::macos_cli::InstallError::Failed(err)) => {
                    super::error_ui::push_error(
                        t_args(
                            "settings-macos-cli-install-failed",
                            &[("error", kith_i18n::FluentValue::from(err.as_str()))],
                        ),
                        window,
                        cx,
                    );
                }
            }
            cx.notify();
        },
    ));
    settings_detail_row(theme, label, Some(detail.into()), button.into_any_element())
}

pub(super) fn action_button(button: Button) -> Button {
    button
        .small()
        .h(px(tokens::SETTINGS_CONTROL_HEIGHT))
        .px(px(tokens::SPACE_3 + tokens::SPACE_0_5))
        .rounded(px(tokens::CONTROL_RADIUS))
}

pub(super) fn settings_icon_button(id: impl Into<ElementId>, icon: impl Into<Icon>, tip: SharedString) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .h(px(tokens::SETTINGS_CONTROL_HEIGHT))
        .w(px(tokens::SETTINGS_CONTROL_HEIGHT))
        .rounded(px(tokens::CONTROL_RADIUS))
        .icon(icon)
        .accessibility_label(tip.clone())
        .caption_tooltip(tip)
}

fn choice_trigger(id: impl Into<ElementId>, label: SharedString) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .px(px(tokens::SETTINGS_CHOICE_PADDING))
        .accessibility_label(label.clone())
        .child(div().min_w_0().text_ui_small().truncate().child(label))
}

pub(super) fn dropdown_trigger(id: impl Into<ElementId>, label: SharedString, kit: &KithTokens) -> Button {
    choice_trigger(id, label)
        .h(px(tokens::SETTINGS_CHOICE_HEIGHT))
        .rounded(px(tokens::CONTROL_RADIUS))
        .bg(kit.layer_02)
        .child(Icon::new(IconName::ChevronDown).size(px(tokens::ICON_SIZE_SMALL)))
}

pub(super) fn segment_bar(kit: &KithTokens) -> Div {
    h_flex()
        .p(px(tokens::SETTINGS_SEGMENT_INSET))
        .gap(px(tokens::SPACE_0_5))
        .rounded(px(tokens::CONTROL_RADIUS))
        .bg(kit.layer_02)
}

pub(super) fn segment_button(
    id: impl Into<ElementId>,
    label: SharedString,
    selected: bool,
    kit: &KithTokens,
) -> Button {
    choice_trigger(id, label)
        .h(px(tokens::SETTINGS_CHOICE_HEIGHT - 2. * tokens::SETTINGS_SEGMENT_INSET))
        .rounded(px(tokens::CONTROL_RADIUS - tokens::SETTINGS_SEGMENT_INSET))
        .when(selected, |btn| btn.bg(kit.composer_fill).shadow_xs())
        .toggled(selected)
}

pub(super) fn settings_segmented_control(
    id: impl Into<SharedString>,
    kit: &KithTokens,
    choices: Vec<SettingsChoice>,
) -> AnyElement {
    segmented_control(id, kit, choices, false)
}

pub(super) fn segmented_control(
    id: impl Into<SharedString>,
    kit: &KithTokens,
    choices: Vec<SettingsChoice>,
    disabled: bool,
) -> AnyElement {
    let base: SharedString = id.into();
    let mut strip = segment_bar(kit).id(base.clone()).test_support();
    for (index, (label, selected, handler)) in choices.into_iter().enumerate() {
        let item_id: ElementId = SharedString::from(format!("{base}-{index}")).into();
        strip = strip.child(
            segment_button(item_id, label, selected, kit)
                .disabled(disabled)
                .on_click(move |event, window, cx| handler(event, window, cx)),
        );
    }
    strip.into_any_element()
}

pub(super) fn settings_choice_button(
    id: impl Into<ElementId>,
    current: impl Into<SharedString>,
    choices: Vec<SettingsChoice>,
    kit: &KithTokens,
) -> AnyElement {
    grouped_choice_button(id, current, choices.into_iter().map(|item| (None, item)).collect(), kit)
}

fn settings_tab_menu_button(
    id: impl Into<ElementId>,
    current: impl Into<SharedString>,
    service_label: SharedString,
    choices: Vec<(SettingsTab, Option<&'static str>, SettingsChoice)>,
    kit: &KithTokens,
) -> AnyElement {
    dropdown_trigger(id, current.into(), kit)
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            let mut menu = menu;
            for (tab, heading, (label, selected, handler)) in &choices {
                if *tab == SettingsTab::Model {
                    menu = menu.separator().label(service_label.clone());
                } else if *tab == SettingsTab::About {
                    menu = menu.separator();
                }
                if let Some(key) = heading {
                    menu = menu.label(t(key));
                }
                let label = label.clone();
                let selected = *selected;
                let handler = handler.clone();
                menu = menu.item(PopupMenuItem::new(label).checked(selected).on_click(move |event, window, cx| {
                    handler(event, window, cx);
                }));
            }
            menu
        })
        .into_any_element()
}

fn grouped_choice_button(
    id: impl Into<ElementId>,
    current: impl Into<SharedString>,
    choices: Vec<(Option<&'static str>, SettingsChoice)>,
    kit: &KithTokens,
) -> AnyElement {
    dropdown_trigger(id, current.into(), kit)
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            let mut menu = menu;
            for (heading, (label, selected, handler)) in &choices {
                if let Some(key) = heading {
                    menu = menu.label(t(key));
                }
                let label = label.clone();
                let selected = *selected;
                let handler = handler.clone();
                menu = menu.item(PopupMenuItem::new(label).checked(selected).on_click(move |event, window, cx| {
                    handler(event, window, cx);
                }));
            }
            menu
        })
        .into_any_element()
}

fn settings_mode_row(
    theme: &Theme,
    current: PermissionMode,
    on_select: super::chat::PermissionModeSelectHandler,
) -> AnyElement {
    let label =
        h_flex().items_center().gap(px(tokens::SPACE_1)).child(t("settings-default-mode")).child(
            h_flex()
                .id("setting-default-mode-help")
                .p(px(tokens::SPACE_1))
                .text_color(theme.kit().text_muted)
                .child(Icon::new(IconName::Info).size(px(tokens::ICON_SIZE_SMALL)))
                .tooltip(|window, cx| {
                    super::tooltip::caption_tooltip_element(
                        |_, cx| {
                            v_flex()
                                .gap(px(tokens::SPACE_1))
                                .text_caption()
                                .text_color(cx.theme().kit().text_muted)
                                .children(PERMISSION_MODES.map(|mode| {
                                    div().child(format!("{}  {}", t(mode_key(mode)), t(mode_desc_key(mode))))
                                }))
                                .into_any_element()
                        },
                        window,
                        cx,
                    )
                }),
        );
    let control = dropdown_trigger("setting-default-mode", t(mode_key(current)), &theme.kit())
        .icon(super::chat::mode_icon(current))
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            permission_mode_menu(menu, current, Rc::clone(&on_select))
        })
        .into_any_element();
    settings_row_content(theme, label, None, None, control)
}

pub(super) fn settings_switch(
    id: impl Into<ElementId>,
    checked: bool,
    cx: &mut Context<AppView>,
    handler: impl Fn(&mut AppView, bool, &mut Window, &mut Context<AppView>) + 'static,
) -> AnyElement {
    let view = cx.entity().downgrade();
    Switch::new(id)
        .checked(checked)
        .on_change(move |value, window, cx| {
            let value = *value;
            let view = view.clone();
            let _ = view.update(cx, |this, cx| handler(this, value, window, cx));
        })
        .into_any_element()
}

pub(super) fn settings_card(theme: &Theme, kit: &KithTokens, title: SharedString, rows: Vec<AnyElement>) -> AnyElement {
    settings_card_with_header(theme, kit, title, None, rows)
}

/// Card header action with the enabled / total skill counts; hidden while the list is empty.
fn skills_count_header(kit: &KithTokens, skills: &[kith_client::SkillToggleState]) -> Option<AnyElement> {
    let enabled = skills.iter().filter(|skill| skill.effective).count();
    settings_count_header("settings-skills-count", "settings-skills-count", kit, enabled, skills.len())
}

fn settings_count_header(
    id: &'static str,
    key: &'static str,
    kit: &KithTokens,
    enabled: usize,
    total: usize,
) -> Option<AnyElement> {
    if total == 0 {
        return None;
    }
    let count = t_args(key, &[("enabled", (enabled as i64).into()), ("total", (total as i64).into())]);
    Some(
        div()
            .id(id)
            .aria_label(count.clone())
            .test_support()
            .text_caption()
            .text_color(kit.text_faint)
            .child(count)
            .into_any_element(),
    )
}

pub(super) fn settings_card_with_header(
    theme: &Theme,
    kit: &KithTokens,
    title: impl IntoElement,
    header_action: Option<AnyElement>,
    rows: Vec<AnyElement>,
) -> AnyElement {
    let mut card = v_flex()
        .w_full()
        .max_w(px(tokens::SETTINGS_CARD_WIDTH))
        .bg(kit.layer_01)
        .rounded(px(tokens::CARD_RADIUS))
        .border_1()
        .border_color(kit.border_muted)
        .overflow_hidden()
        .child(
            h_flex()
                .w_full()
                .min_h(px(tokens::SETTINGS_CARD_HEADER_HEIGHT))
                .items_center()
                .justify_between()
                .gap(px(tokens::SPACE_3))
                .px(px(tokens::SETTINGS_CARD_PAD_X))
                .py(px(tokens::SPACE_2))
                .border_b_1()
                .border_color(kit.border_muted)
                .child(
                    div()
                        .text_ui_small()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.kit().text_muted)
                        .child(title),
                )
                .when_some(header_action, |header, action| header.child(action)),
        );
    for (index, row) in rows.into_iter().enumerate() {
        card = card.child(
            div()
                .px(px(tokens::SETTINGS_CARD_PAD_X))
                .when(index > 0, |row| row.border_t_1().border_color(kit.border_muted))
                .child(row),
        );
    }
    card.into_any_element()
}

pub(super) fn settings_empty_row(icon: IconName, text: SharedString) -> AnyElement {
    super::empty::empty_state_compact(icon, text).into_any_element()
}

pub(super) fn settings_note_row(theme: &Theme, text: SharedString) -> AnyElement {
    h_flex()
        .w_full()
        .min_h(px(tokens::SETTINGS_ROW_COMPACT_HEIGHT))
        .items_center()
        .py(px(tokens::SPACE_2))
        .child(div().w_full().min_w_0().text_empty().text_color(theme.kit().text_muted).whitespace_normal().child(text))
        .into_any_element()
}

pub(super) fn settings_row(
    theme: &Theme,
    title: impl IntoElement,
    hint: Option<SharedString>,
    control: AnyElement,
) -> AnyElement {
    settings_row_content(theme, title, hint, None, control)
}

pub(super) fn settings_detail_row(
    theme: &Theme,
    title: impl IntoElement,
    detail: Option<SharedString>,
    control: AnyElement,
) -> AnyElement {
    settings_row_content(theme, title, None, detail, control)
}

pub(super) fn settings_service_row(
    theme: &Theme,
    os_id: &str,
    dot: Hsla,
    title: SharedString,
    detail: Option<SharedString>,
    control: AnyElement,
) -> AnyElement {
    let kit = theme.kit();
    h_flex()
        .w_full()
        .min_h(px(tokens::SETTINGS_ROW_TALL_HEIGHT))
        .items_center()
        .justify_between()
        .gap(px(tokens::SPACE_4))
        .py(px(tokens::SETTINGS_ROW_PAD_Y))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(tokens::SPACE_3))
                .child(super::sidebar::service_avatar(os_id, dot, theme, kit.layer_01, kit.layer_02, (40., 24., 10.)))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(tokens::SPACE_0_5))
                        .child(div().text_ui_medium().truncate().child(title))
                        .when_some(detail, |column, detail| {
                            column.child(div().text_caption().text_color(kit.text_faint).truncate().child(detail))
                        }),
                ),
        )
        .child(div().flex_none().child(control))
        .into_any_element()
}

pub(super) fn settings_hint(hint: impl Into<SharedString>, theme: &Theme) -> impl IntoElement {
    let hint = hint.into();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    hint.hash(&mut hasher);
    let id = SharedString::from(format!("setting-hint-{:x}", hasher.finish()));
    h_flex()
        .id(id)
        .flex_none()
        .p(px(tokens::SPACE_1))
        .rounded(px(tokens::CONTROL_RADIUS))
        .text_color(theme.kit().text_muted)
        .hover(|style| style.bg(theme.accent))
        .aria_label(t("settings-hint"))
        .child(Icon::new(IconName::Info).size(px(tokens::ICON_SIZE_SMALL)))
        .tooltip(move |window, cx| super::tooltip::caption_tooltip(hint.clone(), window, cx))
}

/// Stacked field label + control block for forms inside settings dialogs.
/// Non-warning hints sit in the standard info tooltip beside the label.
pub(super) fn settings_dialog_field(
    theme: &Theme,
    label: impl IntoElement,
    hint: Option<SharedString>,
    control: impl IntoElement,
) -> AnyElement {
    let header = h_flex()
        .items_center()
        .gap(px(tokens::SPACE_1))
        .child(div().text_field_label().text_color(theme.foreground).child(label))
        .when_some(hint, |row, hint| row.child(settings_hint(hint, theme)));
    v_flex().w_full().gap(px(tokens::SPACE_1_5)).child(header).child(control).into_any_element()
}

pub(super) fn settings_status_dot(id: impl Into<ElementId>, configured: bool, kit: &KithTokens) -> AnyElement {
    let status = t(if configured { "settings-status-configured" } else { "settings-provider-no-key" });
    div()
        .id(id)
        .test_support()
        .aria_label(status.clone())
        .flex_none()
        .size(px(tokens::SIDEBAR_STATUS_DOT))
        .rounded_full()
        .bg(if configured { kit.status_healthy } else { kit.status_unknown })
        .tooltip(move |window, cx| super::tooltip::caption_tooltip(status.clone(), window, cx))
        .into_any_element()
}

fn settings_row_content(
    theme: &Theme,
    title: impl IntoElement,
    hint: Option<SharedString>,
    detail: Option<SharedString>,
    control: AnyElement,
) -> AnyElement {
    let faint = theme.kit().text_faint;
    let min_height = if detail.is_some() { tokens::SETTINGS_ROW_TALL_HEIGHT } else { tokens::SETTINGS_ROW_HEIGHT };
    let title = h_flex()
        .items_center()
        .gap(px(tokens::SPACE_1))
        .min_w_0()
        .child(div().min_w_0().child(title))
        .when_some(hint, |row, hint| row.child(settings_hint(hint, theme)));
    h_flex()
        .w_full()
        .min_h(px(min_height))
        .items_center()
        .justify_between()
        .gap(px(tokens::SPACE_4))
        .py(px(tokens::SETTINGS_ROW_PAD_Y))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(tokens::SPACE_0_5))
                .child(div().text_ui_medium().child(title))
                .when_some(detail, |column, detail| column.child(div().text_caption().text_color(faint).child(detail))),
        )
        .child(div().flex_none().child(control))
        .into_any_element()
}

fn mermaid_edge_label_key(style: super::ui_prefs::MermaidEdgeStyle) -> &'static str {
    match style {
        super::ui_prefs::MermaidEdgeStyle::Curved => "settings-mermaid-edge-curved",
        super::ui_prefs::MermaidEdgeStyle::Rounded => "settings-mermaid-edge-rounded",
        super::ui_prefs::MermaidEdgeStyle::Orthogonal => "settings-mermaid-edge-orthogonal",
    }
}

fn mermaid_theme_label(theme: super::ui_prefs::MermaidTheme) -> &'static str {
    match theme {
        super::ui_prefs::MermaidTheme::Kith => "Kith",
        super::ui_prefs::MermaidTheme::Studio => "Studio",
        super::ui_prefs::MermaidTheme::Tokyo => "Tokyo",
        super::ui_prefs::MermaidTheme::Aurora => "Aurora",
        super::ui_prefs::MermaidTheme::Prism => "Prism",
        super::ui_prefs::MermaidTheme::Gruvbox => "Gruvbox",
        super::ui_prefs::MermaidTheme::Paper => "Paper",
        super::ui_prefs::MermaidTheme::Sketch => "Sketch",
        super::ui_prefs::MermaidTheme::Monograph => "Monograph",
    }
}

fn editor_theme_label(theme: EditorTheme) -> &'static str {
    match theme {
        EditorTheme::Kith => "Kith",
        EditorTheme::Ayu => "Ayu",
        EditorTheme::Flexoki => "Flexoki",
        EditorTheme::Catppuccin => "Catppuccin",
        EditorTheme::Gruvbox => "Gruvbox",
    }
}

fn accent_key(accent: AccentColor) -> &'static str {
    match accent {
        AccentColor::Ink => "settings-accent-ink",
        AccentColor::Vermilion => "settings-accent-vermilion",
        AccentColor::Slate => "settings-accent-slate",
        AccentColor::Sage => "settings-accent-sage",
        AccentColor::Quartz => "settings-accent-quartz",
        AccentColor::Amber => "settings-accent-amber",
        AccentColor::Iris => "settings-accent-iris",
        AccentColor::Snow => "settings-accent-snow",
        AccentColor::Fjord => "settings-accent-fjord",
        AccentColor::Garnet => "settings-accent-garnet",
        AccentColor::Cloud => "settings-accent-cloud",
    }
}

fn session_label_text(session: &SessionSummary) -> String {
    session_label(session)
}

fn format_archive_time(ms: i64) -> String {
    super::time_fmt::format_archive_time(ms)
}

pub(super) fn tab_label(tab: SettingsTab) -> SharedString {
    SETTINGS_TABS
        .iter()
        .find(|(candidate, _)| *candidate == tab)
        .map(|(_, key)| t(key))
        .unwrap_or_else(|| t("sidebar-settings"))
}

pub(super) fn provider_name(provider: &str) -> SharedString {
    match provider {
        "openai" => "OpenAI",
        "commandcode" => "Command Code",
        "deepseek" => "DeepSeek",
        "anthropic" => "Anthropic",
        "opencode" => "OpenCode Zen",
        "openrouter" => "OpenRouter",
        other => other,
    }
    .to_string()
    .into()
}

fn parse_allowed_domains(raw: &str) -> Vec<String> {
    let mut domains = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for entry in raw.split([',', '，', '\n', '\r', ';']) {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            continue;
        }
        if seen.insert(trimmed.to_ascii_lowercase()) {
            domains.push(trimmed.to_owned());
        }
    }
    domains
}

fn status_label(value: bool) -> SharedString {
    if value { t("settings-plugin-on") } else { t("settings-plugin-off") }
}

fn project_status_summary(project: &kith_protocol::model::Project, default_sandbox: bool) -> SharedString {
    let sandbox =
        if project.sandbox.unwrap_or(default_sandbox) { t("settings-memory-on") } else { t("settings-memory-off") };
    let memory = if project.memory_enabled { t("settings-memory-on") } else { t("settings-memory-off") };
    t_args(
        "settings-project-summary",
        &[
            ("sandbox", kith_i18n::FluentValue::from(sandbox.as_ref())),
            ("memory", kith_i18n::FluentValue::from(memory.as_ref())),
        ],
    )
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::{LogLevel, SETTINGS_TABS, SettingsTab, parse_log_line, short_log_time, tokens};
    use crate::app::AppView;
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, Focusable as _, ScrollDelta, TestAppContext, point, px};

    #[test]
    fn log_line_parsing_splits_time_level_and_message() {
        let parsed = parse_log_line("2026-12-28T01:44:04.123+08:00  INFO kith_core::agent: turn finished").unwrap();
        assert_eq!(parsed.time, "2026-12-28T01:44:04.123+08:00");
        assert_eq!(parsed.level, LogLevel::Info);
        assert_eq!(parsed.message, "kith_core::agent: turn finished");

        let parsed = parse_log_line("2026-12-28T01:44:04.123+08:00 ERROR kithd::routes: boom").unwrap();
        assert_eq!(parsed.level, LogLevel::Error);
        assert_eq!(parsed.message, "kithd::routes: boom");

        let parsed = parse_log_line("2026-12-28T01:44:04.123+08:00 WARN kithd: retrying").unwrap();
        assert_eq!(parsed.level, LogLevel::Warn);
        let parsed = parse_log_line("2026-12-28T01:44:04.123+08:00 DEBUG kithd: detail").unwrap();
        assert_eq!(parsed.level, LogLevel::Debug);
        let parsed = parse_log_line("2026-12-28T01:44:04.123+08:00 TRACE kithd: detail").unwrap();
        assert_eq!(parsed.level, LogLevel::Trace);

        // Continuation lines and unknown words are not log records.
        assert!(parse_log_line("    at /some/path.rs:10").is_none());
        assert!(parse_log_line("no timestamp here").is_none());
        assert!(parse_log_line("2026-12-28 blah").is_none());
    }

    #[test]
    fn short_log_time_drops_year_millis_and_offset() {
        assert_eq!(short_log_time("2026-12-28T19:46:04.058+08:00"), "12-28 19:46:04");
        assert_eq!(short_log_time("2026-12-28T19:46:04.058-05:00"), "12-28 19:46:04");
        assert_eq!(short_log_time("2026-12-28T19:46:04.058Z"), "12-28 19:46:04");
        assert_eq!(short_log_time("not-a-time"), "not-a-time");
    }

    #[test]
    fn plugin_list_excludes_mcp_servers_and_builtin_memory() {
        let mut plugin = kith_client::PluginSummary {
            id: "example".into(),
            name: "Example".into(),
            version: "1".into(),
            runtime: "process".into(),
            state: "installed".into(),
            description: String::new(),
            tools: Vec::new(),
            error: None,
            sandbox: None,
            toggleable: true,
            global: None,
            project: None,
            effective: Some(false),
        };
        assert!(super::is_visible_plugin(&plugin));
        plugin.runtime = "mcp_stdio".into();
        assert!(!super::is_visible_plugin(&plugin));
        plugin.runtime = "mcp_http".into();
        assert!(!super::is_visible_plugin(&plugin));
        plugin.runtime = "builtin".into();
        plugin.id = kith_protocol::plugins::MEMORY.into();
        assert!(!super::is_visible_plugin(&plugin));
    }

    #[gpui::test]
    fn device_copy_uses_only_the_new_token_and_disappears_on_revocation(cx: &mut TestAppContext) {
        use crate::live::UiUpdate;
        use kith_protocol::auth::{DeviceTokenSummary, IssuedDeviceToken};

        cx.update(gpui_kit::init);
        let (cmd_tx, _commands) = unbounded();
        let (_updates, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        cx.update(|window, cx| {
            window.activate_window();
            let mut device = DeviceTokenSummary {
                id: "test-device".into(),
                label: "Test".into(),
                created_at: 1,
                last_used_at: None,
                expires_at: None,
                revoked_at: None,
            };
            let token = "test-only-".repeat(12);
            app.update(cx, |view, cx| {
                view.open_settings_at(SettingsTab::Devices, None, window, cx);
                view.apply_update(0, UiUpdate::Devices(vec![device.clone()]), window, cx);
                let issued = IssuedDeviceToken { device: device.clone(), token: token.clone() };
                view.apply_update(0, UiUpdate::DeviceIssued(Ok(issued)), window, cx);
            });
            window.render_frame(cx);
            window.click("copy-token-test-device", cx);
            assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()), Some(token));
            device.revoked_at = Some(2);
            app.update(cx, |view, cx| view.apply_update(0, UiUpdate::Devices(vec![device]), window, cx));
            window.render_frame(cx);
            assert!(window.try_find("copy-token-test-device").is_none());
        });
    }

    #[gpui::test]
    fn non_local_devices_tab_hides_controls_without_polluting_link(cx: &mut TestAppContext) {
        use super::UiCmd;
        use crate::live::UiUpdate;

        cx.update(gpui_kit::init);
        let (cmd_tx, mut commands) = unbounded();
        let (_updates, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.apply_update(0, UiUpdate::Link(String::new()), window, cx);
                // Opening General must not eagerly query /v1/auth/devices.
                view.open_settings_at(SettingsTab::General, None, window, cx);
            });
            let general_cmds: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
            assert!(!general_cmds.iter().any(|cmd| matches!(cmd, UiCmd::RefreshDevices)));

            // Receiving DevicesForbidden hides management controls without poisoning `self.link`.
            app.update(cx, |view, cx| {
                view.open_settings_at(SettingsTab::Devices, None, window, cx);
                view.apply_update(0, UiUpdate::DevicesForbidden, window, cx);
                assert!(view.link.is_empty());
            });
            while commands.try_recv().is_ok() {}
            window.render_frame(cx);
            assert!(window.try_find("create-device").is_none());

            #[cfg(feature = "gpui")]
            {
                app.update(cx, |view, cx| {
                    view.devices_forbidden = false;
                    view.server.id = Some("remote-1".into());
                    view.server.remote = true;
                    view.open_settings_at(SettingsTab::Devices, None, window, cx);
                });
                let remote_cmds: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
                assert!(!remote_cmds.iter().any(|cmd| matches!(cmd, UiCmd::RefreshDevices | UiCmd::RefreshRemote)));
                window.render_frame(cx);
                assert!(window.try_find("create-device").is_none());
                assert!(window.try_find("switch-to-local-service").is_some());
            }
        });
    }

    #[gpui::test]
    fn switching_back_to_system_uses_the_os_palette_and_saves_system(cx: &mut TestAppContext) {
        use super::UiCmd;
        use gpui_kit::component::{Theme, ThemeMode};
        use kith_protocol::config::ColorMode;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
        });
        let (cmd_tx, mut commands) = unbounded();
        let (_update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| view.open_settings_at(SettingsTab::Appearance, None, window, cx));
            window.render_frame(cx);
            let dark = ThemeMode::from(window.appearance()).is_dark();
            window.click("setting-color", cx);
            window.render_frame(cx);
            window.within("popup-menu").click(if dark { 1usize } else { 2usize }, cx);
            window.render_frame(cx);
            assert_ne!(Theme::global(cx).is_dark(), dark);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let dark = ThemeMode::from(window.appearance()).is_dark();
            window.click("setting-color", cx);
            window.render_frame(cx);
            window.within("popup-menu").click(0usize, cx);
            window.render_frame(cx);
            assert_eq!(Theme::global(cx).is_dark(), dark);
            assert_eq!(app.read(cx).ui_prefs.color_mode, ColorMode::System);
            // Interface preferences are saved on this device, not sent to the service (K-229).
            assert!(
                !std::iter::from_fn(|| commands.try_recv().ok()).any(|cmd| matches!(cmd, UiCmd::SaveConfig { .. }))
            );
        });
    }

    #[gpui::test]
    fn permission_changes_save_without_dismissing_settings(cx: &mut TestAppContext) {
        use super::{SandboxNetwork, UiCmd};
        use crate::live::UiUpdate;

        cx.update(gpui_kit::init);
        let (cmd_tx, mut commands) = unbounded();
        let (_update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.config.model.default = Some("provider/model".into());
                view.config.sandbox.network = SandboxNetwork::Restricted;
                view.open_settings_at(SettingsTab::Permissions, None, window, cx);
            });
            window.render_frame(cx);
            let mut expected = app.read(cx).config.clone();
            app.update(cx, |view, cx| {
                view.config.permissions.mode = super::PermissionMode::Beast;
                cx.notify();
            });
            window.render_frame(cx);
            window.click("setting-sandbox-network-1", cx);
            assert_eq!(app.read(cx).config.sandbox, expected.sandbox);
            app.update(cx, |view, cx| {
                view.config.permissions.mode = super::PermissionMode::Auto;
                cx.notify();
            });
            window.render_frame(cx);
            expected.sandbox.network = SandboxNetwork::Enabled;
            window.click("setting-sandbox-network-1", cx);
            let saved = std::iter::from_fn(|| commands.try_recv().ok()).find_map(|cmd| match cmd {
                UiCmd::SaveConfig { previous, config, dismiss: false } => Some((*previous, *config)),
                _ => None,
            });
            assert_eq!(saved, Some((kith_protocol::config::Config::default(), expected.clone())));
            app.update(cx, |view, cx| {
                view.apply_update(0, UiUpdate::ConfigSaved { result: Ok(expected), dismiss: false }, window, cx);
            });
            assert_eq!(app.read(cx).settings.as_ref().map(|p| p.tab), Some(SettingsTab::Permissions));
        });
    }

    #[gpui::test]
    fn accent_color_changes_apply_palette_and_save_without_dismissing_settings(cx: &mut TestAppContext) {
        use super::{AccentColor, UiCmd};
        use gpui_kit::component::{Theme, try_parse_color};

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
        });
        let (cmd_tx, mut commands) = unbounded();
        let (_update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.expect("app view");
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| view.open_settings_at(SettingsTab::Appearance, None, window, cx));
            window.render_frame(cx);
            assert_eq!(app.read(cx).ui_prefs.accent_color, AccentColor::Ink);
            for (accent, light_primary) in [
                (AccentColor::Vermilion, "#c45134"),
                (AccentColor::Slate, "#3d5a80"),
                (AccentColor::Sage, "#386654"),
                (AccentColor::Quartz, "#2f54eb"),
                (AccentColor::Amber, "#8a5a12"),
                (AccentColor::Iris, "#5e4b8b"),
                (AccentColor::Snow, "#171717"),
                (AccentColor::Fjord, "#0f646e"),
                (AccentColor::Garnet, "#842438"),
                (AccentColor::Cloud, "#1170d1"),
                (AccentColor::Ink, "#1c1b1a"),
            ] {
                window.click(("accent-choice", accent as usize), cx);
                window.render_frame(cx);
                assert_eq!(app.read(cx).ui_prefs.accent_color, accent);
                assert!(app.read(cx).settings.is_some());
                if !Theme::global(cx).is_dark() {
                    assert_eq!(Theme::global(cx).primary, try_parse_color(light_primary).unwrap());
                }
                // Interface preferences are saved on this device, not sent to the service (K-229).
                assert!(
                    !std::iter::from_fn(|| commands.try_recv().ok()).any(|cmd| matches!(cmd, UiCmd::SaveConfig { .. }))
                );
            }
        });
    }

    #[gpui::test]
    fn app_icon_changes_save_without_dismissing_settings(cx: &mut TestAppContext) {
        use super::{AppIcon, UiCmd};

        cx.update(gpui_kit::init);
        let (cmd_tx, mut commands) = unbounded();
        let (_update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.expect("app view");
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| view.open_settings_at(SettingsTab::Appearance, None, window, cx));
            window.render_frame(cx);
            assert_eq!(app.read(cx).ui_prefs.app_icon, AppIcon::Flying);
            for icon in [AppIcon::Perched, AppIcon::Flying] {
                window.click(("icon-choice", icon as usize), cx);
                window.render_frame(cx);
                assert_eq!(app.read(cx).ui_prefs.app_icon, icon);
                assert!(app.read(cx).settings.is_some());
                // Interface preferences are saved on this device, not sent to the service (K-229).
                assert!(
                    !std::iter::from_fn(|| commands.try_recv().ok()).any(|cmd| matches!(cmd, UiCmd::SaveConfig { .. }))
                );
            }
        });
    }

    #[gpui::test]
    fn editor_theme_changes_apply_syntax_theme_and_save_without_dismissing_settings(cx: &mut TestAppContext) {
        use super::{EditorTheme, UiCmd};
        use gpui_kit::component::{Theme, try_parse_color};

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
        });
        let (cmd_tx, mut commands) = unbounded();
        let (_update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.expect("app view");
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| view.open_settings_at(SettingsTab::Appearance, None, window, cx));
            window.render_frame(cx);
            assert_eq!(app.read(cx).ui_prefs.display.editor_theme, EditorTheme::Kith);
            let dark = Theme::global(cx).is_dark();
            for (theme, light_bg, dark_bg) in [
                (EditorTheme::Ayu, "#FCFCFC", "#0d1016"),
                (EditorTheme::Flexoki, "#FFFCF0", "#100F0F"),
                (EditorTheme::Catppuccin, "#EFF1F5", "#181825"),
                (EditorTheme::Gruvbox, "#fbf1c7", "#1d2021"),
                (EditorTheme::Kith, "#ffffff", "#161616"),
            ] {
                app.update(cx, |view, cx| view.set_editor_theme(theme, window, cx));
                window.render_frame(cx);
                assert_eq!(app.read(cx).ui_prefs.display.editor_theme, theme);
                assert!(app.read(cx).settings.is_some());
                assert_eq!(
                    Theme::global(cx).highlight_theme.style.editor_background,
                    Some(try_parse_color(if dark { dark_bg } else { light_bg }).unwrap())
                );
                // Interface preferences are saved on this device, not sent to the service (K-229).
                assert!(
                    !std::iter::from_fn(|| commands.try_recv().ok()).any(|cmd| matches!(cmd, UiCmd::SaveConfig { .. }))
                );
            }
        });
    }

    #[gpui::test]
    fn preview_preferences_save_and_update_the_current_window(cx: &mut TestAppContext) {
        use super::{PreviewLayout, UiCmd};
        use gpui_kit::component::diff::DiffMode;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
        });
        let (cmd_tx, mut commands) = unbounded();
        let (_update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.expect("app view");
        cx.simulate_resize(gpui_kit::size(px(1200.), px(1500.)));
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| view.show_settings(window, cx));
            window.render_frame(cx);
            for id in ["setting-language", "setting-conversation-detail", "setting-busy-mode"] {
                assert_eq!(window.find(id).bounds().size.height, px(tokens::SETTINGS_CHOICE_HEIGHT));
            }
            app.update(cx, |view, cx| view.open_settings_at(SettingsTab::Appearance, None, window, cx));
            window.render_frame(cx);
            for id in ["setting-width", "setting-preview", "setting-diff-layout", "setting-diff-changes"] {
                assert_eq!(window.find(id).bounds().size.height, px(tokens::SETTINGS_CHOICE_HEIGHT));
            }
            window.click("setting-preview-1", cx);
            window.render_frame(cx);
            window.click("setting-diff-layout-1", cx);
            window.render_frame(cx);
            window.click("setting-diff-wrap", cx);
            window.render_frame(cx);
            let view = app.read(cx);
            assert_eq!(view.preview_layout(), PreviewLayout::Split);
            assert_eq!(view.diff_mode, DiffMode::Split);
            assert!(view.diff_soft_wrap);
            // Interface preferences are saved on this device, not sent to the service (K-229).
            assert!(
                !std::iter::from_fn(|| commands.try_recv().ok()).any(|cmd| matches!(cmd, UiCmd::SaveConfig { .. }))
            );
        });
    }

    #[gpui::test]
    fn every_settings_tab_renders(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (_update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.expect("app view");
        cx.update(|window, cx| {
            window.activate_window();
            for (tab, _) in SETTINGS_TABS {
                app.update(cx, |view, cx| view.open_settings_at(*tab, None, window, cx));
                window.render_frame(cx);
            }
        });
    }

    #[gpui::test]
    fn settings_page_fills_window_hides_chrome_and_restores_sidebars(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (_update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.expect("app view");
        cx.simulate_resize(gpui_kit::size(px(1200.), px(396.)));
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.sidebar_open = true;
                view.drawer_open = true;
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("workspace-bar").is_some());

            app.update(cx, |view, cx| view.show_settings(window, cx));
            window.render_frame(cx);

            let page = window.find("settings-page").bounds();
            let expected_top = if crate::chrome::SEPARATE_BAR { tokens::WINDOW_BAR_HEIGHT } else { 0. };
            assert!((f32::from(page.size.width) - 1200.).abs() <= 1.);
            assert!((f32::from(page.size.height) - (396. - expected_top)).abs() <= 1.);
            assert!(window.try_find("workspace-bar").is_none());
            assert!(window.try_find("workspace-search").is_none());
            assert!(window.try_find("sidebar-toggle").is_none());

            // Sidebar, drawer, and command palette shortcuts are ignored while Settings is open.
            app.update(cx, |view, cx| {
                view.toggle_sidebar(cx);
                view.toggle_drawer(cx);
                view.open_palette(window, cx);
            });
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
            assert!(app.read(cx).sidebar_open);
            assert!(app.read(cx).drawer_open);

            window.click("settings-title", cx);
            window.render_frame(cx);
            assert!(app.read(cx).settings.is_some());
            let title_top = window.find("settings-title").bounds().top();
            let before = window.find("settings-content").bounds().top();
            window.scroll("setting-language", ScrollDelta::Pixels(point(px(0.), px(-160.))), cx);
            window.render_frame(cx);
            assert_eq!(window.find("settings-title").bounds().top(), title_top);
            assert!(window.find("settings-content").bounds().top() < before);
        });
        cx.simulate_resize(gpui_kit::size(px(1200.), px(900.)));
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click(("settings-nav", SettingsTab::Model as usize), cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).settings.as_ref().map(|page| page.tab), Some(SettingsTab::Model));
            window.click(("settings-nav", SettingsTab::Usage as usize), cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).settings.as_ref().map(|page| page.tab), Some(SettingsTab::Usage));

            // Sub-dialogs opened inside Settings sit cleanly on the dialog layer and handle Escape first.
            window.open_dialog(cx, |dialog, _, _| {
                dialog.title("Inner dialog").content(|content, _, _| gpui::ParentElement::child(content, "Body"))
            });
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert!(app.read(cx).settings.is_some());
            window.close_dialog(cx);
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
            assert!(app.read(cx).settings.is_some());

            // Closing Settings via back button restores both sidebars' pre-entry states.
            window.click("settings-back-wide", cx);
            window.render_frame(cx);
            assert!(app.read(cx).settings.is_none());
            assert!(app.read(cx).sidebar_open);
            assert!(app.read(cx).drawer_open);
            assert!(window.try_find("workspace-bar").is_some());

            // Closing via close button and Escape also preserves closed sidebar states.
            app.update(cx, |view, cx| {
                view.sidebar_open = false;
                view.drawer_open = false;
                view.show_settings(window, cx);
            });
            window.render_frame(cx);
            window.click("settings-close", cx);
            window.render_frame(cx);
            assert!(app.read(cx).settings.is_none());
            assert!(!app.read(cx).sidebar_open);
            assert!(!app.read(cx).drawer_open);

            app.update(cx, |view, cx| view.show_settings(window, cx));
            window.render_frame(cx);
            window.press("escape", cx);
            window.render_frame(cx);
            assert!(app.read(cx).settings.is_none());
        });
    }

    #[gpui::test]
    fn projects_tab_navigates_between_overview_and_detail(cx: &mut TestAppContext) {
        use kith_protocol::ids::ProjectId;
        use kith_protocol::model::Project;

        cx.update(gpui_kit::init);
        let (cmd_tx, mut cmd_rx) = unbounded();
        let (_update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.expect("app view");
        let alpha = Project {
            id: ProjectId::new("p-alpha"),
            root_path: "/code/alpha".into(),
            name: "Alpha".into(),
            sandbox: None,
            memory_enabled: true,
            use_global_memory: None,
            pinned_at: None,
            created_at: 0,
            last_used_at: 10,
        };
        let beta = Project {
            id: ProjectId::new("p-beta"),
            root_path: "/code/beta".into(),
            name: "Beta".into(),
            sandbox: Some(false),
            memory_enabled: false,
            use_global_memory: Some(true),
            pinned_at: None,
            created_at: 0,
            last_used_at: 20,
        };
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.projects = vec![alpha.clone(), beta.clone()];
                view.open_settings_at(SettingsTab::Projects, None, window, cx);
            });
            window.render_frame(cx);
            assert_eq!(app.read(cx).settings.as_ref().and_then(|p| p.project_id.clone()), None);
            assert!(window.try_find(("project-row", 0usize)).is_some());
            assert!(window.try_find(("project-row", 1usize)).is_some());
            assert!(window.try_find("projects-back-overview").is_none());

            while cmd_rx.try_recv().is_ok() {}
            window.click(("project-row", 1usize), cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).settings.as_ref().and_then(|p| p.project_id.clone()), Some(beta.id.clone()));
            assert_eq!(app.read(cx).settings.as_ref().map(|p| p.project_tab), Some(super::ProjectDetailTab::General));
            assert!(window.try_find("projects-back-overview").is_some());
            assert!(window.try_find("setting-project-sandbox").is_some());
            let refreshed = std::iter::from_fn(|| cmd_rx.try_recv().ok()).any(
                |cmd| matches!(cmd, crate::live::UiCmd::RefreshPlugins { project: Some(id), .. } if id == beta.id),
            );
            assert!(refreshed);

            // Switch horizontal detail tabs inside the project.
            window.click(("project-tab", super::ProjectDetailTab::Memory as usize), cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).settings.as_ref().map(|p| p.project_tab), Some(super::ProjectDetailTab::Memory));
            assert!(window.try_find("setting-project-sandbox").is_none());

            window.click(("project-tab", super::ProjectDetailTab::Skills as usize), cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).settings.as_ref().map(|p| p.project_tab), Some(super::ProjectDetailTab::Skills));

            window.click("projects-back-overview", cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).settings.as_ref().and_then(|p| p.project_id.clone()), None);
            assert_eq!(app.read(cx).settings.as_ref().map(|p| p.project_tab), Some(super::ProjectDetailTab::General));
            assert!(window.try_find(("project-row", 0usize)).is_some());

            // Opening directly from a sidebar project jumps straight into its detail page.
            app.update(cx, |view, cx| {
                view.open_settings_at(SettingsTab::Projects, Some(alpha.id.clone()), window, cx);
            });
            window.render_frame(cx);
            assert_eq!(app.read(cx).settings.as_ref().and_then(|p| p.project_id.clone()), Some(alpha.id.clone()));
            assert!(window.try_find("projects-back-overview").is_some());

            // Clicking the Projects nav item returns to the overview list.
            window.click(("settings-nav", SettingsTab::Projects as usize), cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).settings.as_ref().and_then(|p| p.project_id.clone()), None);
        });
    }

    #[gpui::test]
    fn network_tab_saves_and_clears_proxy_url(cx: &mut TestAppContext) {
        use crate::live::{UiCmd, UiUpdate};

        cx.update(gpui_kit::init);
        let (cmd_tx, mut cmd_rx) = unbounded();
        let (_tx, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| view.open_settings_at(SettingsTab::General, None, window, cx));
            window.render_frame(cx);
            assert!(window.try_find("save-proxy-url").is_none());
            window.click(("settings-nav", SettingsTab::Network as usize), cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).settings.as_ref().map(|page| page.tab), Some(SettingsTab::Network));
            assert!(window.try_find("save-proxy-url").is_some());
            while cmd_rx.try_recv().is_ok() {}

            // An asynchronously loaded service configuration updates an untouched field.
            let mut loaded = app.read(cx).config.clone();
            loaded.proxy_url = Some("http://service:8080".into());
            app.update(cx, |view, cx| view.apply_update(0, UiUpdate::Config(loaded.clone()), window, cx));
            assert_eq!(app.read(cx).settings.as_ref().unwrap().proxy_url.read(cx).value().as_ref(), "http://service:8080");

            window.render_frame(cx);
            let proxy = app.read(cx).settings.as_ref().unwrap().proxy_url.clone();
            window.click("settings-proxy-input", cx);
            window.render_frame(cx);
            assert!(proxy.focus_handle(cx).is_focused(window));
            window.click_at("settings-content", point(px(4.), px(4.)), cx);
            window.render_frame(cx);
            assert!(!proxy.focus_handle(cx).is_focused(window));
            assert!(app.read(cx).settings_focus.is_focused(window));
            assert_eq!(proxy.read(cx).value().as_ref(), "http://service:8080");

            // A failed save leaves the last accepted configuration available to other settings.
            app.update(cx, |view, cx| {
                let field = view.settings.as_ref().unwrap().proxy_url.clone();
                field.update(cx, |state, cx| state.set_value(" invalid ", window, cx));
            });
            window.click("save-proxy-url", cx);
            assert_eq!(app.read(cx).config.proxy_url.as_deref(), Some("http://service:8080"));
            assert!(std::iter::from_fn(|| cmd_rx.try_recv().ok()).any(|cmd| {
                matches!(cmd, UiCmd::SaveConfig { config, .. } if config.proxy_url.as_deref() == Some("invalid"))
            }));
            app.update(cx, |view, cx| {
                view.apply_update(
                    0,
                    UiUpdate::ProxySaveFailed { value: "invalid".into(), message: "invalid proxy".into() },
                    window,
                    cx,
                );
                view.save_config(false, window, cx);
            });
            let error_toasts = window.notifications(cx).len();
            assert_eq!(error_toasts, 0);
            assert!(std::iter::from_fn(|| cmd_rx.try_recv().ok()).any(|cmd| {
                matches!(cmd, UiCmd::SaveConfig { config, .. } if config.proxy_url.as_deref() == Some("http://service:8080"))
            }));

            // An unrelated config update must not erase an in-progress edit.
            app.update(cx, |view, cx| view.apply_update(0, UiUpdate::Config(loaded.clone()), window, cx));
            assert_eq!(app.read(cx).settings.as_ref().unwrap().proxy_url.read(cx).value().as_ref(), "invalid");

            for (input, expected) in [(" socks5h://localhost:1080 ", Some("socks5h://localhost:1080")), (" ", None)] {
                app.update(cx, |view, cx| {
                    let field = view.settings.as_ref().unwrap().proxy_url.clone();
                    field.update(cx, |state, cx| state.set_value(input, window, cx));
                });
                window.click("save-proxy-url", cx);
                let saved = std::iter::from_fn(|| cmd_rx.try_recv().ok()).find_map(|cmd| match cmd {
                    UiCmd::SaveConfig { config, .. } if config.proxy_url.as_deref() == expected => Some(*config),
                    _ => None,
                }).unwrap();
                app.update(cx, |view, cx| view.apply_update(0, UiUpdate::ConfigSaved { result: Ok(saved), dismiss: false }, window, cx));
                assert_eq!(app.read(cx).config.proxy_url.as_deref(), expected);
                assert_eq!(window.notifications(cx).len(), error_toasts);
            }

            // A reopened page for a different service also receives its delayed config.
            app.update(cx, |view, cx| {
                view.settings = None;
                view.config = Default::default();
                view.open_settings_at(SettingsTab::Network, None, window, cx);
                let mut remote = view.config.clone();
                remote.proxy_url = Some("http://remote:3128".into());
                view.apply_update(0, UiUpdate::Config(remote), window, cx);
            });
            assert_eq!(app.read(cx).settings.as_ref().unwrap().proxy_url.read(cx).value().as_ref(), "http://remote:3128");
        });
    }

    #[gpui::test]
    fn tools_tab_saves_web_search_key_and_web_fetch_domains(cx: &mut TestAppContext) {
        use crate::live::{UiCmd, UiUpdate};
        use kith_protocol::config::WebSearchSettings;

        cx.update(gpui_kit::init);
        let (cmd_tx, mut cmd_rx) = unbounded();
        let (_tx, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();

        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| view.open_settings_at(SettingsTab::Tools, None, window, cx));
            window.render_frame(cx);

            assert!(window.try_find("save-web-search-key").is_some());
            assert_eq!(window.find("web-search-key-status").label(), Some(crate::i18n::t("settings-provider-no-key").as_ref()));
            assert!(window.try_find("clear-web-search-key").is_none());
            assert_eq!(app.read(cx).settings.as_ref().unwrap().search_api_key.read(cx).presentation().placeholder().as_ref(), "tvly-…");
            assert!(window.try_find("setting-web-fetch-allowlist").is_some());
            assert!(window.try_find("save-web-fetch-domains").is_none());

            // Drain initial refresh commands.
            while cmd_rx.try_recv().is_ok() {}

            app.update(cx, |view, cx| {
                let input = view.settings.as_ref().unwrap().search_api_key.clone();
                input.update(cx, |state, cx| state.set_value("tvly-ui-test-key", window, cx));
            });
            window.click("save-web-search-key", cx);
            window.render_frame(cx);
            let sent_save = std::iter::from_fn(|| cmd_rx.try_recv().ok()).any(|cmd| {
                matches!(
                    cmd,
                    UiCmd::SaveWebSearch(req) if req.api_key.as_deref() == Some("tvly-ui-test-key") && !req.clear_api_key
                )
            });
            assert!(sent_save);

            app.update(cx, |view, cx| {
                view.apply_update(
                    0,
                    UiUpdate::WebSearchSaved {
                        result: Ok(WebSearchSettings { has_stored_key: true, key_from_env: false }),
                        cleared: false,
                    },
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            assert!(window.try_find("clear-web-search-key").is_some());
            assert_eq!(window.find("web-search-key-status").label(), Some(crate::i18n::t("settings-status-configured").as_ref()));
            assert!(app.read(cx).settings.as_ref().unwrap().search_api_key.read(cx).value().is_empty());
            assert_eq!(app.read(cx).settings.as_ref().unwrap().search_api_key.read(cx).presentation().placeholder().as_ref(),
                crate::i18n::t("settings-web-search-keep-key").as_ref());
            window.click("save-web-search-key", cx);
            assert!(!std::iter::from_fn(|| cmd_rx.try_recv().ok()).any(|cmd| matches!(cmd, UiCmd::SaveWebSearch(_))));

            window.click("clear-web-search-key", cx);
            window.render_frame(cx);
            let sent_clear = std::iter::from_fn(|| cmd_rx.try_recv().ok())
                .any(|cmd| matches!(cmd, UiCmd::SaveWebSearch(req) if req.clear_api_key));
            assert!(sent_clear);

            // Turn on allowlist switch, then edit domains in a dialog and save.
            window.click("setting-web-fetch-allowlist", cx);
            window.render_frame(cx);
            assert!(app.read(cx).config.web_fetch.allowlist_enabled);
            assert!(window.try_find("edit-web-fetch-domains").is_some());
            assert!(window.try_find("save-web-fetch-domains").is_none());
            while cmd_rx.try_recv().is_ok() {}

            window.click("edit-web-fetch-domains", cx);
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert!(window.try_find("save-web-fetch-domains").is_some());
            assert!(window.try_find("clear-web-fetch-domains").is_none());

            app.update(cx, |view, cx| {
                let input = view.settings.as_ref().unwrap().web_fetch_domains.clone();
                input.update(cx, |state, cx| state.set_value("docs.rs, *.rust-lang.org\nDOCS.RS", window, cx));
            });
            window.click("save-web-fetch-domains", cx);
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
            assert_eq!(app.read(cx).config.web_fetch.allowed_domains, ["docs.rs", "*.rust-lang.org"]);
            let saved_config = std::iter::from_fn(|| cmd_rx.try_recv().ok()).any(|cmd| {
                matches!(
                    cmd,
                    UiCmd::SaveConfig { config, .. }
                        if config.web_fetch.allowlist_enabled
                            && config.web_fetch.allowed_domains == ["docs.rs", "*.rust-lang.org"]
                )
            });
            assert!(saved_config);

            window.click("edit-web-fetch-domains", cx);
            window.render_frame(cx);
            assert!(window.try_find("clear-web-fetch-domains").is_some());
            window.click("clear-web-fetch-domains", cx);
            window.render_frame(cx);
            assert_eq!(
                app.read(cx).settings.as_ref().unwrap().web_fetch_domains.read(cx).value().trim(),
                ""
            );
            window.click("save-web-fetch-domains", cx);
            window.render_frame(cx);
            assert!(app.read(cx).config.web_fetch.allowed_domains.is_empty());
        });
    }

    #[gpui::test]
    fn skills_pages_show_enabled_and_total_counts(cx: &mut TestAppContext) {
        use crate::live::UiUpdate;
        use kith_client::SkillToggleState;
        use kith_protocol::extensions::{ExtensionScope, SkillSummary};
        use kith_protocol::ids::ProjectId;
        use kith_protocol::model::Project;

        let skill = |name: &str, global: Option<bool>, project: Option<bool>| {
            let effective = project.or(global).unwrap_or(true);
            SkillToggleState {
                skill: SkillSummary {
                    name: name.into(),
                    description: format!("{name} description"),
                    scope: ExtensionScope::Global,
                    source: "global".into(),
                },
                global,
                project,
                effective,
            }
        };
        let count_label = |enabled: i64, total: i64| {
            crate::i18n::t_args("settings-skills-count", &[("enabled", enabled.into()), ("total", total.into())])
        };

        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (_tx, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.expect("app view");

        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| view.open_settings_at(SettingsTab::Skills, None, window, cx));
            window.render_frame(cx);
            // No skills yet: the header stays clean and the empty row explains where skills live.
            assert!(window.try_find("settings-skills-count").is_none());

            app.update(cx, |view, cx| {
                let skills = vec![
                    skill("alpha", None, None),
                    skill("beta", Some(false), None),
                    skill("gamma", Some(true), None),
                ];
                view.apply_update(0, UiUpdate::Skills(skills), window, cx);
            });
            window.render_frame(cx);
            let count = window.find("settings-skills-count");
            assert_eq!(count.label(), Some(count_label(2, 3).as_ref()));
            assert!(window.try_find("skill-description-alpha").is_none());
            assert!(window.try_find("skill-description-beta").is_none());
            window.click("skill-expand-alpha", cx);
            window.render_frame(cx);
            assert!(window.try_find("skill-description-alpha").is_some());
            assert!(window.try_find("skill-description-beta").is_none());
            window.click("skill-expand-alpha", cx);
            window.render_frame(cx);
            assert!(window.try_find("skill-description-alpha").is_none());
        });

        // A project counts the list loaded for that project, not the open session's extensions.
        cx.update(|window, cx| {
            let project = Project {
                id: ProjectId::new("p-alpha"),
                root_path: "/code/alpha".into(),
                name: "Alpha".into(),
                sandbox: None,
                memory_enabled: true,
                use_global_memory: None,
                pinned_at: None,
                created_at: 0,
                last_used_at: 10,
            };
            app.update(cx, |view, cx| {
                view.projects = vec![project.clone()];
                view.open_settings_at(SettingsTab::Projects, Some(project.id.clone()), window, cx);
                view.apply_update(0, UiUpdate::Skills(Vec::new()), window, cx);
            });
            window.render_frame(cx);
            window.click(("project-tab", super::ProjectDetailTab::Skills as usize), cx);
            window.render_frame(cx);
            assert!(window.try_find("settings-skills-count").is_none());

            app.update(cx, |view, cx| {
                let skills = vec![skill("alpha", Some(true), None), skill("beta", Some(true), Some(false))];
                view.apply_update(0, UiUpdate::Skills(skills), window, cx);
            });
            window.render_frame(cx);
            let count = window.find("settings-skills-count");
            assert_eq!(count.label(), Some(count_label(1, 2).as_ref()));
            assert!(window.try_find("skill-description-alpha").is_none());
            window.click("skill-expand-alpha", cx);
            window.render_frame(cx);
            assert!(window.try_find("skill-description-alpha").is_some());
            assert!(window.try_find("skill-description-beta").is_none());
            // The tab label counts enabled project skills.
            let tab = window.find(("project-tab", super::ProjectDetailTab::Skills as usize));
            assert_eq!(tab.label(), Some(format!("{} · 1", crate::i18n::t("settings-skills")).as_str()));
        });
    }

    #[gpui::test]
    fn settings_sidebar_shows_current_service_divider_and_updates_for_remote(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (_tx, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();

        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| view.open_settings_at(SettingsTab::General, None, window, cx));
            window.render_frame(cx);

            let local_label = app.read(cx).settings_current_service_label();
            assert!(!local_label.contains("本机"), "service divider must not use 本机: {local_label}");
            assert!(window.try_find("settings-service-divider").is_some());

            app.update(cx, |view, cx| {
                view.services = vec![crate::connection::SavedService::for_test(
                    "srv-fedora",
                    "fedora",
                    "https://fedora.example:3849",
                )];
                view.server.remote = true;
                view.server.id = Some("srv-fedora".into());
                view.server.name = "fedora".into();
                view.server.url = "https://fedora.example:3849".into();
                cx.notify();
            });
            window.render_frame(cx);

            let remote_label = app.read(cx).settings_current_service_label();
            assert!(remote_label.contains("fedora"), "expected remote service name in {remote_label}");
        });
    }

    #[gpui::test]
    fn service_editor_opens_as_dialog_and_cancel_keeps_saved_service(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
        });
        let (cmd_tx, _cmd_rx) = unbounded();
        let (_tx, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.services =
                    vec![crate::connection::SavedService::for_test("srv", "My server", "https://example.com")];
                view.open_settings_at(SettingsTab::Connection, None, window, cx);
            });
            window.render_frame(cx);
            assert!(window.try_find("service-dialog").is_none());
            assert!(window.try_find("save-server").is_none());
            window.click("service-add", cx);
            window.render_frame(cx);
            assert!(window.try_find("service-dialog").is_some());
            let name = app.read(cx).settings.as_ref().unwrap().connection.name.clone();
            assert!(name.focus_handle(cx).is_focused(window));
            window.click("dialog-heading", cx);
            window.render_frame(cx);
            assert!(!name.focus_handle(cx).is_focused(window));
            assert!(window.has_active_dialog(cx));
            let toast_count = window.notifications(cx).len();
            window.click("save-server", cx);
            window.render_frame(cx);
            assert!(window.try_find("service-url-error").is_some());
            assert!(window.try_find("service-token-error").is_some());
            assert_eq!(window.notifications(cx).len(), toast_count);
            let form = &app.read(cx).settings.as_ref().unwrap().connection;
            let url = form.url.clone();
            let token = form.token.clone();
            assert!(url.focus_handle(cx).is_focused(window));

            url.update(cx, |input, cx| input.set_value("https://example.com/invalid-path", window, cx));
            window.render_frame(cx);
            assert!(window.try_find("service-url-error").is_some());
            url.update(cx, |input, cx| input.set_value("https://example.com", window, cx));
            window.render_frame(cx);
            assert!(window.try_find("service-url-error").is_none());
            assert!(window.try_find("service-token-error").is_some());
            let error = window.find("service-token-error").bounds();
            let save = window.find("save-server").bounds();
            assert!(save.top() - error.bottom() >= px(tokens::DIALOG_SECTION_GAP - 1.));
            window.click("test-server", cx);
            window.render_frame(cx);
            assert!(token.focus_handle(cx).is_focused(window));
            assert_eq!(window.notifications(cx).len(), toast_count);
            let surface = window.within("dialog").find("surface").bounds();
            let viewport = window.find("dialog-scroll-viewport").bounds();
            let field = window.find("service-token").bounds();
            assert!(field.left() - surface.left() >= px(tokens::DIALOG_PADDING_X));
            assert!(surface.right() - field.right() >= px(tokens::DIALOG_PADDING_X));
            assert!(field.left() - viewport.left() >= px(3.));
            assert!(viewport.right() - field.right() >= px(3.));

            token.update(cx, |input, cx| input.set_value("device-token-for-test", window, cx));
            window.render_frame(cx);
            assert!(window.try_find("service-token-error").is_none());
            window.click("cancel-server", cx);
            window.render_frame(cx);
            window.click("service-edit-srv", cx);
            window.render_frame(cx);
            let page = app.read(cx).settings.as_ref().unwrap();
            assert_eq!(page.connection.name.read(cx).value().as_ref(), "My server");
            assert_eq!(page.connection.url.read(cx).value().as_ref(), "https://example.com");
            assert!(page.connection.token.read(cx).value().is_empty());
            assert!(window.try_find("service-url-error").is_none());
            assert!(window.try_find("service-token-error").is_none());
            window.click("cancel-server", cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).services[0].name, "My server");
        });
    }

    #[gpui::test]
    fn devices_tab_manages_owner_password_on_local_service_only(cx: &mut TestAppContext) {
        use crate::live::{UiCmd, UiUpdate};

        cx.update(gpui_kit::init);
        let (cmd_tx, mut cmd_rx) = unbounded();
        let (_tx, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();

        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| view.open_settings_at(SettingsTab::Devices, None, window, cx));
            window.render_frame(cx);

            let initial: Vec<_> = std::iter::from_fn(|| cmd_rx.try_recv().ok()).collect();
            assert!(initial.iter().any(|cmd| matches!(cmd, UiCmd::RefreshAuthMethods)));
            assert!(window.try_find("save-owner-password").is_some());
            assert!(window.try_find("clear-owner-password").is_none());

            // Short password is rejected client-side before sending any command.
            app.update(cx, |view, cx| {
                let input = view.settings.as_ref().unwrap().owner_password.clone();
                input.update(cx, |state, cx| state.set_value("short", window, cx));
            });
            window.click("save-owner-password", cx);
            window.render_frame(cx);
            assert!(window.notifications(cx).is_empty());
            let password = &app.read(cx).settings.as_ref().unwrap().owner_password;
            assert!(password.focus_handle(cx).is_focused(window));
            assert!(
                !std::iter::from_fn(|| cmd_rx.try_recv().ok()).any(|cmd| matches!(cmd, UiCmd::SetOwnerPassword(_)))
            );

            // Valid password dispatches SetOwnerPassword and clears input once saved.
            app.update(cx, |view, cx| {
                let input = view.settings.as_ref().unwrap().owner_password.clone();
                input.update(cx, |state, cx| state.set_value("correct-horse-battery", window, cx));
            });
            window.click("save-owner-password", cx);
            window.render_frame(cx);
            assert!(
                std::iter::from_fn(|| cmd_rx.try_recv().ok())
                    .any(|cmd| matches!(cmd, UiCmd::SetOwnerPassword(p) if p == "correct-horse-battery"))
            );

            app.update(cx, |view, cx| view.apply_update(0, UiUpdate::PasswordAction(Ok(true)), window, cx));
            window.render_frame(cx);
            assert!(app.read(cx).settings.as_ref().unwrap().owner_password.read(cx).value().is_empty());
            assert!(window.try_find("clear-owner-password").is_some());

            // Clearing dispatches ClearOwnerPassword and hides the clear button after success.
            window.click("clear-owner-password", cx);
            window.render_frame(cx);
            assert!(std::iter::from_fn(|| cmd_rx.try_recv().ok()).any(|cmd| matches!(cmd, UiCmd::ClearOwnerPassword)));

            app.update(cx, |view, cx| view.apply_update(0, UiUpdate::PasswordAction(Ok(false)), window, cx));
            window.render_frame(cx);
            assert!(window.try_find("clear-owner-password").is_none());

            // Forbidden hides owner password controls as well as device token controls.
            app.update(cx, |view, cx| view.apply_update(0, UiUpdate::DevicesForbidden, window, cx));
            window.render_frame(cx);
            assert!(window.try_find("save-owner-password").is_none());
            assert!(window.try_find("create-device").is_none());
        });
    }

    #[gpui::test]
    fn appearance_tab_exposes_markdown_preview_mode_and_width_controls(cx: &mut TestAppContext) {
        use crate::ui_prefs::{DEFAULT_MARKDOWN_PREVIEW_WIDTH, MarkdownPreviewMode};

        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (_update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.expect("app view");
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| view.open_settings_at(SettingsTab::Appearance, None, window, cx));
            window.render_frame(cx);

            assert_eq!(app.read(cx).ui_prefs.markdown_default_mode, MarkdownPreviewMode::Preview);
            assert_eq!(app.read(cx).ui_prefs.markdown_preview_width, Some(DEFAULT_MARKDOWN_PREVIEW_WIDTH));
            assert!(window.try_find("setting-markdown-mode").is_some());
            assert!(window.try_find("setting-markdown-width").is_some());

            // Second segmented choice switches default view to Source.
            window.click("setting-markdown-mode-1", cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).ui_prefs.markdown_default_mode, MarkdownPreviewMode::Source);

            window.click("setting-markdown-mode-0", cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).ui_prefs.markdown_default_mode, MarkdownPreviewMode::Preview);
        });
    }

    #[gpui::test]
    fn appearance_tab_exposes_mermaid_theme_and_edge_controls(cx: &mut TestAppContext) {
        use crate::markdown_preview::MermaidPrefs;
        use crate::ui_prefs::{MermaidEdgeStyle, MermaidTheme};

        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (_update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.expect("app view");
        cx.simulate_resize(gpui_kit::size(px(1200.), px(1600.)));
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| view.open_settings_at(SettingsTab::Appearance, None, window, cx));
            window.render_frame(cx);

            assert_eq!(app.read(cx).ui_prefs.mermaid_theme, MermaidTheme::Kith);
            assert_eq!(app.read(cx).ui_prefs.mermaid_edge_style, MermaidEdgeStyle::Curved);
            let prefs = cx.try_global::<MermaidPrefs>().copied().unwrap();
            assert_eq!(prefs.theme, MermaidTheme::Kith);
            assert_eq!(prefs.edge_style, MermaidEdgeStyle::Curved);
            for id in ["setting-mermaid-theme", "setting-mermaid-edge"] {
                assert_eq!(window.find(id).bounds().size.height, px(tokens::SETTINGS_CHOICE_HEIGHT));
            }
        });
    }

    #[gpui::test]
    fn appearance_tab_exposes_sidebar_opacity_and_wallpaper_controls(cx: &mut TestAppContext) {
        use crate::ui_prefs::{DEFAULT_BACKGROUND_OVERLAY_OPACITY, DEFAULT_SIDEBAR_OPACITY};

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
        });
        let (cmd_tx, _cmd_rx) = unbounded();
        let (_update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.expect("app view");
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| view.open_settings_at(SettingsTab::Appearance, None, window, cx));
            window.render_frame(cx);

            assert_eq!(app.read(cx).ui_prefs.sidebar_opacity, DEFAULT_SIDEBAR_OPACITY);
            assert_eq!(app.read(cx).ui_prefs.background_overlay_opacity, DEFAULT_BACKGROUND_OVERLAY_OPACITY);
            assert!(window.try_find("setting-sidebar-opacity").is_some());
            assert!(window.try_find("setting-wallpaper-pick").is_some());
            assert!(window.try_find("setting-wallpaper-clear").is_none());
            assert!(window.try_find("setting-wallpaper-overlay").is_none());
            assert!(window.try_find("app-wallpaper-image").is_none());
            assert!(window.try_find("app-wallpaper-scrim").is_none());

            // Enabling translucent sidebar clears painted sidebar/root tokens while keeping colors solid.
            app.update(cx, |view, cx| view.set_sidebar_opacity(75, window, cx));
            window.render_frame(cx);
            assert_eq!(app.read(cx).ui_prefs.sidebar_opacity, 75);
            assert!(app.read(cx).sidebar_blur_active());
            assert_eq!(
                gpui_kit::component::Theme::global(cx).tokens.sidebar.background,
                gpui_kit::transparent_black().into()
            );

            // Setting a wallpaper renders the image and readability scrim and exposes clear/overlay controls.
            let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
            let image = std::sync::Arc::new(gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, png));
            app.update(cx, |view, cx| {
                view.ui_prefs.background_image = Some("wallpaper.png".into());
                view.wallpaper_image = Some(image);
                view.sync_window_backdrop(window, cx);
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("app-wallpaper-image").is_some());
            assert!(window.try_find("app-wallpaper-scrim").is_some());
            assert!(window.try_find("setting-wallpaper-clear").is_some());
            assert!(window.try_find("setting-wallpaper-overlay").is_some());

            // Clearing removes the wallpaper, scrim, and conditional controls.
            window.click("setting-wallpaper-clear", cx);
            window.render_frame(cx);
            assert!(app.read(cx).wallpaper_image.is_none());
            assert!(app.read(cx).ui_prefs.background_image.is_none());
            assert!(window.try_find("app-wallpaper-image").is_none());
            assert!(window.try_find("app-wallpaper-scrim").is_none());
            assert!(window.try_find("setting-wallpaper-clear").is_none());
            assert!(window.try_find("setting-wallpaper-overlay").is_none());
        });
    }

    #[gpui::test]
    fn memory_list_shows_newest_first_and_toggles_sort_order(cx: &mut TestAppContext) {
        use crate::live::UiUpdate;
        use kith_protocol::memory::{MemoryRecord, MemoryScope, MemorySource, MemoryStatus};

        let memory = |id: &str, updated_at: i64| MemoryRecord {
            id: id.into(),
            scope: MemoryScope::Global,
            project_id: None,
            content: format!("{id} content"),
            tags: Vec::new(),
            source: MemorySource::User,
            status: MemoryStatus::Active,
            source_session_id: None,
            source_entry_id: None,
            source_note: None,
            created_at: updated_at,
            updated_at,
        };

        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (_tx, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.expect("app view");

        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| view.open_settings_at(SettingsTab::Memory, None, window, cx));
            app.update(cx, |view, cx| {
                // Stored oldest first; the list should still show the newest update at the top.
                let memories = vec![memory("old", 1_000), memory("mid", 2_000), memory("new", 3_000)];
                view.apply_update(0, UiUpdate::ScopedMemories(memories), window, cx);
            });
            window.render_frame(cx);
            assert!(window.try_find("memory-sort").is_some());
            assert!(window.find("memory-row-new").bounds().top() < window.find("memory-row-mid").bounds().top());
            assert!(window.find("memory-row-mid").bounds().top() < window.find("memory-row-old").bounds().top());

            window.click("memory-sort", cx);
            window.render_frame(cx);
            assert!(window.find("memory-row-old").bounds().top() < window.find("memory-row-mid").bounds().top());
            assert!(window.find("memory-row-mid").bounds().top() < window.find("memory-row-new").bounds().top());

            window.click("memory-sort", cx);
            window.render_frame(cx);
            assert!(window.find("memory-row-new").bounds().top() < window.find("memory-row-old").bounds().top());

            app.update(cx, |view, cx| {
                view.apply_update(0, UiUpdate::ScopedMemories(vec![memory("only", 1_000)]), window, cx);
            });
            window.render_frame(cx);
            assert!(window.try_find("memory-sort").is_none());
        });
    }

    fn sample_update(breaking_schema: bool) -> kith_client::update::UpdateInfo {
        kith_client::update::UpdateInfo {
            current_version: env!("CARGO_PKG_VERSION").into(),
            version: "9.9.9".into(),
            tag: "v9.9.9".into(),
            channel: kith_client::update::UpdateChannel::Stable,
            published_at: Some("2026-12-29T00:00:00Z".into()),
            release_url: "https://github.com/johnny0x38e/kith/releases/tag/v9.9.9".into(),
            notes: "Bug fixes and improvements.".into(),
            breaking_schema,
            asset: Some(kith_client::update::ReleaseAsset {
                kind: kith_client::update::AssetKind::Desktop,
                platform: "macos-arm64".into(),
                format: kith_client::update::AssetFormat::Dmg,
                name: "Kith-Desktop-9.9.9-macos-arm64.dmg".into(),
                url: "https://github.com/johnny0x38e/kith/releases/download/v9.9.9/Kith-Desktop-9.9.9-macos-arm64.dmg"
                    .into(),
                sha256: "0".repeat(64),
                size: 1024,
            }),
            allow_loopback_http: false,
        }
    }

    #[gpui::test]
    fn about_tab_shows_update_badges_skip_and_manual_ready(cx: &mut TestAppContext) {
        use crate::live::UiUpdate;
        use crate::updater_ui::UpdateUiEvent;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
        });
        let (cmd_tx, _cmd_rx) = unbounded();
        let (_update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.expect("app view");
        cx.simulate_resize(gpui_kit::size(px(1200.), px(900.)));

        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| view.open_settings_at(SettingsTab::About, None, window, cx));
            window.render_frame(cx);
            assert!(window.try_find("update-check").is_some());
            assert!(window.try_find("update-channel").is_some());
            assert!(window.try_find("settings-about-update-dot").is_none());

            // Delivering an available update lights up the badge and install button.
            app.update(cx, |view, cx| {
                view.apply_update(
                    0,
                    UiUpdate::Update(Box::new(UpdateUiEvent::Available {
                        info: sample_update(true),
                        checked_at: 1_000,
                        etag: Some("\"v9\"".into()),
                    })),
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            assert!(window.try_find("settings-about-update-dot").is_some());
            assert!(window.try_find("update-install").is_some());
            assert!(app.read(cx).visible_update().is_some());

            // Skipping hides the badge while leaving the About card populated.
            app.update(cx, |view, cx| view.skip_update("9.9.9".into(), window, cx));
            window.render_frame(cx);
            assert!(window.try_find("settings-about-update-dot").is_none());
            assert!(app.read(cx).visible_update().is_none());

            // ManualReady renders folder action for Linux / non-bundle packages.
            app.update(cx, |view, cx| {
                view.ui_prefs.skipped_update_version = None;
                view.apply_update(
                    0,
                    UiUpdate::Update(Box::new(UpdateUiEvent::ManualReady {
                        info: sample_update(false),
                        path: std::path::PathBuf::from("/tmp/Kith-Desktop-9.9.9-linux-x86_64.deb"),
                        command: Some("sudo apt install '/tmp/Kith-Desktop-9.9.9-linux-x86_64.deb'".into()),
                    })),
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            assert!(window.try_find("update-open-folder").is_some());
        });
    }

    #[gpui::test]
    fn active_local_session_blocks_install_trigger(cx: &mut TestAppContext) {
        use crate::live::{UiCmd, UiUpdate};
        use crate::updater_ui::{UpdateUiEvent, UpdateUiState};

        cx.update(gpui_kit::init);
        let (cmd_tx, mut cmd_rx) = unbounded();
        let (_update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.expect("app view");

        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.sessions = vec![kith_client::SessionSummary {
                    id: kith_protocol::ids::SessionId::new("s-run"),
                    project_id: None,
                    title: Some("Active".into()),
                    title_generating: false,
                    archived_at: None,
                    pinned_at: None,
                    cwd: None,
                    model: Some("deepseek/deepseek-chat".into()),
                    permission_mode: kith_protocol::permission::PermissionMode::Ask,
                    status: "running".into(),
                    pending_attention: false,
                    last_event_seq: 1,
                    created_at: 1,
                    updated_at: 1,
                }];
                let info = sample_update(false);
                view.apply_update(
                    0,
                    UiUpdate::Update(Box::new(UpdateUiEvent::Available {
                        info: info.clone(),
                        checked_at: 1_000,
                        etag: None,
                    })),
                    window,
                    cx,
                );
                assert_eq!(view.local_active_sessions_count(), 1);
                view.trigger_update_install(info, window, cx);
                if cfg!(target_os = "linux") {
                    assert!(matches!(view.update_state, UpdateUiState::Downloading { .. }));
                } else {
                    assert!(matches!(view.update_state, UpdateUiState::Available(_)));
                }
            });
            if cfg!(target_os = "linux") {
                assert!(matches!(cmd_rx.try_recv(), Ok(UiCmd::InstallUpdate { .. })));
            } else {
                assert!(cmd_rx.try_recv().is_err());
            }
        });
    }
}
