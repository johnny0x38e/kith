//! Local Web saved remote service management and service switching.

use super::app::AppView;
use super::error_ui;
use super::i18n::t;
use super::live::UiCmd;
use super::service_dialog::ServiceFieldError;
use super::settings::{
    settings_card, settings_card_with_header, settings_empty_row, settings_icon_button, settings_note_row,
    settings_service_row,
};
use super::settings_config::SettingsTab;
use crate::theme::{KithTheme as _, tokens};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;
use kith_protocol::services::{SaveServiceRequest, SavedServiceSummary, TestServiceRequest};

fn server_origin(raw: &str) -> Option<String> {
    let url = web_sys::Url::new(raw.trim()).ok()?;
    if !matches!(url.protocol().as_str(), "http:" | "https:") || url.hostname().is_empty() {
        return None;
    }
    let origin = url.origin();
    (url.href() == format!("{origin}/")).then_some(origin)
}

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
    pub(super) dialog: Option<gpui_kit::component::dialog::DialogId>,
    pub(super) revision: u64,
    pub(super) busy: bool,
    pub(super) show_validation: bool,
    pub(super) failure: Option<String>,
}

impl ConnectionForm {
    pub fn new(window: &mut Window, cx: &mut Context<AppView>) -> Self {
        Self {
            editing: None,
            name: cx.new(|cx| InputState::new(window, cx)),
            url: cx.new(|cx| InputState::new(window, cx).placeholder("https://kith.example.com:9495")),
            token: cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("kith_dev_…")),
            dialog: None,
            revision: 0,
            busy: false,
            show_validation: false,
            failure: None,
        }
    }

    pub(super) fn candidate(
        &self,
        services: &[SavedServiceSummary],
        cx: &App,
    ) -> Result<SaveServiceRequest, ServiceFieldError> {
        let url = server_origin(&self.url.read(cx).value()).ok_or(ServiceFieldError::InvalidUrl)?;
        let token = self.token.read(cx).value();
        let token = token.trim();
        let can_reuse_token = self.editing.as_ref().is_some_and(|id| {
            services.iter().any(|service| &service.id == id && service.has_token && service.url == url)
        });
        if token.is_empty() && !can_reuse_token {
            return Err(ServiceFieldError::MissingToken);
        }
        Ok(SaveServiceRequest {
            name: self.name.read(cx).value().trim().to_owned(),
            url,
            token: (!token.is_empty()).then(|| token.to_owned()),
        })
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
        self.clear_session_cache();
        self.epoch = self.epoch.saturating_add(1);
        self.current = None;
        self.sessions.clear();
        self.regenerating_titles.clear();
        self.server_title_generating.clear();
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
        page.connection.busy = false;
        page.connection.name.update(cx, |input, cx| input.set_value(name, window, cx));
        page.connection.url.update(cx, |input, cx| input.set_value(url, window, cx));
        page.connection.token.update(cx, |input, cx| input.set_value(String::new(), window, cx));
        self.open_service_dialog(window, cx);
        cx.notify();
    }

    pub(super) fn remove_service(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.cmd_tx.unbounded_send(UiCmd::DeleteService(id)).is_err() {
            error_ui::push_error(t("settings-link-closed"), window, cx);
        }
        cx.notify();
    }

    pub(super) fn test_service(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let cmd = match id {
            None => UiCmd::TestLocalService,
            Some(id) => UiCmd::TestService {
                key: id.clone(),
                request: TestServiceRequest { id: Some(id), url: String::new(), token: None },
            },
        };
        if self.cmd_tx.unbounded_send(cmd).is_err() {
            error_ui::push_error(t("settings-link-closed"), window, cx);
        }
        cx.notify();
    }

    pub(super) fn check_server(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.settings.as_mut() else { return };
        let form = &mut page.connection;
        if form.busy {
            return;
        }
        form.show_validation = true;
        form.failure = None;
        let request = match form.candidate(&self.web_services, cx) {
            Ok(request) => request,
            Err(error) => {
                error.focus(form, window, cx);
                cx.notify();
                return;
            }
        };
        let editing = form.editing.clone();
        let revision = form.revision;
        form.busy = true;
        let cmd = if save {
            UiCmd::SaveService { id: editing, request, revision }
        } else {
            UiCmd::TestService {
                key: format!("__form__{revision}"),
                request: TestServiceRequest { id: editing, url: request.url, token: request.token },
            }
        };
        if self.cmd_tx.unbounded_send(cmd).is_err()
            && let Some(page) = self.settings.as_mut()
        {
            page.connection.busy = false;
            page.connection.failure = Some(t("settings-link-closed").to_string());
        }
        cx.notify();
    }

    pub(super) fn connection_panel(&self, _form: &ConnectionForm, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let menu_rows = self.service_menu_rows();
        let avatar_meta = |target_id: Option<&str>| -> (&str, Hsla) {
            menu_rows.iter().find(|row| row.id.as_deref() == target_id).map_or(("", kit.status_unknown), |row| {
                (row.os_id.as_str(), super::sidebar::service_card_dot(row, &kit))
            })
        };
        let (local_os_id, local_dot) = avatar_meta(None);
        let local_error = match self.web_service_status.get("") {
            Some(ServiceStatus::Failed(error)) => Some(error.clone()),
            _ => None,
        };
        let local_row = settings_service_row(
            &theme,
            local_os_id,
            local_dot,
            self.web_local_service_label().into(),
            None,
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
        );
        let local_rows = vec![if let Some(error) = local_error {
            v_flex()
                .w_full()
                .gap(px(tokens::SPACE_1))
                .pb(px(tokens::SPACE_2))
                .child(local_row)
                .child(error_ui::error_inline_note("service-error-local", error.into(), &theme))
                .into_any_element()
        } else {
            local_row
        }];
        let local_card = settings_card(&theme, &kit, t("server-this-device"), local_rows);
        let mut remote_rows: Vec<AnyElement> = Vec::new();
        if self.web_services.is_empty() {
            remote_rows.push(settings_empty_row(gpui_kit::component::IconName::Inbox, t("server-other-empty")));
            remote_rows.push(settings_note_row(&theme, t("server-other-computers-hint")));
        }
        for service in &self.web_services {
            let id = service.id.clone();
            let (os_id, dot) = avatar_meta(Some(id.as_str()));
            let service_error = match self.web_service_status.get(&id) {
                Some(ServiceStatus::Failed(error)) => Some(error.clone()),
                _ => None,
            };
            let (test_id, edit_id, remove_id) = (id.clone(), id.clone(), id.clone());
            let row =
                settings_service_row(
                    &theme,
                    os_id,
                    dot,
                    SharedString::from(service.label()),
                    Some(service.url.clone().into()),
                    h_flex()
                        .gap(px(tokens::SPACE_1))
                        .child(
                            settings_icon_button(
                                SharedString::from(format!("service-test-{id}")),
                                gpui_kit::assets::IconName::PlugZap,
                                t("settings-provider-test"),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.test_service(Some(test_id.clone()), window, cx)
                            })),
                        )
                        .child(
                            settings_icon_button(
                                SharedString::from(format!("service-edit-{id}")),
                                gpui_kit::assets::IconName::Pencil,
                                t("server-edit"),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.edit_service(Some(edit_id.clone()), window, cx)
                            })),
                        )
                        .child(
                            settings_icon_button(
                                SharedString::from(format!("service-remove-{id}")),
                                gpui_kit::assets::IconName::Trash,
                                t("server-remove"),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.remove_service(remove_id.clone(), window, cx)
                            })),
                        )
                        .into_any_element(),
                );
            if let Some(error) = service_error {
                remote_rows.push(
                    v_flex()
                        .w_full()
                        .gap(px(tokens::SPACE_1))
                        .pb(px(tokens::SPACE_2))
                        .child(row)
                        .child(error_ui::error_inline_note(format!("service-error-{id}"), error.into(), &theme))
                        .into_any_element(),
                );
            } else {
                remote_rows.push(row);
            }
        }
        let add = settings_icon_button("service-add", gpui_kit::assets::IconName::Plus, t("server-add"))
            .on_click(cx.listener(|this, _, window, cx| this.edit_service(None, window, cx)));
        let others_card = settings_card_with_header(
            &theme,
            &kit,
            t("server-other-computers"),
            Some(add.into_any_element()),
            remote_rows,
        );

        v_flex().gap(px(tokens::SPACE_4)).child(local_card).child(others_card).into_any_element()
    }
}
