use super::app::AppView;
use super::i18n::t;
use super::session_actions::dialog_action_button;
use super::settings::settings_dialog_field;
use crate::theme::{KithTextStyle as _, tokens};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_SERVICE_DIALOG: AtomicU64 = AtomicU64::new(1);

struct ServiceDialog {
    app: WeakEntity<AppView>,
    _subscription: Subscription,
    _url_subscription: Subscription,
}

impl Render for ServiceDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app) = self.app.upgrade() else { return div().into_any_element() };
        let Some(page) = &app.read(cx).settings else { return div().into_any_element() };
        let form = &page.connection;
        let name = form.name.clone();
        let url = form.url.clone();
        let token = form.token.clone();
        let busy = form.busy;
        let insecure = kith_protocol::services::insecure_server(&url.read(cx).value());
        let app_test = self.app.clone();
        let app_save = self.app.clone();
        let app_cancel = self.app.clone();
        let theme = cx.theme().clone();
        v_flex()
            .id("service-dialog")
            .test_support()
            .w_full()
            .gap(px(tokens::SPACE_3))
            .child(settings_dialog_field(&theme, t("server-name"), None, Input::new(&name).disabled(busy)))
            .child(settings_dialog_field(
                &theme,
                t("server-url"),
                Some(t("server-url-hint")),
                Input::new(&url).disabled(busy),
            ))
            .child(settings_dialog_field(
                &theme,
                t("server-token"),
                Some(t("server-token-hint")),
                Input::new(&token).disabled(busy),
            ))
            .when(insecure, |col| col.child(div().text_ui_small().text_color(theme.danger).child(t("server-insecure"))))
            .child(
                h_flex()
                    .w_full()
                    .justify_end()
                    .gap(px(tokens::SPACE_2))
                    .child(
                        dialog_action_button(Button::new("cancel-server")).ghost().label(t("server-cancel")).on_click(
                            move |_, window, cx| {
                                let _ = app_cancel.update(cx, |view, cx| view.close_service_dialog(window, cx));
                            },
                        ),
                    )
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
                    ),
            )
            .into_any_element()
    }
}

impl AppView {
    pub(super) fn open_service_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.settings.as_mut() else { return };
        if let Some(id) = page.connection.dialog.take() {
            window.close_dialog_by_id(id, cx);
        }
        page.connection.revision = NEXT_SERVICE_DIALOG.fetch_add(1, Ordering::Relaxed);
        let revision = page.connection.revision;
        let title = if page.connection.editing.is_some() { t("server-edit-service") } else { t("server-add") };
        let focus = page.connection.name.focus_handle(cx);
        let url = page.connection.url.clone();
        let app = cx.entity();
        let dialog_view = cx.new(|cx| ServiceDialog {
            app: app.downgrade(),
            _subscription: cx.observe(&app, |_, _, cx| cx.notify()),
            _url_subscription: cx.observe(&url, |_, _, cx| cx.notify()),
        });
        let weak = app.downgrade();
        let id = window.open_dialog(cx, move |dialog, _, _| {
            let weak = weak.clone();
            let close = weak.clone();
            dialog
                .w(px(tokens::DIALOG_WIDTH))
                .rounded(px(tokens::CARD_RADIUS))
                .close_button(false)
                .overlay_closable(false)
                .title(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .pb(px(tokens::DIALOG_TITLE_GAP - tokens::SPACE_2))
                        .child(div().text_dialog_title().child(title.clone()))
                        .child(
                            Button::new("dialog-close")
                                .small()
                                .ghost()
                                .icon(gpui_kit::component::IconName::Close)
                                .on_click(move |_, window, cx| {
                                    let _ = close.update(cx, |view, cx| view.close_service_dialog(window, cx));
                                }),
                        ),
                )
                .child(dialog_view.clone())
                .on_cancel(move |_, _, cx| {
                    let _ = weak.update(cx, |view, _| {
                        if let Some(page) = view.settings.as_mut()
                            && page.connection.revision == revision
                        {
                            page.connection.dialog = None;
                            page.connection.revision = 0;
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
