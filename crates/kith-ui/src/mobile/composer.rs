//! Compact single-row mobile composer with expandable secondary controls.

use crate::app::AppView;
use crate::chat::composer_shadows;
use crate::i18n::t;
use crate::theme::{KithTheme as _, tokens};
use crate::tooltip::CaptionTooltipExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

impl AppView {
    /// Render the compact mobile composer without multi-row toolbar wrapping.
    pub(super) fn render_mobile_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let model = self.active_model_spec().unwrap_or_default();
        let focused = self.composer.focus_handle(cx).is_focused(window);
        let images_supported = self.current_model_supports_images();
        let controls_open = self.mobile.composer_controls_open;
        let paste_view = cx.weak_entity();

        let editor = div().w_full().min_w_0().px(px(tokens::SPACE_1)).child(
            Textarea::new(&self.composer)
                .bordered(false)
                .appearance(false)
                .max_h(px(tokens::MOBILE_COMPOSER_MAX_HEIGHT))
                .on_paste(move |item, _, cx| {
                    paste_view.update(cx, |this, cx| this.paste_images(item, cx)).unwrap_or(false)
                }),
        );

        let options_button = Button::new("mobile-composer-options")
            .ghost()
            .h(px(tokens::MOBILE_TOUCH_TARGET))
            .w(px(tokens::MOBILE_TOUCH_TARGET))
            .rounded(px(tokens::RADIUS_PILL))
            .icon(IconName::SlidersHorizontal)
            .caption_tooltip(t("mobile-composer-options"))
            .when(controls_open, |btn| btn.bg(kit.row_active))
            .on_click(cx.listener(|this, _, _, cx| {
                this.mobile.toggle_composer_controls();
                cx.notify();
            }));

        let primary_bar = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap(px(tokens::SPACE_1))
            .pt(px(tokens::SPACE_0_5))
            .child(
                Button::new("mobile-attach")
                    .ghost()
                    .h(px(tokens::MOBILE_TOUCH_TARGET))
                    .w(px(tokens::MOBILE_TOUCH_TARGET))
                    .rounded(px(tokens::RADIUS_PILL))
                    .icon(IconName::Plus)
                    .caption_tooltip(if images_supported { t("chat-attach") } else { t("chat-images-unsupported") })
                    .on_click(cx.listener(|this, _, window, cx| this.pick_images(window, cx))),
            )
            .child(options_button)
            .child(div().flex_1().min_w(px(tokens::SPACE_1)))
            .child(self.send_or_stop(window, cx));

        let secondary_controls = controls_open.then(|| {
            h_flex()
                .id("mobile-composer-secondary")
                .w_full()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .gap(px(tokens::SPACE_1_5))
                .pt(px(tokens::SPACE_1))
                .border_t_1()
                .border_color(kit.border_muted)
                .children(self.permission_trigger(window, cx))
                .children(self.model_trigger(&model, window, cx))
                .children(self.effort_trigger(&model, window, cx))
        });

        let dark = theme.is_dark();
        let composer_border = if focused {
            theme.ring.opacity(if dark { 0.62 } else { 0.48 })
        } else if dark {
            theme.border
        } else {
            kit.border_muted
        };

        let input = v_flex()
            .id("mobile-composer-frame")
            .w_full()
            .gap(px(tokens::SPACE_1))
            .children(self.render_attachment_strip(&theme, &kit, cx))
            .child(editor)
            .child(primary_bar)
            .children(secondary_controls)
            .px(px(tokens::SPACE_2 + tokens::SPACE_0_5))
            .pt(px(tokens::SPACE_2))
            .pb(px(tokens::SPACE_1_5))
            .rounded(px(tokens::COMPOSER_RADIUS))
            .border_1()
            .border_color(composer_border)
            .bg(kit.composer_fill)
            .shadow(composer_shadows(dark, focused));

        let top_tray = self.render_composer_tray(window, cx);
        let bottom_bar = (self.current.is_none() && controls_open).then(|| self.render_draft_context_bar(cx));
        let content: AnyElement = if top_tray.is_some() || bottom_bar.is_some() {
            v_flex()
                .id("mobile-composer-shell")
                .w_full()
                .p(px(tokens::COMPOSER_SHELL_INSET))
                .rounded(px(tokens::COMPOSER_SHELL_RADIUS))
                .border_1()
                .border_color(kit.border_muted)
                .bg(kit.layer_01)
                .children(top_tray)
                .child(input)
                .children(bottom_bar)
                .into_any_element()
        } else {
            input.into_any_element()
        };

        let safe = super::safe_area(window);
        let bottom_inset = if super::keyboard_covers_bottom(window) { px(0.) } else { safe.bottom };
        v_flex()
            .id("mobile-composer")
            .flex_none()
            .w_full()
            // The app root blurs the composer on any bubbled mouse down (tap on touch), so keep
            // taps inside the mobile composer from reaching it, as the desktop composer does.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    // Only presses on the text editor itself focus it. The queued messages, todos
                    // and subtasks tray and the permission/model/effort controls live inside this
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
            .child(content)
            .into_any_element()
    }
}
