use super::app::AppView;
use super::chat::{status_view, tool_icon};
use super::data::{ToolStatus, activities, decisions, memories};
use super::i18n::t;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::memory::MemoryScope;

impl AppView {
    pub(super) fn render_drawer(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let tab = self.drawer_tab.min(2);
        let pending = matches!(self.approval[self.pi()], super::app::ApprovalState::Pending) as usize;

        let body = match tab {
            0 => self.drawer_tools(cx).into_any_element(),
            1 => self.drawer_approvals(cx).into_any_element(),
            _ => self.drawer_memory(cx).into_any_element(),
        };

        v_flex()
            .size_full()
            .min_w_0()
            .border_l_1()
            .border_color(theme.border)
            .bg(theme.sidebar)
            .child(
                h_flex()
                    .h(px(48.))
                    .flex_none()
                    .px_4()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().text_sm().font_semibold().child(t("drawer-title")))
                    .child(
                        Button::new("drawer-close")
                            .ghost()
                            .small()
                            .icon(IconName::Close)
                            .tooltip(t("toolbar-drawer-hide"))
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_drawer(cx))),
                    ),
            )
            .child(
                div().px_3().pb_2().child(
                    TabBar::new("drawer-tabs")
                        .underline()
                        .small()
                        .selected_index(tab)
                        .on_click(cx.listener(|this, ix: &usize, _, cx| {
                            this.drawer_tab = *ix;
                            cx.notify();
                        }))
                        .child(Tab::new().label(t("drawer-tab-tools")))
                        .child(Tab::new().label(if pending > 0 {
                            format!("{} {}", t("drawer-tab-approvals"), pending)
                        } else {
                            t("drawer-tab-approvals").to_string()
                        }))
                        .child(Tab::new().label(t("drawer-tab-memory"))),
                ),
            )
            .child(div().id("drawer-scroll").flex_1().min_h_0().overflow_y_scroll().px_4().pb_4().child(body))
    }

    fn drawer_tools(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let all = activities(self.profile);
        let row = |a: &super::data::Activity, cx: &App| {
            let theme = cx.theme();
            h_flex()
                .w_full()
                .min_h(px(44.))
                .gap_2()
                .items_center()
                .child(Icon::new(tool_icon(a.name)).small().text_color(theme.muted_foreground))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_sm().child(a.name))
                        .child(div().truncate().text_xs().text_color(theme.muted_foreground).child(a.target)),
                )
                .child(
                    v_flex()
                        .items_end()
                        .gap_0p5()
                        .child(status_view(a.status, "", cx))
                        .child(div().text_xs().text_color(theme.muted_foreground).child(a.time)),
                )
        };
        let mut running = v_flex().gap_1();
        let mut finished = v_flex().gap_1();
        for a in &all {
            if matches!(a.status, ToolStatus::Running | ToolStatus::Waiting) {
                running = running.child(row(a, cx));
            } else {
                finished = finished.child(row(a, cx));
            }
        }
        v_flex().gap_4().child(section(t("drawer-tools-running"), running, &theme)).child(section(
            t("drawer-tools-finished"),
            finished,
            &theme,
        ))
    }

    fn drawer_approvals(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let pi = self.pi();
        let pending = matches!(self.approval[pi], super::app::ApprovalState::Pending);
        let current = match self.profile {
            super::data::ProfileKind::Coding => ("bash", "cargo test -p kith-core"),
            super::data::ProfileKind::Daily => ("messages.send", "发送给「家人群」"),
        };

        let pending_block = if pending {
            h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .p_3()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.warning.opacity(0.5))
                .bg(theme.warning.opacity(0.08))
                .child(Icon::new(IconName::TriangleAlert).small().text_color(theme.warning))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_sm().child(current.0))
                        .child(div().truncate().text_xs().text_color(theme.muted_foreground).child(current.1)),
                )
                .child(Tag::warning().small().child(t("tool-status-waiting")))
                .into_any_element()
        } else {
            div().text_sm().text_color(theme.muted_foreground).child(t("drawer-approvals-empty")).into_any_element()
        };

        let mut history = v_flex().gap_1();
        for d in decisions(self.profile) {
            history = history.child(
                h_flex()
                    .w_full()
                    .min_h(px(44.))
                    .gap_2()
                    .items_center()
                    .child(
                        Icon::new(if d.allowed { IconName::CircleCheck } else { IconName::CircleX })
                            .small()
                            .text_color(if d.allowed { theme.success } else { theme.danger }),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().text_sm().child(d.summary))
                            .child(div().text_xs().text_color(theme.muted_foreground).child(d.time)),
                    )
                    .child(Tag::secondary().small().child(t(d.by_key))),
            );
        }
        v_flex().gap_4().child(section(t("drawer-approvals-pending"), pending_block, &theme)).child(section(
            t("drawer-approvals-history"),
            history,
            &theme,
        ))
    }

    fn drawer_memory(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let all = memories(self.profile);
        let mut col = v_flex().gap_4();
        col = col.child(div().text_xs().text_color(theme.muted_foreground).child(t("drawer-memory-hint")));
        for (scope, title_key, desc_key) in [
            (MemoryScope::Profile, "memory-scope-profile", "memory-profile-desc"),
            (MemoryScope::User, "memory-scope-user", "memory-user-desc"),
            (MemoryScope::Workspace, "memory-scope-workspace", "memory-workspace-desc"),
        ] {
            let mut items = v_flex().gap_2();
            for m in all.iter().filter(|m| m.scope == scope) {
                items = items.child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .items_start()
                        .px_3()
                        .py_2()
                        .rounded(theme.radius)
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.background)
                        .child(div().flex_1().min_w_0().text_sm().child(m.text))
                        .when(m.pending, |this| {
                            this.child(Tag::warning().small().outline().child(t("memory-pending-tag")))
                        }),
                );
            }
            col = col.child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_baseline()
                            .child(div().text_sm().font_semibold().child(t(title_key)))
                            .child(div().text_xs().text_color(theme.muted_foreground).child(t(desc_key))),
                    )
                    .child(items),
            );
        }
        col
    }
}

fn section(title: SharedString, body: impl IntoElement, theme: &gpui_kit::component::Theme) -> impl IntoElement {
    v_flex().gap_2().child(div().text_xs().font_medium().text_color(theme.muted_foreground).child(title)).child(body)
}
