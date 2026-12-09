use super::app::AppView;
use super::i18n::t;
use super::live::session_label;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::sidebar::{Sidebar, SidebarFooter, SidebarGroup, SidebarHeader, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::*;

impl AppView {
    pub(super) fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let mut menu = SidebarMenu::new();
        for session in &self.sessions {
            let id = session.id.clone();
            let active = self.current.as_ref() == Some(&session.id);
            let label = session_label(session);
            menu = menu.child(
                SidebarMenuItem::new(label)
                    .active(active)
                    .on_click(cx.listener(move |this, _, _, cx| this.open_session(id.clone(), cx))),
            );
        }

        let status = if self.link.is_empty() { t("app-connected") } else { self.link.clone().into() };
        let status_color = if self.link_is_error() { theme.danger } else { theme.muted_foreground };

        Sidebar::new("sidebar")
            .border_r_0()
            .w_full()
            .header(
                SidebarHeader::new().child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .items_center()
                        .child(div().flex_1().text_base().font_semibold().child(t("app-name")))
                        .child(
                            Button::new("new-session")
                                .ghost()
                                .small()
                                .icon(IconName::Plus)
                                .tooltip(t("sidebar-new-session"))
                                .on_click(cx.listener(|this, _, _, cx| this.new_session(cx))),
                        ),
                ),
            )
            .child(SidebarGroup::new(t("sidebar-sessions")).child(menu))
            .footer(
                SidebarFooter::new().child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .items_center()
                        .child(Avatar::new().name("Johnny").small())
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(div().text_sm().child("Johnny"))
                                .child(div().text_xs().text_color(status_color).child(status)),
                        )
                        .child(
                            Button::new("settings")
                                .ghost()
                                .small()
                                .icon(IconName::Settings)
                                .tooltip(t("sidebar-settings"))
                                .on_click(cx.listener(|this, _, window, cx| this.show_settings(window, cx))),
                        ),
                ),
            )
    }

    pub(super) fn link_is_error(&self) -> bool {
        !self.link.is_empty() && self.link != t("link-connecting").as_ref()
    }
}
