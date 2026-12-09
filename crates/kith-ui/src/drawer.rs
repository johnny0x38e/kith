use super::app::AppView;
use super::i18n::t;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::*;

impl AppView {
    pub(super) fn render_drawer(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let tab = self.drawer_tab.min(2);
        let pending = self.transcript.pending.len();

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
                            format!("{} {pending}", t("drawer-tab-approvals"))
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
        let lines = &self.transcript.tools;
        if lines.is_empty() {
            return div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(t("drawer-tools-empty"))
                .into_any_element();
        }
        let mut col = v_flex().gap_2();
        for (index, line) in lines.iter().enumerate() {
            let status = if line.output.is_none() {
                t("tool-status-running")
            } else if line.error {
                t("tool-status-error")
            } else {
                t("tool-status-done")
            };
            let mut card = v_flex().w_full().gap_1().child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new(("tool-details", index))
                            .ghost()
                            .small()
                            .icon(if line.expanded { IconName::ChevronDown } else { IconName::ChevronRight })
                            .tooltip(if line.expanded { t("tool-collapse") } else { t("tool-expand") })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(line) = this.transcript.tools.get_mut(index) {
                                    line.expanded = !line.expanded;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(div().flex_1().min_w_0().truncate().text_sm().child(line.name.clone()))
                    .child(div().text_xs().text_color(theme.muted_foreground).child(status)),
            );
            if line.expanded {
                card = card
                    .child(div().text_xs().text_color(theme.muted_foreground).child(t("tool-input")))
                    .child(div().text_sm().child(format!("{:#}", line.input)));
                if let Some(output) = &line.output {
                    card = card
                        .child(div().text_xs().text_color(theme.muted_foreground).child(t("tool-output")))
                        .child(div().text_sm().child(output.clone()));
                }
            } else {
                card = card
                    .child(div().truncate().text_xs().text_color(theme.muted_foreground).child(line.detail.clone()));
            }
            col = col.child(card);
        }
        col.into_any_element()
    }

    fn drawer_approvals(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let pending = self.transcript.pending.clone();
        if pending.is_empty() {
            return div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(t("drawer-approvals-empty"))
                .into_any_element();
        }
        let mut col = v_flex().gap_2();
        for request in pending {
            col = col.child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(div().text_sm().child(request.tool))
                    .child(div().text_xs().text_color(theme.muted_foreground).child(request.summary)),
            );
        }
        col.into_any_element()
    }

    fn drawer_memory(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        v_flex().gap_3().child(div().text_xs().text_color(theme.muted_foreground).child(t("drawer-memory-hint"))).child(
            v_flex()
                .gap_1()
                .child(div().text_sm().font_semibold().child(t("memory-scope-profile")))
                .child(div().text_xs().text_color(theme.muted_foreground).child(t("memory-profile-desc")))
                .child(div().text_sm().font_semibold().child(t("memory-scope-user")))
                .child(div().text_xs().text_color(theme.muted_foreground).child(t("memory-user-desc")))
                .child(div().text_sm().font_semibold().child(t("memory-scope-workspace")))
                .child(div().text_xs().text_color(theme.muted_foreground).child(t("memory-workspace-desc"))),
        )
    }
}
