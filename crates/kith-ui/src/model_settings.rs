use super::app::AppView;
use super::i18n::{t, t_args};
use super::live::UiCmd;
use super::model_picker::ModelPickerPopover;
use super::provider_icon::provider_icon;
use super::settings::{
    action_button, choice, dropdown_trigger, provider_name, segment_bar, segment_button, settings_card,
    settings_card_with_header, settings_choice_button, settings_detail_row, settings_empty_row, settings_row,
    settings_switch,
};
use crate::theme::{KithTextStyle as _, KithTheme as _, KithTokens, tokens};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Icon, IconName, Theme, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::provider::{
    ProviderModelInfo, ProviderOption, SaveProviderRequest, is_valid_model_id, is_valid_provider_id,
};
use kith_protocol::reasoning::{Capability, Efforts, ModelOptions, Reasoning, ReasoningEffort, ReasoningOverride};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ModelFilter {
    All,
    Enabled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OpenAiAuthTab {
    Plan,
    ApiKey,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ModelView {
    Overview,
    Provider(String),
    AddProvider,
}

pub(super) struct ModelEditorState {
    pub(super) provider: String,
    pub(super) model_id: String,
    context_window: Entity<InputState>,
    max_output: Entity<InputState>,
    protocol: Option<String>,
    custom_reasoning: bool,
    efforts: Vec<ReasoningEffort>,
    effort_default: ReasoningEffort,
    tools: Option<bool>,
    images: Option<bool>,
    fast: Option<bool>,
    error: Option<String>,
}

pub(super) struct ModelSettingsState {
    pub(super) view: ModelView,
    pub(super) message: Option<String>,
    pub(super) message_is_error: bool,
    pub(super) pending_open_provider: Option<String>,
    pub(super) api_key: Entity<InputState>,
    edit_base_url: Entity<InputState>,
    edit_kind: String,
    edit_require_key: bool,
    pub(super) openai_auth: OpenAiAuthTab,
    confirm_delete: bool,
    new_id: Entity<InputState>,
    new_kind: String,
    new_base_url: Entity<InputState>,
    new_require_key: bool,
    new_api_key: Entity<InputState>,
    search: Entity<InputState>,
    filter: ModelFilter,
    adding_model: bool,
    new_model_id: Entity<InputState>,
    pub(super) editing_model: Option<ModelEditorState>,
}

impl ModelSettingsState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<AppView>) -> Self {
        Self {
            view: ModelView::Overview,
            message: None,
            message_is_error: false,
            pending_open_provider: None,
            api_key: cx
                .new(|cx| InputState::new(window, cx).masked(true).placeholder(t("settings-api-key-placeholder"))),
            edit_base_url: cx.new(|cx| InputState::new(window, cx).placeholder("https://api.example.com/v1")),
            edit_kind: "openai_compat".into(),
            edit_require_key: true,
            openai_auth: OpenAiAuthTab::ApiKey,
            confirm_delete: false,
            new_id: cx.new(|cx| InputState::new(window, cx).placeholder(t("settings-provider-id-placeholder"))),
            new_kind: "openai_compat".into(),
            new_base_url: cx.new(|cx| InputState::new(window, cx).placeholder("https://api.example.com/v1")),
            new_require_key: true,
            new_api_key: cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(t("settings-api-key-enter"))),
            search: cx.new(|cx| InputState::new(window, cx).placeholder(t("model-search"))),
            filter: ModelFilter::All,
            adding_model: false,
            new_model_id: cx.new(|cx| InputState::new(window, cx).placeholder(t("settings-model-add-placeholder"))),
            editing_model: None,
        }
    }

    pub(super) fn set_status(&mut self, text: String, is_error: bool) {
        self.message = Some(text);
        self.message_is_error = is_error;
    }

    pub(super) fn clear_status(&mut self) {
        self.message = None;
        self.message_is_error = false;
    }

    pub(super) fn open_provider_detail(
        &mut self,
        option: &ProviderOption,
        window: &mut Window,
        cx: &mut Context<AppView>,
    ) {
        self.view = ModelView::Provider(option.id.clone());
        self.clear_status();
        self.confirm_delete = false;
        self.adding_model = false;
        self.editing_model = None;
        self.filter = ModelFilter::All;
        self.edit_kind = option.kind.clone();
        self.edit_require_key = option.require_api_key;
        self.openai_auth = if option.plan_account.is_some() { OpenAiAuthTab::Plan } else { OpenAiAuthTab::ApiKey };
        self.api_key.update(cx, |s, cx| s.set_value("", window, cx));
        self.edit_base_url.update(cx, |s, cx| s.set_value(option.base_url.clone(), window, cx));
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.new_model_id.update(cx, |s, cx| s.set_value("", window, cx));
    }

    fn open_add_provider(&mut self, window: &mut Window, cx: &mut Context<AppView>) {
        self.view = ModelView::AddProvider;
        self.clear_status();
        self.confirm_delete = false;
        self.editing_model = None;
        self.new_kind = "openai_compat".into();
        self.new_require_key = true;
        self.new_id.update(cx, |s, cx| s.set_value("", window, cx));
        self.new_base_url.update(cx, |s, cx| s.set_value("", window, cx));
        self.new_api_key.update(cx, |s, cx| s.set_value("", window, cx));
    }

    pub(super) fn return_to_overview(&mut self) {
        self.view = ModelView::Overview;
        self.clear_status();
        self.confirm_delete = false;
        self.adding_model = false;
        self.editing_model = None;
    }
}

fn effort_name(effort: ReasoningEffort) -> &'static str {
    match effort {
        ReasoningEffort::None => "none",
        ReasoningEffort::Minimal => "minimal",
        ReasoningEffort::Low => "low",
        ReasoningEffort::Medium => "medium",
        ReasoningEffort::High => "high",
        ReasoningEffort::Xhigh => "xhigh",
        ReasoningEffort::Max => "max",
    }
}

fn kind_label(kind: &str) -> SharedString {
    match kind {
        "anthropic" => t("settings-provider-kind-anthropic"),
        "deepseek" => "DeepSeek".into(),
        "aggregator" => t("settings-provider-kind-aggregator"),
        _ => t("settings-provider-kind-openai"),
    }
}

fn describe_reasoning(reasoning: &Reasoning) -> String {
    match reasoning {
        Reasoning::Toggle { .. } => t("model-cap-supported").to_string(),
        Reasoning::Effort { levels, .. } => {
            let names: Vec<&str> = levels.choices().iter().copied().map(effort_name).collect();
            names.join("/")
        }
    }
}

fn describe_detected_reasoning(cap: &Capability<Reasoning>) -> String {
    match cap {
        Capability::Unknown => t("model-cap-unknown").to_string(),
        Capability::Unsupported { .. } => t("model-cap-unsupported").to_string(),
        Capability::Supported { value, .. } => describe_reasoning(value),
    }
}

fn describe_detected_flag(cap: &Capability<bool>) -> SharedString {
    match cap {
        Capability::Unknown => t("model-cap-unknown"),
        Capability::Unsupported { .. } => t("model-cap-unsupported"),
        Capability::Supported { value: true, .. } => t("model-cap-supported"),
        Capability::Supported { value: false, .. } => t("model-cap-unsupported"),
    }
}

fn flag_choice_label(current: Option<bool>) -> SharedString {
    match current {
        None => t("model-cap-unknown"),
        Some(true) => t("model-cap-supported"),
        Some(false) => t("model-cap-unsupported"),
    }
}

fn readonly_cap_value(label: impl Into<SharedString>, theme: &Theme) -> AnyElement {
    div()
        .h(px(tokens::SETTINGS_CHOICE_HEIGHT))
        .px(px(tokens::SETTINGS_CHOICE_PADDING))
        .flex()
        .items_center()
        .text_ui_small()
        .text_color(theme.muted_foreground)
        .child(label.into())
        .into_any_element()
}

fn protocol_short_label(protocol: &str) -> &str {
    match protocol {
        "chat" => "Chat Completions",
        "messages" => "Messages",
        "responses" => "Responses",
        other => other,
    }
}

fn format_context_window(tokens: u32) -> String {
    if tokens >= 1_000_000 && tokens.is_multiple_of(1_000_000) {
        format!("{}M", tokens / 1_000_000)
    } else {
        format!("{}k", tokens / 1_000)
    }
}

fn format_model_spec_label(providers: &[ProviderOption], spec: &str) -> SharedString {
    if let Some((pid, mid)) = spec.split_once('/') {
        let model_label = providers
            .iter()
            .find(|p| p.id == pid)
            .and_then(|p| p.models.iter().find(|m| m.id == mid))
            .and_then(|m| m.display_name.as_deref())
            .unwrap_or(mid);
        format!("{} / {model_label}", provider_name(pid)).into()
    } else {
        spec.to_string().into()
    }
}

fn provider_status_summary(option: &ProviderOption, enabled_count: usize) -> SharedString {
    let total = option.models.len();
    let count_text = if total > 0 {
        t_args(
            "settings-provider-enabled-count",
            &[("enabled", (enabled_count as i64).into()), ("total", (total as i64).into())],
        )
        .to_string()
    } else {
        String::new()
    };
    let auth = if let Some(email) = option.plan_account.as_deref() {
        t_args("settings-provider-status-plan", &[("account", email.into())]).to_string()
    } else if !option.require_api_key {
        t("settings-provider-status-no-auth").to_string()
    } else if option.has_stored_key {
        t("settings-provider-key-set").to_string()
    } else if option.key_from_env {
        t_args("settings-provider-status-env", &[("env", option.api_key_env.as_str().into())]).to_string()
    } else {
        t("settings-provider-no-key").to_string()
    };
    if count_text.is_empty() { auth.into() } else { format!("{auth} · {count_text}").into() }
}

impl AppView {
    pub(super) fn model_cards(
        &self,
        state: &ModelSettingsState,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        match &state.view {
            ModelView::Overview => self.model_overview_cards(theme, kit, cx),
            ModelView::AddProvider => self.add_provider_cards(state, theme, kit, cx),
            ModelView::Provider(id) => self.provider_detail_cards(state, id, theme, kit, cx),
        }
    }

    pub(super) fn usage_cards(&self, theme: &Theme, kit: &KithTokens) -> Vec<AnyElement> {
        let row = |key, usage| {
            settings_detail_row(
                theme,
                t(key),
                Some(super::settings::usage_line(t(key).as_str(), usage)),
                div().into_any_element(),
            )
        };
        let mut rows = vec![row("cli-usage-session", &self.current_usage)];
        if self.has_project {
            rows.push(row("cli-usage-project", &self.current_project_usage));
        }
        vec![settings_card(theme, kit, t("settings-usage"), rows)]
    }

    fn settings_model_picker(
        &self,
        id: &'static str,
        label: SharedString,
        for_classifier: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current = if for_classifier {
            self.owner_config.model.classifier_model.as_deref()
        } else {
            self.owner_config.model.default.as_deref().or(self.providers.default.as_deref())
        };
        let groups = self.model_picker_groups(current, for_classifier);
        let current_provider = current.and_then(|spec| spec.split_once('/').map(|(provider, _)| provider));
        let view = cx.weak_entity();
        let trigger = dropdown_trigger(id, label, &cx.kit())
            .when_some(current_provider, |btn, pid| btn.icon(provider_icon(pid, tokens::ICON_SIZE_SMALL)));
        ModelPickerPopover::new(id, Anchor::TopRight, trigger, groups, move |chosen, _, cx| {
            let spec = chosen.map(|(provider, model)| format!("{provider}/{model}"));
            let _ = view.update(cx, |view, cx| {
                if for_classifier {
                    view.owner_config.model.classifier_model = spec;
                } else {
                    view.owner_config.model.default = spec;
                }
                view.save_owner_config(false, cx);
                cx.notify();
            });
        })
        .into_any_element()
    }

    fn model_overview_cards(&self, theme: &Theme, kit: &KithTokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let effective_default = self.owner_config.model.default.as_deref().or(self.providers.default.as_deref());
        let default_label = effective_default
            .map(|spec| format_model_spec_label(&self.providers.providers, spec))
            .unwrap_or_else(|| t("settings-model-unconfigured"));
        let classifier_label = self
            .owner_config
            .model
            .classifier_model
            .as_deref()
            .map(|spec| format_model_spec_label(&self.providers.providers, spec))
            .unwrap_or_else(|| t("settings-classifier-follow"));

        let defaults_card = settings_card(
            theme,
            kit,
            t("settings-default-models"),
            vec![
                settings_row(
                    theme,
                    t("settings-default-model"),
                    Some(t("settings-default-model-hint")),
                    self.settings_model_picker("pick-default-model", default_label, false, cx),
                ),
                settings_row(
                    theme,
                    t("settings-classifier-model"),
                    Some(t("settings-classifier-hint")),
                    self.settings_model_picker("pick-classifier-model", classifier_label, true, cx),
                ),
            ],
        );

        let mut provider_rows = Vec::new();
        for (index, option) in self.providers.providers.iter().enumerate() {
            let id = option.id.clone();
            let ready = option.has_key || option.plan_account.is_some();
            let enabled_count = option
                .models
                .iter()
                .filter(|item| self.owner_config.model.enabled(&option.id, &item.id, option.kind != "aggregator"))
                .count();
            let status_text = provider_status_summary(option, enabled_count);
            let dot_color = if ready { kit.status_healthy } else { kit.status_unknown };
            let custom_badge = option.custom.then(|| {
                div()
                    .px(px(tokens::SPACE_2))
                    .py(px(1.))
                    .rounded(px(tokens::BADGE_RADIUS))
                    .bg(kit.layer_02)
                    .text_caption()
                    .text_color(theme.muted_foreground)
                    .child(t("settings-provider-custom-badge"))
            });
            provider_rows.push(
                h_flex()
                    .id(("provider-row", index))
                    .test_support()
                    .w_full()
                    .min_h(px(tokens::SETTINGS_ROW_TALL_HEIGHT))
                    .items_center()
                    .justify_between()
                    .gap(px(tokens::SPACE_3))
                    .py(px(tokens::SETTINGS_ROW_PAD_Y))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let option = this.providers.providers.iter().find(|p| p.id == id).cloned();
                        if let Some(option) = option {
                            let should_refresh =
                                option.supports_discovery && option.models.is_empty() && option.has_key;
                            if let Some(page) = &mut this.settings {
                                page.models.open_provider_detail(&option, window, cx);
                            }
                            if should_refresh {
                                let _ = this.cmd_tx.unbounded_send(UiCmd::RefreshProviderModels(option.id));
                            }
                            cx.notify();
                        }
                    }))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap(px(tokens::SPACE_3))
                            .child(
                                h_flex()
                                    .flex_none()
                                    .size(px(30.))
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(tokens::RADIUS_LG))
                                    .bg(kit.layer_02)
                                    .child(provider_icon(&option.id, 16.).text_color(theme.foreground)),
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
                                            .child(div().text_ui_medium().child(provider_name(&option.id)))
                                            .when_some(custom_badge, |row, badge| row.child(badge)),
                                    )
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap(px(tokens::SPACE_1_5))
                                            .child(
                                                div()
                                                    .size(px(tokens::SIDEBAR_STATUS_DOT))
                                                    .flex_none()
                                                    .rounded_full()
                                                    .bg(dot_color),
                                            )
                                            .child(div().text_caption().text_color(kit.text_faint).child(status_text)),
                                    ),
                            ),
                    )
                    .child(
                        Icon::new(IconName::ChevronRight)
                            .size(px(tokens::ICON_SIZE_SMALL))
                            .text_color(theme.muted_foreground),
                    )
                    .into_any_element(),
            );
        }

        let add_btn = action_button(Button::new("add-custom-provider"))
            .ghost()
            .icon(IconName::Plus)
            .label(t("settings-provider-add"))
            .on_click(cx.listener(|this, _, window, cx| {
                if let Some(page) = &mut this.settings {
                    page.models.open_add_provider(window, cx);
                }
                cx.notify();
            }))
            .into_any_element();

        let providers_card =
            settings_card_with_header(theme, kit, t("settings-provider"), Some(add_btn), provider_rows);
        vec![defaults_card, providers_card]
    }

    fn add_provider_cards(
        &self,
        state: &ModelSettingsState,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let back_bar = h_flex()
            .w_full()
            .max_w(px(tokens::SETTINGS_CARD_WIDTH))
            .items_center()
            .gap(px(tokens::SPACE_2))
            .child(
                action_button(Button::new("models-back-overview"))
                    .ghost()
                    .icon(IconName::ChevronLeft)
                    .label(t("settings-tab-model"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(page) = &mut this.settings {
                            page.models.return_to_overview();
                        }
                        cx.notify();
                    })),
            )
            .child(div().text_ui().text_color(theme.muted_foreground).child("/"))
            .child(div().text_ui_medium().child(t("settings-provider-add")))
            .into_any_element();

        let kinds = ["openai_compat", "anthropic", "aggregator"]
            .into_iter()
            .map(|kind| {
                choice(
                    kind_label(kind),
                    state.new_kind == kind,
                    cx.listener(move |this, _, _, cx| {
                        if let Some(page) = &mut this.settings {
                            page.models.new_kind = kind.into();
                        }
                        cx.notify();
                    }),
                )
            })
            .collect();

        let mut rows = vec![
            settings_row(
                theme,
                t("settings-provider-id"),
                Some(t("settings-provider-id-hint")),
                Input::new(&state.new_id).w(px(tokens::SETTINGS_CONTROL_WIDTH)).into_any_element(),
            ),
            settings_row(
                theme,
                t("settings-provider-kind"),
                None,
                settings_choice_button("new-provider-kind", kind_label(&state.new_kind), kinds, kit),
            ),
            settings_row(
                theme,
                t("settings-provider-base-url"),
                Some(t("settings-provider-base-url-hint")),
                Input::new(&state.new_base_url).w(px(tokens::SETTINGS_CONTROL_WIDTH)).into_any_element(),
            ),
            settings_row(
                theme,
                t("settings-provider-require-key"),
                Some(t("settings-provider-require-key-hint")),
                settings_switch("new-provider-require-key", state.new_require_key, cx, |this, value, _, cx| {
                    if let Some(page) = &mut this.settings {
                        page.models.new_require_key = value;
                    }
                    cx.notify();
                }),
            ),
        ];
        if state.new_require_key {
            rows.push(settings_row(
                theme,
                t("settings-api-key"),
                None,
                Input::new(&state.new_api_key).mask_toggle().w(px(tokens::SETTINGS_CONTROL_WIDTH)).into_any_element(),
            ));
        }
        if let Some(msg) = state.message.as_ref() {
            let color = if state.message_is_error { theme.danger } else { theme.muted_foreground };
            rows.push(
                div().py(px(tokens::SPACE_2)).text_ui_small().text_color(color).child(msg.clone()).into_any_element(),
            );
        }
        rows.push(
            h_flex()
                .w_full()
                .min_h(px(tokens::SETTINGS_ROW_HEIGHT))
                .items_center()
                .justify_end()
                .gap(px(tokens::SPACE_2))
                .py(px(tokens::SETTINGS_ROW_PAD_Y))
                .child(
                    action_button(Button::new("cancel-add-provider"))
                        .ghost()
                        .label(t("session-checkpoint-cancel"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(page) = &mut this.settings {
                                page.models.return_to_overview();
                            }
                            cx.notify();
                        })),
                )
                .child(
                    action_button(Button::new("submit-add-provider"))
                        .primary()
                        .label(t("settings-provider-create"))
                        .on_click(cx.listener(|this, _, _, cx| this.create_custom_provider(cx))),
                )
                .into_any_element(),
        );

        vec![back_bar, settings_card(theme, kit, t("settings-provider-add"), rows)]
    }

    fn create_custom_provider(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &self.settings else { return };
        let id = page.models.new_id.read(cx).value().trim().to_owned();
        let base_url = page.models.new_base_url.read(cx).value().trim().to_owned();
        let kind = page.models.new_kind.clone();
        let require_key = page.models.new_require_key;
        let api_key = page.models.new_api_key.read(cx).value().trim().to_owned();

        if !is_valid_provider_id(&id) {
            if let Some(page) = &mut self.settings {
                page.models.set_status(t("settings-provider-invalid-id").to_string(), true);
            }
            cx.notify();
            return;
        }
        if self.providers.providers.iter().any(|p| p.id == id) {
            if let Some(page) = &mut self.settings {
                page.models.set_status(t("settings-provider-exists").to_string(), true);
            }
            cx.notify();
            return;
        }
        if base_url.is_empty() {
            if let Some(page) = &mut self.settings {
                page.models.set_status(t("settings-provider-url-required").to_string(), true);
            }
            cx.notify();
            return;
        }
        let request = SaveProviderRequest {
            provider: id.clone(),
            kind: Some(kind),
            base_url: Some(base_url),
            require_api_key: Some(require_key),
            api_key: (require_key && !api_key.is_empty()).then_some(api_key),
            set_default: Some(false),
            ..Default::default()
        };
        if let Some(page) = &mut self.settings {
            page.models.pending_open_provider = Some(id);
            page.models.clear_status();
        }
        if self.cmd_tx.unbounded_send(UiCmd::SaveProvider(request)).is_err()
            && let Some(page) = &mut self.settings
        {
            page.models.set_status(t("settings-link-closed").to_string(), true);
        }
        cx.notify();
    }

    fn provider_detail_cards(
        &self,
        state: &ModelSettingsState,
        provider_id: &str,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(option) = self.providers.providers.iter().find(|p| p.id == provider_id) else {
            return self.model_overview_cards(theme, kit, cx);
        };
        let ready = option.has_key || option.plan_account.is_some();
        let dot_color = if ready { kit.status_healthy } else { kit.status_unknown };
        let back_bar = h_flex()
            .w_full()
            .max_w(px(tokens::SETTINGS_CARD_WIDTH))
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .items_center()
                    .gap(px(tokens::SPACE_2))
                    .child(
                        action_button(Button::new("models-back-overview"))
                            .ghost()
                            .icon(IconName::ChevronLeft)
                            .label(t("settings-tab-model"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(page) = &mut this.settings {
                                    page.models.return_to_overview();
                                }
                                cx.notify();
                            })),
                    )
                    .child(div().text_ui().text_color(theme.muted_foreground).child("/"))
                    .child(provider_icon(&option.id, 15.).text_color(theme.foreground))
                    .child(div().text_ui_medium().child(provider_name(&option.id))),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(tokens::SPACE_1 + tokens::SPACE_0_5))
                    .child(div().size(px(tokens::SIDEBAR_STATUS_DOT)).rounded_full().bg(dot_color))
                    .child(div().text_ui_small().text_color(theme.muted_foreground).child(if ready {
                        t("settings-provider-ready")
                    } else {
                        t("settings-provider-no-key")
                    })),
            )
            .into_any_element();

        let auth_card = self.provider_auth_card(state, option, theme, kit, cx);
        let models_card = self.provider_models_card(state, option, theme, kit, cx);
        vec![back_bar, auth_card, models_card]
    }

    fn provider_auth_card(
        &self,
        state: &ModelSettingsState,
        option: &ProviderOption,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut rows = Vec::new();
        let pid = option.id.clone();

        if option.id == "openai" {
            let plan_active = state.openai_auth == OpenAiAuthTab::Plan;
            let auth_toggle = segment_bar(kit)
                .child(segment_button("openai-auth-plan", t("settings-openai-auth-plan"), plan_active, kit).on_click(
                    cx.listener(|this, _, _, cx| {
                        if let Some(page) = &mut this.settings {
                            page.models.openai_auth = OpenAiAuthTab::Plan;
                            page.models.clear_status();
                        }
                        cx.notify();
                    }),
                ))
                .child(segment_button("openai-auth-key", t("settings-api-key"), !plan_active, kit).on_click(
                    cx.listener(|this, _, _, cx| {
                        if let Some(page) = &mut this.settings {
                            page.models.openai_auth = OpenAiAuthTab::ApiKey;
                            page.models.clear_status();
                        }
                        cx.notify();
                    }),
                ))
                .into_any_element();
            rows.push(settings_row(theme, t("settings-provider-auth-mode"), None, auth_toggle));
        }

        if option.id == "openai" && state.openai_auth == OpenAiAuthTab::Plan {
            let account = option.plan_account.as_deref();
            if let Some(email) = account {
                rows.push(settings_detail_row(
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
                    action_button(Button::new("chatgpt")).primary().label(label).on_click(cx.listener(
                        move |this, _, _, cx| {
                            if let Some(page) = &mut this.settings {
                                page.models.set_status(t("plan-wait").to_string(), false);
                            }
                            let _ = this.cmd_tx.unbounded_send(UiCmd::ChatGpt(login));
                            cx.notify();
                        },
                    )),
                );
                if account.is_some() {
                    actions = actions.child(
                        action_button(Button::new("settings-plan-usage"))
                            .icon(IconName::ExternalLink)
                            .label(t("plan-usage"))
                            .on_click(|_, _, _| {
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
                        .child(action_button(Button::new("chatgpt")).label(t("plan-logout")).on_click(cx.listener(
                            |this, _, _, cx| {
                                if let Some(page) = &mut this.settings {
                                    page.models.set_status(t("plan-wait").to_string(), false);
                                }
                                let _ = this.cmd_tx.unbounded_send(UiCmd::ChatGpt(false));
                                cx.notify();
                            },
                        )))
                        .into_any_element(),
                );
            }
        } else {
            if option.id == "openai" && option.plan_account.is_some() {
                rows.push(
                    div()
                        .py(px(tokens::SETTINGS_ROW_PAD_Y))
                        .text_ui()
                        .text_color(theme.muted_foreground)
                        .child(t("settings-openai-signout-first"))
                        .into_any_element(),
                );
            } else {
                if option.editable {
                    let kinds = ["openai_compat", "anthropic", "aggregator"]
                        .into_iter()
                        .map(|kind| {
                            choice(
                                kind_label(kind),
                                state.edit_kind == kind,
                                cx.listener(move |this, _, _, cx| {
                                    if let Some(page) = &mut this.settings {
                                        page.models.edit_kind = kind.into();
                                    }
                                    cx.notify();
                                }),
                            )
                        })
                        .collect();
                    rows.push(settings_row(
                        theme,
                        t("settings-provider-kind"),
                        None,
                        settings_choice_button("edit-provider-kind", kind_label(&state.edit_kind), kinds, kit),
                    ));
                    rows.push(settings_row(
                        theme,
                        t("settings-provider-base-url"),
                        None,
                        Input::new(&state.edit_base_url).w(px(tokens::SETTINGS_CONTROL_WIDTH)).into_any_element(),
                    ));
                    rows.push(settings_row(
                        theme,
                        t("settings-provider-require-key"),
                        Some(t("settings-provider-require-key-hint")),
                        settings_switch(
                            "edit-provider-require-key",
                            state.edit_require_key,
                            cx,
                            |this, value, _, cx| {
                                if let Some(page) = &mut this.settings {
                                    page.models.edit_require_key = value;
                                }
                                cx.notify();
                            },
                        ),
                    ));
                } else if option.custom {
                    rows.push(settings_detail_row(
                        theme,
                        t("settings-provider-base-url"),
                        Some(SharedString::from(format!(
                            "{} · {}",
                            kind_label(&option.kind),
                            t("settings-provider-config-toml")
                        ))),
                        div()
                            .text_code(theme)
                            .text_color(theme.muted_foreground)
                            .child(option.base_url.clone())
                            .into_any_element(),
                    ));
                }

                let show_key = if option.editable { state.edit_require_key } else { option.require_api_key };
                if show_key {
                    let key_input = Input::new(&state.api_key)
                        .mask_toggle()
                        .w(px(tokens::SETTINGS_CONTROL_WIDTH))
                        .into_any_element();
                    if option.has_stored_key && option.key_from_env {
                        rows.push(settings_detail_row(
                            theme,
                            t("settings-api-key"),
                            Some(t_args("settings-provider-key-both", &[("env", option.api_key_env.as_str().into())])),
                            key_input,
                        ));
                    } else if option.has_stored_key {
                        rows.push(settings_detail_row(
                            theme,
                            t("settings-api-key"),
                            Some(t("settings-api-key-placeholder")),
                            key_input,
                        ));
                    } else if option.key_from_env {
                        rows.push(settings_detail_row(
                            theme,
                            t("settings-api-key"),
                            Some(t_args(
                                "settings-provider-status-env",
                                &[("env", option.api_key_env.as_str().into())],
                            )),
                            key_input,
                        ));
                    } else {
                        rows.push(settings_row(
                            theme,
                            t("settings-api-key"),
                            Some(t_args(
                                "settings-provider-key-env-hint",
                                &[("env", option.api_key_env.as_str().into())],
                            )),
                            key_input,
                        ));
                    }
                }

                let mut left_actions = h_flex().gap(px(tokens::SPACE_2)).items_center();
                if option.editable {
                    if state.confirm_delete {
                        let del_id = pid.clone();
                        left_actions = left_actions
                            .child(
                                action_button(Button::new("confirm-delete-provider"))
                                    .danger()
                                    .label(t("settings-provider-delete-confirm"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.cmd_tx.unbounded_send(UiCmd::DeleteProvider(del_id.clone())).is_err()
                                            && let Some(page) = &mut this.settings
                                        {
                                            page.models.set_status(t("settings-link-closed").to_string(), true);
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                action_button(Button::new("cancel-delete-provider"))
                                    .ghost()
                                    .label(t("session-checkpoint-cancel"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(page) = &mut this.settings {
                                            page.models.confirm_delete = false;
                                        }
                                        cx.notify();
                                    })),
                            );
                    } else {
                        left_actions = left_actions.child(
                            action_button(Button::new("delete-provider"))
                                .ghost()
                                .label(t("settings-provider-delete"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(page) = &mut this.settings {
                                        page.models.confirm_delete = true;
                                    }
                                    cx.notify();
                                })),
                        );
                    }
                }

                let mut right_actions = h_flex().gap(px(tokens::SPACE_2)).items_center();
                if show_key && option.has_stored_key {
                    let clear_id = pid.clone();
                    right_actions = right_actions.child(
                        action_button(Button::new("clear-provider-key"))
                            .ghost()
                            .label(t("settings-provider-clear-key"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let req = SaveProviderRequest {
                                    provider: clear_id.clone(),
                                    clear_api_key: true,
                                    set_default: Some(false),
                                    ..Default::default()
                                };
                                if this.cmd_tx.unbounded_send(UiCmd::SaveProvider(req)).is_err()
                                    && let Some(page) = &mut this.settings
                                {
                                    page.models.set_status(t("settings-link-closed").to_string(), true);
                                }
                                cx.notify();
                            })),
                    );
                }
                let test_id = pid.clone();
                let save_id = pid.clone();
                right_actions = right_actions
                    .child(
                        action_button(Button::new("test-provider"))
                            .label(t("settings-provider-test"))
                            .on_click(cx.listener(move |this, _, _, cx| this.test_provider_detail(&test_id, cx))),
                    )
                    .child(
                        action_button(Button::new("save-provider"))
                            .primary()
                            .label(t("settings-provider-save"))
                            .on_click(cx.listener(move |this, _, _, cx| this.save_provider_detail(&save_id, cx))),
                    );

                rows.push(
                    h_flex()
                        .w_full()
                        .min_h(px(tokens::SETTINGS_ROW_HEIGHT))
                        .items_center()
                        .justify_between()
                        .gap(px(tokens::SPACE_2))
                        .py(px(tokens::SETTINGS_ROW_PAD_Y))
                        .child(left_actions)
                        .child(right_actions)
                        .into_any_element(),
                );
            }
        }

        if let Some(msg) = state.message.as_ref() {
            let color = if state.message_is_error { theme.danger } else { theme.muted_foreground };
            rows.push(
                div().py(px(tokens::SPACE_2)).text_ui_small().text_color(color).child(msg.clone()).into_any_element(),
            );
        }

        settings_card(theme, kit, t("settings-provider-connection"), rows)
    }

    fn build_detail_request(&self, provider_id: &str, cx: &Context<Self>) -> Result<SaveProviderRequest, String> {
        let Some(page) = &self.settings else { return Err(t("settings-provider-invalid").to_string()) };
        let Some(option) = self.providers.providers.iter().find(|p| p.id == provider_id) else {
            return Err(t("settings-provider-invalid").to_string());
        };
        let api_key = page.models.api_key.read(cx).value().trim().to_owned();
        let (kind, base_url, require_api_key) = if option.editable {
            let url = page.models.edit_base_url.read(cx).value().trim().to_owned();
            if url.is_empty() {
                return Err(t("settings-provider-url-required").to_string());
            }
            (Some(page.models.edit_kind.clone()), Some(url), Some(page.models.edit_require_key))
        } else {
            (None, None, None)
        };
        Ok(SaveProviderRequest {
            provider: provider_id.to_string(),
            api_key: (!api_key.is_empty()).then_some(api_key),
            kind,
            base_url,
            require_api_key,
            set_default: Some(false),
            ..Default::default()
        })
    }

    fn save_provider_detail(&mut self, provider_id: &str, cx: &mut Context<Self>) {
        match self.build_detail_request(provider_id, cx) {
            Ok(req) => {
                let Some(option) = self.providers.providers.iter().find(|p| p.id == provider_id) else { return };
                let needs_key = req.require_api_key.unwrap_or(option.require_api_key);
                if !option.editable && needs_key && !option.has_key && req.api_key.is_none() {
                    if let Some(page) = &mut self.settings {
                        page.models.set_status(t("settings-provider-key-required").to_string(), true);
                    }
                    cx.notify();
                    return;
                }
                if self.cmd_tx.unbounded_send(UiCmd::SaveProvider(req)).is_err()
                    && let Some(page) = &mut self.settings
                {
                    page.models.set_status(t("settings-link-closed").to_string(), true);
                }
            }
            Err(err) => {
                if let Some(page) = &mut self.settings {
                    page.models.set_status(err, true);
                }
            }
        }
        cx.notify();
    }

    fn test_provider_detail(&mut self, provider_id: &str, cx: &mut Context<Self>) {
        match self.build_detail_request(provider_id, cx) {
            Ok(req) => {
                if let Some(page) = &mut self.settings {
                    page.models.set_status(t("settings-provider-testing").to_string(), false);
                }
                if self.cmd_tx.unbounded_send(UiCmd::TestProvider(req)).is_err()
                    && let Some(page) = &mut self.settings
                {
                    page.models.set_status(t("settings-link-closed").to_string(), true);
                }
            }
            Err(err) => {
                if let Some(page) = &mut self.settings {
                    page.models.set_status(err, true);
                }
            }
        }
        cx.notify();
    }

    fn provider_models_card(
        &self,
        state: &ModelSettingsState,
        option: &ProviderOption,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let provider = option.id.clone();
        let enabled_total = option
            .models
            .iter()
            .filter(|m| self.owner_config.model.enabled(&provider, &m.id, option.kind != "aggregator"))
            .count();
        let title = if option.models.is_empty() {
            t("settings-provider-models")
        } else {
            t_args(
                "settings-provider-models-title",
                &[("enabled", (enabled_total as i64).into()), ("total", (option.models.len() as i64).into())],
            )
        };

        let mut header_actions = h_flex().gap(px(tokens::SPACE_1)).items_center();
        if option.supports_discovery {
            let pid = provider.clone();
            header_actions = header_actions.child(
                action_button(Button::new("refresh-provider-models"))
                    .ghost()
                    .icon(IconName::RefreshCw)
                    .label(t("settings-model-refresh"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.cmd_tx.unbounded_send(UiCmd::RefreshProviderModels(pid.clone()));
                        cx.notify();
                    })),
            );
        }
        if option.plan_account.is_none() {
            header_actions = header_actions.child(
                action_button(Button::new("toggle-add-model"))
                    .ghost()
                    .icon(IconName::Plus)
                    .label(t("settings-model-add"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some(page) = &mut this.settings {
                            page.models.adding_model = !page.models.adding_model;
                            page.models.new_model_id.update(cx, |s, cx| s.set_value("", window, cx));
                        }
                        cx.notify();
                    })),
            );
        }

        let mut rows = Vec::new();
        if state.adding_model {
            let pid = provider.clone();
            rows.push(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(tokens::SPACE_2))
                    .py(px(tokens::SPACE_3))
                    .child(div().flex_1().min_w_0().child(Input::new(&state.new_model_id)))
                    .child(
                        action_button(Button::new("confirm-add-model"))
                            .primary()
                            .label(t("settings-model-add-confirm"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let Some(page) = &mut this.settings else { return };
                                let model_id = page.models.new_model_id.read(cx).value().trim().to_owned();
                                if !is_valid_model_id(&model_id) {
                                    page.models.set_status(t("settings-provider-invalid-model").to_string(), true);
                                    cx.notify();
                                    return;
                                }
                                page.models.adding_model = false;
                                page.models.new_model_id.update(cx, |s, cx| s.set_value("", window, cx));
                                let req = SaveProviderRequest {
                                    provider: pid.clone(),
                                    add_model: Some(model_id),
                                    set_default: Some(false),
                                    ..Default::default()
                                };
                                let _ = this.cmd_tx.unbounded_send(UiCmd::SaveProvider(req));
                                cx.notify();
                            })),
                    )
                    .child(
                        action_button(Button::new("cancel-add-model"))
                            .ghost()
                            .label(t("session-checkpoint-cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(page) = &mut this.settings {
                                    page.models.adding_model = false;
                                }
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );
        }

        if !option.models.is_empty() {
            rows.push(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(tokens::SPACE_2))
                    .py(px(tokens::SPACE_3))
                    .child(div().flex_1().min_w_0().child(Input::new(&state.search)))
                    .child(
                        segment_bar(kit)
                            .child(
                                segment_button(
                                    "filter-models-all",
                                    t("model-filter-all"),
                                    state.filter == ModelFilter::All,
                                    kit,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(page) = &mut this.settings {
                                        page.models.filter = ModelFilter::All;
                                    }
                                    cx.notify();
                                })),
                            )
                            .child(
                                segment_button(
                                    "filter-models-enabled",
                                    t("model-enabled"),
                                    state.filter == ModelFilter::Enabled,
                                    kit,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(page) = &mut this.settings {
                                        page.models.filter = ModelFilter::Enabled;
                                    }
                                    cx.notify();
                                })),
                            ),
                    )
                    .into_any_element(),
            );
        }

        let query = state.search.read(cx).value().trim().to_ascii_lowercase();
        let mut shown = 0usize;
        for (index, item) in option.models.iter().enumerate() {
            let enabled = self.owner_config.model.enabled(&provider, &item.id, option.kind != "aggregator");
            if state.filter == ModelFilter::Enabled && !enabled {
                continue;
            }
            if !query.is_empty() {
                let id_match = item.id.to_ascii_lowercase().contains(&query);
                let name_match = item.display_name.as_deref().is_some_and(|n| n.to_ascii_lowercase().contains(&query));
                if !id_match && !name_match {
                    continue;
                }
            }
            shown += 1;
            let is_editing =
                state.editing_model.as_ref().is_some_and(|ed| ed.provider == provider && ed.model_id == item.id);
            let label: SharedString = item.display_name.as_ref().unwrap_or(&item.id).clone().into();
            let has_thinking = matches!(&item.capabilities.reasoning, Capability::Supported { .. });
            let ctx_text = (item.context_window > 0).then(|| format_context_window(item.context_window));
            let proto_text = item.protocol.as_deref().map(protocol_short_label);
            let model_id = item.id.clone();
            let item_clone = item.clone();
            let custom_badge = item.custom.then(|| {
                div()
                    .flex_none()
                    .px(px(tokens::SPACE_2))
                    .py(px(1.))
                    .rounded(px(tokens::BADGE_RADIUS))
                    .bg(kit.layer_02)
                    .text_caption()
                    .text_color(theme.muted_foreground)
                    .child(t("settings-provider-custom-badge"))
            });

            let mut meta = h_flex().flex_none().items_center().gap(px(tokens::SPACE_2)).mr(px(tokens::SPACE_1));
            if let Some(proto) = proto_text {
                meta = meta.child(
                    div()
                        .px(px(tokens::SPACE_1_5))
                        .py(px(1.))
                        .rounded(px(tokens::BADGE_RADIUS))
                        .bg(kit.layer_02)
                        .text_caption()
                        .text_color(kit.text_faint)
                        .child(proto.to_string()),
                );
            }
            if let Some(ctx_label) = ctx_text {
                let tooltip_text = format!("{}: {ctx_label}", t("model-context"));
                meta = meta.child(
                    h_flex()
                        .id(("model-ctx", index))
                        .items_center()
                        .gap(px(tokens::SPACE_1))
                        .text_caption()
                        .text_color(kit.text_faint)
                        .tooltip(move |window, cx| crate::tooltip::caption_tooltip(tooltip_text.clone(), window, cx))
                        .child(
                            Icon::new(gpui_kit::assets::IconName::Layers)
                                .size(px(tokens::ICON_SIZE_SMALL - 1.))
                                .text_color(kit.text_faint),
                        )
                        .child(ctx_label),
                );
            }
            if has_thinking {
                let thinking_tip = t("model-thinking");
                meta = meta.child(
                    div()
                        .id(("model-thinking", index))
                        .flex()
                        .items_center()
                        .tooltip(move |window, cx| crate::tooltip::caption_tooltip(thinking_tip.clone(), window, cx))
                        .child(
                            Icon::new(gpui_kit::assets::IconName::Brain)
                                .size(px(tokens::ICON_SIZE_SMALL))
                                .text_color(theme.muted_foreground),
                        ),
                );
            }

            let mut row_block = v_flex().w_full().child(
                h_flex()
                    .w_full()
                    .min_h(px(tokens::SETTINGS_ROW_COMPACT_HEIGHT))
                    .items_center()
                    .justify_between()
                    .gap(px(tokens::SPACE_3))
                    .py(px(tokens::SPACE_2))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap(px(tokens::SPACE_2))
                            .child(div().min_w_0().truncate().text_ui_medium().child(label))
                            .when_some(custom_badge, |r, b| r.child(b)),
                    )
                    .child(
                        h_flex()
                            .flex_none()
                            .items_center()
                            .gap(px(tokens::SPACE_2))
                            .child(meta)
                            .child(
                                Button::new(("edit-model", index))
                                    .ghost()
                                    .h(px(tokens::SETTINGS_CONTROL_HEIGHT))
                                    .w(px(tokens::SETTINGS_CONTROL_HEIGHT))
                                    .rounded(px(tokens::RADIUS_PILL))
                                    .toggled(is_editing)
                                    .icon(IconName::Settings)
                                    .tooltip(t("model-configure"))
                                    .on_click(cx.listener({
                                        let provider = provider.clone();
                                        let item = item_clone.clone();
                                        move |this, _, window, cx| {
                                            this.toggle_model_editor(&provider, &item, window, cx);
                                        }
                                    })),
                            )
                            .child(settings_switch(("model-enabled", index), enabled, cx, {
                                let provider = provider.clone();
                                let model_id = model_id.clone();
                                move |this, value, _, cx| {
                                    this.owner_config.model.options_mut(&provider, &model_id).enabled = Some(value);
                                    this.save_owner_config(false, cx);
                                    cx.notify();
                                }
                            })),
                    ),
            );

            if is_editing && let Some(editor) = state.editing_model.as_ref() {
                row_block = row_block.child(self.render_inline_model_editor(editor, option, item, theme, kit, cx));
            }
            rows.push(row_block.into_any_element());
        }

        if shown == 0 {
            let empty_key = if option.models.is_empty() { "settings-models-empty" } else { "model-empty" };
            rows.push(settings_empty_row(theme, t(empty_key)));
        }

        settings_card_with_header(theme, kit, title, Some(header_actions.into_any_element()), rows)
    }

    fn toggle_model_editor(
        &mut self,
        provider: &str,
        item: &ProviderModelInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let already_open = self
            .settings
            .as_ref()
            .and_then(|page| page.models.editing_model.as_ref())
            .is_some_and(|ed| ed.provider == provider && ed.model_id == item.id);
        if already_open {
            if let Some(page) = &mut self.settings {
                page.models.editing_model = None;
            }
            cx.notify();
            return;
        }
        let opts = self
            .owner_config
            .model
            .overrides
            .get(provider)
            .and_then(|models| models.get(&item.id))
            .cloned()
            .unwrap_or_default();
        let default_ctx =
            if item.default_context_window > 0 { item.default_context_window } else { item.context_window };
        let default_out = if item.default_max_output > 0 { item.default_max_output } else { item.max_output };
        let context_window = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(default_ctx.to_string())
                .default_value(opts.context_window.map(|n| n.to_string()).unwrap_or_default())
        });
        let max_output = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(default_out.to_string())
                .default_value(opts.max_output.map(|n| n.to_string()).unwrap_or_default())
        });
        let default_efforts =
            vec![ReasoningEffort::None, ReasoningEffort::Low, ReasoningEffort::Medium, ReasoningEffort::High];
        let detected = &item.detected_capabilities;
        let (custom_reasoning, efforts, effort_default) = if matches!(detected.reasoning, Capability::Unknown) {
            match &opts.reasoning {
                Some(ReasoningOverride::Enabled(true)) => (true, default_efforts, ReasoningEffort::Medium),
                Some(ReasoningOverride::Description(Reasoning::Toggle { default })) => (
                    true,
                    vec![ReasoningEffort::None, ReasoningEffort::High],
                    if *default { ReasoningEffort::High } else { ReasoningEffort::None },
                ),
                Some(ReasoningOverride::Description(Reasoning::Effort { levels, default })) => {
                    let chosen = levels.choices().to_vec();
                    let list = if chosen.is_empty() { default_efforts } else { chosen };
                    let picked = default
                        .filter(|d| list.contains(d))
                        .or_else(|| list.iter().copied().find(|l| *l == ReasoningEffort::Medium))
                        .or_else(|| list.first().copied())
                        .unwrap_or(ReasoningEffort::Medium);
                    (true, list, picked)
                }
                None | Some(ReasoningOverride::Enabled(false)) => (false, default_efforts, ReasoningEffort::Medium),
            }
        } else {
            (false, default_efforts, ReasoningEffort::Medium)
        };
        let editor = ModelEditorState {
            provider: provider.to_string(),
            model_id: item.id.clone(),
            context_window,
            max_output,
            protocol: item.protocol.clone(),
            custom_reasoning,
            efforts,
            effort_default,
            tools: matches!(detected.tools, Capability::Unknown).then_some(opts.tools).flatten(),
            images: matches!(detected.images, Capability::Unknown).then_some(opts.images).flatten(),
            fast: matches!(detected.fast, Capability::Unknown).then_some(opts.fast).flatten(),
            error: None,
        };
        if let Some(page) = &mut self.settings {
            page.models.editing_model = Some(editor);
        }
        cx.notify();
    }

    fn render_inline_model_editor(
        &self,
        editor: &ModelEditorState,
        option: &ProviderOption,
        item: &ProviderModelInfo,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let detected = &item.detected_capabilities;
        let mut panel = v_flex()
            .id("inline-model-editor")
            .test_support()
            .w_full()
            .mb(px(tokens::SPACE_3))
            .p(px(tokens::SPACE_3))
            .rounded(px(tokens::CARD_RADIUS))
            .bg(kit.layer_01)
            .border_1()
            .border_color(kit.border_muted)
            .gap(px(tokens::SPACE_2 + tokens::SPACE_0_5));

        // 1. Context window & max output side by side.
        panel = panel.child(
            h_flex()
                .w_full()
                .gap(px(tokens::SPACE_3))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(tokens::SPACE_1))
                        .child(div().text_ui_small().text_color(theme.muted_foreground).child(t("model-context")))
                        .child(Input::new(&editor.context_window)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(tokens::SPACE_1))
                        .child(div().text_ui_small().text_color(theme.muted_foreground).child(t("model-output")))
                        .child(Input::new(&editor.max_output)),
                ),
        );

        // Optional protocol override for custom / aggregator providers.
        if option.custom || option.kind == "aggregator" {
            let current_proto = editor.protocol.as_deref().unwrap_or("");
            let proto_label = match current_proto {
                "chat" => t("model-protocol-chat"),
                "messages" => t("model-protocol-messages"),
                _ => t("model-protocol-inherit"),
            };
            let proto_choices = vec![
                choice(
                    t("model-protocol-inherit"),
                    current_proto.is_empty(),
                    cx.listener(|this, _, _, cx| {
                        if let Some(ed) = this.settings.as_mut().and_then(|p| p.models.editing_model.as_mut()) {
                            ed.protocol = None;
                        }
                        cx.notify();
                    }),
                ),
                choice(
                    t("model-protocol-chat"),
                    current_proto == "chat",
                    cx.listener(|this, _, _, cx| {
                        if let Some(ed) = this.settings.as_mut().and_then(|p| p.models.editing_model.as_mut()) {
                            ed.protocol = Some("chat".into());
                        }
                        cx.notify();
                    }),
                ),
                choice(
                    t("model-protocol-messages"),
                    current_proto == "messages",
                    cx.listener(|this, _, _, cx| {
                        if let Some(ed) = this.settings.as_mut().and_then(|p| p.models.editing_model.as_mut()) {
                            ed.protocol = Some("messages".into());
                        }
                        cx.notify();
                    }),
                ),
            ];
            panel = panel.child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(div().text_ui_small().text_color(theme.muted_foreground).child(t("model-protocol")))
                    .child(settings_choice_button("editor-model-protocol", proto_label, proto_choices, kit)),
            );
        }

        // 2. Reasoning configuration: read-only when detected, customizable only when unknown.
        let reasoning_unknown = matches!(detected.reasoning, Capability::Unknown);
        let reasoning_control: AnyElement = if reasoning_unknown {
            action_button(Button::new("editor-reasoning-custom"))
                .ghost()
                .h(px(tokens::SETTINGS_CHOICE_HEIGHT))
                .px(px(tokens::SETTINGS_CHOICE_PADDING))
                .bg(kit.layer_02)
                .toggled(editor.custom_reasoning)
                .label(t("model-reasoning-custom"))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(ed) = this.settings.as_mut().and_then(|p| p.models.editing_model.as_mut()) {
                        ed.custom_reasoning = !ed.custom_reasoning;
                    }
                    cx.notify();
                }))
                .into_any_element()
        } else {
            readonly_cap_value(describe_detected_reasoning(&detected.reasoning), theme)
        };

        panel = panel.child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(tokens::SPACE_3))
                .child(div().text_ui_small().text_color(theme.muted_foreground).child(t("model-thinking")))
                .child(reasoning_control),
        );

        if reasoning_unknown && editor.custom_reasoning {
            let mut checks = h_flex().flex_wrap().gap_x(px(tokens::SPACE_4)).gap_y(px(tokens::SPACE_2));
            for level in ReasoningEffort::ALL {
                let active = editor.efforts.contains(&level);
                checks = checks.child(
                    Checkbox::new(("effort-level", level as usize)).checked(active).label(effort_name(level)).on_click(
                        cx.listener(move |this, _, _, cx| {
                            if let Some(ed) = this.settings.as_mut().and_then(|p| p.models.editing_model.as_mut()) {
                                if let Some(pos) = ed.efforts.iter().position(|x| *x == level) {
                                    if ed.efforts.len() > 1 {
                                        ed.efforts.remove(pos);
                                        if ed.effort_default == level {
                                            ed.effort_default = ed
                                                .efforts
                                                .iter()
                                                .copied()
                                                .find(|l| *l == ReasoningEffort::Medium)
                                                .or_else(|| ed.efforts.first().copied())
                                                .unwrap_or(ReasoningEffort::Medium);
                                        }
                                    }
                                } else {
                                    ed.efforts.push(level);
                                    ed.efforts
                                        .sort_by_key(|l| ReasoningEffort::ALL.iter().position(|x| x == l).unwrap_or(0));
                                }
                            }
                            cx.notify();
                        }),
                    ),
                );
            }
            let default_label: SharedString = effort_name(editor.effort_default).into();
            let default_choices: Vec<_> = editor
                .efforts
                .iter()
                .copied()
                .map(|level| {
                    choice(
                        effort_name(level),
                        editor.effort_default == level,
                        cx.listener(move |this, _, _, cx| {
                            if let Some(ed) = this.settings.as_mut().and_then(|p| p.models.editing_model.as_mut()) {
                                ed.effort_default = level;
                            }
                            cx.notify();
                        }),
                    )
                })
                .collect();
            panel = panel
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(tokens::SPACE_1 + tokens::SPACE_0_5))
                        .child(div().text_ui_small().text_color(theme.muted_foreground).child(t("model-effort-levels")))
                        .child(checks),
                )
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            div().text_ui_small().text_color(theme.muted_foreground).child(t("model-effort-default")),
                        )
                        .child(settings_choice_button("editor-effort-default", default_label, default_choices, kit)),
                );
        }

        // 3. Other capabilities: read-only when detected, Supported/Unsupported choices only when unknown.
        let make_flag_control = |id: &'static str,
                                 current: Option<bool>,
                                 detected_cap: &Capability<bool>,
                                 field: u8,
                                 cx: &mut Context<Self>|
         -> AnyElement {
            if !matches!(detected_cap, Capability::Unknown) {
                return readonly_cap_value(describe_detected_flag(detected_cap), theme);
            }
            let choices = [true, false]
                .into_iter()
                .map(|supported| {
                    choice(
                        flag_choice_label(Some(supported)),
                        current == Some(supported),
                        cx.listener(move |this, _, _, cx| {
                            if let Some(ed) = this.settings.as_mut().and_then(|p| p.models.editing_model.as_mut()) {
                                match field {
                                    0 => ed.tools = Some(supported),
                                    1 => ed.images = Some(supported),
                                    _ => ed.fast = Some(supported),
                                }
                            }
                            cx.notify();
                        }),
                    )
                })
                .collect();
            settings_choice_button(id, flag_choice_label(current), choices, kit)
        };
        let tools_control = make_flag_control("editor-cap-tools", editor.tools, &detected.tools, 0, cx);
        let images_control = make_flag_control("editor-cap-images", editor.images, &detected.images, 1, cx);
        let fast_control = make_flag_control("editor-cap-fast", editor.fast, &detected.fast, 2, cx);

        panel = panel
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(div().text_ui_small().text_color(theme.muted_foreground).child(t("model-cap-tools")))
                    .child(tools_control),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(div().text_ui_small().text_color(theme.muted_foreground).child(t("model-cap-images")))
                    .child(images_control),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(div().text_ui_small().text_color(theme.muted_foreground).child(t("model-cap-fast")))
                    .child(fast_control),
            );

        if let Some(err) = editor.error.as_ref() {
            panel = panel.child(div().text_ui_small().text_color(theme.danger).child(err.clone()));
        }

        // 4. Footer actions.
        let mut left = h_flex().gap(px(tokens::SPACE_2)).child(
            action_button(Button::new("reset-model-overrides"))
                .ghost()
                .label(t("model-reset-defaults"))
                .on_click(cx.listener(|this, _, _, cx| this.reset_editing_model(cx))),
        );
        if item.custom {
            let pid = option.id.clone();
            let mid = item.id.clone();
            left = left.child(
                action_button(Button::new("remove-custom-model")).ghost().label(t("settings-model-remove")).on_click(
                    cx.listener(move |this, _, _, cx| {
                        if let Some(page) = &mut this.settings {
                            page.models.editing_model = None;
                        }
                        let req = SaveProviderRequest {
                            provider: pid.clone(),
                            remove_model: Some(mid.clone()),
                            set_default: Some(false),
                            ..Default::default()
                        };
                        let _ = this.cmd_tx.unbounded_send(UiCmd::SaveProvider(req));
                        cx.notify();
                    }),
                ),
            );
        }

        panel = panel.child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .pt(px(tokens::SPACE_2))
                .border_t_1()
                .border_color(kit.border_muted)
                .child(left)
                .child(
                    h_flex()
                        .gap(px(tokens::SPACE_2))
                        .child(
                            action_button(Button::new("cancel-model-edit"))
                                .ghost()
                                .label(t("session-checkpoint-cancel"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(page) = &mut this.settings {
                                        page.models.editing_model = None;
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(
                            action_button(Button::new("apply-model"))
                                .primary()
                                .label(t("model-apply"))
                                .on_click(cx.listener(|this, _, _, cx| this.apply_editing_model(cx))),
                        ),
                ),
        );

        panel.into_any_element()
    }

    fn reset_editing_model(&mut self, cx: &mut Context<Self>) {
        let Some((provider, model_id, clear_protocol)) =
            self.settings.as_ref().and_then(|p| p.models.editing_model.as_ref()).map(|ed| {
                let clear_proto = self
                    .providers
                    .providers
                    .iter()
                    .find(|p| p.id == ed.provider)
                    .is_some_and(|p| p.custom || p.kind == "aggregator");
                (ed.provider.clone(), ed.model_id.clone(), clear_proto)
            })
        else {
            return;
        };
        let keep_enabled = self
            .owner_config
            .model
            .overrides
            .get(&provider)
            .and_then(|models| models.get(&model_id))
            .and_then(|opts| opts.enabled);
        let opts = self.owner_config.model.options_mut(&provider, &model_id);
        *opts = ModelOptions { enabled: keep_enabled, ..Default::default() };
        if let Some(page) = &mut self.settings {
            page.models.editing_model = None;
        }
        self.save_owner_config(false, cx);
        if clear_protocol {
            let req = SaveProviderRequest {
                provider,
                model: model_id,
                model_protocol: Some(String::new()),
                set_default: Some(false),
                ..Default::default()
            };
            let _ = self.cmd_tx.unbounded_send(UiCmd::SaveProvider(req));
        }
        cx.notify();
    }

    fn apply_editing_model(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &mut self.settings else { return };
        let Some(ed) = &mut page.models.editing_model else { return };
        let parse_opt_u32 = |input: &Entity<InputState>| -> Option<Option<u32>> {
            let value = input.read(cx).value();
            if value.trim().is_empty() {
                Some(None)
            } else {
                value.trim().parse::<u32>().ok().filter(|n| *n > 0).map(Some)
            }
        };
        let (Some(context_window), Some(max_output)) =
            (parse_opt_u32(&ed.context_window), parse_opt_u32(&ed.max_output))
        else {
            ed.error = Some(t("model-invalid-limit").to_string());
            cx.notify();
            return;
        };
        let provider = ed.provider.clone();
        let model_id = ed.model_id.clone();
        let protocol = ed.protocol.clone();
        let custom_reasoning = ed.custom_reasoning;
        let efforts = ed.efforts.clone();
        let effort_default = ed.effort_default;
        let tools = ed.tools;
        let images = ed.images;
        let fast = ed.fast;
        let provider_entry = self.providers.providers.iter().find(|p| p.id == provider);
        let provider_allows_protocol = provider_entry.is_some_and(|p| p.custom || p.kind == "aggregator");
        let model_entry = provider_entry.and_then(|p| p.models.iter().find(|m| m.id == model_id));
        let existing_protocol = model_entry.and_then(|m| m.protocol.clone());
        let detected = model_entry.map(|m| m.detected_capabilities.clone()).unwrap_or_default();
        let reasoning = if matches!(detected.reasoning, Capability::Unknown) && custom_reasoning {
            let levels = if efforts.is_empty() { vec![ReasoningEffort::Medium] } else { efforts };
            let default = if levels.contains(&effort_default) {
                effort_default
            } else {
                levels.first().copied().unwrap_or(ReasoningEffort::Medium)
            };
            Some(ReasoningOverride::Description(Reasoning::Effort {
                levels: Efforts::List(levels),
                default: Some(default),
            }))
        } else {
            None
        };

        let opts = self.owner_config.model.options_mut(&provider, &model_id);
        opts.context_window = context_window;
        opts.max_output = max_output;
        opts.reasoning = reasoning;
        opts.tools = matches!(detected.tools, Capability::Unknown).then_some(tools).flatten();
        opts.images = matches!(detected.images, Capability::Unknown).then_some(images).flatten();
        opts.fast = matches!(detected.fast, Capability::Unknown).then_some(fast).flatten();

        page.models.editing_model = None;
        self.save_owner_config(false, cx);

        if provider_allows_protocol && protocol != existing_protocol {
            let req = SaveProviderRequest {
                provider,
                model: model_id,
                model_protocol: Some(protocol.unwrap_or_default()),
                set_default: Some(false),
                ..Default::default()
            };
            let _ = self.cmd_tx.unbounded_send(UiCmd::SaveProvider(req));
        }
        cx.notify();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::ModelView;
    use crate::app::AppView;
    use crate::live::UiCmd;
    use crate::settings_config::SettingsTab;
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, TestAppContext};
    use kith_protocol::provider::{ProviderModelInfo, ProviderOption, ProviderSettings};
    use kith_protocol::reasoning::{Capabilities, Capability, Reasoning, Source};

    fn sample_providers() -> ProviderSettings {
        let model = |id: &str, ctx: u32| ProviderModelInfo {
            display_name: None,
            id: id.into(),
            protocol: Some("chat".into()),
            context_window: ctx,
            max_output: 8192,
            capabilities: Capabilities {
                reasoning: Capability::Supported {
                    source: Source::Catalog,
                    value: Reasoning::Toggle { default: false },
                },
                ..Default::default()
            },
            custom: false,
            default_context_window: ctx,
            default_max_output: 8192,
            detected_capabilities: Capabilities {
                reasoning: Capability::Supported {
                    source: Source::Catalog,
                    value: Reasoning::Toggle { default: false },
                },
                ..Default::default()
            },
        };
        ProviderSettings {
            default: Some("deepseek/deepseek-flash".into()),
            providers: vec![ProviderOption {
                plan_account: None,
                id: "deepseek".into(),
                kind: "deepseek".into(),
                base_url: "https://api.deepseek.com/v1".into(),
                api_key_env: "DEEPSEEK_API_KEY".into(),
                models: vec![model("deepseek-flash", 128_000), model("deepseek-reasoner", 128_000)],
                has_key: true,
                selected: true,
                current_model: "deepseek-flash".into(),
                custom: false,
                editable: false,
                require_api_key: true,
                has_stored_key: true,
                key_from_env: false,
                supports_discovery: false,
            }],
        }
    }

    #[gpui::test]
    fn model_settings_overview_detail_inline_editor_and_add_provider_flow(cx: &mut TestAppContext) {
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
            app.update(cx, |view, cx| {
                view.providers = sample_providers();
                view.open_settings_at(SettingsTab::Model, None, window, cx);
            });
            window.render_frame(cx);
            assert_eq!(app.read(cx).settings.as_ref().map(|p| p.models.view.clone()), Some(ModelView::Overview));

            // Enter Add Custom Provider and cancel back to Overview.
            window.click("add-custom-provider", cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).settings.as_ref().map(|p| p.models.view.clone()), Some(ModelView::AddProvider));
            window.click("cancel-add-provider", cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).settings.as_ref().map(|p| p.models.view.clone()), Some(ModelView::Overview));

            // Enter provider detail from overview list.
            window.click(("provider-row", 0usize), cx);
            window.render_frame(cx);
            assert_eq!(
                app.read(cx).settings.as_ref().map(|p| p.models.view.clone()),
                Some(ModelView::Provider("deepseek".into()))
            );
            assert!(window.try_find("inline-model-editor").is_none());

            // Expand inline model editor directly below row 0, above row 1.
            window.click(("edit-model", 0usize), cx);
            window.render_frame(cx);
            let editor_bounds = window.find("inline-model-editor").bounds();
            let row0_btn = window.find(("edit-model", 0usize)).bounds();
            let row1_btn = window.find(("edit-model", 1usize)).bounds();
            assert!(editor_bounds.top() > row0_btn.bottom());
            assert!(editor_bounds.bottom() < row1_btn.top());

            // Scroll the inline editor into view, then apply and verify SaveConfig.
            while commands.try_recv().is_ok() {}
            window.scroll(
                "inline-model-editor",
                gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-320.))),
                cx,
            );
            window.render_frame(cx);
            window.click("apply-model", cx);
            window.render_frame(cx);
            assert!(window.try_find("inline-model-editor").is_none());
            let saved = std::iter::from_fn(|| commands.try_recv().ok())
                .any(|cmd| matches!(cmd, UiCmd::SaveConfig { dismiss: false, .. }));
            assert!(saved);

            // Scroll back to top and navigate back to Overview.
            window.scroll(
                ("edit-model", 0usize),
                gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(400.))),
                cx,
            );
            window.render_frame(cx);
            window.click("models-back-overview", cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).settings.as_ref().map(|p| p.models.view.clone()), Some(ModelView::Overview));
        });
    }

    #[gpui::test]
    fn inline_model_editor_locks_known_capabilities_and_edits_unknown_ones(cx: &mut TestAppContext) {
        use kith_protocol::reasoning::{Efforts, ReasoningEffort, ReasoningOverride};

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
            let mut providers = sample_providers();
            // Model 0: all capabilities known -> no interactive selectors.
            let known = Capabilities {
                tools: Capability::Supported { source: Source::Catalog, value: true },
                images: Capability::Unsupported { source: Source::Catalog },
                fast: Capability::Supported { source: Source::Catalog, value: false },
                reasoning: Capability::Supported {
                    source: Source::Catalog,
                    value: Reasoning::Effort {
                        levels: Efforts::List(vec![ReasoningEffort::Low, ReasoningEffort::High]),
                        default: Some(ReasoningEffort::High),
                    },
                },
            };
            providers.providers[0].models[0].capabilities = known.clone();
            providers.providers[0].models[0].detected_capabilities = known;
            // Model 1: all capabilities unknown -> Custom reasoning button + flag dropdowns.
            providers.providers[0].models[1].capabilities = Capabilities::default();
            providers.providers[0].models[1].detected_capabilities = Capabilities::default();

            app.update(cx, |view, cx| {
                view.providers = providers;
                view.open_settings_at(SettingsTab::Model, None, window, cx);
            });
            window.render_frame(cx);
            window.click(("provider-row", 0usize), cx);
            window.render_frame(cx);

            // Open known model: none of the interactive capability controls render.
            window.click(("edit-model", 0usize), cx);
            window.render_frame(cx);
            assert!(window.try_find("editor-reasoning-custom").is_none());
            assert!(window.try_find("editor-cap-tools").is_none());
            assert!(window.try_find("editor-cap-images").is_none());
            assert!(window.try_find("editor-cap-fast").is_none());

            // Open unknown model: Custom reasoning button and flag dropdowns render.
            window.click(("edit-model", 1usize), cx);
            window.render_frame(cx);
            assert!(window.try_find("editor-reasoning-custom").is_some());
            assert!(window.try_find("editor-cap-tools").is_some());
            assert!(window.try_find("editor-cap-images").is_some());
            assert!(window.try_find("editor-cap-fast").is_some());
            assert!(window.try_find("editor-effort-default").is_none());

            // Click Custom to expand custom effort levels and save.
            window.click("editor-reasoning-custom", cx);
            window.render_frame(cx);
            assert!(window.try_find("editor-effort-default").is_some());

            while commands.try_recv().is_ok() {}
            window.scroll(
                "inline-model-editor",
                gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-400.))),
                cx,
            );
            window.render_frame(cx);
            window.click("apply-model", cx);
            window.render_frame(cx);

            let saved = app
                .read(cx)
                .owner_config
                .model
                .overrides
                .get("deepseek")
                .and_then(|models| models.get("deepseek-reasoner"))
                .and_then(|opts| opts.reasoning.clone());
            assert!(matches!(
                saved,
                Some(ReasoningOverride::Description(Reasoning::Effort { default: Some(ReasoningEffort::Medium), .. }))
            ));
        });
    }
}
