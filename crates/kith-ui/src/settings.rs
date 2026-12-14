use super::app::AppView;
use super::chat::{mode_key, work_mode_key};
use super::i18n::{t, t_args};
use super::live::UiCmd;
use super::settings_config::{SETTINGS_TABS, SettingsTab, settings_project, updated_config};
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
    models_open: bool,
    editing: Option<(String, String, Entity<InputState>, Entity<InputState>)>,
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
        if self.settings.is_none() {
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
    }

    /// Switch tabs and load what the new tab lists.
    fn select_settings_tab(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        let Some(page) = &mut self.settings else { return };
        page.tab = tab;
        match tab {
            SettingsTab::Memory => {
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
            models_open: false,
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
            let key_status = if option.plan_account.is_some() {
                t("plan-using")
            } else if option.has_key {
                t("settings-provider-key-set")
            } else {
                t("settings-provider-no-key")
            };
            provider_buttons = provider_buttons.child(
                Button::new(("provider", index))
                    .small()
                    .selected(page.provider == option.id)
                    .label(format!("{} · {key_status}", option.id))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(page) = &mut this.settings {
                            page.provider = id.clone();
                            page.models_open = false;
                            page.editing = None;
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
        let account = selected_provider.and_then(|p| p.plan_account.clone());
        let mut model_picker = v_flex().gap_1();
        if page.provider == "openai" {
            if let Some(email) = &account {
                model_picker = model_picker.child(format!("ChatGPT · {email}")).child(t("plan-active"));
            }
            #[cfg(not(target_family = "wasm"))]
            {
                let login = account.is_none();
                let label = if login { t("plan-login") } else { t("plan-logout") };
                let mut actions = h_flex().gap_2().child(Button::new("chatgpt").small().label(label).on_click(
                    cx.listener(move |this, _, _, cx| {
                        if let Some(page) = &mut this.settings {
                            page.provider_message = Some(t("plan-wait").to_string());
                        }
                        let _ = this.cmd_tx.unbounded_send(UiCmd::ChatGpt(login));
                        cx.notify();
                    }),
                ));
                if account.is_some() {
                    actions = actions.child(
                        Button::new("settings-plan-usage").small().label(t("plan-usage")).on_click(|_, _, _| {
                            let _ = open::that("https://chatgpt.com/#settings/Usage");
                        }),
                    );
                }
                model_picker = model_picker.child(actions);
            }
            #[cfg(target_family = "wasm")]
            {
                if account.is_some() {
                    model_picker = model_picker.child(Button::new("chatgpt").small().label(t("plan-logout")).on_click(
                        cx.listener(|this, _, _, cx| {
                            if let Some(page) = &mut this.settings {
                                page.provider_message = Some(t("plan-wait").to_string());
                            }
                            let _ = this.cmd_tx.unbounded_send(UiCmd::ChatGpt(false));
                            cx.notify();
                        }),
                    ));
                } else {
                    model_picker = model_picker.child(t("plan-use-cli"));
                }
            }
        }
        if let Some(option) = selected_provider {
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
                    .when(option.kind == "aggregator" || option.plan_account.is_some(), |row| {
                        row.child(
                            Button::new("refresh-provider-models").small().label(t("settings-model-refresh")).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    if this.cmd_tx.unbounded_send(UiCmd::RefreshProviderModels(id.clone())).is_err()
                                        && let Some(page) = &mut this.settings
                                    {
                                        page.provider_message = Some(t("settings-link-closed").to_string());
                                    }
                                    cx.notify();
                                }),
                            ),
                        )
                    }),
            );
            if page.models_open {
                let mut list = v_flex().gap_1();
                for (index, model) in option.models.iter().enumerate() {
                    let id = model.id.clone();
                    let label = format!(
                        "{} · {}",
                        model.display_name.as_ref().unwrap_or(&model.id),
                        model.protocol.as_deref().unwrap_or("chat")
                    );
                    let provider = option.id.clone();
                    let enabled = self.owner_config.model.enabled(&provider, &id, option.kind != "aggregator");
                    let key = (provider.clone(), id.clone());
                    let toggle = Button::new(("enable-model", index))
                        .small()
                        .selected(enabled)
                        .label(t("model-enabled"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.owner_config.model.options_mut(&key.0, &key.1).enabled = Some(!enabled);
                            this.save_owner_config(false, cx);
                            cx.notify();
                        }));
                    let mut line = h_flex().flex_wrap().gap_1().child(toggle);
                    if enabled {
                        let key = (provider.clone(), id.clone());
                        let context = model.context_window.to_string();
                        let output = model.max_output.to_string();
                        line = line.child(Button::new(("limits", index)).small().label(t("model-limits")).on_click(
                            cx.listener(move |this, _, window, cx| {
                                let opts =
                                    this.owner_config.model.overrides.get(&key.0).and_then(|models| models.get(&key.1));
                                let context_input = cx.new(|cx| {
                                    InputState::new(window, cx).placeholder(context.clone()).default_value(
                                        opts.and_then(|o| o.context_window).map(|n| n.to_string()).unwrap_or_default(),
                                    )
                                });
                                let output_input = cx.new(|cx| {
                                    InputState::new(window, cx).placeholder(output.clone()).default_value(
                                        opts.and_then(|o| o.max_output).map(|n| n.to_string()).unwrap_or_default(),
                                    )
                                });
                                if let Some(page) = &mut this.settings {
                                    page.editing = Some((key.0.clone(), key.1.clone(), context_input, output_input));
                                }
                                cx.notify();
                            }),
                        ));
                    }
                    if enabled {
                        let key = (provider.clone(), id.clone());
                        let overridden = self
                            .owner_config
                            .model
                            .overrides
                            .get(&provider)
                            .and_then(|models| models.get(&id))
                            .and_then(|m| m.reasoning.as_ref());
                        let label = match overridden {
                            None => "model-auto",
                            Some(kith_protocol::reasoning::ReasoningOverride::Enabled(false)) => "model-off",
                            Some(_) => "model-on",
                        };
                        line = line.child(
                            Button::new(("reasoning-override", index))
                                .small()
                                .label(format!("{} · {}", t("model-thinking"), t(label)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    use kith_protocol::reasoning::ReasoningOverride;
                                    let opts = this.owner_config.model.options_mut(&key.0, &key.1);
                                    opts.reasoning = match opts.reasoning {
                                        None => Some(ReasoningOverride::Enabled(true)),
                                        Some(ReasoningOverride::Enabled(true)) => {
                                            Some(ReasoningOverride::Enabled(false))
                                        }
                                        _ => None,
                                    };
                                    this.save_owner_config(false, cx);
                                    cx.notify();
                                })),
                        );
                    }
                    list = list.child(line.child(Button::new(("model-choice", index)).small().label(label).on_click(
                        cx.listener(move |this, _, window, cx| {
                            if enabled && let Some(page) = &mut this.settings {
                                page.provider_model.update(cx, |state, cx| state.set_value(id.clone(), window, cx));
                                page.models_open = false;
                            }
                            cx.notify();
                        }),
                    )));
                }
                model_picker =
                    model_picker.child(div().id("provider-model-list").max_h(px(240.)).overflow_y_scroll().child(list));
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
                None => "model-auto",
                Some(true) => "model-on",
                Some(false) => "model-off",
            };
            model_picker = model_picker
                .child(model.clone())
                .child(t("model-context"))
                .child(Input::new(context))
                .child(t("model-output"))
                .child(Input::new(output))
                .child(Button::new("model-fast").small().label(format!("Fast · {}", t(fast_label))).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.owner_config.model.options_mut(&key.0, &key.1).fast = match fast {
                            None => Some(true),
                            Some(true) => Some(false),
                            Some(false) => None,
                        };
                        this.save_owner_config(false, cx);
                        cx.notify();
                    }),
                ))
                .child(Button::new("apply-model").small().label(t("model-apply")).on_click(cx.listener(
                    |this, _, _, cx| {
                        let Some(page) = &mut this.settings else { return };
                        let Some((provider, model, context, output)) = &page.editing else { return };
                        let parse = |input: &Entity<InputState>| {
                            let s = input.read(cx).value();
                            if s.trim().is_empty() {
                                Some(None)
                            } else {
                                s.trim().parse::<u32>().ok().filter(|n| *n > 0).map(Some)
                            }
                        };
                        if let (Some(context_window), Some(max_output)) = (parse(context), parse(output)) {
                            let opts = this.owner_config.model.options_mut(provider, model);
                            opts.context_window = context_window;
                            opts.max_output = max_output;
                            page.editing = None;
                            page.provider_message = None;
                            this.save_owner_config(false, cx);
                        } else {
                            page.provider_message = Some(t("model-invalid-limit").to_string());
                        }
                        cx.notify();
                    },
                )));
        }
        let tab = page.tab;
        let general = tab == SettingsTab::General;
        let model_tab = tab == SettingsTab::Model;
        let permissions = tab == SettingsTab::Permissions;
        let plugins_tab = tab == SettingsTab::Plugins;
        let memory_tab = tab == SettingsTab::Memory;
        let projects_tab = tab == SettingsTab::Projects;
        let devices = tab == SettingsTab::Devices;
        let about = tab == SettingsTab::About;
        let mut tabs = h_flex().gap_1().flex_wrap();
        for (index, (tab, key)) in SETTINGS_TABS.iter().copied().enumerate() {
            tabs = tabs.child(
                Button::new(("settings-tab", index))
                    .small()
                    .selected(page.tab == tab)
                    .label(t(key))
                    .on_click(cx.listener(move |this, _, _, cx| this.select_settings_tab(tab, cx))),
            );
        }
        let saved_locale = self.owner_config.locale.clone();
        let mut languages = h_flex().gap_2().flex_wrap().child(
            Button::new("locale-system")
                .small()
                .selected(saved_locale.is_none())
                .label(t("settings-language-system"))
                .on_click(cx.listener(|this, _, window, cx| this.change_language(None, window, cx))),
        );
        for (locale, name) in [("en", "English"), ("zh-CN", "简体中文")] {
            let selected = saved_locale.as_deref() == Some(locale);
            languages =
                languages.child(
                    Button::new(locale).small().selected(selected).label(name).on_click(
                        cx.listener(move |this, _, window, cx| this.change_language(Some(locale), window, cx)),
                    ),
                );
        }
        let color = self.owner_config.color_mode;
        let mut colors = h_flex().gap_2().flex_wrap();
        for (index, (mode, key)) in [
            (kith_protocol::owner::ColorMode::System, "settings-color-system"),
            (kith_protocol::owner::ColorMode::Light, "settings-color-light"),
            (kith_protocol::owner::ColorMode::Dark, "settings-color-dark"),
        ]
        .into_iter()
        .enumerate()
        {
            colors = colors.child(
                Button::new(("color-mode", index))
                    .small()
                    .selected(color == mode)
                    .label(t(key))
                    .on_click(cx.listener(move |this, _, window, cx| this.set_color_mode(mode, window, cx))),
            );
        }
        let thinking = self.owner_config.thinking_display;
        let mut thinking_modes = h_flex().gap_2().flex_wrap();
        for (index, (mode, key)) in [
            (kith_protocol::owner::ThinkingDisplay::Expanded, "settings-thinking-expanded"),
            (kith_protocol::owner::ThinkingDisplay::Collapse, "settings-thinking-collapse"),
            (kith_protocol::owner::ThinkingDisplay::Ticker, "settings-thinking-ticker"),
        ]
        .into_iter()
        .enumerate()
        {
            thinking_modes = thinking_modes.child(
                Button::new(("thinking-display", index)).small().selected(thinking == mode).label(t(key)).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.owner_config.thinking_display = mode;
                        this.save_owner_config(false, cx);
                        cx.notify();
                    }),
                ),
            );
        }
        let global_memory = self.owner_config.memory.global;
        let mut memory_switch = h_flex().gap_1().flex_wrap();
        for (index, (enabled, key)) in
            [(true, "settings-memory-on"), (false, "settings-memory-off")].into_iter().enumerate()
        {
            memory_switch = memory_switch.child(
                Button::new(("global-memory", index))
                    .small()
                    .selected(global_memory == enabled)
                    .label(t(key))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_global_memory(enabled, cx))),
            );
        }
        let version = self.daemon_version.clone().unwrap_or_else(|| t("settings-about-version-unknown").to_string());
        let connection =
            if self.link.is_empty() { t("settings-about-connected").to_string() } else { self.link.clone() };

        let body = v_flex().p_5().gap_3().child(div().font_semibold().child(t("sidebar-settings"))).child(tabs);
        #[cfg(feature = "gpui")]
        let body =
            body.when(tab == SettingsTab::Connection, |body| body.child(self.connection_panel(&page.connection, cx)));
        let mut body = body
            .when(general, |el| {
                el.child(t("settings-language"))
                    .child(languages)
                    .child(t("settings-color"))
                    .child(colors)
                    .child(t("settings-thinking"))
                    .child(thinking_modes)
            })
            .when(model_tab, |el| el.child(div().font_semibold().child(t("settings-provider"))))
            .when(model_tab, |el| {
                el.child(provider_buttons)
                    .child(t("settings-provider-model"))
                    .child(Input::new(&page.provider_model))
                    .child(model_picker)
                    .when(account.is_none(), |el| el.child(t("settings-api-key")).child(Input::new(&page.api_key)))
                    .when_some(page.provider_message.as_ref(), |el, message| {
                        el.child(div().text_xs().child(message.clone()))
                    })
                    .child(
                        h_flex()
                            .gap_2()
                            .when(account.is_none(), |el| {
                                el.child(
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
                            ),
                    )
                    .child(div().font_semibold().child(t("settings-new")))
                    .child(t("settings-model"))
                    .child(Input::new(&page.model))
                    .child(t("settings-classifier-model"))
                    .child(Input::new(&page.classifier_model))
                    .child(div().font_semibold().child(t("settings-usage")))
                    .child(div().text_xs().child(usage_line(t("cli-usage-session").as_str(), &self.current_usage)))
                    .child(
                        div().text_xs().child(usage_line(t("cli-usage-project").as_str(), &self.current_project_usage)),
                    )
            })
            .when(permissions, |el| {
                el.child(t("settings-default-mode"))
                    .child(modes)
                    .child(div().font_semibold().child(t("settings-sandbox")))
                    .child(sandbox_switch)
                    .child(t("settings-sandbox-network"))
                    .child(sandbox_network)
                    .child(div().font_semibold().child(t("settings-rules")))
                    .child(saved_rules)
            })
            .when(devices, |el| {
                el.child(div().font_semibold().child(t("settings-devices"))).child(
                    h_flex().gap_2().items_center().child(div().flex_1().child(Input::new(&page.device_label))).child(
                        Button::new("create-device")
                            .small()
                            .label(t("settings-device-create"))
                            .on_click(cx.listener(|this, _, _, cx| this.create_device_token(cx))),
                    ),
                )
            })
            .when(devices, |el| {
                el.when_some(page.device_message.as_ref(), |el, message| {
                    el.child(div().text_xs().child(message.clone()))
                })
                .child(device_list)
            })
            .when(memory_tab, |el| {
                el.child(div().font_semibold().child(t("settings-memory-global")))
                    .child(memory_switch)
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(t("settings-memory-project-hint")),
                    )
                    .child(self.render_memory_list(None, cx))
            })
            .when(about, |el| {
                el.child(div().font_semibold().child(t_args(
                    "settings-about-version",
                    &[("version", kith_i18n::FluentValue::from(version.as_str()))],
                )))
                .child(div().text_xs().child(connection))
            })
            .when_some(page.error.as_ref(), |el, err| el.child(div().text_color(cx.theme().danger).child(err.clone())))
            .when(model_tab || permissions, |el| {
                el.child(
                    Button::new("save-settings")
                        .small()
                        .primary()
                        .label(t("settings-save"))
                        .on_click(cx.listener(|this, _, _, cx| this.save_settings(cx))),
                )
            })
            .child(Button::new("close-settings").small().label(t("settings-close")).on_click(cx.listener(
                |this, _, _, cx| {
                    this.settings = None;
                    cx.notify();
                },
            )));
        #[cfg(target_family = "wasm")]
        if general {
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
            if permissions {
                body = body.child(div().font_semibold().child(t("settings-current-mode"))).child(row);
            }
        }
        if plugins_tab {
            body = body.child(self.render_plugin_rows(None, cx));
        }
        if projects_tab {
            #[cfg(feature = "gpui")]
            if self.server.remote {
                body = body.child(self.folder_panel(&page.picker, cx));
            }
            body = body.child(self.render_projects_tab(cx));
        }
        div()
            .id("settings-scroll")
            .size_full()
            .overflow_y_scroll()
            .child(body.when(!self.link.is_empty(), |el| el.child(self.link.clone())))
            .into_any_element()
    }

    /// The Projects tab: a project picker, then every per-project setting for the picked project.
    fn render_projects_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut body = v_flex().gap_2();
        let session = self.current_session().cloned();
        let Some(page) = &self.settings else { return body.into_any_element() };
        if self.projects.is_empty() {
            return body
                .child(div().text_color(cx.theme().muted_foreground).child(t("settings-project-empty")))
                .into_any_element();
        }
        let mut picker = h_flex().gap_1().flex_wrap();
        for (index, project) in self.projects.iter().enumerate() {
            let id = project.id.clone();
            let selected = page.project_id.as_ref() == Some(&project.id);
            picker = picker.child(
                Button::new(("project-pick", index))
                    .small()
                    .selected(selected)
                    .label(project.name.clone())
                    .tooltip(project.root_path.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(page) = &mut this.settings {
                            page.project_id = Some(id.clone());
                        }
                        this.refresh_project_settings();
                        cx.notify();
                    })),
            );
        }
        body = body.child(div().font_semibold().child(t("settings-project-pick"))).child(picker);
        let Some(project_id) = page.project_id.clone() else {
            return body.into_any_element();
        };
        if let Some(project) = self.projects.iter().find(|project| project.id == project_id) {
            body = body.child(div().text_xs().text_color(cx.theme().muted_foreground).child(project.root_path.clone()));
        }
        let session_here = session.filter(|session| session.project_id == project_id);
        if let Some(session) = &session_here {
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
        }
        if let Some(project) = self.projects.iter().find(|project| project.id == project_id).cloned() {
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
            let memory_on = project.memory_enabled;
            let mut memory_row = h_flex().gap_1().flex_wrap();
            for (index, enabled) in [true, false].into_iter().enumerate() {
                let id = project.id.clone();
                let key = if enabled { "settings-memory-on" } else { "settings-memory-off" };
                memory_row = memory_row.child(
                    Button::new(("project-memory", index))
                        .small()
                        .selected(memory_on == enabled)
                        .label(t(key))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let cmd = UiCmd::SetProjectMemory { project: id.clone(), enabled };
                            if this.cmd_tx.unbounded_send(cmd).is_err() {
                                this.link = t("settings-link-closed").to_string();
                                cx.notify();
                            }
                        })),
                );
            }
            body = body.child(div().font_semibold().child(t("settings-memory-project"))).child(memory_row);
            let use_global = project.use_global_memory;
            let mut use_row = h_flex().gap_1().flex_wrap();
            for (index, (value, key)) in TOGGLES.into_iter().enumerate() {
                let id = project.id.clone();
                use_row = use_row.child(
                    Button::new(("use-global-memory", index))
                        .small()
                        .selected(use_global == value)
                        .label(t(key))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let setting = match value {
                                None => kith_protocol::owner::ProjectSandboxSetting::Inherit,
                                Some(true) => kith_protocol::owner::ProjectSandboxSetting::On,
                                Some(false) => kith_protocol::owner::ProjectSandboxSetting::Off,
                            };
                            let cmd = UiCmd::SetProjectUseGlobal { project: id.clone(), setting };
                            if this.cmd_tx.unbounded_send(cmd).is_err() {
                                this.link = t("settings-link-closed").to_string();
                                cx.notify();
                            }
                        })),
                );
            }
            body = body
                .child(t("settings-memory-use-global"))
                .child(use_row)
                .child(self.render_memory_list(Some(project.id.clone()), cx));
        }
        body = body.child(self.render_plugin_rows(Some(project_id), cx));
        body.child(self.render_project_skills(session_here.is_some(), cx)).into_any_element()
    }

    /// Memories in one layer with delete buttons: global when `project` is `None`.
    fn render_memory_list(&self, project: Option<kith_protocol::ids::ProjectId>, cx: &mut Context<Self>) -> AnyElement {
        let scope = if project.is_some() {
            kith_protocol::memory::MemoryScope::Project
        } else {
            kith_protocol::memory::MemoryScope::Global
        };
        let mut list = v_flex().gap_1();
        if self.listed_memories.is_empty() {
            list = list.child(div().text_xs().child(t("settings-memory-empty")));
        }
        for (index, item) in self.listed_memories.iter().enumerate() {
            let id = item.id.clone();
            let project = project.clone();
            list = list.child(
                h_flex().gap_2().items_center().child(div().flex_1().text_xs().child(item.content.clone())).child(
                    Button::new(("memory-delete", index)).small().label(t("settings-memory-delete")).on_click(
                        cx.listener(move |this, _, _, cx| {
                            if this.cmd_tx.unbounded_send(UiCmd::RejectMemory(id.clone())).is_err() {
                                this.link = t("settings-link-closed").to_string();
                            } else {
                                let _ =
                                    this.cmd_tx.unbounded_send(UiCmd::ListMemories { scope, project: project.clone() });
                            }
                            cx.notify();
                        }),
                    ),
                ),
            );
        }
        list.into_any_element()
    }

    /// Skills of the picked project, read-only. Skills are discovered per session, so the list is
    /// only known when the picked project owns the current session; per-project switches are K-158g.
    fn render_project_skills(&self, session_here: bool, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let mut body = v_flex()
            .gap_1()
            .child(div().font_semibold().child(t("settings-skills")))
            .child(div().text_xs().text_color(muted).child(t("settings-skills-readonly")));
        if !session_here {
            return body.child(div().text_xs().child(t("settings-skills-open-session"))).into_any_element();
        }
        if self.extensions.skills.is_empty() {
            return body.child(div().text_xs().child(t("settings-skills-empty"))).into_any_element();
        }
        for skill in &self.extensions.skills {
            let scope = match skill.scope {
                kith_protocol::extensions::ExtensionScope::Global => t("settings-skill-scope-global"),
                kith_protocol::extensions::ExtensionScope::Project => t("settings-skill-scope-project"),
            };
            body = body.child(
                v_flex()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(div().text_sm().child(skill.name.clone()))
                            .child(div().text_xs().child(scope)),
                    )
                    .when(!skill.description.is_empty(), |el| {
                        el.child(div().text_xs().text_color(muted).child(skill.description.clone()))
                    })
                    .child(div().text_xs().text_color(muted).child(skill.source.clone())),
            );
        }
        body.into_any_element()
    }

    fn render_plugin_rows(&self, project: Option<kith_protocol::ids::ProjectId>, cx: &mut Context<Self>) -> AnyElement {
        let mut body = v_flex().gap_2().child(div().font_semibold().child(t("settings-plugins")));
        if self.plugins.is_empty() {
            return body
                .child(div().text_color(cx.theme().muted_foreground).child(t("settings-plugins-empty")))
                .into_any_element();
        }
        let mode = self.current_session().map(|session| session.work_mode);
        for (index, plugin) in self.plugins.iter().enumerate() {
            if plugin.id == kith_protocol::plugins::MEMORY {
                // The Projects tab shows project memory in its own section.
                if project.is_none() {
                    body = body.child(self.memory_plugin_switch(cx));
                }
                continue;
            }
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
                let refresh = project.clone();
                global = global.child(
                    Button::new(("plugin-global", index * 3 + k))
                        .small()
                        .selected(plugin.global == value)
                        .label(t(key))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let cmd = UiCmd::SetPluginGlobal {
                                id: id.clone(),
                                enabled: value,
                                project: refresh.clone(),
                                mode,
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
                let Some(project_id) = project.clone() else { continue };
                scoped = scoped.child(
                    Button::new(("plugin-project", index * 3 + k))
                        .small()
                        .selected(plugin.project == value)
                        .label(t(key))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let cmd = UiCmd::SetProjectPlugin {
                                project: project_id.clone(),
                                id: id.clone(),
                                enabled: value,
                                mode,
                            };
                            if this.cmd_tx.unbounded_send(cmd).is_err() {
                                this.link = t("settings-link-closed").to_string();
                                cx.notify();
                            }
                        })),
                );
            }
            if project.is_none() {
                body = body.child(item.when(!plugin.project_only, |item| item.child(global)));
            } else {
                body = body.child(item.child(scoped));
            }
        }
        body.into_any_element()
    }

    /// The memory row on the Plugins tab: the same global switch as the Memory tab.
    fn memory_plugin_switch(&self, cx: &mut Context<Self>) -> AnyElement {
        let selected = self.owner_config.memory.global;
        let mut row = h_flex().gap_1().flex_wrap().child(t("settings-memory-global"));
        for (index, enabled) in [true, false].into_iter().enumerate() {
            let key = if enabled { "settings-memory-on" } else { "settings-memory-off" };
            row = row.child(
                Button::new(("memory-plugin", index))
                    .small()
                    .selected(selected == enabled)
                    .label(t(key))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_global_memory(enabled, cx))),
            );
        }
        row.into_any_element()
    }
}
