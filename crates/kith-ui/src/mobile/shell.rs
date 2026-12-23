//! Compact mobile workspace shell: single-row top bar, full-width chat/preview, and slide-over
//! sidebar/drawer sheets.

use super::state::{MobileOverlay, overlay_width};
use crate::app::AppView;
use crate::i18n::t;
use crate::session_actions::session_label;
use crate::settings_config::SettingsTab;
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use crate::tooltip::CaptionTooltipExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::shimmer::ShimmerText;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

fn mobile_icon_button(id: &'static str, icon: IconName, hint: SharedString) -> Button {
    Button::new(id)
        .ghost()
        .h(px(tokens::MOBILE_TOUCH_TARGET))
        .w(px(tokens::MOBILE_TOUCH_TARGET))
        .p_0()
        .rounded(px(tokens::RADIUS_PILL))
        .accessibility_label(hint.clone())
        .caption_tooltip(hint)
        .child(Icon::new(icon).size(px(tokens::MOBILE_ICON_SIZE)))
}

impl AppView {
    /// Entry point for compact viewports (`viewport_width < tokens::MOBILE_BREAKPOINT`).
    pub(crate) fn render_mobile_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let content = if let Some(page) = self.settings.as_ref() {
            self.render_mobile_settings(page, window, cx)
        } else if let Some(page) = self.artifacts_page.as_ref() {
            let safe = super::safe_area(window);
            div()
                .size_full()
                .pt(safe.top)
                .pb(safe.bottom)
                .pl(safe.left)
                .pr(safe.right)
                .bg(cx.theme().background)
                .child(self.render_artifacts_page(page, window, cx))
                .into_any_element()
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
        // Follow the visual viewport (keyboard, browser chrome) but not the safe areas: the shell
        // paints under the status bar and home indicator and pads its own bars instead.
        let visible = window.visual_viewport_bounds();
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
        let header = self.render_mobile_header(window, cx);
        let showing_preview_strip =
            self.current_tabs().is_some_and(|tabs| tabs.visible && tabs.active_tab().is_some() && tabs.tabs.len() > 1);
        let safe = super::safe_area(window);
        let showing_preview = self.current_tabs().is_some_and(|tabs| tabs.visible && tabs.active_tab().is_some());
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
            .children(showing_preview_strip.then(|| self.render_mobile_preview_tabs(cx)).flatten())
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .pl(safe.left)
                    .pr(safe.right)
                    // Previews have no composer, so keep their content above the home indicator.
                    .when(showing_preview && !super::keyboard_covers_bottom(window), |el| el.pb(safe.bottom))
                    .overflow_hidden()
                    .child(main),
            )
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

    fn render_mobile_header(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let safe = super::safe_area(window);
        let showing_preview = self.current_tabs().is_some_and(|tabs| tabs.visible && tabs.active_tab().is_some());
        let left_button = if showing_preview {
            mobile_icon_button("mobile-preview-back", IconName::ChevronLeft, t("mobile-back"))
                .on_click(cx.listener(|this, _, _, cx| this.show_conversation(cx)))
        } else {
            let sidebar_hint = if self.mobile.overlay == MobileOverlay::Sidebar {
                t("toolbar-sidebar-hide")
            } else {
                t("toolbar-sidebar-show")
            };
            mobile_icon_button("mobile-menu-toggle", IconName::Menu, sidebar_hint).on_click(cx.listener(
                |this, _, _, cx| {
                    this.mobile.toggle_sidebar();
                    cx.notify();
                },
            ))
        };

        let right_buttons: Vec<AnyElement> = if showing_preview {
            let active = self.current_tabs().map_or(0, |tabs| tabs.active);
            vec![
                mobile_icon_button("mobile-preview-close", IconName::Close, t("tab-close"))
                    .on_click(cx.listener(move |this, _, _, cx| this.close_tab(active, cx)))
                    .into_any_element(),
            ]
        } else {
            let drawer_hint = if self.mobile.overlay == MobileOverlay::Drawer {
                t("toolbar-drawer-hide")
            } else {
                t("toolbar-drawer-show")
            };
            vec![
                mobile_icon_button("mobile-new-session", IconName::Plus, t("sidebar-new-session"))
                    .on_click(cx.listener(|this, _, _, cx| this.new_session(cx)))
                    .into_any_element(),
                mobile_icon_button("mobile-drawer-toggle", IconName::PanelRight, drawer_hint)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.mobile.toggle_drawer();
                        cx.notify();
                    }))
                    .into_any_element(),
            ]
        };

        let regenerating =
            !showing_preview && self.current.as_ref().is_some_and(|id| self.is_session_title_generating(id));
        let title_el: AnyElement = if regenerating {
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(tokens::SPACE_1_5))
                .px(px(tokens::SPACE_1))
                .child(Spinner::new().xsmall().color(theme.kit().text_muted))
                .child(
                    div().flex_1().min_w_0().child(
                        ShimmerText::new(self.mobile_header_title())
                            .id("mobile-title-shimmer")
                            .spread(0.55)
                            .highlight_color(theme.foreground)
                            .text_color(theme.kit().text_muted)
                            .text_title()
                            .truncate(),
                    ),
                )
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_w_0()
                .px(px(tokens::SPACE_1))
                .truncate()
                .text_title()
                .text_color(theme.foreground)
                .child(self.mobile_header_title())
                .into_any_element()
        };

        h_flex()
            .id("mobile-top-bar")
            .flex_none()
            .w_full()
            .h(px(tokens::MOBILE_HEADER_HEIGHT) + safe.top)
            .pt(safe.top)
            .pl(px(tokens::SPACE_1_5) + safe.left)
            .pr(px(tokens::SPACE_1_5) + safe.right)
            .gap(px(tokens::SPACE_1))
            .items_center()
            .bg(theme.background)
            .border_b_1()
            .border_color(theme.border)
            .child(left_button)
            .child(title_el)
            .children(right_buttons)
            .into_any_element()
    }

    /// Horizontally scrollable strip of open preview tabs, shown on compact viewports when more
    /// than one tab is open.
    fn render_mobile_preview_tabs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tabs = self.current_tabs()?;
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let menu_view = cx.entity().downgrade();
        let tab_count = tabs.tabs.len();
        let mut strip = h_flex()
            .id("mobile-preview-tabs")
            .flex_none()
            .w_full()
            .min_w_0()
            .gap(px(tokens::SPACE_1))
            .px(px(tokens::SPACE_2))
            .py(px(tokens::SPACE_1))
            .items_center()
            .overflow_x_scroll()
            .bg(theme.background)
            .border_b_1()
            .border_color(theme.border);
        for (index, kind) in tabs.tabs.iter().enumerate() {
            let selected = tabs.visible && tabs.active == index;
            let label = match kind {
                crate::tabs::TabKind::Terminal => t("drawer-tab-terminal").to_string(),
                _ => kind.title(),
            };
            strip = strip.child(
                h_flex()
                    .id(("mobile-preview-tab", index))
                    .flex_none()
                    .max_w(px(tokens::TAB_MAX_WIDTH))
                    .h(px(36.))
                    .pl(px(tokens::SPACE_2))
                    .pr(px(tokens::SPACE_0_5))
                    .gap(px(tokens::SPACE_1))
                    .items_center()
                    .rounded(px(tokens::CONTROL_RADIUS))
                    .cursor_pointer()
                    .text_ui_small()
                    .when(selected, |tab| tab.bg(kit.row_active).text_color(theme.foreground))
                    .when(!selected, |tab| tab.text_color(kit.text_muted))
                    .child(div().min_w_0().truncate().child(label))
                    .child(
                        Button::new(("mobile-preview-tab-close", index))
                            .ghost()
                            .h(px(32.))
                            .w(px(32.))
                            .rounded(px(tokens::RADIUS_PILL))
                            .icon(IconName::Close)
                            .caption_tooltip(t("tab-close"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.close_tab(index, cx);
                            })),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.select_tab(index, cx)))
                    .context_menu({
                        let menu_view = menu_view.clone();
                        move |menu, _, _| crate::chrome::preview_tab_menu(menu, &menu_view, index, tab_count)
                    }),
            );
        }
        Some(strip.into_any_element())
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
            .child(self.render_conversation(false, window, cx))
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

        let safe = super::safe_area(window);
        let sheet_header = h_flex()
            .flex_none()
            .w_full()
            .h(px(tokens::MOBILE_HEADER_HEIGHT) + safe.top)
            .pt(safe.top)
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
            .when(overlay == MobileOverlay::Sidebar, |el| el.left_0().pl(safe.left).border_r_1())
            .when(overlay == MobileOverlay::Drawer, |el| el.right_0().pr(safe.right).border_l_1())
            .w(px(sheet_width))
            .bg(sheet_bg)
            .border_color(theme.border)
            .shadow_md()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(sheet_header)
            .child(div().flex_1().min_h_0().min_w_0().pb(safe.bottom).overflow_hidden().child(body));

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
