use super::app::{AppView, ApprovalState};
use super::data::{Approval, Block, ToolCall, ToolStatus, Turn, conversation, sessions};
use super::i18n::t;
use gpui_kit::component::bubble::{Bubble, BubbleVariant};
use gpui_kit::component::button::{Button, ButtonVariants as _, DropdownButton};
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::message::{Message, MessageAlignment, MessageContent};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::permission::Risk;

impl AppView {
    pub(super) fn render_main(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .min_w_0()
            .child(self.render_toolbar(cx))
            .child(self.render_conversation(cx))
            .child(self.render_composer(cx))
    }

    fn render_toolbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let pi = self.pi();
        let title = sessions(self.profile)[self.session[pi]].title;
        let drawer_open = self.drawer_open[pi];
        let dark = theme.is_dark();

        h_flex()
            .h(px(48.))
            .flex_none()
            .px_4()
            .gap_2()
            .items_center()
            .border_b_1()
            .border_color(theme.border)
            .child(div().flex_1().min_w_0().truncate().text_sm().font_semibold().child(title))
            .child(Tag::secondary().small().child(t("mode.manual")))
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(Button::new("palette").ghost().small().icon(IconName::Search).tooltip(t("toolbar.search")))
                    .when_some(Keystroke::parse("ctrl-k").ok(), |el, ks| el.child(Kbd::new(ks))),
            )
            .child(
                Button::new("theme")
                    .ghost()
                    .small()
                    .icon(if dark { IconName::Sun } else { IconName::Moon })
                    .tooltip(if dark { t("toolbar.theme.light") } else { t("toolbar.theme.dark") })
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_theme(window, cx))),
            )
            .child(
                Button::new("drawer")
                    .ghost()
                    .small()
                    .selected(drawer_open)
                    .icon(if drawer_open { IconName::PanelRightClose } else { IconName::PanelRightOpen })
                    .tooltip(if drawer_open { t("toolbar.drawer.hide") } else { t("toolbar.drawer.show") })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_drawer(cx))),
            )
    }

    fn render_conversation(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let pi = self.pi();
        let turns = conversation(self.profile);
        let mut column = v_flex().w_full().max_w(px(768.)).mx_auto().px_6().py_6().gap_6();

        for (ti, turn) in turns.iter().enumerate() {
            column = match turn {
                Turn::User(text) => column.child(user_message(text)),
                Turn::Assistant(blocks) => {
                    let mut stack = v_flex().w_full().min_w_0().gap_3();
                    for (bi, block) in blocks.iter().enumerate() {
                        stack = match block {
                            Block::Markdown(md) => stack.child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .text_sm()
                                    .child(TextView::markdown(format!("md-{pi}-{ti}-{bi}"), *md)),
                            ),
                            Block::Tool(call) => {
                                let status = self.tool_status(call.status, false);
                                stack.child(self.render_tool_card(call, status, cx))
                            }
                            Block::Approval(approval) => stack.child(self.render_approval(approval, cx)),
                        };
                    }
                    column.child(stack)
                }
            };
        }
        for (si, text) in self.sent[pi].iter().enumerate() {
            column = column.child(user_message(text));
            column = column.child(
                div()
                    .id(("mock-reply", si))
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(t("chat.mock_reply")),
            );
        }

        if std::mem::take(&mut self.stick_bottom) {
            self.chat_scroll.scroll_to_bottom();
            cx.notify();
        }
        div()
            .id("chat-scroll")
            .track_scroll(&self.chat_scroll)
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .child(column)
    }

    /// Collapsible tool-call card: one header row (name, target, status), output on expand.
    fn render_tool_card(&mut self, call: &ToolCall, status: ToolStatus, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let id = call.id;
        let open = self.open_tools.contains(id);
        let gated = self.tool_is_gated(id);
        let output =
            if gated && status == ToolStatus::Done { "test result: ok. 12 passed; 0 failed" } else { call.output };

        let header = h_flex()
            .id(SharedString::from(format!("tool-head-{id}")))
            .h(px(36.))
            .px_3()
            .gap_2()
            .items_center()
            .cursor_pointer()
            .hover(|s| s.bg(theme.muted))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_tool(id, cx)))
            .child(Icon::new(tool_icon(call.name)).small().text_color(theme.muted_foreground))
            .child(div().text_sm().font_medium().child(call.name))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_family(theme.mono_font_family.clone())
                    .text_color(theme.muted_foreground)
                    .child(call.target),
            )
            .child(status_view(status, call.duration, cx))
            .child(
                Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                    .small()
                    .text_color(theme.muted_foreground),
            );

        let body = div()
            .w_full()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(theme.border)
            .text_xs()
            .font_family(theme.mono_font_family.clone())
            .text_color(theme.muted_foreground)
            .child(output);

        div()
            .w_full()
            .min_w_0()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.secondary.opacity(0.5))
            .overflow_hidden()
            .child(Collapsible::new().open(open).child(header).content(body))
    }

    pub(super) fn tool_is_gated(&self, id: &str) -> bool {
        id == "t-bash" || id == "t-msg"
    }

    /// Pending: warning-tinted card with Allow / Deny / Always allow. Resolved: one quiet line.
    fn render_approval(&mut self, approval: &Approval, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let pi = self.pi();
        let state = self.approval[pi];
        let critical = approval.risk >= Risk::Critical;
        let accent = if critical { theme.danger } else { theme.warning };
        let risk_label = if critical { t("approval.risk.r3") } else { t("approval.risk.r2") };
        let risk_tag = if critical { Tag::danger().small() } else { Tag::warning().small() };

        if let ApprovalState::Allowed { .. } | ApprovalState::Denied = state {
            let allowed = matches!(state, ApprovalState::Allowed { .. });
            return h_flex()
                .id("approval-resolved")
                .w_full()
                .gap_2()
                .items_center()
                .px_3()
                .h(px(36.))
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.border)
                .child(
                    Icon::new(if allowed { IconName::CircleCheck } else { IconName::CircleX })
                        .small()
                        .text_color(if allowed { theme.success } else { theme.danger }),
                )
                .child(div().text_sm().child(format!(
                    "{} · {}",
                    if allowed { t("approval.allowed") } else { t("approval.denied") },
                    approval.tool
                )))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(approval.preview),
                )
                .into_any_element();
        }

        let weak = cx.entity().downgrade();
        let always = DropdownButton::new("approval-always")
            .button(Button::new("approval-always-main").label(t("approval.always")).ghost())
            .dropdown_menu(move |menu, _, _| {
                let mut menu = menu;
                for key in [
                    "approval.always.session",
                    "approval.always.profile",
                    "approval.always.user",
                    "approval.always.workspace",
                ] {
                    let weak = weak.clone();
                    menu = menu.item(PopupMenuItem::new(t(key)).on_click(move |_, _, cx| {
                        weak.update(cx, |this, cx| this.resolve_approval(ApprovalState::Allowed { by_rule: true }, cx))
                            .ok();
                    }));
                }
                menu
            });

        v_flex()
            .id("approval-card")
            .w_full()
            .min_w_0()
            .gap_3()
            .p_4()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(accent.opacity(0.5))
            .bg(accent.opacity(if critical { 0.04 } else { 0.08 }))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(Icon::new(IconName::TriangleAlert).small().text_color(accent))
                    .child(div().text_sm().font_semibold().child(t("approval.title")))
                    .child(risk_tag.child(risk_label))
                    .child(div().flex_1())
                    .child(div().text_xs().text_color(theme.muted_foreground).child(approval.tool)),
            )
            .child(div().text_sm().text_color(theme.muted_foreground).child(approval.detail))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .px_3()
                    .py_2()
                    .rounded(theme.radius)
                    .bg(theme.background)
                    .border_1()
                    .border_color(theme.border)
                    .text_sm()
                    .font_family(theme.mono_font_family.clone())
                    .child(approval.preview),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(Button::new("approval-allow").primary().label(t("approval.allow")).on_click(cx.listener(
                        |this, _, _, cx| this.resolve_approval(ApprovalState::Allowed { by_rule: false }, cx),
                    )))
                    .child(
                        Button::new("approval-deny")
                            .outline()
                            .label(t("approval.deny"))
                            .on_click(cx.listener(|this, _, _, cx| this.resolve_approval(ApprovalState::Denied, cx))),
                    )
                    .child(always),
            )
            .into_any_element()
    }

    fn render_composer(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        div().w_full().flex_none().px_6().pb_5().child(
            v_flex()
                .w_full()
                .max_w(px(768.))
                .mx_auto()
                .gap_1()
                .p_2()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .shadow_sm()
                .child(Textarea::new(&self.composer).bordered(false).appearance(false))
                .child(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .child(
                            Button::new("attach")
                                .ghost()
                                .small()
                                .icon(IconName::Plus)
                                .tooltip(t("chat.composer.attach")),
                        )
                        .child(Button::new("mode").ghost().small().label(t("mode.manual")))
                        .child(div().flex_1())
                        .child(div().text_xs().text_color(theme.muted_foreground).child("claude-sonnet-4-5"))
                        .child(
                            Button::new("send")
                                .primary()
                                .small()
                                .icon(IconName::ArrowUp)
                                .tooltip(t("chat.composer.send"))
                                .on_click(cx.listener(|this, _, window, cx| this.send_message(window, cx))),
                        ),
                ),
        )
    }
}

fn user_message(text: &str) -> impl IntoElement {
    Message::new().alignment(MessageAlignment::End).content(
        MessageContent::new().bubble(Bubble::new().with_variant(BubbleVariant::Secondary).child(text.to_string())),
    )
}

pub(super) fn tool_icon(name: &str) -> IconName {
    match name {
        "bash" => IconName::SquareTerminal,
        "read" => IconName::FileText,
        "edit" | "write" => IconName::File,
        "grep" | "glob" => IconName::Search,
        n if n.starts_with("calendar") => IconName::Calendar,
        n if n.starts_with("messages") => IconName::Bell,
        n if n.starts_with("memory") => IconName::BookOpen,
        n if n.starts_with("task") => IconName::Bot,
        _ => IconName::Frame,
    }
}

pub(super) fn status_view(status: ToolStatus, detail: &str, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (color, label) = match status {
        ToolStatus::Running => (theme.muted_foreground, t("tool.status.running")),
        ToolStatus::Done => (theme.success, t("tool.status.done")),
        ToolStatus::Error => (theme.danger, t("tool.status.error")),
        ToolStatus::Waiting => (theme.warning, t("tool.status.waiting")),
    };
    let icon: AnyElement = match status {
        ToolStatus::Running => Spinner::new().xsmall().into_any_element(),
        ToolStatus::Done => Icon::new(IconName::CircleCheck).xsmall().text_color(color).into_any_element(),
        ToolStatus::Error => Icon::new(IconName::CircleX).xsmall().text_color(color).into_any_element(),
        ToolStatus::Waiting => Icon::new(IconName::CircleAlert).xsmall().text_color(color).into_any_element(),
    };
    let text =
        if status == ToolStatus::Done && !detail.is_empty() { SharedString::from(detail.to_string()) } else { label };
    h_flex()
        .gap_1()
        .items_center()
        .flex_none()
        .child(icon)
        .child(div().text_xs().text_color(color).child(text))
        .into_any_element()
}
