//! Local Web saved remote service management and service switching.

use super::app::AppView;
use super::i18n::t;
use super::live::UiCmd;
use super::settings::{
    action_button, settings_card, settings_empty_row, settings_icon_button, settings_note_row, settings_row,
    settings_service_row,
};
use super::settings_config::SettingsTab;
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::services::{SaveServiceRequest, TestServiceRequest};

/// Last known result of connecting to or testing one service, kept in memory per service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ServiceStatus {
    Connected,
    Failed(String),
}

pub(super) struct ConnectionForm {
    /// Service being edited; `None` adds a new one.
    pub(super) editing: Option<String>,
    pub(super) name: Entity<InputState>,
    pub(super) url: Entity<InputState>,
    pub(super) token: Entity<InputState>,
    pub(super) message: String,
}

impl ConnectionForm {
    pub fn new(window: &mut Window, cx: &mut Context<AppView>) -> Self {
        Self {
            editing: None,
            name: cx.new(|cx| InputState::new(window, cx)),
            url: cx.new(|cx| InputState::new(window, cx).placeholder("https://kith.example.com:9495")),
            token: cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("kith_dev_…")),
            message: String::new(),
        }
    }
}

impl AppView {
    pub(super) fn web_local_service_label(&self) -> String {
        let os_id = if self.web_local_os_id.is_empty() { &self.daemon_os_id } else { &self.web_local_os_id };
        super::app::local_service_name(os_id)
    }

    /// Switch the active service in local Web (`None` = local `kithd`, `Some(id)` = proxied saved service).
    pub(super) fn switch_server(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if id == self.web_active_service {
            return;
        }
        if let Some(target_id) = &id {
            let usable = self.web_services.iter().any(|s| &s.id == target_id && s.has_token);
            if !usable {
                self.open_settings_at(SettingsTab::Connection, None, window, cx);
                return;
            }
        }
        self.web_active_service = id.clone();
        self.epoch = self.epoch.saturating_add(1);
        self.current = None;
        self.sessions.clear();
        self.archived_sessions.clear();
        self.projects.clear();
        self.draft_project = None;
        self.draft_git_branch = None;
        self.queued.clear();
        self.queue_editor = None;
        self.approval = None;
        self.question = None;
        self.git_status = None;
        self.git_diffs.clear();
        self.tool_diffs.clear();
        self.inline_diffs.clear();
        self.tabs.clear();
        self.file_tree.set_root(None);
        self.local_remote = None;
        self.local_remote_error = None;
        self.devices.clear();
        self.devices_forbidden = false;
        self.owner_password_enabled = None;
        self.daemon_version = None;
        self.daemon_os_id.clear();
        self.daemon_os.clear();
        self.link = t("link-connecting").to_string();
        self.reset_transcript(cx);
        if self.cmd_tx.unbounded_send(UiCmd::SwitchService { id, epoch: self.epoch }).is_err() {
            self.link = t("settings-link-closed").to_string();
        }
        cx.notify();
    }

    pub(super) fn edit_service(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.settings.as_mut() else { return };
        let existing = id.as_deref().and_then(|id| self.web_services.iter().find(|s| s.id == id)).cloned();
        let (name, url) = match &existing {
            Some(service) => (service.name.clone(), service.url.clone()),
            None => (String::new(), String::new()),
        };
        page.connection.editing = existing.map(|s| s.id);
        page.connection.message.clear();
        page.connection.name.update(cx, |input, cx| input.set_value(name, window, cx));
        page.connection.url.update(cx, |input, cx| input.set_value(url, window, cx));
        page.connection.token.update(cx, |input, cx| input.set_value(String::new(), window, cx));
        cx.notify();
    }

    pub(super) fn remove_service(&mut self, id: String, _window: &mut Window, cx: &mut Context<Self>) {
        if self.cmd_tx.unbounded_send(UiCmd::DeleteService(id)).is_err()
            && let Some(page) = self.settings.as_mut()
        {
            page.connection.message = t("settings-link-closed").to_string();
        }
        cx.notify();
    }

    pub(super) fn test_service(&mut self, id: Option<String>, _window: &mut Window, cx: &mut Context<Self>) {
        let cmd = match id {
            None => UiCmd::TestLocalService,
            Some(id) => UiCmd::TestService {
                key: id.clone(),
                request: TestServiceRequest { id: Some(id), url: String::new(), token: None },
            },
        };
        let _ = self.cmd_tx.unbounded_send(cmd);
        cx.notify();
    }

    pub(super) fn check_server(&mut self, save: bool, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.settings.as_mut() else { return };
        let editing = page.connection.editing.clone();
        let name = page.connection.name.read(cx).value().trim().to_owned();
        let url = page.connection.url.read(cx).value().trim().to_owned();
        let token = page.connection.token.read(cx).value().trim().to_owned();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            page.connection.message = t("server-invalid").to_string();
            cx.notify();
            return;
        }
        let existing_same_url = editing
            .as_deref()
            .and_then(|id| self.web_services.iter().find(|s| s.id == id))
            .is_some_and(|s| s.has_token && s.url.trim_end_matches('/') == url.trim_end_matches('/'));
        if token.is_empty() && !existing_same_url {
            page.connection.message = t("server-missing-token").to_string();
            cx.notify();
            return;
        }
        page.connection.message = t("link-connecting").to_string();
        let token_opt = if token.is_empty() { None } else { Some(token) };
        let cmd = if save {
            UiCmd::SaveService { id: editing, request: SaveServiceRequest { name, url, token: token_opt } }
        } else {
            UiCmd::TestService {
                key: "__form__".to_owned(),
                request: TestServiceRequest { id: editing, url, token: token_opt },
            }
        };
        if self.cmd_tx.unbounded_send(cmd).is_err()
            && let Some(page) = self.settings.as_mut()
        {
            page.connection.message = t("settings-link-closed").to_string();
        }
        cx.notify();
    }

    pub(super) fn connection_panel(&self, form: &ConnectionForm, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let menu_rows = self.service_menu_rows();
        let avatar_meta = |target_id: Option<&str>| -> (&str, Hsla) {
            menu_rows.iter().find(|row| row.id.as_deref() == target_id).map_or(("", kit.status_unknown), |row| {
                (row.os_id.as_str(), super::sidebar::service_card_dot(row, &kit))
            })
        };
        let (local_os_id, local_dot) = avatar_meta(None);
        let local_card = settings_card(
            &theme,
            &kit,
            t("server-this-device"),
            vec![settings_service_row(
                &theme,
                local_os_id,
                local_dot,
                self.web_local_service_label().into(),
                match self.web_service_status.get("") {
                    Some(ServiceStatus::Failed(error)) => Some(error.clone().into()),
                    _ => None,
                },
                h_flex()
                    .gap(px(tokens::SPACE_1))
                    .child(
                        settings_icon_button(
                            "service-test-local",
                            gpui_kit::assets::IconName::PlugZap,
                            t("settings-provider-test"),
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.test_service(None, window, cx))),
                    )
                    .into_any_element(),
            )],
        );
        let mut remote_rows: Vec<AnyElement> = Vec::new();
        if self.web_services.is_empty() {
            remote_rows.push(settings_empty_row(gpui_kit::component::IconName::Inbox, t("server-other-empty")));
            remote_rows.push(settings_note_row(&theme, t("server-other-computers-hint")));
        }
        for service in &self.web_services {
            let id = service.id.clone();
            let (os_id, dot) = avatar_meta(Some(id.as_str()));
            let description = match self.web_service_status.get(&id) {
                Some(ServiceStatus::Failed(error)) => format!("{} · {error}", service.url),
                _ => service.url.clone(),
            };
            let (test_id, edit_id, remove_id) = (id.clone(), id.clone(), id.clone());
            remote_rows.push(settings_service_row(
                &theme,
                os_id,
                dot,
                SharedString::from(service.label()),
                Some(description.into()),
                h_flex()
                    .gap(px(tokens::SPACE_1))
                    .child(
                        settings_icon_button(
                            SharedString::from(format!("service-test-{id}")),
                            gpui_kit::assets::IconName::PlugZap,
                            t("settings-provider-test"),
                        )
                        .on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.test_service(Some(test_id.clone()), window, cx)
                            }),
                        ),
                    )
                    .child(
                        settings_icon_button(
                            SharedString::from(format!("service-edit-{id}")),
                            gpui_kit::assets::IconName::Pencil,
                            t("server-edit"),
                        )
                        .on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.edit_service(Some(edit_id.clone()), window, cx)
                            }),
                        ),
                    )
                    .child(
                        settings_icon_button(
                            SharedString::from(format!("service-remove-{id}")),
                            gpui_kit::assets::IconName::Trash,
                            t("server-remove"),
                        )
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.remove_service(remove_id.clone(), window, cx)),
                        ),
                    )
                    .into_any_element(),
            ));
        }
        let others_card = settings_card(&theme, &kit, t("server-other-computers"), remote_rows);

        let mut form_rows = vec![
            settings_row(
                &theme,
                t("server-name"),
                None,
                Input::new(&form.name).w(px(tokens::SETTINGS_CONTROL_WIDTH)).into_any_element(),
            ),
            settings_row(
                &theme,
                t("server-url"),
                None,
                Input::new(&form.url).w(px(tokens::SETTINGS_CONTROL_WIDTH)).into_any_element(),
            ),
            settings_row(
                &theme,
                div()
                    .id("server-token-label")
                    .tooltip(|window, cx| crate::tooltip::caption_tooltip(t("server-hint"), window, cx))
                    .child(t("server-token")),
                None,
                Input::new(&form.token).w(px(tokens::SETTINGS_CONTROL_WIDTH)).into_any_element(),
            ),
        ];
        if kith_protocol::services::insecure_server(&form.url.read(cx).value()) {
            form_rows.push(
                div()
                    .py(px(tokens::SPACE_2))
                    .text_ui_small()
                    .text_color(theme.danger)
                    .child(t("server-insecure"))
                    .into_any_element(),
            );
        }
        let editing = form.editing.is_some();
        form_rows.push(
            h_flex()
                .w_full()
                .min_h(px(tokens::SETTINGS_ROW_HEIGHT))
                .items_center()
                .justify_end()
                .gap(px(tokens::SPACE_2))
                .py(px(tokens::SETTINGS_ROW_PAD_Y))
                .when(editing, |row| {
                    row.child(
                        action_button(Button::new("cancel-server"))
                            .label(t("server-cancel"))
                            .on_click(cx.listener(|this, _, window, cx| this.edit_service(None, window, cx))),
                    )
                })
                .child(
                    action_button(Button::new("test-server"))
                        .label(t("settings-provider-test"))
                        .on_click(cx.listener(|this, _, window, cx| this.check_server(false, window, cx))),
                )
                .child(
                    action_button(Button::new("save-server"))
                        .primary()
                        .label(t("server-save"))
                        .on_click(cx.listener(|this, _, window, cx| this.check_server(true, window, cx))),
                )
                .into_any_element(),
        );
        if !form.message.is_empty() {
            form_rows.push(
                div()
                    .py(px(tokens::SPACE_2))
                    .text_ui_small()
                    .text_color(theme.kit().text_muted)
                    .child(form.message.clone())
                    .into_any_element(),
            );
        }
        let title = if editing { t("server-edit-service") } else { t("server-add") };
        v_flex()
            .gap(px(tokens::SPACE_4))
            .child(local_card)
            .child(others_card)
            .child(settings_card(&theme, &kit, title, form_rows))
            .into_any_element()
    }
}
