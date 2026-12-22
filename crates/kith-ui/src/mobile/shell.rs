//! Compact mobile workspace shell: single-row top bar, full-width chat/preview, and slide-over
//! sidebar/drawer sheets.

use super::state::{MobileOverlay, overlay_width};
use crate::app::AppView;
use crate::i18n::t;
use crate::session_actions::session_label;
use crate::settings_config::SettingsTab;
use crate::theme::{KithTextStyle as _, tokens};
use crate::tooltip::CaptionTooltipExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

fn mobile_icon_button(id: &'static str, icon: IconName, hint: SharedString) -> Button {
    Button::new(id)
        .ghost()
        .h(px(tokens::MOBILE_TOUCH_TARGET))
        .w(px(tokens::MOBILE_TOUCH_TARGET))
        .rounded(px(tokens::RADIUS_PILL))
        .icon(icon)
        .caption_tooltip(hint)
}

impl AppView {
    /// Entry point for compact viewports (`viewport_width < tokens::MOBILE_BREAKPOINT`).
    pub(crate) fn render_mobile_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let content = if let Some(page) = self.settings.as_ref() {
            self.render_mobile_settings(page, window, cx)
        } else if let Some(page) = self.artifacts_page.as_ref() {
            self.render_artifacts_page(page, window, cx)
        } else {
            self.render_mobile_workspace(window, cx)
        };
        Self::fit_mobile_to_visible_viewport(content, window)
    }

    /// Keeps the mobile shell inside the part of the canvas the browser still shows.
    ///
    /// On iOS the software keyboard shrinks or shifts the visual viewport while the canvas keeps
    /// its full height, so a full-size shell would leave the composer under the keyboard.
    /// gpui-pre-web reports the visible rectangle in canvas coordinates and redraws on visual
    /// viewport changes, so laying the shell out on that rectangle keeps it above the keyboard.
    fn fit_mobile_to_visible_viewport(content: AnyElement, window: &Window) -> AnyElement {
        let visible = window.fully_visible_bounds();
        let viewport = window.viewport_size();
        if visible.size.width <= px(0.) || visible.size.height <= px(0.) {
            return content;
        }
        if visible.origin == point(px(0.), px(0.)) && visible.size == viewport {
            return content;
        }
        div()
            .absolute()
            .left(visible.origin.x)
            .top(visible.origin.y)
            .w(visible.size.width)
            .h(visible.size.height)
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(content)
            .into_any_element()
    }

    fn render_mobile_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let viewport_width = window.viewport_size().width.as_f32();
        let header = self.render_mobile_header(cx);
        let main = self.render_mobile_main(window, cx);
        let overlay = self.render_mobile_overlay(viewport_width, window, cx);

        v_flex()
            .id("mobile-shell")
            .relative()
            .flex_1()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(header)
            .child(div().flex_1().min_h_0().min_w_0().overflow_hidden().child(main))
            .children(overlay)
            .into_any_element()
    }

    fn mobile_header_title(&self) -> SharedString {
        if let Some(tab) = self.current_tabs().and_then(|tabs| tabs.active_tab()) {
            let title = tab.title();
            if !title.is_empty() {
                return title.into();
            }
        }
        if let Some(session) = self.current_session() {
            return session_label(session).into();
        }
        if let Some(project) = self.draft_project.as_ref() {
            return project.name.clone().into();
        }
        "Kith".into()
    }

    fn render_mobile_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let showing_preview = self.current_tabs().is_some_and(|tabs| tabs.visible && tabs.active_tab().is_some());
        let sidebar_hint = if self.mobile.overlay == MobileOverlay::Sidebar {
            t("toolbar-sidebar-hide")
        } else {
            t("toolbar-sidebar-show")
        };
        let drawer_hint = if self.mobile.overlay == MobileOverlay::Drawer {
            t("toolbar-drawer-hide")
        } else {
            t("toolbar-drawer-show")
        };

        let left_button = if showing_preview {
            mobile_icon_button("mobile-preview-back", IconName::ChevronLeft, t("mobile-back"))
                .on_click(cx.listener(|this, _, _, cx| this.show_conversation(cx)))
        } else {
            mobile_icon_button("mobile-menu-toggle", IconName::Menu, sidebar_hint).on_click(cx.listener(
                |this, _, _, cx| {
                    this.mobile.toggle_sidebar();
                    cx.notify();
                },
            ))
        };

        h_flex()
            .id("mobile-top-bar")
            .flex_none()
            .w_full()
            .h(px(tokens::MOBILE_HEADER_HEIGHT))
            .px(px(tokens::SPACE_1_5))
            .gap(px(tokens::SPACE_1))
            .items_center()
            .bg(theme.background)
            .border_b_1()
            .border_color(theme.border)
            .child(left_button)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(tokens::SPACE_1))
                    .truncate()
                    .text_title()
                    .text_color(theme.foreground)
                    .child(self.mobile_header_title()),
            )
            .child(
                mobile_icon_button("mobile-new-session", IconName::Plus, t("sidebar-new-session"))
                    .on_click(cx.listener(|this, _, _, cx| this.new_session(cx))),
            )
            .child(mobile_icon_button("mobile-drawer-toggle", IconName::PanelRight, drawer_hint).on_click(cx.listener(
                |this, _, _, cx| {
                    this.mobile.toggle_drawer();
                    cx.notify();
                },
            )))
            .into_any_element()
    }

    fn render_mobile_main(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut column = v_flex().size_full().min_h_0().min_w_0().overflow_hidden();
        if let Some(link) = self.link_notice(cx) {
            column = column.child(link);
        }

        if self.current.is_none() {
            let welcome = v_flex()
                .items_center()
                .px(px(tokens::SPACE_4))
                .gap(px(tokens::SPACE_3))
                .child(crate::app_icon::mark(self.ui_prefs.app_icon, cx.theme().is_dark(), 44.))
                .child(div().text_heading_1().child(t("workspace-welcome")))
                .when(self.link_is_error(), |welcome| {
                    welcome.child(
                        Button::new("mobile-workspace-model-settings")
                            .outline()
                            .label(t("settings-default-model"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_settings_at(SettingsTab::Model, None, window, cx);
                            })),
                    )
                });
            return column
                .child(
                    v_flex()
                        .id("mobile-draft-landing")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .items_center()
                        .justify_center()
                        .gap(px(tokens::SPACE_4))
                        .child(welcome),
                )
                .child(self.render_mobile_composer(window, cx))
                .into_any_element();
        }

        if let Some(kind) = self.current_tabs().and_then(|tabs| tabs.active_tab()).cloned() {
            let preview = self.render_tab_content(&kind, window, cx);
            return column
                .child(div().flex_1().min_h_0().min_w_0().overflow_hidden().child(preview))
                .into_any_element();
        }

        column
            .child(self.render_conversation(false, cx))
            .child(self.render_mobile_composer(window, cx))
            .into_any_element()
    }

    fn render_mobile_overlay(
        &mut self,
        viewport_width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let overlay = self.mobile.overlay;
        if overlay == MobileOverlay::None {
            return None;
        }
        let theme = cx.theme().clone();
        let sheet_width = overlay_width(viewport_width);
        let (title, sheet_bg, body): (SharedString, Hsla, AnyElement) = match overlay {
            MobileOverlay::Sidebar => {
                (t("sidebar-sessions"), theme.sidebar, self.render_sidebar(window, cx).into_any_element())
            }
            MobileOverlay::Drawer => {
                ("Kith".into(), theme.background, self.render_drawer(window, cx).into_any_element())
            }
            MobileOverlay::None => return None,
        };

        let sheet_header = h_flex()
            .flex_none()
            .w_full()
            .h(px(tokens::MOBILE_HEADER_HEIGHT))
            .px(px(tokens::SPACE_2))
            .items_center()
            .border_b_1()
            .border_color(theme.border)
            .child(div().flex_1().min_w_0().truncate().text_title().text_color(theme.foreground).child(title))
            .child(mobile_icon_button("mobile-sheet-close", IconName::Close, t("settings-close")).on_click(
                cx.listener(|this, _, _, cx| {
                    this.mobile.dismiss_overlay();
                    cx.notify();
                }),
            ));

        let sheet = v_flex()
            .id("mobile-overlay-sheet")
            .absolute()
            .top_0()
            .bottom_0()
            .when(overlay == MobileOverlay::Sidebar, |el| el.left_0().border_r_1())
            .when(overlay == MobileOverlay::Drawer, |el| el.right_0().border_l_1())
            .w(px(sheet_width))
            .bg(sheet_bg)
            .border_color(theme.border)
            .shadow_md()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(sheet_header)
            .child(div().flex_1().min_h_0().min_w_0().overflow_hidden().child(body));

        let backdrop = div()
            .id("mobile-overlay-backdrop")
            .absolute()
            .inset_0()
            .bg(hsla(0., 0., 0., 0.42))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.mobile.dismiss_overlay();
                    cx.notify();
                }),
            )
            .child(sheet);

        Some(backdrop.into_any_element())
    }
}
