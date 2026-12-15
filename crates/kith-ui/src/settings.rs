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
use kith_protocol::owner::{AppIcon, ConversationWidth, DisplayPrefs, PreviewLayout, SandboxNetwork};
use kith_protocol::permission::{PermissionMode, RuleScope};
use kith_protocol::provider::SaveProviderRequest;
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
    model: Entity<InputState>,
    classifier_model: Entity<InputState>,
    mode: PermissionMode,
    pub(super) provider: String,
    pub(super) provider_model: Entity<InputState>,
    editing: Option<(String, String, Entity<InputState>, Entity<InputState>)>,
    pub(super) api_key: Entity<InputState>,
    pub(super) provider_message: Option<String>,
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

fn provider_request(
    settings: &kith_protocol::provider::ProviderSettings,
    provider: &str,
    model: &str,
    api_key: &str,
) -> Result<SaveProviderRequest, String> {
    let Some(option) = settings.providers.iter().find(|option| option.id == provider) else {
        return Err(t("settings-provider-invalid").to_string());
    };
    if !kith_protocol::provider::is_valid_model_id(model) {
        return Err(t("settings-provider-invalid-model").to_string());
    }
    let api_key = api_key.trim();
    if option.plan_account.is_none() && !option.has_key && api_key.is_empty() {
        return Err(t("settings-provider-key-required").to_string());
    }
    Ok(SaveProviderRequest {
        provider: provider.to_string(),
        model: model.to_string(),
        api_key: (!api_key.is_empty()).then(|| api_key.to_string()),
    })
}

fn usage_line(scope: &str, summary: &UsageSummary) -> gpui_kit::SharedString {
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
    fn save_provider_settings(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &self.settings else { return };
        let model = page.provider_model.read(cx).value().to_string();
        let api_key = if self.providers.providers.iter().any(|p| p.id == page.provider && p.plan_account.is_some()) {
            String::new()
        } else {
            page.api_key.read(cx).value().trim().to_owned()
        };
        match provider_request(&self.providers, &page.provider, &model, &api_key) {
            Ok(request) => {
                if self.cmd_tx.unbounded_send(UiCmd::SaveProvider(request)).is_err()
                    && let Some(page) = &mut self.settings
                {
                    page.provider_message = Some(t("settings-link-closed").to_string());
                }
            }
            Err(message) => {
                if let Some(page) = &mut self.settings {
                    page.provider_message = Some(message);
                }
            }
        }
        cx.notify();
    }

    fn test_provider_settings(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &self.settings else { return };
        let model = page.provider_model.read(cx).value().to_string();
        let api_key = page.api_key.read(cx).value().trim().to_owned();
        match provider_request(&self.providers, &page.provider, &model, &api_key) {
            Ok(request) => {
                if self.cmd_tx.unbounded_send(UiCmd::TestProvider(request)).is_err()
                    && let Some(page) = &mut self.settings
                {
                    page.provider_message = Some(t("settings-link-closed").to_string());
                } else if let Some(page) = &mut self.settings {
                    page.provider_message = Some(t("settings-provider-testing").to_string());
                }
            }
            Err(message) => {
                if let Some(page) = &mut self.settings {
                    page.provider_message = Some(message);
                }
            }
        }
        cx.notify();
    }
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
        let model = self.owner_config.model.default.clone().unwrap_or_default();
        let model = cx.new(|cx| InputState::new(window, cx).placeholder("provider/model").default_value(model));
        let classifier = self.owner_config.model.classifier_model.clone().unwrap_or_default();
        let classifier_model =
            cx.new(|cx| InputState::new(window, cx).placeholder("provider/model").default_value(classifier));
        let mode = self.owner_config.permissions.mode;
        let selected = self
            .providers
            .providers
            .iter()
            .find(|provider| provider.selected)
            .or_else(|| self.providers.providers.first());
        let provider = selected.map(|provider| provider.id.clone()).unwrap_or_default();
        let needs_models = selected.is_some_and(|provider| provider.kind == "aggregator" && provider.models.is_empty());
        let provider_model = selected.map(|provider| provider.current_model.clone()).unwrap_or_default();
        let provider_model =
            cx.new(|cx| InputState::new(window, cx).placeholder("model").default_value(provider_model));
        let api_key = cx.new(|cx| InputState::new(window, cx).placeholder(t("settings-api-key-placeholder")));
        let device_label = cx.new(|cx| InputState::new(window, cx).placeholder(t("settings-device-label-placeholder")));
        self.session_actions = None;
        let current = self.current_session().map(|session| session.project_id.clone());
        let project_id = settings_project(&self.projects, None, current.as_ref());
        self.settings = Some(SettingsPage {
            #[cfg(feature = "gpui")]
            connection: super::connection::ConnectionForm::new(&self.server, window, cx),
            #[cfg(feature = "gpui")]
            picker: super::remote_files::FolderPicker::new(window, cx),
            tab: SettingsTab::General,
            project_id,
            model,
            classifier_model,
            mode,
            provider,
            provider_model,
            editing: None,
            api_key,
            provider_message: None,
            device_label,
            device_message: None,
            error: None,
            sandbox_enabled: self.owner_config.sandbox.enabled,
            sandbox_network: self.owner_config.sandbox.network,
        });
        let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshRules);
        if needs_models && let Some(page) = &self.settings {
            let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshProviderModels(page.provider.clone()));
        }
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
        let input = page.model.read(cx).value();
        let spec: &str = input.as_ref();
        let classifier_input = page.classifier_model.read(cx).value();
        let classifier: &str = classifier_input.as_ref();
        if [spec, classifier].into_iter().any(|value| {
            !value.is_empty()
                && !value.split_once('/').is_some_and(|(p, m)| {
                    !p.is_empty() && !p.contains(char::is_whitespace) && kith_protocol::provider::is_valid_model_id(m)
                })
        }) {
            page.error = Some(t("settings-invalid-model").to_string());
        } else {
            let mut config = updated_config(
                self.owner_config.clone(),
                (!spec.is_empty()).then(|| spec.to_owned()),
                page.mode,
                page.sandbox_enabled,
                page.sandbox_network,
            );
            config.model.classifier_model = (!classifier.is_empty()).then(|| classifier.to_owned());
            if self.cmd_tx.unbounded_send(UiCmd::SaveConfig { config: Box::new(config), dismiss: true }).is_err() {
                page.error = Some(t("settings-link-closed").to_string());
            }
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
        let narrow = width < tokens::SETTINGS_NARROW_BREAKPOINT;
        let mut card = div()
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
            .child(self.render_settings(page, window, cx));
        if !narrow {
            card = card.child(
                Button::new("settings-close-modal")
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .tooltip(t("settings-close"))
                    .absolute()
                    .top(px(tokens::SPACE_2))
                    .right(px(tokens::SPACE_3))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings = None;
                        cx.notify();
                    })),
            );
        }
        let card = card.focus_trap("modal-focus-trap", &self.settings_focus);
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
            .w_full()
            .max_w(px(tokens::SETTINGS_PAGE_MAX_WIDTH + 2. * tokens::SETTINGS_CONTENT_INSET))
            .mx_auto()
            .px(px(tokens::SETTINGS_CONTENT_INSET))
            .py(px(tokens::SPACE_6))
            .gap(px(tokens::SPACE_4))
            .child(div().id("settings-title").test_support().text_heading_1().child(title.clone()));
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
                        .border_b_1()
                        .border_color(theme.border)
                        .child(
                            Button::new("settings-back")
                                .ghost()
                                .h(px(tokens::SIDEBAR_ROW_HEIGHT))
                                .w(px(tokens::SIDEBAR_ROW_HEIGHT))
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
                                        .size(px(tokens::ICON_SIZE_SMALL + 2.))
                                        .text_color(theme.muted_foreground),
                                )
                                .child(div().text_heading_1().child(t("sidebar-settings"))),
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
                                    h_flex()
                                        .id(("settings-nav", tab as usize))
                                        .test_support()
                                        .h(px(tokens::SIDEBAR_ROW_HEIGHT))
                                        .w_full()
                                        .items_center()
                                        .rounded(px(tokens::RADIUS_MD))
                                        .px(px(tokens::SPACE_2))
                                        .cursor_pointer()
                                        .text_ui()
                                        .when(page.tab == tab, |row| row.bg(theme.sidebar_accent))
                                        .when(page.tab != tab, |row| {
                                            row.hover(|this| this.bg(theme.sidebar_accent.opacity(0.7)))
                                        })
                                        .child(t(key))
                                        .on_click(cx.listener(move |this, _, _, cx| this.select_settings_tab(tab, cx)))
                                        .into_any_element()
                                })),
                        ),
                )
                .child(div().flex_1().min_h_0().h_full().overflow_y_scrollbar().id("settings-scroll").child(content))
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
            SettingsTab::Model => self.model_cards(page, theme, kit, cx),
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
                    Button::new("logout")
                        .small()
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

    fn model_cards(
        &self,
        page: &SettingsPage,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let selected = self.providers.providers.iter().find(|option| option.id == page.provider);
        let provider_label = selected.map(|option| provider_name(&option.id)).unwrap_or_else(|| "—".into());
        let providers = self
            .providers
            .providers
            .iter()
            .map(|option| {
                let id = option.id.clone();
                let model = option.current_model.clone();
                let needs_models = option.kind == "aggregator" && option.models.is_empty();
                let key_status = if option.plan_account.is_some() {
                    t("plan-using")
                } else if option.has_key {
                    t("settings-provider-key-set")
                } else {
                    t("settings-provider-no-key")
                };
                let selected = page.provider == option.id;
                choice(
                    SharedString::from(format!("{} · {key_status}", provider_name(&option.id))),
                    selected,
                    cx.listener(move |this, _, window, cx| {
                        if let Some(page) = &mut this.settings {
                            page.provider = id.clone();
                            page.editing = None;
                            page.provider_model.update(cx, |state, cx| state.set_value(model.clone(), window, cx));
                        }
                        if needs_models {
                            let _ = this.cmd_tx.unbounded_send(UiCmd::RefreshProviderModels(id.clone()));
                        }
                        cx.notify();
                    }),
                )
            })
            .collect();
        let mut model_choices = Vec::new();
        let mut model_label = t("settings-model-picker");
        if let Some(option) = selected {
            let provider = option.id.clone();
            for (index, item) in option.models.iter().enumerate() {
                if !self.owner_config.model.enabled(&provider, &item.id, option.kind != "aggregator") {
                    continue;
                }
                let id = item.id.clone();
                let label: SharedString = item.display_name.as_ref().unwrap_or(&item.id).clone().into();
                if item.id == option.current_model {
                    model_label = label.clone();
                }
                model_choices.push(choice(
                    label,
                    item.id == option.current_model,
                    cx.listener(move |this, _, window, cx| {
                        if let Some(page) = &mut this.settings {
                            page.provider_model.update(cx, |state, cx| state.set_value(id.clone(), window, cx));
                        }
                        cx.notify();
                    }),
                ));
                let _ = index;
            }
        }
        let provider_controls = h_flex().gap(px(tokens::SPACE_2)).items_center().when(
            selected.is_some_and(|option| option.kind == "aggregator" || option.plan_account.is_some()),
            |row| {
                row.child(Button::new("refresh-provider-models").small().label(t("settings-model-refresh")).on_click(
                    cx.listener(|this, _, _, cx| {
                        if let Some(page) = &this.settings {
                            let id = page.provider.clone();
                            let _ = this.cmd_tx.unbounded_send(UiCmd::RefreshProviderModels(id));
                        }
                        cx.notify();
                    }),
                ))
            },
        );
        let mut provider_rows = vec![
            settings_row(
                theme,
                t("settings-provider-current"),
                None,
                settings_choice_button("setting-provider", provider_label, providers),
            ),
            settings_row(
                theme,
                t("settings-provider-model"),
                None,
                h_flex()
                    .gap(px(tokens::SPACE_1))
                    .items_center()
                    .child(settings_choice_button("setting-model", model_label, model_choices))
                    .child(provider_controls)
                    .into_any_element(),
            ),
            settings_row(
                theme,
                t("settings-model-id"),
                Some(t("settings-model-id-hint")),
                Input::new(&page.provider_model).w(px(tokens::SETTINGS_CONTROL_WIDTH)).into_any_element(),
            ),
        ];
        let account = selected.and_then(|option| option.plan_account.clone());
        if account.is_none() {
            provider_rows.push(settings_row(
                theme,
                t("settings-api-key"),
                Some(t("settings-api-key-placeholder")),
                Input::new(&page.api_key).w(px(tokens::SETTINGS_CONTROL_WIDTH)).into_any_element(),
            ));
        }
        provider_rows.push(
            h_flex()
                .w_full()
                .items_center()
                .justify_end()
                .gap(px(tokens::SPACE_2))
                .py(px(tokens::SETTINGS_ROW_PAD_Y))
                .when(account.is_none(), |row| {
                    row.child(
                        Button::new("test-provider")
                            .small()
                            .label(t("settings-provider-test"))
                            .on_click(cx.listener(|this, _, _, cx| this.test_provider_settings(cx))),
                    )
                })
                .child(
                    Button::new("save-provider")
                        .small()
                        .primary()
                        .label(t("settings-provider-save"))
                        .on_click(cx.listener(|this, _, _, cx| this.save_provider_settings(cx))),
                )
                .into_any_element(),
        );
        if let Some(message) = page.provider_message.as_ref() {
            provider_rows.push(
                div()
                    .py(px(tokens::SPACE_2))
                    .text_ui_small()
                    .text_color(theme.muted_foreground)
                    .child(message.clone())
                    .into_any_element(),
            );
        }
        let mut cards = vec![settings_card(theme, kit, t("settings-provider"), provider_rows)];
        if page.provider == "openai" {
            let mut rows = Vec::new();
            if let Some(email) = account.as_ref() {
                rows.push(settings_row(
                    theme,
                    "ChatGPT",
                    Some(SharedString::from(format!("{email} · {}", t("plan-active")))),
                    div().into_any_element(),
                ));
            } else {
                rows.push(settings_row(theme, "ChatGPT", Some(t("plan-use-cli")), div().into_any_element()));
            }
            #[cfg(not(target_family = "wasm"))]
            {
                let login = account.is_none();
                let label = if login { t("plan-login") } else { t("plan-logout") };
                let mut actions = h_flex().gap(px(tokens::SPACE_2)).child(
                    Button::new("chatgpt").small().label(label).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(page) = &mut this.settings {
                            page.provider_message = Some(t("plan-wait").to_string());
                        }
                        let _ = this.cmd_tx.unbounded_send(UiCmd::ChatGpt(login));
                        cx.notify();
                    })),
                );
                if account.is_some() {
                    actions = actions.child(
                        Button::new("settings-plan-usage").small().label(t("plan-usage")).on_click(|_, _, _| {
                            let _ = open::that("https://chatgpt.com/#settings/Usage");
                        }),
                    );
                }
                rows.push(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap(px(tokens::SPACE_2))
                        .py(px(tokens::SETTINGS_ROW_PAD_Y))
                        .child(actions)
                        .into_any_element(),
                );
            }
            #[cfg(target_family = "wasm")]
            if account.is_some() {
                rows.push(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .py(px(tokens::SETTINGS_ROW_PAD_Y))
                        .child(Button::new("chatgpt").small().label(t("plan-logout")).on_click(cx.listener(
                            |this, _, _, cx| {
                                if let Some(page) = &mut this.settings {
                                    page.provider_message = Some(t("plan-wait").to_string());
                                }
                                let _ = this.cmd_tx.unbounded_send(UiCmd::ChatGpt(false));
                                cx.notify();
                            },
                        )))
                        .into_any_element(),
                );
            }
            cards.push(settings_card(theme, kit, "ChatGPT".into(), rows));
        }
        cards.push(settings_card(
            theme,
            kit,
            t("settings-new"),
            vec![
                settings_row(
                    theme,
                    t("settings-default-model"),
                    Some(t("settings-model-hint")),
                    Input::new(&page.model).w(px(tokens::SETTINGS_CONTROL_WIDTH)).into_any_element(),
                ),
                settings_row(
                    theme,
                    t("settings-classifier-model"),
                    Some(t("settings-classifier-hint")),
                    Input::new(&page.classifier_model).w(px(tokens::SETTINGS_CONTROL_WIDTH)).into_any_element(),
                ),
            ],
        ));
        cards.push(settings_card(
            theme,
            kit,
            t("settings-usage"),
            vec![
                settings_row(
                    theme,
                    t("cli-usage-session"),
                    Some(usage_line(t("cli-usage-session").as_str(), &self.current_usage)),
                    div().into_any_element(),
                ),
                settings_row(
                    theme,
                    t("cli-usage-project"),
                    Some(usage_line(t("cli-usage-project").as_str(), &self.current_project_usage)),
                    div().into_any_element(),
                ),
            ],
        ));
        if let Some(option) = selected {
            let mut rows = Vec::new();
            let provider = option.id.clone();
            for (index, item) in option.models.iter().enumerate() {
                let id = item.id.clone();
                let enabled = self.owner_config.model.enabled(&provider, &id, option.kind != "aggregator");
                let key = (provider.clone(), id.clone());
                let overridden = self
                    .owner_config
                    .model
                    .overrides
                    .get(&key.0)
                    .and_then(|models| models.get(&key.1))
                    .and_then(|model| model.reasoning.as_ref());
                let reasoning_label = match overridden {
                    None => t("model-auto"),
                    Some(kith_protocol::reasoning::ReasoningOverride::Enabled(false)) => t("model-off"),
                    Some(_) => t("model-on"),
                };
                let reasoning_choices = vec![
                    choice(
                        t("model-auto"),
                        overridden.is_none(),
                        cx.listener({
                            let provider = key.0.clone();
                            let model = key.1.clone();
                            move |this, _, _, cx| {
                                this.owner_config.model.options_mut(&provider, &model).reasoning = None;
                                this.save_owner_config(false, cx);
                                cx.notify();
                            }
                        }),
                    ),
                    choice(
                        t("model-on"),
                        matches!(overridden, Some(kith_protocol::reasoning::ReasoningOverride::Enabled(true))),
                        cx.listener({
                            let provider = key.0.clone();
                            let model = key.1.clone();
                            move |this, _, _, cx| {
                                use kith_protocol::reasoning::ReasoningOverride;
                                this.owner_config.model.options_mut(&provider, &model).reasoning =
                                    Some(ReasoningOverride::Enabled(true));
                                this.save_owner_config(false, cx);
                                cx.notify();
                            }
                        }),
                    ),
                    choice(
                        t("model-off"),
                        matches!(overridden, Some(kith_protocol::reasoning::ReasoningOverride::Enabled(false))),
                        cx.listener({
                            let provider = key.0.clone();
                            let model = key.1.clone();
                            move |this, _, _, cx| {
                                use kith_protocol::reasoning::ReasoningOverride;
                                this.owner_config.model.options_mut(&provider, &model).reasoning =
                                    Some(ReasoningOverride::Enabled(false));
                                this.save_owner_config(false, cx);
                                cx.notify();
                            }
                        }),
                    ),
                ];
                let label: SharedString = item.display_name.as_ref().unwrap_or(&item.id).clone().into();
                let description =
                    format!("{} · {}k ctx", item.protocol.as_deref().unwrap_or("chat"), item.context_window / 1000);
                rows.push(settings_row(
                    theme,
                    label,
                    Some(description.into()),
                    h_flex()
                        .gap(px(tokens::SPACE_2))
                        .items_center()
                        .child(settings_switch(("model-enabled", index), enabled, cx, {
                            let provider = provider.clone();
                            let model = id.clone();
                            move |this, value, _, cx| {
                                this.owner_config.model.options_mut(&provider, &model).enabled = Some(value);
                                this.save_owner_config(false, cx);
                                cx.notify();
                            }
                        }))
                        .child(Button::new(("limits", index)).ghost().small().label(t("model-limits")).on_click(
                            cx.listener({
                                let key = (provider.clone(), id.clone());
                                let context = item.context_window.to_string();
                                let output = item.max_output.to_string();
                                move |this, _, window, cx| {
                                    let opts = this
                                        .owner_config
                                        .model
                                        .overrides
                                        .get(&key.0)
                                        .and_then(|models| models.get(&key.1));
                                    let context_input = cx.new(|cx| {
                                        InputState::new(window, cx).placeholder(context.clone()).default_value(
                                            opts.and_then(|o| o.context_window)
                                                .map(|n| n.to_string())
                                                .unwrap_or_default(),
                                        )
                                    });
                                    let output_input = cx.new(|cx| {
                                        InputState::new(window, cx).placeholder(output.clone()).default_value(
                                            opts.and_then(|o| o.max_output).map(|n| n.to_string()).unwrap_or_default(),
                                        )
                                    });
                                    if let Some(page) = &mut this.settings {
                                        page.editing =
                                            Some((key.0.clone(), key.1.clone(), context_input, output_input));
                                    }
                                    cx.notify();
                                }
                            }),
                        ))
                        .child(settings_choice_button(("reasoning", index), reasoning_label, reasoning_choices))
                        .into_any_element(),
                ));
            }
            if !rows.is_empty() {
                cards.push(settings_card(theme, kit, t("settings-model-options"), rows));
            }
        }
        if let Some((provider, model, context, output)) = &page.editing {
            let key = (provider.clone(), model.clone());
            let fast = self
                .owner_config
                .model
                .overrides
                .get(provider)
                .and_then(|items| items.get(model))
                .and_then(|opts| opts.fast);
            let fast_label = match fast {
                None => t("model-auto"),
                Some(true) => t("model-on"),
                Some(false) => t("model-off"),
            };
            let rows = vec![
                settings_row(
                    theme,
                    t("model-context"),
                    None,
                    Input::new(context).w(px(tokens::SETTINGS_CONTROL_WIDTH)).into_any_element(),
                ),
                settings_row(
                    theme,
                    t("model-output"),
                    None,
                    Input::new(output).w(px(tokens::SETTINGS_CONTROL_WIDTH)).into_any_element(),
                ),
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_end()
                    .gap(px(tokens::SPACE_2))
                    .py(px(tokens::SETTINGS_ROW_PAD_Y))
                    .child(
                        Button::new("model-fast").small().label(format!("Fast · {}", t(fast_label.as_ref()))).on_click(
                            cx.listener({
                                let provider = key.0.clone();
                                let model = key.1.clone();
                                move |this, _, _, cx| {
                                    this.owner_config.model.options_mut(&provider, &model).fast = match fast {
                                        None => Some(true),
                                        Some(true) => Some(false),
                                        Some(false) => None,
                                    };
                                    this.save_owner_config(false, cx);
                                    cx.notify();
                                }
                            }),
                        ),
                    )
                    .child(Button::new("apply-model").small().primary().label(t("model-apply")).on_click(cx.listener(
                        |this, _, _, cx| {
                            let Some(page) = &mut this.settings else { return };
                            let Some((provider, model, context, output)) = &page.editing else { return };
                            let parse = |input: &Entity<InputState>| {
                                let value = input.read(cx).value();
                                if value.trim().is_empty() {
                                    Some(None)
                                } else {
                                    value.trim().parse::<u32>().ok().filter(|n| *n > 0).map(Some)
                                }
                            };
                            if let (Some(context_window), Some(max_output)) = (parse(context), parse(output)) {
                                let opts = this.owner_config.model.options_mut(provider, model);
                                opts.context_window = context_window;
                                opts.max_output = max_output;
                                page.editing = None;
                                this.save_owner_config(false, cx);
                            } else {
                                page.provider_message = Some(t("model-invalid-limit").to_string());
                            }
                            cx.notify();
                        },
                    )))
                    .into_any_element(),
            ];
            cards.push(settings_card(theme, kit, t("model-limits"), rows));
        }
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
                    Button::new("save-settings")
                        .small()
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
                Button::new(("delete-rule", index))
                    .ghost()
                    .small()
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
                        .child(Button::new(("memory-save", index)).small().primary().label(t("memory-save")).on_click(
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
                        .child(Button::new(("memory-cancel", index)).small().label(t("memory-cancel")).on_click(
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
                            Button::new(("memory-confirm", index))
                                .small()
                                .primary()
                                .label(t("memory-confirm"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if this.cmd_tx.unbounded_send(UiCmd::ConfirmMemory(confirm_id.clone())).is_err() {
                                        this.memory_error = Some(t("settings-link-closed").to_string());
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(Button::new(("memory-edit", index)).small().label(t("memory-edit")).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.editing_memory = Some(edit_id.clone());
                                this.memory_edit.update(cx, |state, cx| {
                                    state.set_value(edit_content.clone(), window, cx);
                                });
                                cx.notify();
                            }),
                        ))
                        .child(Button::new(("memory-reject", index)).small().label(t("memory-reject")).on_click(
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
                Button::new(("memory-delete", index))
                    .ghost()
                    .small()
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
                    Button::new("create-device")
                        .small()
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
                    Button::new(("revoke-device", index))
                        .ghost()
                        .small()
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

pub(super) fn settings_choice_button(
    id: impl Into<ElementId>,
    current: impl Into<SharedString>,
    choices: Vec<SettingsChoice>,
) -> AnyElement {
    Button::new(id)
        .ghost()
        .h(px(tokens::COMPOSER_TRIGGER_HEIGHT))
        .pl(px(tokens::SPACE_2))
        .pr(px(tokens::SPACE_1 + tokens::SPACE_0_5))
        .gap(px(tokens::SPACE_1))
        .rounded(px(tokens::RADIUS_MD))
        .child(h_flex().items_center().gap(px(tokens::SPACE_1)).text_ui().child(current.into()))
        .child(Icon::new(IconName::ChevronDown).size(px(tokens::SPACE_4)))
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

fn settings_switch(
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
    let mut card = v_flex()
        .w_full()
        .max_w(px(tokens::SETTINGS_CARD_WIDTH))
        .bg(kit.layer_01)
        .rounded(px(tokens::SETTINGS_CARD_RADIUS))
        .border_1()
        .border_color(kit.border_muted)
        .overflow_hidden()
        .child(
            div()
                .px(px(tokens::SETTINGS_CARD_PAD_X))
                .pt(px(tokens::SETTINGS_ROW_PAD_Y))
                .pb(px(tokens::SPACE_3))
                .border_b_1()
                .border_color(theme.border)
                .text_ui_medium()
                .child(title),
        );
    for (index, row) in rows.into_iter().enumerate() {
        card = card.child(
            div()
                .px(px(tokens::SETTINGS_CARD_PAD_X))
                .when(index > 0, |row| row.border_t_1().border_color(theme.border))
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
                .gap(px(tokens::SPACE_1))
                .child(div().text_ui_medium().child(title.into()))
                .when_some(description, |column, description| {
                    column.child(div().text_ui().text_color(theme.muted_foreground).child(description))
                }),
        )
        .child(div().flex_none().child(control))
        .into_any_element()
}

fn tab_label(tab: SettingsTab) -> SharedString {
    SETTINGS_TABS
        .iter()
        .find(|(candidate, _)| *candidate == tab)
        .map(|(_, key)| t(key))
        .unwrap_or_else(|| t("sidebar-settings"))
}

fn provider_name(provider: &str) -> SharedString {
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
            window.click(("settings-nav", SettingsTab::Model as usize), cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).settings.as_ref().map(|page| page.tab), Some(SettingsTab::Model));
            let before = window.find("settings-title").bounds().top();
            window.scroll("settings-title", ScrollDelta::Pixels(point(px(0.), px(-160.))), cx);
            window.render_frame(cx);
            assert!(window.try_find("settings-title").expect("settings title").bounds().top() < before);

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
