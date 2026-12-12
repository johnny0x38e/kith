use super::app::AppView;
use super::chat::{mode_key, work_mode_key};
use super::i18n::{set_ui_locale, t, t_args, ui_locale};
use super::live::UiCmd;
use super::settings_config::updated_config;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Selectable as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::owner::SandboxNetwork;
use kith_protocol::permission::{PermissionMode, RuleScope};
use kith_protocol::provider::SaveProviderRequest;
use kith_protocol::usage::UsageSummary;

pub(super) struct SettingsPage {
    model: Entity<InputState>,
    classifier_model: Entity<InputState>,
    mode: PermissionMode,
    provider: String,
    provider_model: Entity<InputState>,
    models_open: bool,
    pub(super) api_key: Entity<InputState>,
    pub(super) provider_message: Option<String>,
    pub(super) device_label: Entity<InputState>,
    pub(super) device_message: Option<String>,
    pub(super) error: Option<String>,
    sandbox_enabled: bool,
    sandbox_network: SandboxNetwork,
}

const WORK_MODES: [kith_client::WorkMode; 2] = [kith_client::WorkMode::Coding, kith_client::WorkMode::Office];

/// Three-state toggle buttons: on, off, and inherit the next layer.
const TOGGLES: [(Option<bool>, &str); 3] = [
    (Some(true), "settings-plugin-enable"),
    (Some(false), "settings-plugin-disable"),
    (None, "settings-plugin-inherit"),
];

fn project_default(
    projects: &[kith_protocol::model::Project],
    id: &kith_protocol::ids::ProjectId,
) -> kith_client::WorkMode {
    projects.iter().find(|project| &project.id == id).map(|project| project.default_work_mode).unwrap_or_default()
}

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
    if !option.has_key && api_key.is_empty() {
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
        let api_key = page.api_key.read(cx).value().trim().to_owned();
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
        if self.settings.is_some() {
            return;
        }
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
        self.settings = Some(SettingsPage {
            model,
            classifier_model,
            mode,
            provider,
            provider_model,
            models_open: false,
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
        self.refresh_plugins();
        cx.notify();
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
            if self.cmd_tx.unbounded_send(UiCmd::SaveConfig(config)).is_err() {
                page.error = Some(t("settings-link-closed").to_string());
            }
        }
        cx.notify();
    }

    fn change_language(&mut self, locale: &str, window: &mut Window, cx: &mut Context<Self>) {
        let connecting = self.link == t("link-connecting").as_ref();
        set_ui_locale(locale);
        self.owner_config.locale = Some(locale.to_owned());
        self.composer.update(cx, |s, cx| s.set_placeholder(t("chat-placeholder"), window, cx));
        if connecting {
            self.link = t("link-connecting").to_string();
        }
        if self.cmd_tx.unbounded_send(UiCmd::SaveConfig(self.owner_config.clone())).is_err()
            && let Some(page) = &mut self.settings
        {
            page.error = Some(t("settings-link-closed").to_string());
        }
        cx.notify();
    }

    pub(super) fn render_settings(&self, page: &SettingsPage, cx: &mut Context<Self>) -> AnyElement {
        let mut modes = h_flex().gap_1().flex_wrap();
        for (index, mode) in MODES.into_iter().enumerate() {
            modes = modes.child(
                Button::new(("default-mode", index))
                    .small()
                    .selected(page.mode == mode)
                    .label(t(mode_key(mode)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(page) = &mut this.settings {
                            page.mode = mode;
                        }
                        cx.notify();
                    })),
            );
        }
        let mut sandbox_switch = h_flex().gap_1().flex_wrap();
        for (index, (enabled, key)) in
            [(true, "settings-sandbox-on"), (false, "settings-sandbox-off")].into_iter().enumerate()
        {
            sandbox_switch = sandbox_switch.child(
                Button::new(("sandbox-enabled", index))
                    .small()
                    .selected(page.sandbox_enabled == enabled)
                    .label(t(key))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(page) = &mut this.settings {
                            page.sandbox_enabled = enabled;
                        }
                        cx.notify();
                    })),
            );
        }
        let mut sandbox_network = h_flex().gap_1().flex_wrap();
        for (index, (network, key)) in [
            (SandboxNetwork::Restricted, "settings-sandbox-network-restricted"),
            (SandboxNetwork::Enabled, "settings-sandbox-network-enabled"),
        ]
        .into_iter()
        .enumerate()
        {
            sandbox_network = sandbox_network.child(
                Button::new(("sandbox-network", index))
                    .small()
                    .selected(page.sandbox_network == network)
                    .label(t(key))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(page) = &mut this.settings {
                            page.sandbox_network = network;
                        }
                        cx.notify();
                    })),
            );
        }
        let mut saved_rules = v_flex().gap_1();
        if self.rules.is_empty() {
            saved_rules = saved_rules.child(div().text_xs().child(t("settings-rules-empty")));
        }
        for (index, rule) in self.rules.iter().enumerate() {
            let id = rule.id.clone();
            saved_rules = saved_rules.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().flex_1().text_xs().child(format!(
                        "{} · {} · {}",
                        t(scope_key(rule.scope)),
                        rule.action,
                        rule.resource
                    )))
                    .child(Button::new(("delete-rule", index)).small().label(t("settings-rule-delete")).on_click(
                        cx.listener(move |this, _, _, cx| {
                            if this.cmd_tx.unbounded_send(UiCmd::DeleteRule(id.clone())).is_err() {
                                this.link = t("settings-link-closed").to_string();
                                cx.notify();
                            }
                        }),
                    )),
            );
        }

        let mut device_list = v_flex().gap_1();
        if self.devices.is_empty() {
            device_list = device_list.child(div().text_xs().child(t("settings-devices-empty")));
        }
        for (index, dev) in self.devices.iter().enumerate() {
            let id = dev.id.clone();
            let revoked = dev.revoked_at.is_some();
            let suffix = if revoked { format!(" · {}", t("settings-device-revoked")) } else { String::new() };
            let mut row = h_flex()
                .gap_2()
                .items_center()
                .child(div().flex_1().text_xs().child(format!("{} · {}{suffix}", dev.label, dev.id)));
            if !revoked {
                row = row.child(
                    Button::new(("revoke-device", index)).small().label(t("settings-device-revoke")).on_click(
                        cx.listener(move |this, _, _, cx| {
                            if this.cmd_tx.unbounded_send(UiCmd::RevokeDevice(id.clone())).is_err() {
                                this.link = t("settings-link-closed").to_string();
                                cx.notify();
                            }
                        }),
                    ),
                );
            }
            device_list = device_list.child(row);
        }

        let mut provider_buttons = h_flex().gap_1().flex_wrap();
        for (index, option) in self.providers.providers.iter().enumerate() {
            let id = option.id.clone();
            let model = option.current_model.clone();
            let needs_models = option.kind == "aggregator" && option.models.is_empty();
            let key_status =
                if option.has_key { t("settings-provider-key-set") } else { t("settings-provider-no-key") };
            provider_buttons = provider_buttons.child(
                Button::new(("provider", index))
                    .small()
                    .selected(page.provider == option.id)
                    .label(format!("{} · {key_status}", option.id))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(page) = &mut this.settings {
                            page.provider = id.clone();
                            page.models_open = false;
                            page.provider_model.update(cx, |state, cx| state.set_value(model.clone(), window, cx));
                        }
                        if needs_models {
                            let _ = this.cmd_tx.unbounded_send(UiCmd::RefreshProviderModels(id.clone()));
                        }
                        cx.notify();
                    })),
            );
        }

        let selected_provider = self.providers.providers.iter().find(|option| option.id == page.provider);
        let mut model_picker = v_flex().gap_1();
        if let Some(option) = selected_provider
            && option.kind == "aggregator"
        {
            let id = option.id.clone();
            model_picker = model_picker.child(
                h_flex()
                    .gap_2()
                    .child(Button::new("model-picker").small().label(t("settings-model-picker")).on_click(cx.listener(
                        |this, _, _, cx| {
                            if let Some(page) = &mut this.settings {
                                page.models_open = !page.models_open;
                            }
                            cx.notify();
                        },
                    )))
                    .child(Button::new("refresh-provider-models").small().label(t("settings-model-refresh")).on_click(
                        cx.listener(move |this, _, _, cx| {
                            if this.cmd_tx.unbounded_send(UiCmd::RefreshProviderModels(id.clone())).is_err()
                                && let Some(page) = &mut this.settings
                            {
                                page.provider_message = Some(t("settings-link-closed").to_string());
                            }
                            cx.notify();
                        }),
                    )),
            );
            if page.models_open {
                let mut list = v_flex().gap_1();
                for (index, model) in option.models.iter().enumerate() {
                    let id = model.id.clone();
                    let label = format!("{} · {}", model.id, model.protocol.as_deref().unwrap_or("chat"));
                    list = list.child(Button::new(("model-choice", index)).small().label(label).on_click(cx.listener(
                        move |this, _, window, cx| {
                            if let Some(page) = &mut this.settings {
                                page.provider_model.update(cx, |state, cx| state.set_value(id.clone(), window, cx));
                                page.models_open = false;
                            }
                            cx.notify();
                        },
                    )));
                }
                model_picker =
                    model_picker.child(div().id("provider-model-list").max_h(px(240.)).overflow_y_scroll().child(list));
            }
        }

        let mut body = v_flex()
            .p_5()
            .gap_3()
            .child(div().font_semibold().child(t("sidebar-settings")))
            .child(t("settings-language"))
            .child(h_flex().gap_2().children([("en", "English"), ("zh-CN", "简体中文")].map(|(locale, name)| {
                Button::new(locale)
                    .small()
                    .selected(ui_locale() == locale)
                    .label(name)
                    .on_click(cx.listener(move |this, _, window, cx| this.change_language(locale, window, cx)))
            })))
            .child(div().font_semibold().child(t("settings-provider")))
            .child(provider_buttons)
            .child(t("settings-provider-model"))
            .child(Input::new(&page.provider_model))
            .child(model_picker)
            .child(t("settings-api-key"))
            .child(Input::new(&page.api_key))
            .when_some(page.provider_message.as_ref(), |el, message| el.child(div().text_xs().child(message.clone())))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("test-provider")
                            .small()
                            .label(t("settings-provider-test"))
                            .on_click(cx.listener(|this, _, _, cx| this.test_provider_settings(cx))),
                    )
                    .child(
                        Button::new("save-provider")
                            .small()
                            .primary()
                            .label(t("settings-provider-save"))
                            .on_click(cx.listener(|this, _, _, cx| this.save_provider_settings(cx))),
                    ),
            )
            .child(div().font_semibold().child(t("settings-new")))
            .child(t("settings-model"))
            .child(Input::new(&page.model))
            .child(t("settings-classifier-model"))
            .child(Input::new(&page.classifier_model))
            .child(t("settings-default-mode"))
            .child(modes)
            .child(div().font_semibold().child(t("settings-sandbox")))
            .child(sandbox_switch)
            .child(t("settings-sandbox-network"))
            .child(sandbox_network)
            .child(div().font_semibold().child(t("settings-rules")))
            .child(saved_rules)
            .child(div().font_semibold().child(t("settings-devices")))
            .child(
                h_flex().gap_2().items_center().child(div().flex_1().child(Input::new(&page.device_label))).child(
                    Button::new("create-device")
                        .small()
                        .label(t("settings-device-create"))
                        .on_click(cx.listener(|this, _, _, cx| this.create_device_token(cx))),
                ),
            )
            .when_some(page.device_message.as_ref(), |el, message| el.child(div().text_xs().child(message.clone())))
            .child(device_list)
            .child(div().font_semibold().child(t("settings-usage")))
            .child(div().text_xs().child(usage_line(t("cli-usage-session").as_str(), &self.current_usage)))
            .child(div().text_xs().child(usage_line(t("cli-usage-project").as_str(), &self.current_project_usage)))
            .when_some(page.error.as_ref(), |el, err| el.child(div().text_color(cx.theme().danger).child(err.clone())))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("save-settings")
                            .small()
                            .primary()
                            .label(t("settings-save"))
                            .on_click(cx.listener(|this, _, _, cx| this.save_settings(cx))),
                    )
                    .child(Button::new("close-settings").small().label(t("settings-close")).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.settings = None;
                            cx.notify();
                        },
                    ))),
            );
        #[cfg(target_family = "wasm")]
        {
            body = body.child(Button::new("logout").small().label(t("settings-logout")).on_click(cx.listener(
                |this, _, _, cx| {
                    if this.cmd_tx.unbounded_send(UiCmd::Logout).is_err() {
                        this.link = t("settings-link-closed").to_string();
                        cx.notify();
                    }
                },
            )));
        }
        if let Some(session) = self.current_session() {
            let mut row = h_flex().gap_1().flex_wrap();
            for (index, mode) in MODES.into_iter().enumerate() {
                let id = session.id.clone();
                row = row.child(
                    Button::new(("current-mode", index))
                        .small()
                        .selected(mode == session.permission_mode)
                        .label(t(mode_key(mode)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.cmd_tx.unbounded_send(UiCmd::SetMode { id: id.clone(), mode }).is_err() {
                                this.link = t("settings-link-closed").to_string();
                                cx.notify();
                            }
                        })),
                );
            }
            body = body.child(div().font_semibold().child(t("settings-current-mode"))).child(row);
        }
        body = body.child(self.render_work_mode_and_plugins(cx));
        div()
            .id("settings-scroll")
            .size_full()
            .overflow_y_scroll()
            .child(body.when(!self.link.is_empty(), |el| el.child(self.link.clone())))
            .into_any_element()
    }

    /// Work mode for the session and project, then three-state plugin toggles (K-158).
    fn render_work_mode_and_plugins(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut body = v_flex().gap_2();
        let Some(session) = self.current_session() else {
            return body.into_any_element();
        };
        let mut row = h_flex().gap_1().flex_wrap();
        for (index, mode) in WORK_MODES.into_iter().enumerate() {
            let id = session.id.clone();
            row = row.child(
                Button::new(("session-work-mode", index))
                    .small()
                    .selected(mode == session.work_mode)
                    .label(t(work_mode_key(mode)))
                    .on_click(cx.listener(move |this, _, _, cx| this.send_work_mode(id.clone(), mode, cx))),
            );
        }
        body = body.child(div().font_semibold().child(t("settings-work-mode"))).child(row);
        let project_id = session.project_id.clone();
        if let Some(project) = self.projects.iter().find(|project| project.id == project_id) {
            let mut row = h_flex().gap_1().flex_wrap();
            for (index, mode) in WORK_MODES.into_iter().enumerate() {
                let project = project.id.clone();
                row = row.child(
                    Button::new(("project-work-mode", index))
                        .small()
                        .selected(mode == project_default(&self.projects, &project))
                        .label(t(work_mode_key(mode)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let cmd = UiCmd::SetProjectWorkMode { project: project.clone(), mode };
                            if this.cmd_tx.unbounded_send(cmd).is_err() {
                                this.link = t("settings-link-closed").to_string();
                                cx.notify();
                            }
                        })),
                );
            }
            body = body.child(div().font_semibold().child(t("settings-project-work-mode"))).child(row);
            let current = project.sandbox;
            let mut row = h_flex().gap_1().flex_wrap();
            for (index, (value, key)) in TOGGLES.into_iter().enumerate() {
                let project = project.id.clone();
                row = row.child(
                    Button::new(("project-sandbox", index)).small().selected(current == value).label(t(key)).on_click(
                        cx.listener(move |this, _, _, cx| {
                            let cmd = UiCmd::SetProjectSandbox { project: project.clone(), enabled: value };
                            if this.cmd_tx.unbounded_send(cmd).is_err() {
                                this.link = t("settings-link-closed").to_string();
                                cx.notify();
                            }
                        }),
                    ),
                );
            }
            body = body.child(div().font_semibold().child(t("settings-sandbox-project"))).child(row);
        }
        body = body.child(div().font_semibold().child(t("settings-plugins")));
        if self.plugins.is_empty() {
            body = body.child(div().text_color(cx.theme().muted_foreground).child(t("settings-plugins-empty")));
        }
        let mode = session.work_mode;
        for (index, plugin) in self.plugins.iter().enumerate() {
            let status =
                if plugin.effective == Some(true) { t("settings-plugin-on") } else { t("settings-plugin-off") };
            let mut item = v_flex()
                .gap_1()
                .child(h_flex().gap_2().child(div().font_semibold().child(plugin.id.clone())).child(status))
                .when(!plugin.description.is_empty(), |el| {
                    el.child(div().text_color(cx.theme().muted_foreground).child(plugin.description.clone()))
                });
            if !plugin.toggleable {
                item = item.child(div().text_color(cx.theme().muted_foreground).child(t("settings-plugin-config")));
                body = body.child(item);
                continue;
            }
            let mut global = h_flex().gap_1().flex_wrap().child(t("settings-plugin-global"));
            for (k, (value, key)) in TOGGLES.into_iter().enumerate() {
                let id = plugin.id.clone();
                let project = project_id.clone();
                global = global.child(
                    Button::new(("plugin-global", index * 3 + k))
                        .small()
                        .selected(plugin.global == value)
                        .label(t(key))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let cmd = UiCmd::SetPluginGlobal {
                                id: id.clone(),
                                enabled: value,
                                project: Some(project.clone()),
                                mode: Some(mode),
                            };
                            if this.cmd_tx.unbounded_send(cmd).is_err() {
                                this.link = t("settings-link-closed").to_string();
                                cx.notify();
                            }
                        })),
                );
            }
            let mut scoped = h_flex().gap_1().flex_wrap().child(t("settings-plugin-project"));
            for (k, (value, key)) in TOGGLES.into_iter().enumerate() {
                let id = plugin.id.clone();
                let project = project_id.clone();
                scoped = scoped.child(
                    Button::new(("plugin-project", index * 3 + k))
                        .small()
                        .selected(plugin.project == value)
                        .label(t(key))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let cmd = UiCmd::SetProjectPlugin {
                                project: project.clone(),
                                id: id.clone(),
                                enabled: value,
                                mode: Some(mode),
                            };
                            if this.cmd_tx.unbounded_send(cmd).is_err() {
                                this.link = t("settings-link-closed").to_string();
                                cx.notify();
                            }
                        })),
                );
            }
            body = body.child(item.when(!plugin.project_only, |item| item.child(global)).child(scoped));
        }
        body.into_any_element()
    }
}
