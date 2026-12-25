use super::{AppView, t, tokens};
use crate::session_actions::{
    dialog_action_button, dialog_alert_description, dialog_alert_title, form_dialog_content, titled_dialog,
};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{ButtonVariant, ButtonVariants as _};
use gpui_kit::component::dialog::DialogClose;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, WindowExt as _};
use gpui_kit::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsEditor {
    Provider,
    AddModel,
    ModelParameters,
    Memory,
    Mcp,
    Rule,
    LoginQr,
    WebFetchDomains,
}

type RenderForm = dyn Fn(&AppView, &mut Context<AppView>) -> AnyElement;

struct SettingsForm {
    app: WeakEntity<AppView>,
    render_form: Box<RenderForm>,
    _subscription: Subscription,
}

impl Render for SettingsForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.app.update(cx, |view, cx| (self.render_form)(view, cx)).unwrap_or_else(|_| div().into_any_element())
    }
}

impl AppView {
    pub(crate) fn open_settings_editor(
        &mut self,
        editor: SettingsEditor,
        title: SharedString,
        render_form: impl Fn(&AppView, &mut Context<Self>) -> AnyElement + 'static,
        cancel: fn(&mut Self) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = &mut self.settings else { return };
        if page.editor_dialog.is_some() {
            return;
        }
        page.editor_failure = None;
        let app = cx.entity();
        let form = cx.new(|cx| SettingsForm {
            app: app.downgrade(),
            render_form: Box::new(render_form),
            _subscription: cx.observe(&app, |_, _, cx| cx.notify()),
        });
        let app = app.downgrade();
        let id = window.open_dialog(cx, move |dialog, _, cx| {
            let app = app.clone();
            let dialog = titled_dialog(dialog, title.clone(), cx);
            form_dialog_content(dialog, form.clone()).overlay_closable(false).on_cancel(move |_, _, cx| {
                app.update(cx, |view, cx| {
                    if !cancel(view) {
                        return false;
                    }
                    if let Some(page) = &mut view.settings
                        && page.editor_dialog.is_some_and(|(active, _)| active == editor)
                    {
                        page.editor_dialog = None;
                    }
                    cx.notify();
                    true
                })
                .unwrap_or(true)
            })
        });
        if let Some(page) = &mut self.settings {
            page.editor_dialog = Some((editor, id));
        }
        cx.notify();
    }

    pub(crate) fn close_settings_editor(
        &mut self,
        editor: SettingsEditor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(page) = &mut self.settings
            && let Some((active, id)) = page.editor_dialog
            && active == editor
        {
            page.editor_dialog = None;
            window.close_dialog_by_id(id, cx);
            cx.notify();
        }
    }
}

pub(crate) fn cancel_button(id: &'static str, label: SharedString, disabled: bool) -> impl IntoElement {
    div().id(id).test_support().flex_none().child(
        DialogClose::new().trigger(|button| dialog_action_button(button).ghost().label(label).disabled(disabled)),
    )
}

pub(crate) fn confirm_delete(
    title: SharedString,
    description: SharedString,
    window: &mut Window,
    cx: &mut Context<AppView>,
    on_confirm: impl Fn(&mut AppView, &mut Window, &mut Context<AppView>) -> bool + 'static,
) {
    let app = cx.entity().downgrade();
    let on_confirm = std::rc::Rc::new(on_confirm);
    window.open_alert_dialog(cx, move |alert, _, cx| {
        let app = app.clone();
        let on_confirm = on_confirm.clone();
        alert
            .width(px(tokens::DIALOG_WIDTH))
            .px(px(tokens::DIALOG_PADDING_X))
            .py(px(tokens::DIALOG_PADDING_Y))
            .rounded(px(tokens::CARD_RADIUS))
            .bg(cx.theme().background)
            .gap(px(tokens::DIALOG_SECTION_GAP))
            .title(dialog_alert_title(title.clone()))
            .description(dialog_alert_description(description.clone()))
            .confirm()
            .cancel_text(t("session-checkpoint-cancel"))
            .ok_text(t("settings-rule-delete"))
            .ok_variant(ButtonVariant::Danger)
            .on_ok(move |_, window, cx| app.update(cx, |view, cx| on_confirm(view, window, cx)).unwrap_or(true))
    });
}
