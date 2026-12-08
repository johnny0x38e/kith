use super::app::AppView;
use super::data::{ProfileKind, SessionGroup, sessions};
use super::i18n::t;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::sidebar::{Sidebar, SidebarFooter, SidebarGroup, SidebarHeader, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::*;

impl AppView {
    pub(super) fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let pi = self.pi();
        let all = sessions(self.profile);
        let selected = self.session[pi];

        let group = |label: &'static str, which: SessionGroup, cx: &mut Context<Self>| {
            let mut menu = SidebarMenu::new();
            for (ix, s) in all.iter().enumerate().filter(|(_, s)| s.group == which) {
                let when = s.when;
                menu = menu.child(
                    SidebarMenuItem::new(s.title)
                        .active(ix == selected)
                        .suffix(move |_, cx| div().text_xs().text_color(cx.theme().muted_foreground).child(when))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let pi = this.pi();
                            this.session[pi] = ix;
                            cx.notify();
                        })),
                );
            }
            SidebarGroup::new(t(label)).child(menu)
        };

        let workspace_label = match self.profile {
            ProfileKind::Coding => t("sidebar.workspace.team"),
            ProfileKind::Daily => t("sidebar.workspace.household"),
        };

        Sidebar::new("sidebar")
            .w_full()
            .header(
                SidebarHeader::new().child(
                    v_flex()
                        .w_full()
                        .gap_3()
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(div().text_base().font_semibold().child(t("app.name")))
                                .child(Tag::secondary().small().child(workspace_label)),
                        )
                        .child(h_flex().w_full().gap_1().children(ProfileKind::ALL.map(|kind| {
                            let active = self.profile == kind;
                            let icon =
                                if kind == ProfileKind::Coding { IconName::SquareTerminal } else { IconName::Heart };
                            let button =
                                Button::new(kind.label_key()).small().flex_1().icon(icon).label(t(kind.label_key()));
                            let button = if active { button.outline() } else { button.ghost() };
                            button.on_click(cx.listener(move |this, _, _, cx| this.set_profile(kind, cx)))
                        }))),
                ),
            )
            .child(SidebarGroup::new(t("sidebar.sessions")).suffix(|_, _| {
                Button::new("new-session").ghost().xsmall().icon(IconName::Plus).tooltip(t("sidebar.new_session"))
            }))
            .child(group("sidebar.today", SessionGroup::Today, cx))
            .child(group("sidebar.earlier", SessionGroup::Earlier, cx))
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
                                .child(div().text_xs().text_color(theme.muted_foreground).child(t("app.connected"))),
                        )
                        .child(
                            Button::new("settings")
                                .ghost()
                                .small()
                                .icon(IconName::Settings)
                                .tooltip(t("sidebar.settings")),
                        ),
                ),
            )
    }
}
