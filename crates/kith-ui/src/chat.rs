use super::app::AppView;
use super::i18n::t;
use super::live::session_label;
use gpui_kit::component::bubble::{Bubble, BubbleVariant};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::message::{Message as ChatBubble, MessageAlignment, MessageContent};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::message::Role;
use kith_protocol::permission::{PermissionMode, PermissionRequest, Risk};

impl AppView {
    pub(super) fn render_main(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let link = self.link.clone();
        let show_link = !link.is_empty();
        let mut column = v_flex().size_full().min_w_0().child(self.render_toolbar(cx));
        if show_link {
            let color = if self.link_is_error() { cx.theme().danger } else { cx.theme().muted_foreground };
            column = column.child(div().flex_none().px_4().py_1().text_xs().text_color(color).child(link));
        }
        column.child(self.render_conversation(cx)).child(self.render_composer(cx))
    }

    fn render_toolbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let title = self.current_session().map(session_label).unwrap_or_else(|| t("app-name").to_string());
        let mode = self.current_session().map(|session| session.permission_mode).unwrap_or(PermissionMode::Manual);
        let drawer_open = self.drawer_open;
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
            .child(Tag::secondary().small().child(t(mode_key(mode))))
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(Button::new("palette").ghost().small().icon(IconName::Search).tooltip(t("toolbar-search")))
                    .when_some(Keystroke::parse("ctrl-k").ok(), |el, ks| el.child(Kbd::new(ks))),
            )
            .child(
                Button::new("theme")
                    .ghost()
                    .small()
                    .icon(if dark { IconName::Sun } else { IconName::Moon })
                    .tooltip(if dark { t("toolbar-theme-light") } else { t("toolbar-theme-dark") })
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_theme(window, cx))),
            )
            .child(
                Button::new("drawer")
                    .ghost()
                    .small()
                    .selected(drawer_open)
                    .icon(if drawer_open { IconName::PanelRightClose } else { IconName::PanelRightOpen })
                    .tooltip(if drawer_open { t("toolbar-drawer-hide") } else { t("toolbar-drawer-show") })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_drawer(cx))),
            )
    }

    fn render_conversation(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows: Vec<(Role, String)> =
            self.transcript.messages.iter().map(|message| (message.role, message.text())).collect();
        let outgoing = self.outgoing.clone();
        let show_draft = !self.transcript.draft.is_empty();
        let pending = self.transcript.pending.first().cloned();
        let notice = self.transcript.notice.clone();
        let mut column = v_flex().w_full().max_w(px(768.)).mx_auto().px_6().py_6().gap_6();

        for (index, (role, text)) in rows.into_iter().enumerate() {
            if text.is_empty() {
                continue;
            }
            column = match role {
                Role::User => column.child(user_message(&text)),
                Role::Assistant => column.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_sm()
                        .child(TextView::markdown(SharedString::from(format!("msg-{index}")), text)),
                ),
            };
        }
        for text in outgoing {
            column = column.child(user_message(&text));
        }
        if show_draft {
            column =
                column.child(div().w_full().min_w_0().text_sm().child(TextView::new(&self.live).stream_fade(true)));
        }
        if let Some(request) = pending {
            column = column.child(self.render_pending(request, cx));
        }
        if !notice.is_empty() {
            column = column.child(div().text_sm().text_color(cx.theme().danger).child(notice));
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

    fn render_pending(&mut self, request: PermissionRequest, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let allow_id = request.id.clone();
        let deny_id = request.id;
        let summary = request.summary;
        let detail = format!("{} · {}", request.tool, t(risk_key(request.risk)));
        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .p_3()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.warning.opacity(0.5))
            .bg(theme.warning.opacity(0.08))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(Icon::new(IconName::TriangleAlert).small().text_color(theme.warning))
                    .child(div().text_sm().font_semibold().child(t("permission-title")))
                    .child(div().flex_1())
                    .child(div().text_xs().text_color(theme.muted_foreground).child(detail)),
            )
            .child(div().text_sm().child(summary))
            .when(!request.resource.is_empty(), |card| {
                card.child(
                    div()
                        .text_xs()
                        .font_family(theme.mono_font_family.clone())
                        .text_color(theme.muted_foreground)
                        .child(request.resource),
                )
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("live-allow")
                            .primary()
                            .small()
                            .label(t("approval-allow"))
                            .on_click(cx.listener(move |this, _, _, cx| this.resolve_live(allow_id.clone(), true, cx))),
                    )
                    .child(
                        Button::new("live-deny")
                            .outline()
                            .small()
                            .label(t("permission-deny"))
                            .on_click(cx.listener(move |this, _, _, cx| this.resolve_live(deny_id.clone(), false, cx))),
                    ),
            )
    }

    fn render_composer(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let model = self.current_session().and_then(|session| session.model.clone()).unwrap_or_default();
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
                        .child(Button::new("attach").ghost().small().icon(IconName::Plus).tooltip(t("chat-attach")))
                        .child(div().flex_1())
                        .when(!model.is_empty(), |row| {
                            row.child(div().text_xs().text_color(theme.muted_foreground).child(model))
                        })
                        .child(
                            Button::new("send")
                                .primary()
                                .small()
                                .icon(IconName::ArrowUp)
                                .tooltip(t("chat-send"))
                                .on_click(cx.listener(|this, _, window, cx| this.send_message(window, cx))),
                        ),
                ),
        )
    }
}

fn user_message(text: &str) -> impl IntoElement {
    ChatBubble::new().alignment(MessageAlignment::End).content(
        MessageContent::new().bubble(Bubble::new().with_variant(BubbleVariant::Secondary).child(text.to_string())),
    )
}

fn mode_key(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Manual => "mode-manual",
        PermissionMode::AcceptEdits => "mode-accept-edits",
        PermissionMode::Auto => "mode-auto",
        PermissionMode::Plan => "mode-plan",
        PermissionMode::DontAsk => "mode-dont-ask",
    }
}

fn risk_key(risk: Risk) -> &'static str {
    match risk {
        Risk::ReadOnly => "approval-risk-r0",
        Risk::LocalWrite => "approval-risk-r1",
        Risk::Exec => "approval-risk-r2",
        Risk::Critical => "approval-risk-r3",
    }
}
