use super::app::AppView;
use super::chat::mode_key;
use super::i18n::{t, t_args};
use super::live::UiCmd;
use super::settings_config::{SETTINGS_TABS, SettingsTab, settings_project, updated_config};
use crate::theme::{KithTextStyle as _, KithTheme as _, KithTokens, tokens};
use gpui_kit::base::FocusTrapElement as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, Theme, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::owner::{AccentColor, AppIcon, ConversationWidth, DisplayPrefs, PreviewLayout, SandboxNetwork};
use kith_protocol::permission::{PermissionMode, RuleScope};
use kith_protocol::usage::UsageSummary;
use std::rc::Rc;

pub(super) struct SettingsPage {
    #[cfg(feature = "gpui")]
    pub(super) connection: super::connection::ConnectionForm,
    #[cfg(feature = "gpui")]
    pub(super) picker: super::remote_files::FolderPicker,
    pub(super) tab: SettingsTab,
    /// Project shown in the Projects tab.
    pub(super) project_id: Option<kith_protocol::ids::ProjectId>,
    pub(super) models: super::model_settings::ModelSettingsState,
    mode: PermissionMode,
    pub(super) device_label: Entity<InputState>,
    pub(super) device_message: Option<String>,
    pub(super) error: Option<String>,
    sandbox_enabled: bool,
    sandbox_network: SandboxNetwork,
}

/// Three-state toggle buttons: on, off, and inherit the next layer.
const TOGGLES: [(Option<bool>, &str); 3] = [
    (Some(true), "settings-plugin-enable"),
    (Some(false), "settings-plugin-disable"),
    (None, "settings-plugin-inherit"),
];

fn scope_key(scope: RuleScope) -> &'static str {
    match scope {
        RuleScope::Global => "settings-rule-scope-global",
        RuleScope::Project => "settings-rule-scope-project",
        RuleScope::Session => "settings-rule-scope-session",
    }
}

const MODES: [PermissionMode; 5] = [
    PermissionMode::Manual,
    PermissionMode::Plan,
    PermissionMode::AcceptEdits,
    PermissionMode::Auto,
    PermissionMode::DontAsk,
];

pub(super) fn usage_line(scope: &str, summary: &UsageSummary) -> gpui_kit::SharedString {
    t_args(
        "settings-usage-line",
        &[
            ("scope", kith_i18n::FluentValue::from(scope)),
            ("input", kith_i18n::FluentValue::from(summary.usage.input_tokens)),
            ("output", kith_i18n::FluentValue::from(summary.usage.output_tokens)),
            ("cost", kith_i18n::FluentValue::from(format!("{:.4}", summary.cost_usd).as_str())),
        ],
    )
}

impl AppView {
    pub(super) fn show_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_at(SettingsTab::General, None, window, cx);
    }

    /// Open settings at `tab`. With `SettingsTab::Projects`, `project` selects the project; the project
    /// rows in the sidebar (K-170) call this to jump straight to one project's settings.
    pub(super) fn open_settings_at(
        &mut self,
        tab: SettingsTab,
        project: Option<kith_protocol::ids::ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let newly_opened = self.settings.is_none();
        if newly_opened {
            self.init_settings_page(window, cx);
        }
        let current = self.current_session().map(|session| session.project_id.clone());
        if let Some(page) = &mut self.settings
            && (project.is_some() || page.project_id.is_none())
        {
            let requested = project.as_ref().or(page.project_id.as_ref());
            page.project_id = settings_project(&self.projects, requested, current.as_ref());
        }
        self.select_settings_tab(tab, cx);
        if newly_opened {
            self.settings_focus.focus(window, cx);
        }
    }

    /// Switch tabs and load what the new tab lists.
    fn select_settings_tab(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        let Some(page) = &mut self.settings else { return };
        page.tab = tab;
        match tab {
            SettingsTab::Memory => {
                let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshMemory);
                let _ = self.cmd_tx.unbounded_send(UiCmd::ListMemories {
                    scope: kith_protocol::memory::MemoryScope::Global,
                    project: None,
                });
            }
            SettingsTab::Plugins => self.refresh_plugins(),
            SettingsTab::Projects => self.refresh_project_settings(),
            _ => {}
        }
        cx.notify();
    }

    /// Reload plugin overrides and project memories for the project picked in the Projects tab.
    fn refresh_project_settings(&mut self) {
        let Some(project) = self.settings.as_ref().and_then(|page| page.project_id.clone()) else { return };
        let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshPlugins { project: Some(project.clone()), mode: None });
        let _ = self.cmd_tx.unbounded_send(UiCmd::ListMemories {
            scope: kith_protocol::memory::MemoryScope::Project,
            project: Some(project),
        });
    }

    fn init_settings_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mode = self.owner_config.permissions.mode;
        let device_label = cx.new(|cx| InputState::new(window, cx).placeholder(t("settings-device-label-placeholder")));
        self.session_actions = None;
        let current = self.current_session().map(|session| session.project_id.clone());
        let project_id = settings_project(&self.projects, None, current.as_ref());
        let models = super::model_settings::ModelSettingsState::new(window, cx);
        self.settings = Some(SettingsPage {
            #[cfg(feature = "gpui")]
            connection: super::connection::ConnectionForm::new(&self.server, window, cx),
            #[cfg(feature = "gpui")]
            picker: super::remote_files::FolderPicker::new(window, cx),
            tab: SettingsTab::General,
            project_id,
            models,
            mode,
            device_label,
            device_message: None,
            error: None,
            sandbox_enabled: self.owner_config.sandbox.enabled,
            sandbox_network: self.owner_config.sandbox.network,
        });
        let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshRules);
        let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshDevices);
        let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshVersion);
        self.refresh_plugins();
    }

    fn create_device_token(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &self.settings else { return };
        let label = page.device_label.read(cx).value().trim().to_owned();
        if label.is_empty() {
            if let Some(page) = &mut self.settings {
                page.device_message = Some(t("settings-device-label-required").to_string());
            }
        } else if self.cmd_tx.unbounded_send(UiCmd::CreateDevice { label }).is_err()
            && let Some(page) = &mut self.settings
        {
            page.device_message = Some(t("settings-link-closed").to_string());
        }
        cx.notify();
    }

    fn save_settings(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &mut self.settings else { return };
        let config = updated_config(
            self.owner_config.clone(),
            self.owner_config.model.default.clone(),
            page.mode,
            page.sandbox_enabled,
            page.sandbox_network,
        );
        if self.cmd_tx.unbounded_send(UiCmd::SaveConfig { config: Box::new(config), dismiss: true }).is_err() {
            page.error = Some(t("settings-link-closed").to_string());
        }
        cx.notify();
    }

    fn change_language(&mut self, locale: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let connecting = self.link == t("link-connecting").as_ref();
        self.owner_config.locale = locale.map(str::to_owned);
        super::i18n::apply_owner_locale(self.owner_config.locale.as_deref());
        self.composer.update(cx, |s, cx| s.set_placeholder(t("chat-placeholder"), window, cx));
        if connecting {
            self.link = t("link-connecting").to_string();
        }
        self.save_owner_config(false, cx);
        cx.notify();
    }

    fn set_global_memory(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.owner_config.memory.global = enabled;
        self.save_owner_config(false, cx);
        let _ = self
            .cmd_tx
            .unbounded_send(UiCmd::ListMemories { scope: kith_protocol::memory::MemoryScope::Global, project: None });
        cx.notify();
    }

    fn settings_modal_size(window: &Window) -> (f32, f32) {
        let viewport = window.viewport_size();
        let margin = tokens::SETTINGS_MODAL_MARGIN * 2.;
        let width = (f32::from(viewport.width) - margin).clamp(0., tokens::SETTINGS_MODAL_WIDTH);
        let height = (f32::from(viewport.height) - margin).clamp(0., tokens::SETTINGS_MODAL_MAX_HEIGHT);
        (width, height)
    }

    pub(super) fn render_settings_modal(
        &self,
        page: &SettingsPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let (width, height) = Self::settings_modal_size(window);
        let backdrop =
            div().id("settings-backdrop").test_support().absolute().inset_0().occlude().bg(theme.overlay).on_click(
                cx.listener(|this, _, _, cx| {
                    if this.settings.is_some() {
                        this.settings = None;
                        cx.notify();
                    }
                }),
            );
        let card = div()
            .id("settings-modal")
            .test_support()
            .occlude()
            .relative()
            .w(px(width))
            .h(px(height))
            .rounded(px(tokens::SETTINGS_MODAL_RADIUS))
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .shadow_xl()
            .overflow_hidden()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" && this.settings.is_some() {
                    this.settings = None;
                    cx.notify();
                }
            }))
            .child(self.render_settings(page, window, cx))
            .focus_trap("modal-focus-trap", &self.settings_focus);
        v_flex()
            .id("settings-layer")
            .test_support()
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .child(backdrop)
            .child(card)
            .into_any_element()
    }

    fn render_settings(&self, page: &SettingsPage, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let narrow = Self::settings_modal_size(window).0 < tokens::SETTINGS_NARROW_BREAKPOINT;
        let title = tab_label(page.tab);
        let tab_choices: Vec<SettingsChoice> = SETTINGS_TABS
            .iter()
            .copied()
            .map(|(tab, key)| {
                choice(t(key), page.tab == tab, cx.listener(move |this, _, _, cx| this.select_settings_tab(tab, cx)))
            })
            .collect();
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
        if let Some(error) = page.error.as_ref() {
            content = content.child(div().text_ui().text_color(theme.danger_foreground).child(error.clone()));
        }
        for card in cards {
            content = content.child(card);
        }
        if !self.link.is_empty() {
            content = content.child(div().text_ui_small().text_color(theme.muted_foreground).child(self.link.clone()));
        }
        if narrow {
            v_flex()
                .size_full()
                .min_h_0()
                .rounded(px(tokens::SETTINGS_MODAL_RADIUS))
                .overflow_hidden()
                .bg(theme.background)
                .child(
                    h_flex()
                        .h(px(tokens::TITLE_BAR_HEIGHT))
                        .flex_none()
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
                                .tooltip(t("settings-close"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.settings = None;
                                    cx.notify();
                                })),
                        )
                        .child(div().flex_1().min_w_0().child(settings_choice_button(
                            "nav-tab-menu",
                            title.clone(),
                            tab_choices,
                        )))
                        .child(
                            Button::new("settings-close-narrow")
                                .ghost()
                                .h(px(tokens::SIDEBAR_ROW_HEIGHT))
                                .w(px(tokens::SIDEBAR_ROW_HEIGHT))
                                .rounded(px(tokens::RADIUS_PILL))
                                .icon(IconName::Close)
                                .tooltip(t("settings-close"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.settings = None;
                                    cx.notify();
                                })),
                        ),
                )
                .child(div().flex_1().min_h_0().overflow_y_scrollbar().id("settings-scroll-narrow").child(content))
                .into_any_element()
        } else {
            h_flex()
                .size_full()
                .min_h_0()
                .rounded(px(tokens::SETTINGS_MODAL_RADIUS))
                .overflow_hidden()
                .bg(theme.background)
                .child(
                    v_flex()
                        .w(px(tokens::SETTINGS_RAIL_WIDTH))
                        .h_full()
                        .flex_none()
                        .rounded_tl(px(tokens::SETTINGS_MODAL_RADIUS))
                        .rounded_bl(px(tokens::SETTINGS_MODAL_RADIUS))
                        .bg(theme.sidebar)
                        .border_r_1()
                        .border_color(theme.border)
                        .child(
                            h_flex()
                                .h(px(tokens::TITLE_BAR_HEIGHT))
                                .flex_none()
                                .px(px(tokens::SPACE_4))
                                .gap(px(tokens::SPACE_2))
                                .items_center()
                                .child(
                                    Icon::new(IconName::Settings)
                                        .size(px(tokens::ICON_SIZE_SMALL))
                                        .text_color(theme.muted_foreground),
                                )
                                .child(div().text_heading_3().child(t("sidebar-settings"))),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scrollbar()
                                .id("settings-nav")
                                .px(px(tokens::SPACE_2))
                                .py(px(tokens::SPACE_1))
                                .gap(px(tokens::SPACE_1))
                                .children(SETTINGS_TABS.iter().copied().map(|(tab, key)| {
                                    let active = page.tab == tab;
                                    h_flex()
                                        .id(("settings-nav", tab as usize))
                                        .test_support()
                                        .h(px(tokens::SIDEBAR_ROW_HEIGHT + 2.))
                                        .w_full()
                                        .items_center()
                                        .rounded_full()
                                        .px(px(tokens::SPACE_3))
                                        .cursor_pointer()
                                        .when(active, |row| row.text_ui_medium().bg(theme.sidebar_accent))
                                        .when(!active, |row| {
                                            row.text_ui().text_color(theme.muted_foreground).hover(|this| {
                                                this.bg(theme.sidebar_accent.opacity(0.65)).text_color(theme.foreground)
                                            })
                                        })
                                        .child(t(key))
                                        .on_click(cx.listener(move |this, _, _, cx| this.select_settings_tab(tab, cx)))
                                        .into_any_element()
                                })),
                        ),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .h_full()
                        .child(
                            h_flex()
                                .h(px(tokens::TITLE_BAR_HEIGHT))
                                .flex_none()
                                .pl(px(tokens::SETTINGS_CONTENT_INSET))
                                .pr(px(tokens::SPACE_2 + 2.))
                                .items_center()
                                .justify_between()
                                .child(div().id("settings-title").test_support().text_heading_2().child(title))
                                .child(
                                    Button::new("settings-close-modal")
                                        .ghost()
                                        .h(px(tokens::SETTINGS_CONTROL_HEIGHT))
                                        .w(px(tokens::SETTINGS_CONTROL_HEIGHT))
                                        .rounded(px(tokens::RADIUS_PILL))
                                        .icon(IconName::Close)
                                        .tooltip(t("settings-close"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.settings = None;
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(div().flex_1().min_h_0().overflow_y_scrollbar().id("settings-scroll").child(content)),
                )
                .into_any_element()
        }
    }

    fn settings_cards(
        &self,
        page: &SettingsPage,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        match page.tab {
            SettingsTab::General => self.general_cards(page, theme, kit, cx),
            SettingsTab::Model => self.model_cards(&page.models, theme, kit, cx),
            SettingsTab::Usage => self.usage_cards(theme, kit),
            SettingsTab::Permissions => self.permission_cards(page, theme, kit, cx),
            SettingsTab::Plugins => self.plugin_cards(None, theme, kit, cx),
            SettingsTab::Memory => {
                let mut cards = self.memory_cards(None, theme, kit, cx);
                cards.push(settings_card(
                    theme,
                    kit,
                    t("settings-memory-pending"),
                    vec![self.pending_memory_rows(cx).into_any_element()],
                ));
                cards
            }
            SettingsTab::Projects => self.project_cards(page, theme, kit, cx),
            SettingsTab::Devices => self.device_cards(page, theme, kit, cx),
            SettingsTab::About => self.about_cards(page, theme, kit),
            #[cfg(feature = "gpui")]
            SettingsTab::Connection => vec![self.connection_panel(&page.connection, cx)],
        }
    }

    fn size_control(&self, code: bool, cx: &mut Context<Self>) -> AnyElement {
        let display = self.owner_config.display;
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
                    cx.listener(move |this, _, _, cx| {
                        if code {
                            this.owner_config.display.code_font_size = value;
                        } else {
                            this.owner_config.display.ui_font_size = value;
                        }
                        crate::theme::apply_sizes(this.owner_config.display, cx);
                        this.save_owner_config(false, cx);
                        cx.notify();
                    }),
                )
            })
            .collect();
        h_flex()
            .gap_3()
            .items_center()
            .child(if code { div().text_code(cx.theme()).child("Aa 01") } else { div().text_ui().child("Aa 01") })
            .child(settings_choice_button(id, format!("{current} px"), choices))
            .into_any_element()
    }

    fn accent_picker(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let dark = theme.is_dark();
        let mut choices = h_flex().items_center().gap(px(tokens::SPACE_2));
        for accent in AccentColor::ALL {
            let selected = self.owner_config.accent_color == accent;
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
                    .tooltip(label)
                    .child(div().size(px(16.)).rounded_full().bg(swatch))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.owner_config.accent_color != accent {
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
            let selected = self.owner_config.app_icon == icon;
            choices = choices.child(
                Button::new(("icon-choice", icon as usize))
                    .ghost()
                    .size(px(54.))
                    .p_0()
                    .rounded(px(13.))
                    .border_2()
                    .border_color(if selected { theme.primary } else { theme.border })
                    .toggled(selected)
                    .accessibility_label(label.clone())
                    .tooltip(label)
                    .child(super::app_icon::preview(icon, 42.))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.owner_config.app_icon != icon {
                            this.owner_config.app_icon = icon;
                            super::app_icon::apply(icon, window);
                            this.save_owner_config(false, cx);
                            cx.notify();
                        }
                    })),
            );
        }
        choices.into_any_element()
    }

    fn general_cards(
        &self,
        page: &SettingsPage,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let saved_locale = self.owner_config.locale.clone();
        let language_label = match saved_locale.as_deref() {
            None => t("settings-language-system"),
            Some("zh-CN") => "简体中文".into(),
            Some(_) => "English".into(),
        };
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
        let color = self.owner_config.color_mode;
        let color_label = match color {
            kith_protocol::owner::ColorMode::System => t("settings-color-system"),
            kith_protocol::owner::ColorMode::Light => t("settings-color-light"),
            kith_protocol::owner::ColorMode::Dark => t("settings-color-dark"),
        };
        let colors = vec![
            choice(
                t("settings-color-system"),
                color == kith_protocol::owner::ColorMode::System,
                cx.listener(|this, _, window, cx| {
                    this.set_color_mode(kith_protocol::owner::ColorMode::System, window, cx)
                }),
            ),
            choice(
                t("settings-color-light"),
                color == kith_protocol::owner::ColorMode::Light,
                cx.listener(|this, _, window, cx| {
                    this.set_color_mode(kith_protocol::owner::ColorMode::Light, window, cx)
                }),
            ),
            choice(
                t("settings-color-dark"),
                color == kith_protocol::owner::ColorMode::Dark,
                cx.listener(|this, _, window, cx| {
                    this.set_color_mode(kith_protocol::owner::ColorMode::Dark, window, cx)
                }),
            ),
        ];
        let layout = self.owner_config.display.preview_layout;
        let layout_label = |value| {
            t(match value {
                PreviewLayout::Full => "preview-full",
                PreviewLayout::Split => "preview-split",
            })
        };
        let layouts = [PreviewLayout::Full, PreviewLayout::Split]
            .into_iter()
            .map(|value| {
                choice(
                    layout_label(value),
                    layout == value,
                    cx.listener(move |this, _, _, cx| {
                        this.owner_config.display.preview_layout = value;
                        for tabs in this.tabs.values_mut() {
                            tabs.layout = None;
                        }
                        this.save_owner_config(false, cx);
                        cx.notify();
                    }),
                )
            })
            .collect();
        let width = self.owner_config.conversation_width;
        let width_label = match width {
            ConversationWidth::Standard => t("settings-conversation-standard"),
            ConversationWidth::Full => t("settings-conversation-full"),
        };
        let widths = vec![
            choice(
                t("settings-conversation-standard"),
                width == ConversationWidth::Standard,
                cx.listener(|this, _, _, cx| this.set_conversation_width(ConversationWidth::Standard, cx)),
            ),
            choice(
                t("settings-conversation-full"),
                width == ConversationWidth::Full,
                cx.listener(|this, _, _, cx| this.set_conversation_width(ConversationWidth::Full, cx)),
            ),
        ];
        let thinking = self.owner_config.thinking_display;
        let thinking_label = match thinking {
            kith_protocol::owner::ThinkingDisplay::Expanded => t("settings-thinking-expanded"),
            kith_protocol::owner::ThinkingDisplay::Collapse => t("settings-thinking-collapse"),
            kith_protocol::owner::ThinkingDisplay::Ticker => t("settings-thinking-ticker"),
        };
        let thinkings = vec![
            choice(
                t("settings-thinking-expanded"),
                thinking == kith_protocol::owner::ThinkingDisplay::Expanded,
                cx.listener(|this, _, _, cx| {
                    this.owner_config.thinking_display = kith_protocol::owner::ThinkingDisplay::Expanded;
                    this.save_owner_config(false, cx);
                    cx.notify();
                }),
            ),
            choice(
                t("settings-thinking-collapse"),
                thinking == kith_protocol::owner::ThinkingDisplay::Collapse,
                cx.listener(|this, _, _, cx| {
                    this.owner_config.thinking_display = kith_protocol::owner::ThinkingDisplay::Collapse;
                    this.save_owner_config(false, cx);
                    cx.notify();
                }),
            ),
            choice(
                t("settings-thinking-ticker"),
                thinking == kith_protocol::owner::ThinkingDisplay::Ticker,
                cx.listener(|this, _, _, cx| {
                    this.owner_config.thinking_display = kith_protocol::owner::ThinkingDisplay::Ticker;
                    this.save_owner_config(false, cx);
                    cx.notify();
                }),
            ),
        ];
        let cards = vec![settings_card(
            theme,
            kit,
            t("settings-appearance"),
            vec![
                settings_row(
                    theme,
                    t("settings-language"),
                    None,
                    settings_choice_button("setting-language", language_label, languages),
                ),
                settings_row(
                    theme,
                    t("settings-color"),
                    None,
                    settings_choice_button("setting-color", color_label, colors),
                ),
                settings_row(
                    theme,
                    t("settings-accent-color"),
                    Some(t("settings-accent-color-hint")),
                    self.accent_picker(theme, cx),
                ),
                settings_row(theme, t("settings-app-icon"), None, self.icon_picker(theme, cx)),
                settings_row(
                    theme,
                    t("settings-ui-size"),
                    Some(t("settings-ui-size-hint")),
                    self.size_control(false, cx),
                ),
                settings_row(
                    theme,
                    t("settings-code-size"),
                    Some(t("settings-code-size-hint")),
                    self.size_control(true, cx),
                ),
                settings_row(
                    theme,
                    t("settings-preview-layout"),
                    Some(t("settings-preview-hint")),
                    settings_choice_button("setting-preview", layout_label(layout), layouts),
                ),
                settings_row(
                    theme,
                    t("settings-conversation-width"),
                    Some(t("settings-conversation-width-hint")),
                    settings_choice_button("setting-width", width_label, widths),
                ),
                settings_row(
                    theme,
                    t("settings-thinking"),
                    None,
                    settings_choice_button("setting-thinking", thinking_label, thinkings),
                ),
            ],
        )];
        #[cfg(target_family = "wasm")]
        let cards = {
            let mut cards = cards;
            cards.push(settings_card(
                theme,
                kit,
                t("settings-tab-general"),
                vec![settings_row(
                    theme,
                    t("settings-logout"),
                    None,
                    pill(Button::new("logout"))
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
        let _ = page;
        cards
    }

    fn permission_cards(
        &self,
        page: &SettingsPage,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mode_label = t(mode_key(page.mode));
        let modes = MODES
            .into_iter()
            .map(|mode| {
                choice(
                    t(mode_key(mode)),
                    page.mode == mode,
                    cx.listener(move |this, _, _, cx| {
                        if let Some(page) = &mut this.settings {
                            page.mode = mode;
                        }
                        cx.notify();
                    }),
                )
            })
            .collect();
        let network_label = match page.sandbox_network {
            SandboxNetwork::Restricted => t("settings-sandbox-network-restricted"),
            SandboxNetwork::Enabled => t("settings-sandbox-network-enabled"),
        };
        let networks = vec![
            choice(
                t("settings-sandbox-network-restricted"),
                page.sandbox_network == SandboxNetwork::Restricted,
                cx.listener(|this, _, _, cx| {
                    if let Some(page) = &mut this.settings {
                        page.sandbox_network = SandboxNetwork::Restricted;
                    }
                    cx.notify();
                }),
            ),
            choice(
                t("settings-sandbox-network-enabled"),
                page.sandbox_network == SandboxNetwork::Enabled,
                cx.listener(|this, _, _, cx| {
                    if let Some(page) = &mut this.settings {
                        page.sandbox_network = SandboxNetwork::Enabled;
                    }
                    cx.notify();
                }),
            ),
        ];
        let mut permission_rows = vec![
            settings_row(
                theme,
                t("settings-default-mode"),
                None,
                settings_choice_button("setting-default-mode", mode_label, modes),
            ),
            settings_row(
                theme,
                t("settings-sandbox"),
                Some(t("settings-sandbox-hint")),
                settings_switch("setting-sandbox", page.sandbox_enabled, cx, |this, value, _, cx| {
                    if let Some(page) = &mut this.settings {
                        page.sandbox_enabled = value;
                    }
                    cx.notify();
                }),
            ),
            settings_row(
                theme,
                t("settings-sandbox-network"),
                None,
                settings_choice_button("setting-sandbox-network", network_label, networks),
            ),
        ];
        permission_rows.push(
            h_flex()
                .w_full()
                .justify_end()
                .py(px(tokens::SETTINGS_ROW_PAD_Y))
                .child(
                    pill(Button::new("save-settings"))
                        .primary()
                        .label(t("settings-save"))
                        .on_click(cx.listener(|this, _, _, cx| this.save_settings(cx))),
                )
                .into_any_element(),
        );
        let mut cards = vec![settings_card(theme, kit, t("settings-tab-permissions"), permission_rows)];
        if let Some(session) = self.current_session() {
            let modes = MODES
                .into_iter()
                .map(|mode| {
                    let id = session.id.clone();
                    choice(
                        t(mode_key(mode)),
                        session.permission_mode == mode,
                        cx.listener(move |this, _, _, cx| {
                            if this.cmd_tx.unbounded_send(UiCmd::SetMode { id: id.clone(), mode }).is_err() {
                                this.link = t("settings-link-closed").to_string();
                                cx.notify();
                            }
                        }),
                    )
                })
                .collect();
            cards.push(settings_card(
                theme,
                kit,
                t("settings-current-mode"),
                vec![settings_row(
                    theme,
                    t("settings-current-mode"),
                    None,
                    settings_choice_button("setting-current-mode", t(mode_key(session.permission_mode)), modes),
                )],
            ));
        }
        let mut rule_rows = Vec::new();
        if self.rules.is_empty() {
            rule_rows.push(
                div()
                    .py(px(tokens::SETTINGS_ROW_PAD_Y))
                    .text_ui()
                    .text_color(theme.muted_foreground)
                    .child(t("settings-rules-empty"))
                    .into_any_element(),
            );
        }
        for (index, rule) in self.rules.iter().enumerate() {
            let id = rule.id.clone();
            rule_rows.push(settings_row(
                theme,
                SharedString::from(format!("{} · {} · {}", t(scope_key(rule.scope)), rule.action, rule.resource)),
                None,
                pill(Button::new(("delete-rule", index)))
                    .ghost()
                    .label(t("settings-rule-delete"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.cmd_tx.unbounded_send(UiCmd::DeleteRule(id.clone())).is_err() {
                            this.link = t("settings-link-closed").to_string();
                            cx.notify();
                        }
                    }))
                    .into_any_element(),
            ));
        }
        cards.push(settings_card(theme, kit, t("settings-rules"), rule_rows));
        cards
    }

    fn pending_memory_rows(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let mut column = v_flex()
            .gap(px(tokens::SPACE_2))
            .child(div().text_ui_small().text_color(theme.muted_foreground).child(t("settings-memory-hint")));
        if let Some(error) = &self.memory_error {
            column = column.child(div().text_ui_small().text_color(theme.danger_foreground).child(error.clone()));
        }
        if self.pending_memories.is_empty() {
            column = column.child(div().text_ui().child(t("memory-pending-empty")));
        }
        for (index, memory) in self.pending_memories.iter().enumerate() {
            let id = memory.id.clone();
            let content = memory.content.clone();
            let editing = self.editing_memory.as_ref() == Some(&id);
            let scope = match memory.scope {
                kith_protocol::memory::MemoryScope::Global => t("memory-scope-global"),
                kith_protocol::memory::MemoryScope::Project => t("memory-scope-project"),
            };
            let mut card = v_flex()
                .gap(px(tokens::SPACE_1))
                .rounded(px(tokens::RADIUS_MD))
                .border_1()
                .border_color(theme.border)
                .p(px(tokens::SPACE_2))
                .child(div().text_ui_small().text_color(theme.muted_foreground).child(scope));
            if editing {
                let save_id = id.clone();
                card = card.child(Input::new(&self.memory_edit)).child(
                    h_flex()
                        .gap(px(tokens::SPACE_1))
                        .child(pill(Button::new(("memory-save", index))).primary().label(t("memory-save")).on_click(
                            cx.listener(move |this, _, _, cx| {
                                let content = this.memory_edit.read(cx).value().trim().to_owned();
                                if this
                                    .cmd_tx
                                    .unbounded_send(UiCmd::UpdateMemory { id: save_id.clone(), content })
                                    .is_err()
                                {
                                    this.memory_error = Some(t("settings-link-closed").to_string());
                                }
                                cx.notify();
                            }),
                        ))
                        .child(pill(Button::new(("memory-cancel", index))).label(t("memory-cancel")).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.editing_memory = None;
                                cx.notify();
                            }),
                        )),
                );
            } else {
                let confirm_id = id.clone();
                let edit_id = id.clone();
                let edit_content = content.clone();
                let reject_id = id.clone();
                card = card.child(div().text_ui().child(content)).child(
                    h_flex()
                        .gap(px(tokens::SPACE_1))
                        .child(
                            pill(Button::new(("memory-confirm", index))).primary().label(t("memory-confirm")).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    if this.cmd_tx.unbounded_send(UiCmd::ConfirmMemory(confirm_id.clone())).is_err() {
                                        this.memory_error = Some(t("settings-link-closed").to_string());
                                    }
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(pill(Button::new(("memory-edit", index))).label(t("memory-edit")).on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.editing_memory = Some(edit_id.clone());
                                this.memory_edit.update(cx, |state, cx| {
                                    state.set_value(edit_content.clone(), window, cx);
                                });
                                cx.notify();
                            },
                        )))
                        .child(pill(Button::new(("memory-reject", index))).label(t("memory-reject")).on_click(
                            cx.listener(move |this, _, _, cx| {
                                if this.cmd_tx.unbounded_send(UiCmd::RejectMemory(reject_id.clone())).is_err() {
                                    this.memory_error = Some(t("settings-link-closed").to_string());
                                }
                                cx.notify();
                            }),
                        )),
                );
            }
            column = column.child(card);
        }
        column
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
                Some(t("settings-memory-project-hint")),
                settings_switch("setting-global-memory", self.owner_config.memory.global, cx, |this, value, _, cx| {
                    this.set_global_memory(value, cx);
                }),
            ));
        }
        if self.listed_memories.is_empty() {
            rows.push(
                div()
                    .py(px(tokens::SETTINGS_ROW_PAD_Y))
                    .text_ui()
                    .text_color(theme.muted_foreground)
                    .child(t("settings-memory-empty"))
                    .into_any_element(),
            );
        }
        for (index, item) in self.listed_memories.iter().enumerate() {
            let id = item.id.clone();
            let refresh = project.clone();
            rows.push(settings_row(
                theme,
                SharedString::from(item.content.clone()),
                None,
                pill(Button::new(("memory-delete", index)))
                    .ghost()
                    .label(t("settings-memory-delete"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.cmd_tx.unbounded_send(UiCmd::RejectMemory(id.clone())).is_err() {
                            this.link = t("settings-link-closed").to_string();
                        } else {
                            let _ = this.cmd_tx.unbounded_send(UiCmd::ListMemories { scope, project: refresh.clone() });
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            ));
        }
        let title = if project.is_some() { t("settings-memory-project") } else { t("settings-memory-global") };
        vec![settings_card(theme, kit, title, rows)]
    }

    fn device_cards(
        &self,
        page: &SettingsPage,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = vec![settings_row(
            theme,
            t("settings-device-label-placeholder"),
            None,
            h_flex()
                .gap(px(tokens::SPACE_1))
                .items_center()
                .child(Input::new(&page.device_label).w(px(tokens::SETTINGS_CONTROL_WIDTH)))
                .child(
                    pill(Button::new("create-device"))
                        .primary()
                        .label(t("settings-device-create"))
                        .on_click(cx.listener(|this, _, _, cx| this.create_device_token(cx))),
                )
                .into_any_element(),
        )];
        if let Some(message) = page.device_message.as_ref() {
            rows.push(div().py(px(tokens::SPACE_2)).text_ui_small().child(message.clone()).into_any_element());
        }
        if self.devices.is_empty() {
            rows.push(
                div()
                    .py(px(tokens::SETTINGS_ROW_PAD_Y))
                    .text_ui()
                    .text_color(theme.muted_foreground)
                    .child(t("settings-devices-empty"))
                    .into_any_element(),
            );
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
                    pill(Button::new(("revoke-device", index)))
                        .ghost()
                        .label(t("settings-device-revoke"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.cmd_tx.unbounded_send(UiCmd::RevokeDevice(id.clone())).is_err() {
                                this.link = t("settings-link-closed").to_string();
                                cx.notify();
                            }
                        }))
                        .into_any_element()
                },
            ));
        }
        vec![settings_card(theme, kit, t("settings-devices"), rows)]
    }

    fn about_cards(&self, _page: &SettingsPage, theme: &Theme, kit: &KithTokens) -> Vec<AnyElement> {
        let version = self.daemon_version.clone().unwrap_or_else(|| t("settings-about-version-unknown").to_string());
        let connection =
            if self.link.is_empty() { t("settings-about-connected").to_string() } else { self.link.clone() };
        vec![settings_card(
            theme,
            kit,
            t("settings-tab-about"),
            vec![
                settings_row(
                    theme,
                    t("settings-about-version-unknown"),
                    Some(format!("kithd {version}").into()),
                    super::app_icon::preview(self.owner_config.app_icon, 40.).into_any_element(),
                ),
                settings_row(theme, t("settings-about-connected"), Some(connection.into()), div().into_any_element()),
            ],
        )]
    }

    fn plugin_cards(
        &self,
        project: Option<kith_protocol::ids::ProjectId>,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mode = Some(self.workspace);
        let mut rows = Vec::new();
        for (index, plugin) in self.plugins.iter().enumerate() {
            if plugin.id == kith_protocol::plugins::MEMORY {
                if project.is_none() {
                    rows.push(settings_row(
                        theme,
                        t("settings-memory-global"),
                        None,
                        settings_switch(
                            "setting-plugin-memory",
                            self.owner_config.memory.global,
                            cx,
                            |this, value, _, cx| {
                                this.set_global_memory(value, cx);
                            },
                        ),
                    ));
                }
                continue;
            }
            let mut control = h_flex().gap(px(tokens::SPACE_2)).items_center();
            if !plugin.toggleable {
                control = control
                    .child(div().text_ui_small().text_color(theme.muted_foreground).child(t("settings-plugin-config")));
            } else if let Some(project_id) = project.clone() {
                let choices = TOGGLES
                    .into_iter()
                    .map(|(value, key)| {
                        let id = plugin.id.clone();
                        let project = project_id.clone();
                        choice(
                            t(key),
                            plugin.project == value,
                            cx.listener(move |this, _, _, cx| {
                                if this
                                    .cmd_tx
                                    .unbounded_send(UiCmd::SetProjectPlugin {
                                        project: project.clone(),
                                        id: id.clone(),
                                        enabled: value,
                                        mode,
                                    })
                                    .is_err()
                                {
                                    this.link = t("settings-link-closed").to_string();
                                    cx.notify();
                                }
                            }),
                        )
                    })
                    .collect();
                control = control.child(settings_choice_button(
                    ("plugin-project", index),
                    status_label(plugin.project),
                    choices,
                ));
            } else if !plugin.project_only {
                let choices = TOGGLES
                    .into_iter()
                    .map(|(value, key)| {
                        let id = plugin.id.clone();
                        let project = project.clone();
                        choice(
                            t(key),
                            plugin.global == value,
                            cx.listener(move |this, _, _, cx| {
                                if this
                                    .cmd_tx
                                    .unbounded_send(UiCmd::SetPluginGlobal {
                                        id: id.clone(),
                                        enabled: value,
                                        project: project.clone(),
                                        mode,
                                    })
                                    .is_err()
                                {
                                    this.link = t("settings-link-closed").to_string();
                                    cx.notify();
                                }
                            }),
                        )
                    })
                    .collect();
                control = control.child(settings_choice_button(
                    ("plugin-global", index),
                    status_label(plugin.global),
                    choices,
                ));
            }
            rows.push(settings_row(
                theme,
                SharedString::from(plugin.id.clone()),
                Some(
                    if plugin.description.is_empty() {
                        status_label(plugin.effective).to_string()
                    } else {
                        plugin.description.clone()
                    }
                    .into(),
                ),
                control.into_any_element(),
            ));
        }
        if rows.is_empty() {
            rows.push(
                div()
                    .py(px(tokens::SETTINGS_ROW_PAD_Y))
                    .text_ui()
                    .text_color(theme.muted_foreground)
                    .child(t("settings-plugins-empty"))
                    .into_any_element(),
            );
        }
        vec![settings_card(theme, kit, t("settings-plugins"), rows)]
    }

    fn project_cards(
        &self,
        page: &SettingsPage,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if self.projects.is_empty() {
            return vec![settings_card(
                theme,
                kit,
                t("settings-tab-projects"),
                vec![
                    div()
                        .py(px(tokens::SETTINGS_ROW_PAD_Y))
                        .text_ui()
                        .text_color(theme.muted_foreground)
                        .child(t("settings-project-empty"))
                        .into_any_element(),
                ],
            )];
        }
        let project_choices: Vec<SettingsChoice> = self
            .projects
            .iter()
            .enumerate()
            .map(|(_index, project)| {
                let id = project.id.clone();
                let selected = page.project_id.as_ref() == Some(&project.id);
                choice(
                    project.name.clone(),
                    selected,
                    cx.listener(move |this, _, _, cx| {
                        if let Some(page) = &mut this.settings {
                            page.project_id = Some(id.clone());
                        }
                        this.refresh_project_settings();
                        cx.notify();
                    }),
                )
            })
            .collect();
        let mut current_label = t("settings-project-pick");
        if let Some(id) = page.project_id.as_ref()
            && let Some(project) = self.projects.iter().find(|project| &project.id == id)
        {
            current_label = project.name.clone().into();
        }
        let mut rows = vec![settings_row(
            theme,
            t("settings-project-selected"),
            page.project_id
                .as_ref()
                .and_then(|id| self.projects.iter().find(|project| &project.id == id))
                .map(|project| SharedString::from(project.root_path.clone())),
            settings_choice_button("setting-project", current_label, project_choices),
        )];
        let Some(project_id) = page.project_id.clone() else {
            return vec![settings_card(theme, kit, t("settings-tab-projects"), rows)];
        };
        let Some(project) = self.projects.iter().find(|project| project.id == project_id) else {
            return vec![settings_card(theme, kit, t("settings-tab-projects"), rows)];
        };
        let session_here = self.current_session().filter(|session| session.project_id == project_id).cloned();
        let sandbox_choices = TOGGLES
            .into_iter()
            .map(|(value, key)| {
                let id = project.id.clone();
                choice(
                    t(key),
                    project.sandbox == value,
                    cx.listener(move |this, _, _, cx| {
                        if this
                            .cmd_tx
                            .unbounded_send(UiCmd::SetProjectSandbox { project: id.clone(), enabled: value })
                            .is_err()
                        {
                            this.link = t("settings-link-closed").to_string();
                            cx.notify();
                        }
                    }),
                )
            })
            .collect();
        rows.push(settings_row(
            theme,
            t("settings-sandbox-project"),
            None,
            settings_choice_button("setting-project-sandbox", status_label(project.sandbox), sandbox_choices),
        ));
        rows.push(settings_row(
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
        ));
        let use_choices = TOGGLES
            .into_iter()
            .map(|(value, key)| {
                let id = project.id.clone();
                choice(
                    t(key),
                    project.use_global_memory == value,
                    cx.listener(move |this, _, _, cx| {
                        let setting = match value {
                            None => kith_protocol::owner::ProjectSandboxSetting::Inherit,
                            Some(true) => kith_protocol::owner::ProjectSandboxSetting::On,
                            Some(false) => kith_protocol::owner::ProjectSandboxSetting::Off,
                        };
                        if this
                            .cmd_tx
                            .unbounded_send(UiCmd::SetProjectUseGlobal { project: id.clone(), setting })
                            .is_err()
                        {
                            this.link = t("settings-link-closed").to_string();
                            cx.notify();
                        }
                    }),
                )
            })
            .collect();
        rows.push(settings_row(
            theme,
            t("settings-memory-use-global"),
            None,
            settings_choice_button("setting-project-use-global", status_label(project.use_global_memory), use_choices),
        ));
        let mut cards = vec![settings_card(theme, kit, t("settings-tab-projects"), rows)];
        cards.extend(self.memory_cards(Some(project_id.clone()), theme, kit, cx));
        cards.extend(self.plugin_cards(Some(project_id.clone()), theme, kit, cx));
        cards.push(self.skill_card(session_here.is_some(), theme, kit));
        #[cfg(feature = "gpui")]
        if self.server.remote {
            cards.insert(0, self.folder_panel(&page.picker, cx));
        }
        cards
    }

    fn skill_card(&self, session_here: bool, theme: &Theme, kit: &KithTokens) -> AnyElement {
        let mut rows = Vec::new();
        if !session_here {
            rows.push(
                div()
                    .py(px(tokens::SETTINGS_ROW_PAD_Y))
                    .text_ui()
                    .text_color(theme.muted_foreground)
                    .child(t("settings-skills-open-session"))
                    .into_any_element(),
            );
        } else if self.extensions.skills.is_empty() {
            rows.push(
                div()
                    .py(px(tokens::SETTINGS_ROW_PAD_Y))
                    .text_ui()
                    .text_color(theme.muted_foreground)
                    .child(t("settings-skills-empty"))
                    .into_any_element(),
            );
        } else {
            for skill in &self.extensions.skills {
                let scope = match skill.scope {
                    kith_protocol::extensions::ExtensionScope::Global => t("settings-skill-scope-global"),
                    kith_protocol::extensions::ExtensionScope::Project => t("settings-skill-scope-project"),
                };
                let mut description = String::new();
                if !skill.description.is_empty() {
                    description.push_str(&skill.description);
                    description.push_str(" · ");
                }
                description.push_str(&skill.source);
                rows.push(settings_row(
                    theme,
                    SharedString::from(skill.name.clone()),
                    Some(format!("{scope} · {description}").into()),
                    div().into_any_element(),
                ));
            }
        }
        settings_card(theme, kit, t("settings-skills"), rows)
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

pub(super) fn pill(button: Button) -> Button {
    button
        .small()
        .h(px(tokens::SETTINGS_CONTROL_HEIGHT))
        .px(px(tokens::SPACE_3 + tokens::SPACE_0_5))
        .rounded(px(tokens::RADIUS_PILL))
}

pub(super) fn settings_choice_button(
    id: impl Into<ElementId>,
    current: impl Into<SharedString>,
    choices: Vec<SettingsChoice>,
) -> AnyElement {
    Button::new(id)
        .outline()
        .h(px(tokens::SETTINGS_CONTROL_HEIGHT))
        .pl(px(tokens::SPACE_3))
        .pr(px(tokens::SPACE_2))
        .gap(px(tokens::SPACE_1_5))
        .rounded(px(tokens::RADIUS_PILL))
        .child(h_flex().items_center().gap(px(tokens::SPACE_1)).text_ui_small().child(current.into()))
        .child(Icon::new(IconName::ChevronDown).size(px(tokens::ICON_SIZE_SMALL)))
        .dropdown_menu(move |menu, _, _| {
            let mut menu = menu;
            for (label, selected, handler) in &choices {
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

pub(super) fn settings_card_with_header(
    theme: &Theme,
    kit: &KithTokens,
    title: SharedString,
    header_action: Option<AnyElement>,
    rows: Vec<AnyElement>,
) -> AnyElement {
    let mut card = v_flex()
        .w_full()
        .max_w(px(tokens::SETTINGS_CARD_WIDTH))
        .bg(kit.layer_01)
        .rounded(px(tokens::SETTINGS_CARD_RADIUS))
        .border_1()
        .border_color(kit.border_muted)
        .overflow_hidden()
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(tokens::SPACE_3))
                .px(px(tokens::SETTINGS_CARD_PAD_X))
                .py(px(tokens::SPACE_3))
                .border_b_1()
                .border_color(kit.border_muted)
                .child(
                    div()
                        .text_ui_small()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.muted_foreground)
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

pub(super) fn settings_row(
    theme: &Theme,
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    control: AnyElement,
) -> AnyElement {
    let faint = theme.kit().text_faint;
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(tokens::SPACE_4))
        .py(px(tokens::SETTINGS_ROW_PAD_Y))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(tokens::SPACE_0_5))
                .child(div().text_ui_medium().child(title.into()))
                .when_some(description, |column, description| {
                    column.child(div().text_caption().text_color(faint).child(description))
                }),
        )
        .child(div().flex_none().child(control))
        .into_any_element()
}

fn accent_key(accent: AccentColor) -> &'static str {
    match accent {
        AccentColor::Ink => "settings-accent-ink",
        AccentColor::Vermilion => "settings-accent-vermilion",
        AccentColor::Slate => "settings-accent-slate",
        AccentColor::Sage => "settings-accent-sage",
    }
}

fn tab_label(tab: SettingsTab) -> SharedString {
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

fn status_label(value: Option<bool>) -> SharedString {
    match value {
        Some(true) => t("settings-plugin-on"),
        Some(false) => t("settings-plugin-off"),
        None => t("settings-plugin-inherit"),
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::{SETTINGS_TABS, SettingsTab, tokens};
    use crate::app::AppView;
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, ScrollDelta, TestAppContext, point, px};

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
            app.update(cx, |view, cx| view.show_settings(window, cx));
            window.render_frame(cx);
            assert_eq!(app.read(cx).owner_config.accent_color, AccentColor::Ink);
            for (accent, light_primary) in [
                (AccentColor::Vermilion, "#c45134"),
                (AccentColor::Slate, "#3d5a80"),
                (AccentColor::Sage, "#386654"),
                (AccentColor::Ink, "#1c1b1a"),
            ] {
                window.click(("accent-choice", accent as usize), cx);
                window.render_frame(cx);
                assert_eq!(app.read(cx).owner_config.accent_color, accent);
                assert!(app.read(cx).settings.is_some());
                if !Theme::global(cx).is_dark() {
                    assert_eq!(Theme::global(cx).primary, try_parse_color(light_primary).unwrap());
                }
                let saved = std::iter::from_fn(|| commands.try_recv().ok()).find_map(|cmd| match cmd {
                    UiCmd::SaveConfig { config, dismiss: false } => Some(config.accent_color),
                    _ => None,
                });
                assert_eq!(saved, Some(accent));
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
            app.update(cx, |view, cx| view.show_settings(window, cx));
            window.render_frame(cx);
            assert_eq!(app.read(cx).owner_config.app_icon, AppIcon::Flying);
            for icon in [AppIcon::Perched, AppIcon::Flying] {
                window.click(("icon-choice", icon as usize), cx);
                window.render_frame(cx);
                assert_eq!(app.read(cx).owner_config.app_icon, icon);
                assert!(app.read(cx).settings.is_some());
                let saved = std::iter::from_fn(|| commands.try_recv().ok()).find_map(|cmd| match cmd {
                    UiCmd::SaveConfig { config, dismiss: false } => Some(config.app_icon),
                    _ => None,
                });
                assert_eq!(saved, Some(icon));
            }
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
    fn settings_modal_stays_centered_and_closes_from_the_main_window(cx: &mut TestAppContext) {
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
            app.update(cx, |view, cx| view.show_settings(window, cx));
            window.render_frame(cx);

            let layer = window.find("settings-layer").bounds();
            let modal = window.find("modal-focus-trap").bounds();
            assert!((f32::from(modal.center().x) - f32::from(layer.center().x)).abs() <= 1.);
            assert!((f32::from(modal.center().y) - f32::from(layer.center().y)).abs() <= 1.);
            assert!(f32::from(modal.size.width) <= tokens::SETTINGS_MODAL_WIDTH);
            assert!(f32::from(modal.size.height) <= tokens::SETTINGS_MODAL_MAX_HEIGHT);
            assert!(window.try_find("navigation-bar").is_some());

            window.click("settings-title", cx);
            window.render_frame(cx);
            assert!(app.read(cx).settings.is_some());
            let title_top = window.find("settings-title").bounds().top();
            let before = window.find("settings-content").bounds().top();
            window.scroll("settings-content", ScrollDelta::Pixels(point(px(0.), px(-160.))), cx);
            window.render_frame(cx);
            assert_eq!(window.find("settings-title").bounds().top(), title_top);
            assert!(window.find("settings-content").bounds().top() < before);
            window.click(("settings-nav", SettingsTab::Model as usize), cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).settings.as_ref().map(|page| page.tab), Some(SettingsTab::Model));
            window.click(("settings-nav", SettingsTab::Usage as usize), cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).settings.as_ref().map(|page| page.tab), Some(SettingsTab::Usage));

            window.click_at("settings-backdrop", point(px(8.), px(8.)), cx);
            window.render_frame(cx);
            assert!(app.read(cx).settings.is_none());
            assert!(window.try_find("modal-focus-trap").is_none());
            assert!(window.try_find("navigation-bar").is_some());

            app.update(cx, |view, cx| view.show_settings(window, cx));
            window.render_frame(cx);
            window.click("settings-close-modal", cx);
            window.render_frame(cx);
            assert!(app.read(cx).settings.is_none());

            app.update(cx, |view, cx| view.show_settings(window, cx));
            window.render_frame(cx);
            window.press("escape", cx);
            window.render_frame(cx);
            assert!(app.read(cx).settings.is_none());
        });
    }
}
