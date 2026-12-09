use super::app::AppView;
use super::chat::mode_key;
use super::i18n::{set_ui_locale, t, ui_locale};
use super::live::{UiCmd, kith_home};
use super::preferences::Preferences;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Selectable as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::permission::PermissionMode;

pub(super) struct SettingsPage {
    model: Entity<InputState>,
    mode: Option<PermissionMode>,
    error: Option<String>,
}

const MODES: [PermissionMode; 5] = [
    PermissionMode::Manual,
    PermissionMode::Plan,
    PermissionMode::AcceptEdits,
    PermissionMode::Auto,
    PermissionMode::DontAsk,
];

impl AppView {
    pub(super) fn show_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            return;
        }
        let (prefs, error) = match Preferences::load(&kith_home()) {
            Ok(prefs) => (prefs, None),
            Err(err) => (Preferences::default(), Some(err.to_string())),
        };
        let model = cx.new(|cx| {
            InputState::new(window, cx).placeholder("provider/model").default_value(prefs.model.unwrap_or_default())
        });
        self.settings = Some(SettingsPage { model, mode: prefs.mode, error });
        cx.notify();
    }

    fn save_settings(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &mut self.settings else { return };
        let input = page.model.read(cx).value();
        let spec = input.trim();
        if !spec.is_empty()
            && !spec
                .split_once('/')
                .is_some_and(|(p, m)| !p.is_empty() && !m.is_empty() && !spec.contains(char::is_whitespace))
        {
            page.error = Some(t("settings-invalid-model").to_string());
        } else {
            let result = Preferences::load(&kith_home()).and_then(|mut prefs| {
                prefs.model = (!spec.is_empty()).then(|| spec.to_owned());
                prefs.mode = page.mode;
                prefs.save(&kith_home())
            });
            match result {
                Ok(()) => self.settings = None,
                Err(err) => page.error = Some(err.to_string()),
            }
        }
        cx.notify();
    }

    fn change_language(&mut self, locale: &str, window: &mut Window, cx: &mut Context<Self>) {
        let result = Preferences::load(&kith_home()).and_then(|mut prefs| {
            prefs.locale = Some(locale.to_owned());
            prefs.save(&kith_home())
        });
        match result {
            Ok(()) => {
                let connecting = self.link == t("link-connecting").as_ref();
                set_ui_locale(locale);
                self.composer.update(cx, |s, cx| s.set_placeholder(t("chat-placeholder"), window, cx));
                if connecting {
                    self.link = t("link-connecting").to_string();
                }
            }
            Err(err) => {
                if let Some(page) = &mut self.settings {
                    page.error = Some(err.to_string());
                }
            }
        }
        cx.notify();
    }

    pub(super) fn render_settings(&self, page: &SettingsPage, cx: &mut Context<Self>) -> AnyElement {
        let mut modes = h_flex().gap_1().flex_wrap();
        for (index, mode) in std::iter::once(None).chain(MODES.map(Some)).enumerate() {
            modes = modes.child(
                Button::new(("default-mode", index))
                    .small()
                    .selected(page.mode == mode)
                    .label(t(mode.map(mode_key).unwrap_or("settings-profile-default")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(page) = &mut this.settings {
                            page.mode = mode;
                        }
                        cx.notify();
                    })),
            );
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
            .child(div().font_semibold().child(t("settings-new")))
            .child(t("settings-model"))
            .child(Input::new(&page.model))
            .child(t("settings-default-mode"))
            .child(modes)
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
        div()
            .id("settings-scroll")
            .size_full()
            .overflow_y_scroll()
            .child(body.when(!self.link.is_empty(), |el| el.child(self.link.clone())))
            .into_any_element()
    }
}
