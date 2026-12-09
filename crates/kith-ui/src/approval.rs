use super::i18n::t;
use super::live::UiCmd;
use futures::channel::mpsc::UnboundedSender;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::ids::SessionId;
use kith_protocol::permission::{PermissionReply, PermissionRequest, Risk, RuleScope};

pub(super) struct ApprovalForm {
    pub request: PermissionRequest,
    // Child requests are resolved through the parent session's approval broker.
    session: SessionId,
    tx: UnboundedSender<UiCmd>,
    reason: Entity<TextareaState>,
    confirming_rule: bool,
    submitting: bool,
    error: Option<String>,
}

impl ApprovalForm {
    pub fn new(
        request: PermissionRequest,
        session: SessionId,
        tx: UnboundedSender<UiCmd>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let reason = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 3).placeholder(t("approval-reason")));
        Self { request, session, tx, reason, confirming_rule: false, submitting: false, error: None }
    }

    fn submit(&mut self, reply: PermissionReply, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        self.submitting = self
            .tx
            .unbounded_send(UiCmd::Resolve { session: self.session.clone(), id: self.request.id.clone(), reply })
            .is_ok();
        self.error = (!self.submitting).then(|| t("approval-disconnected").to_string());
        cx.notify();
    }

    pub fn failed(&mut self, error: String, cx: &mut Context<Self>) {
        self.submitting = false;
        self.error = Some(error);
        cx.notify();
    }
}

impl Render for ApprovalForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let req = &self.request;
        let risk = match req.risk {
            Risk::ReadOnly => "approval-risk-r0",
            Risk::LocalWrite => "approval-risk-r1",
            Risk::Exec => "approval-risk-r2",
            Risk::Critical => "approval-risk-r3",
        };
        let details = v_flex()
            .id("approval-details")
            .max_h(px(180.))
            .overflow_y_scroll()
            .gap_2()
            .child(format!("{} · {}", req.tool, t(risk)))
            .child(req.summary.clone())
            .when_some(req.subagent.as_ref(), |el, name| el.child(format!("{} · {name}", t("approval-subagent"))))
            .when(!req.resource.is_empty(), |el| el.child(div().text_sm().child(req.resource.clone())));
        let mut body = v_flex().gap_2().child(details);
        let button = |id, label| Button::new(id).small().disabled(self.submitting).label(t(label));
        if self.confirming_rule {
            body = body
                .child(t("approval-scope-session"))
                .child(
                    div()
                        .id("approval-rule")
                        .max_h(px(100.))
                        .overflow_y_scroll()
                        .child(format!("{} · {}", req.action, req.resource)),
                )
                .when(req.resource.contains('*'), |el| el.child(t("approval-wildcard")))
                .child(
                    h_flex()
                        .gap_2()
                        .child(button("back", "approval-back").on_click(cx.listener(|this, _, _, cx| {
                            this.confirming_rule = false;
                            cx.notify();
                        })))
                        .child(button("confirm-rule", "permission-allow-always").primary().on_click(cx.listener(
                            |this, _, _, cx| {
                                this.submit(
                                    PermissionReply::AllowAlways {
                                        rule_scope: RuleScope::Session,
                                        pattern: this.request.resource.clone(),
                                    },
                                    cx,
                                );
                            },
                        ))),
                );
        } else {
            body = body.child(Textarea::new(&self.reason)).child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        button("once", "permission-allow-once")
                            .primary()
                            .on_click(cx.listener(|this, _, _, cx| this.submit(PermissionReply::AllowOnce, cx))),
                    )
                    .child(button("always", "permission-allow-always").on_click(cx.listener(|this, _, _, cx| {
                        this.confirming_rule = true;
                        cx.notify();
                    })))
                    .child(button("deny", "permission-deny").on_click(cx.listener(|this, _, _, cx| {
                        let reason = this.reason.read(cx).value().trim().to_owned();
                        this.submit(PermissionReply::Deny { reason: (!reason.is_empty()).then_some(reason) }, cx);
                    }))),
            );
        }
        body.when_some(self.error.as_ref(), |el, err| {
            el.child(div().text_sm().text_color(cx.theme().danger).child(err.clone()))
        })
    }
}
