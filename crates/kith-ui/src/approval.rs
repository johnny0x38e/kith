use super::i18n::t;
use super::live::UiCmd;
use crate::theme::{KithTextStyle as _, tokens};
use futures::channel::mpsc::UnboundedSender;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{DiffMode, DiffState};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::ids::SessionId;
use kith_protocol::owner::DiffChangeStyle;
use kith_protocol::permission::{PermissionReply, PermissionRequest, Risk, RuleScope};

/// Scope preselected when the owner picks "Always allow" (K-167): the rule applies to this project.
const DEFAULT_RULE_SCOPE: RuleScope = RuleScope::Project;

#[derive(Clone)]
pub(super) struct ApprovalDiff {
    pub state: Entity<DiffState>,
    pub additions: usize,
    pub deletions: usize,
}

pub(super) struct ApprovalForm {
    pub request: PermissionRequest,
    // Child requests are resolved through the parent session's approval broker.
    pub(super) session: SessionId,
    pub(super) diff: Option<ApprovalDiff>,
    tx: UnboundedSender<UiCmd>,
    reason: Entity<TextareaState>,
    rule_scope: RuleScope,
    confirming_rule: bool,
    submitting: bool,
    diff_changes: DiffChangeStyle,
    error: Option<String>,
}

impl ApprovalForm {
    pub fn new(
        request: PermissionRequest,
        session: SessionId,
        diff: Option<ApprovalDiff>,
        diff_changes: DiffChangeStyle,
        tx: UnboundedSender<UiCmd>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let reason = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 3).placeholder(t("approval-reason")));
        Self {
            request,
            session,
            diff,
            tx,
            reason,
            rule_scope: DEFAULT_RULE_SCOPE,
            confirming_rule: false,
            submitting: false,
            diff_changes,
            error: None,
        }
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
        let theme = cx.theme().clone();
        let req = &self.request;
        let risk = match req.risk {
            Risk::ReadOnly => "approval-risk-r0",
            Risk::LocalWrite => "approval-risk-r1",
            Risk::Exec => "approval-risk-r2",
            Risk::Critical => "approval-risk-r3",
        };
        let details = v_flex()
            .id("approval-details")
            .text_ui()
            .max_h(px(tokens::APPROVAL_DETAILS_MAX_HEIGHT))
            .overflow_y_scroll()
            .gap_2()
            .child(format!("{} · {}", req.tool, t(risk)))
            .child(req.summary.clone())
            .when_some(req.subagent.as_ref(), |el, name| el.child(format!("{} · {name}", t("approval-subagent"))))
            .when(!req.resource.is_empty(), |el| el.child(req.resource.clone()));
        let mut body = v_flex().gap_2().child(details);
        if let Some(diff) = &self.diff {
            let mode = diff.state.read(cx).mode();
            let unified_state = diff.state.clone();
            let split_state = diff.state.clone();
            body = body.child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_2()
                            .child(div().text_ui_small().text_color(theme.muted_foreground).child(t("diff-preview")))
                            .child(
                                div()
                                    .text_ui_small()
                                    .text_color(theme.success_foreground)
                                    .child(format!("+{}", diff.additions)),
                            )
                            .child(
                                div()
                                    .text_ui_small()
                                    .text_color(theme.danger_foreground)
                                    .child(format!("-{}", diff.deletions)),
                            )
                            .child(div().flex_1())
                            .child(
                                Button::new("approval-diff-unified")
                                    .ghost()
                                    .xsmall()
                                    .selected(mode == DiffMode::Unified)
                                    .label(t("diff-mode-unified"))
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        unified_state.update(cx, |s, cx| s.set_mode(DiffMode::Unified, cx));
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("approval-diff-split")
                                    .ghost()
                                    .xsmall()
                                    .selected(mode == DiffMode::Split)
                                    .label(t("diff-mode-split"))
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        split_state.update(cx, |s, cx| s.set_mode(DiffMode::Split, cx));
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .id("approval-diff-view")
                            .w_full()
                            .h(px(tokens::APPROVAL_DIFF_HEIGHT))
                            .rounded(px(tokens::RADIUS_LG))
                            .border_1()
                            .border_color(theme.border)
                            .overflow_hidden()
                            .child(
                                super::main_tabs::styled_diff(&diff.state, self.diff_changes)
                                    .soft_wrap(true)
                                    .size_full(),
                            ),
                    ),
            );
        }
        let button = |id, label| Button::new(id).small().disabled(self.submitting).label(t(label));
        if self.confirming_rule {
            let scope = |index: usize, label, value: RuleScope| {
                Button::new(("approval-scope", index))
                    .small()
                    .selected(self.rule_scope == value)
                    .label(t(label))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.rule_scope = value;
                        cx.notify();
                    }))
            };
            body = body
                .child(
                    h_flex()
                        .gap_1()
                        .flex_wrap()
                        .child(scope(0, "approval-scope-session", RuleScope::Session))
                        .child(scope(1, "approval-scope-project", RuleScope::Project))
                        .child(scope(2, "approval-scope-global", RuleScope::Global)),
                )
                .child(
                    div()
                        .id("approval-rule")
                        .max_h(px(tokens::APPROVAL_RULE_MAX_HEIGHT))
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
                                        rule_scope: this.rule_scope,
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
            el.child(div().text_ui().text_color(theme.danger_foreground).child(err.clone()))
        })
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::DEFAULT_RULE_SCOPE;
    use crate::app::AppView;
    use crate::live::{UiCmd, UiUpdate};
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, TestAppContext};
    use kith_client::SessionSnapshot;
    use kith_protocol::ids::{PermissionRequestId, ProjectId, SessionId, ToolCallId};
    use kith_protocol::permission::{PermissionMode, PermissionReply, PermissionRequest, Risk, RuleScope};

    fn request() -> PermissionRequest {
        PermissionRequest {
            id: PermissionRequestId::new("r1"),
            session_id: SessionId::new("s1"),
            tool_call_id: ToolCallId::new("t1"),
            tool: "bash".into(),
            action: "bash.exec".into(),
            resource: "cargo test".into(),
            risk: Risk::Exec,
            protected: false,
            summary: "Run cargo test".into(),
            subagent: None,
        }
    }

    fn snapshot() -> SessionSnapshot {
        SessionSnapshot {
            id: SessionId::new("s1"),
            project_id: ProjectId::new("p1"),
            title: None,
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Ask,
            work_mode: Default::default(),
            status: "running".into(),
            leaf_entry_id: None,
            last_event_seq: 1,
            messages: vec![],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![request()],
            pending_questions: vec![],
            resolved_prompts: vec![],
        }
    }

    #[test]
    fn always_allow_defaults_to_the_project_scope() {
        assert_eq!(DEFAULT_RULE_SCOPE, RuleScope::Project);
    }

    #[gpui::test]
    fn confirming_always_allow_without_changing_scope_persists_a_project_rule(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);

        let (cmd_tx, mut cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            gpui_kit::base::Root::new(view, window, cx)
        });

        update_tx.unbounded_send((0, UiUpdate::Snapshot(snapshot()))).unwrap();
        cx.run_until_parked();

        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            window.click("always", cx);
            window.render_frame(cx);
            window.click("confirm-rule", cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();

        match cmd_rx.try_recv().unwrap() {
            UiCmd::Resolve { session, id, reply } => {
                assert_eq!(session, SessionId::new("s1"));
                assert_eq!(id, PermissionRequestId::new("r1"));
                assert_eq!(
                    reply,
                    PermissionReply::AllowAlways { rule_scope: RuleScope::Project, pattern: "cargo test".into() }
                );
            }
            other => panic!("expected Resolve, got {other:?}"),
        }
    }
}
