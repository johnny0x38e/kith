use super::app::AppView;
use super::connection::ConnectionForm;
use super::i18n::t;
use super::session_actions::{dialog_action_button, dialog_actions, dialog_form, form_dialog_content, titled_dialog};
use super::settings::settings_dialog_field;
use crate::theme::{KithTextStyle as _, tokens};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputGroup, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Theme, WindowExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_SERVICE_DIALOG: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ServiceFieldError {
    InvalidUrl,
    MissingToken,
}

impl ServiceFieldError {
    fn message(self) -> SharedString {
        t(match self {
            Self::InvalidUrl => "server-invalid",
            Self::MissingToken => "server-missing-token",
        })
    }

    pub(super) fn focus(self, form: &ConnectionForm, window: &mut Window, cx: &mut App) {
        let input = match self {
            Self::InvalidUrl => &form.url,
            Self::MissingToken => &form.token,
        };
        input.focus_handle(cx).focus(window, cx);
    }
}

fn service_field(
    id: &'static str,
    label: SharedString,
    hint: SharedString,
    input: &Entity<InputState>,
    busy: bool,
    error: Option<ServiceFieldError>,
    theme: &Theme,
) -> AnyElement {
    let control = v_flex()
        .gap(px(tokens::SPACE_1))
        .child(
            InputGroup::new(id)
                .disabled(busy)
                .invalid(error.is_some())
                .input(Input::new(input).aria_label(label.clone())),
        )
        .when_some(error, |field, error| {
            field.child(
                div()
                    .id(SharedString::from(format!("{id}-error")))
                    .test_support()
                    .text_ui_small()
                    .text_color(theme.danger)
                    .child(error.message()),
            )
        });
    settings_dialog_field(theme, label, Some(hint), control)
}

struct ServiceDialog {
    app: WeakEntity<AppView>,
    _subscription: Subscription,
    _url_subscription: Subscription,
    _token_subscription: Subscription,
}

impl Render for ServiceDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app) = self.app.upgrade() else { return div().into_any_element() };
        let app = app.read(cx);
        let Some(page) = &app.settings else { return div().into_any_element() };
        let form = &page.connection;
        let busy = form.busy;
        #[cfg(feature = "gpui")]
        let services = &app.services;
        #[cfg(not(feature = "gpui"))]
        let services = &app.web_services;
        let error = if form.show_validation { form.candidate(services, cx).err() } else { None };
        let insecure = kith_protocol::services::insecure_server(&form.url.read(cx).value());
        let app_test = self.app.clone();
        let app_save = self.app.clone();
        let app_cancel = self.app.clone();
        let theme = cx.theme().clone();
        let body = v_flex()
            .id("service-dialog")
            .test_support()
            .w_full()
            .gap(px(tokens::SPACE_3))
            .child(settings_dialog_field(&theme, t("server-name"), None, Input::new(&form.name).disabled(busy)))
            .child(service_field(
                "service-url",
                t("server-url"),
                t("server-url-hint"),
                &form.url,
                busy,
                error.filter(|error| *error == ServiceFieldError::InvalidUrl),
                &theme,
            ))
            .child(service_field(
                "service-token",
                t("server-token"),
                t("server-token-hint"),
                &form.token,
                busy,
                error.filter(|error| *error == ServiceFieldError::MissingToken),
                &theme,
            ))
            .when(insecure, |col| {
                col.child(div().text_ui_small().text_color(theme.danger).child(t("server-insecure")))
            });
        let actions = dialog_actions()
            .child(dialog_action_button(Button::new("cancel-server")).ghost().label(t("server-cancel")).on_click(
                move |_, window, cx| {
                    let _ = app_cancel.update(cx, |view, cx| view.close_service_dialog(window, cx));
                },
            ))
            .child(
                dialog_action_button(Button::new("test-server"))
                    .label(t("settings-provider-test"))
                    .disabled(busy)
                    .on_click(move |_, window, cx| {
                        let _ = app_test.update(cx, |view, cx| view.check_server(false, window, cx));
                    }),
            )
            .child(
                dialog_action_button(Button::new("save-server"))
                    .primary()
                    .label(t("server-save"))
                    .disabled(busy)
                    .on_click(move |_, window, cx| {
                        let _ = app_save.update(cx, |view, cx| view.check_server(true, window, cx));
                    }),
            );
        dialog_form(body, actions)
    }
}

impl AppView {
    pub(super) fn open_service_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.settings.as_mut() else { return };
        if let Some(id) = page.connection.dialog.take() {
            window.close_dialog_by_id(id, cx);
        }
        page.connection.show_validation = false;
        page.connection.revision = NEXT_SERVICE_DIALOG.fetch_add(1, Ordering::Relaxed);
        let revision = page.connection.revision;
        let title = if page.connection.editing.is_some() { t("server-edit-service") } else { t("server-add") };
        let focus = page.connection.name.focus_handle(cx);
        let url = page.connection.url.clone();
        let token = page.connection.token.clone();
        let app = cx.entity();
        let dialog_view = cx.new(|cx| ServiceDialog {
            app: app.downgrade(),
            _subscription: cx.observe(&app, |_, _, cx| cx.notify()),
            _url_subscription: cx.observe(&url, |_, _, cx| cx.notify()),
            _token_subscription: cx.observe(&token, |_, _, cx| cx.notify()),
        });
        let weak = app.downgrade();
        let id = window.open_dialog(cx, move |dialog, _, cx| {
            let weak = weak.clone();
            let dialog = titled_dialog(dialog, title.clone(), cx);
            form_dialog_content(dialog, dialog_view.clone()).overlay_closable(false).on_cancel(move |_, _, cx| {
                let _ = weak.update(cx, |view, cx| {
                    if let Some(page) = view.settings.as_mut()
                        && page.connection.revision == revision
                    {
                        page.connection.dialog = None;
                        page.connection.revision = 0;
                        page.connection.busy = false;
                        cx.notify();
                    }
                });
                true
            })
        });
        if let Some(page) = self.settings.as_mut() {
            page.connection.dialog = Some(id);
        }
        focus.focus(window, cx);
    }

    pub(super) fn close_service_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = self.settings.as_mut() {
            page.connection.revision = 0;
            page.connection.busy = false;
            if let Some(id) = page.connection.dialog.take() {
                window.close_dialog_by_id(id, cx);
            }
        }
        cx.notify();
    }
}
