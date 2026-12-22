//! Two-pane mobile Settings navigation: section list -> detail view with back button.

use super::state::MobileSettingsPane;
use crate::app::AppView;
use crate::i18n::t;
use crate::settings::{SettingsPage, tab_label};
use crate::settings_config::{SETTINGS_TABS, SettingsTab};
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use crate::tooltip::CaptionTooltipExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::*;

fn mobile_settings_button(id: &'static str, icon: IconName, hint: SharedString) -> Button {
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
    /// Render Settings in compact mode as a clean section list or a detail page with a back button.
    pub(super) fn render_mobile_settings(
        &self,
        page: &SettingsPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match self.mobile.settings_pane {
            MobileSettingsPane::List => self.render_mobile_settings_list(window, cx),
            MobileSettingsPane::Detail => self.render_mobile_settings_detail(page, window, cx),
        }
    }

    fn render_mobile_settings_list(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let safe = super::safe_area(window);
        let kit = theme.kit();
        let can_manage_services = self.can_manage_services();
        let service_label = self.settings_current_service_label();

        let header = h_flex()
            .id("mobile-settings-list-header")
            .flex_none()
            .w_full()
            .h(px(tokens::MOBILE_HEADER_HEIGHT) + safe.top)
            .pt(safe.top)
            .pl(px(tokens::SPACE_2) + safe.left)
            .pr(px(tokens::SPACE_2) + safe.right)
            .gap(px(tokens::SPACE_2))
            .items_center()
            .bg(theme.background)
            .border_b_1()
            .border_color(theme.border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_title().text_color(theme.foreground).child(t("sidebar-settings")))
                    .child(div().truncate().text_ui_small().text_color(theme.kit().text_muted).child(service_label)),
            )
            .child(
                mobile_settings_button("mobile-settings-close-list", IconName::Close, t("settings-close")).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.settings = None;
                        cx.notify();
                    }),
                ),
            );

        let mut list = v_flex()
            .w_full()
            .pl(px(tokens::SPACE_3) + safe.left)
            .pr(px(tokens::SPACE_3) + safe.right)
            .pt(px(tokens::SPACE_2))
            .pb(px(tokens::SPACE_6) + safe.bottom)
            .gap(px(tokens::SPACE_1));

        for &(tab, key) in SETTINGS_TABS {
            if tab == SettingsTab::Connection && !can_manage_services {
                continue;
            }
            if let Some(heading) = tab.group_heading() {
                list = list.child(
                    div()
                        .pt(px(tokens::SPACE_3))
                        .pb(px(tokens::SPACE_1))
                        .px(px(tokens::SPACE_2))
                        .text_ui_small()
                        .text_color(theme.kit().text_muted)
                        .child(t(heading)),
                );
            }
            let row_id = SharedString::from(format!("mobile-settings-tab-{key}"));
            let row = h_flex()
                .id(row_id)
                .w_full()
                .min_h(px(tokens::MOBILE_TOUCH_TARGET + 4.))
                .px(px(tokens::SPACE_3))
                .gap(px(tokens::SPACE_3))
                .items_center()
                .rounded(px(tokens::CONTROL_RADIUS))
                .cursor_pointer()
                .hover(|style| style.bg(kit.overlay_hover))
                .child(Icon::new(tab.icon()).size(px(18.)).text_color(theme.kit().text_muted))
                .child(div().flex_1().min_w_0().truncate().text_ui().text_color(theme.foreground).child(t(key)))
                .child(Icon::new(IconName::ChevronRight).size(px(16.)).text_color(theme.kit().text_muted))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.switch_settings_tab(tab, cx);
                    this.mobile.open_settings_detail();
                    cx.notify();
                }));
            list = list.child(row);
        }

        v_flex()
            .size_full()
            .min_h_0()
            .bg(theme.background)
            .child(header)
            .child(div().flex_1().min_h_0().overflow_y_scrollbar().id("mobile-settings-list-scroll").child(list))
            .into_any_element()
    }

    fn render_mobile_settings_detail(
        &self,
        page: &SettingsPage,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let safe = super::safe_area(window);
        let kit = theme.kit();
        let title = tab_label(page.tab);
        let cards = self.settings_cards(page, &theme, &kit, cx);

        let header = h_flex()
            .id("mobile-settings-detail-header")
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
            .child(mobile_settings_button("mobile-settings-back", IconName::ChevronLeft, t("mobile-back")).on_click(
                cx.listener(|this, _, _, cx| {
                    this.mobile.open_settings_list();
                    cx.notify();
                }),
            ))
            .child(div().flex_1().min_w_0().truncate().text_title().text_color(theme.foreground).child(title))
            .child(
                mobile_settings_button("mobile-settings-close-detail", IconName::Close, t("settings-close")).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.settings = None;
                        cx.notify();
                    }),
                ),
            );

        let mut content = v_flex()
            .id("mobile-settings-content")
            .w_full()
            .pl(px(tokens::SPACE_3) + safe.left)
            .pr(px(tokens::SPACE_3) + safe.right)
            .pt(px(tokens::SPACE_3))
            .pb(px(tokens::SPACE_6) + safe.bottom)
            .gap(px(tokens::SPACE_3));
        if let Some(error) = page.error.as_ref() {
            content = content.child(div().text_ui().text_color(theme.danger).child(error.clone()));
        }
        for card in cards {
            content = content.child(card);
        }
        if !self.link.is_empty() {
            content = content.child(div().text_ui_small().text_color(theme.kit().text_muted).child(self.link.clone()));
        }

        v_flex()
            .size_full()
            .min_h_0()
            .bg(theme.background)
            .child(header)
            .child(div().flex_1().min_h_0().overflow_y_scrollbar().id("mobile-settings-detail-scroll").child(content))
            .into_any_element()
    }
}
