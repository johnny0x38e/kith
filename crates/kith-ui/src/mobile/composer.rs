//! Compact single-row pill mobile composer with a merged `+` options panel.

use crate::app::AppView;
use crate::i18n::t;
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use crate::tooltip::CaptionTooltipExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

impl AppView {
    /// Render the compact single-row pill mobile composer with a merged `+` actions/options panel.
    pub(super) fn render_mobile_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let model = self.active_model_spec().unwrap_or_default();
        let focused = self.composer.focus_handle(cx).is_focused(window);
        let images_supported = self.current_model_supports_images();
        let controls_open = self.mobile.composer_controls_open;
        let paste_view = cx.weak_entity();

        let editor = div()
            .flex_1()
            .min_w_0()
            .min_h(px(tokens::MOBILE_COMPOSER_SEND_SIZE))
            .flex()
            .items_center()
            .px(px(tokens::SPACE_1))
            .child(
                div().w_full().min_w_0().child(
                    Textarea::new(&self.composer)
                        .bordered(false)
                        .appearance(false)
                        .max_h(px(tokens::MOBILE_COMPOSER_MAX_HEIGHT))
                        .on_paste(move |item, window, cx| {
                            paste_view.update(cx, |this, cx| this.paste_images(item, window, cx)).unwrap_or(false)
                        }),
                ),
            );

        let plus_hint = t("mobile-composer-options");
        let plus_button = Button::new("mobile-composer-options")
            .ghost()
            .h(px(tokens::MOBILE_COMPOSER_SEND_SIZE))
            .w(px(tokens::MOBILE_COMPOSER_SEND_SIZE))
            .p_0()
            .rounded(px(tokens::RADIUS_PILL))
            .accessibility_label(plus_hint.clone())
            .caption_tooltip(plus_hint)
            .when(controls_open, |btn| btn.bg(kit.row_active))
            .child(Icon::new(IconName::Plus).size(px(tokens::MOBILE_ICON_SIZE)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.mobile.toggle_composer_controls();
                cx.notify();
            }));

        let pill_row = h_flex()
            .w_full()
            .min_w_0()
            .items_end()
            .gap(px(tokens::SPACE_1))
            .child(plus_button)
            .child(editor)
            .child(self.send_or_stop(window, cx));

        let options_panel = controls_open.then(|| {
            let attach_tip = if images_supported { t("chat-attach") } else { t("chat-images-unsupported") };
            let attach_button = Button::new("mobile-attach")
                .ghost()
                .h(px(tokens::MOBILE_COMPOSER_TRIGGER_HEIGHT))
                .px(px(tokens::COMPOSER_TRIGGER_PAD_START))
                .rounded(px(tokens::CONTROL_RADIUS))
                .caption_tooltip(attach_tip)
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(tokens::SPACE_1_5))
                        .text_ui_small()
                        .text_color(theme.foreground.opacity(0.86))
                        .child(Icon::new(IconName::Image).size(px(tokens::ICON_SIZE_SMALL)))
                        .child(t("chat-attach-image")),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.mobile.close_composer_controls();
                    this.pick_images(window, cx);
                }));
            let attach_file_button = Button::new("mobile-attach-file")
                .ghost()
                .h(px(tokens::MOBILE_COMPOSER_TRIGGER_HEIGHT))
                .px(px(tokens::COMPOSER_TRIGGER_PAD_START))
                .rounded(px(tokens::CONTROL_RADIUS))
                .caption_tooltip(t("chat-attach-file"))
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(tokens::SPACE_1_5))
                        .text_ui_small()
                        .text_color(theme.foreground.opacity(0.86))
                        .child(Icon::new(IconName::FileText).size(px(tokens::ICON_SIZE_SMALL)))
                        .child(t("chat-attach-file")),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.mobile.close_composer_controls();
                    this.pick_file_refs(window, cx);
                }));

            let draft_bar = self.current.is_none().then(|| self.render_draft_context_bar(cx));

            v_flex()
                .id("mobile-composer-secondary")
                .w_full()
                .min_w_0()
                .gap(px(tokens::SPACE_1_5))
                .p(px(tokens::SPACE_2))
                .mb(px(tokens::SPACE_1_5))
                .rounded(px(tokens::COMPOSER_RADIUS))
                .border_1()
                .border_color(kit.border_muted)
                .bg(kit.composer_fill)
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .flex_wrap()
                        .items_center()
                        .gap(px(tokens::SPACE_1_5))
                        .child(attach_button)
                        .child(attach_file_button)
                        .children(self.permission_trigger(window, cx))
                        .children(self.model_trigger(&model, window, cx))
                        .children(self.context_usage_trigger(window, cx)),
                )
                .children(draft_bar)
        });

        let dark = theme.is_dark();
        let composer_border = if focused {
            theme.ring
        } else if dark {
            theme.border
        } else {
            kit.border_muted
        };

        let attachment_strip = self.render_attachment_strip(&theme, &kit, cx).map(|strip| {
            div()
                .w_full()
                .min_w_0()
                .px(px(tokens::SPACE_2))
                .pt(px(tokens::SPACE_1_5))
                .pb(px(tokens::SPACE_1))
                .child(strip)
        });

        let top_tray = self.render_composer_tray(window, cx);
        let nested = top_tray.is_some();
        let input = v_flex()
            .id("mobile-composer-frame")
            .test_support()
            .w_full()
            .min_w_0()
            .children(attachment_strip)
            .child(pill_row)
            .p(px(tokens::SPACE_1))
            .rounded(px(tokens::MOBILE_COMPOSER_PILL_RADIUS))
            .border_1()
            .border_color(composer_border)
            .bg(if nested && dark { theme.background } else { kit.composer_fill });

        let content: AnyElement = if nested {
            v_flex()
                .id("mobile-composer-shell")
                .w_full()
                .p(px(tokens::COMPOSER_SHELL_INSET))
                .rounded(px(tokens::MOBILE_COMPOSER_PILL_RADIUS + tokens::COMPOSER_SHELL_INSET))
                .border_1()
                .border_color(kit.border_muted)
                .bg(kit.layer_02)
                .children(top_tray)
                .child(input)
                .into_any_element()
        } else {
            input.into_any_element()
        };

        let completion = self.render_composer_completion(true, window, cx);
        let safe = super::safe_area(window);
        let bottom_inset = if super::keyboard_covers_bottom(window) { px(0.) } else { safe.bottom };
        let blur_view = cx.weak_entity();
        Self::attach_completion_keys(
            crate::focus::attach_outside_blur_with(
                v_flex().id("mobile-composer"),
                &self.composer,
                move |window, cx| {
                    let _ = blur_view.update(cx, |this, cx| {
                        this.focus_active_prompt(window, cx);
                        cx.notify();
                    });
                },
            )
            .flex_none()
            .w_full(),
            cx,
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, window, cx| {
                // Only presses on the text editor itself focus it. The queued messages, todos
                // and subtasks tray and the merged `+` options panel live inside this
                // container too; tapping them must not focus the editor or open the keyboard.
                let on_editor = this.composer.read(cx).input_bounds().contains(&event.position);
                this.composer_press_on_editor = on_editor;
                let focus = this.composer.focus_handle(cx);
                if on_editor && !focus.is_focused(window) {
                    // Tapping the editor padding focuses the input as well.
                    focus.focus(window, cx);
                }
                if !on_editor && focus.is_focused(window) {
                    window.blur(cx);
                    window.dismiss_virtual_keyboard();
                }
            }),
        )
        // A touch tap is replayed as mouse down/up inside the browser's pointerup, i.e. still
        // within the user gesture iOS requires to open the keyboard. gpui-component inputs call
        // prevent_default on mouse down, which suppresses gpui-pre-web's automatic keyboard
        // request, and an already focused input produces no focus change, so ask explicitly.
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| {
                if this.composer_press_on_editor && this.composer.focus_handle(cx).is_focused(window) {
                    window.request_virtual_keyboard();
                }
                this.composer_press_on_editor = false;
            }),
        )
        .pl(px(tokens::SPACE_2) + safe.left)
        .pr(px(tokens::SPACE_2) + safe.right)
        .pt(px(tokens::SPACE_1_5))
        .pb(px(tokens::SPACE_2) + bottom_inset)
        .children(completion)
        .children(options_panel)
        .child(content)
        .into_any_element()
    }
}
