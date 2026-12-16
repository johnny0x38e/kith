use super::i18n::t;
use super::live::UiCmd;
use super::settings::pill;
use super::shortcuts::{keycap, shortcut_key};
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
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
    focus_handle: FocusHandle,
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
        take_focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let reason = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 3).placeholder(t("approval-reason")));
        let focus_handle = cx.focus_handle();
        let form = Self {
            request,
            session,
            diff,
            tx,
            reason,
            focus_handle,
            rule_scope: DEFAULT_RULE_SCOPE,
            confirming_rule: false,
            submitting: false,
            diff_changes,
            error: None,
        };
        if take_focus {
            form.focus(window, cx);
        }
        form
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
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

    fn deny(&mut self, cx: &mut Context<Self>) {
        let reason = self.reason.read(cx).value().trim().to_owned();
        self.submit(PermissionReply::Deny { reason: (!reason.is_empty()).then_some(reason) }, cx);
    }

    fn confirm_rule(&mut self, cx: &mut Context<Self>) {
        self.submit(
            PermissionReply::AllowAlways { rule_scope: self.rule_scope, pattern: self.request.resource.clone() },
            cx,
        );
    }

    fn handle_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting || event.is_held || self.reason.focus_handle(cx).is_focused(window) {
            return;
        }
        let Some(key) = shortcut_key(event) else { return };
        if self.confirming_rule {
            match key.as_str() {
                "1" => self.rule_scope = RuleScope::Session,
                "2" => self.rule_scope = RuleScope::Project,
                "3" => self.rule_scope = RuleScope::Global,
                "escape" => {
                    self.confirming_rule = false;
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                "enter" if self.focus_handle.is_focused(window) => {
                    self.confirm_rule(cx);
                    cx.stop_propagation();
                    return;
                }
                _ => return,
            }
            cx.notify();
            cx.stop_propagation();
        } else {
            match key.as_str() {
                "1" | "y" => {
                    self.submit(PermissionReply::AllowOnce, cx);
                    cx.stop_propagation();
                }
                "2" | "a" => {
                    self.confirming_rule = true;
                    cx.notify();
                    cx.stop_propagation();
                }
                "3" | "d" => {
                    self.deny(cx);
                    cx.stop_propagation();
                }
                _ => {}
            }
        }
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
        let kit = theme.kit();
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
        let mut body = v_flex()
            .id("approval-card")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| this.handle_key(event, window, cx)))
            .gap_2()
            .child(details);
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
        let submitting = self.submitting;
        let action = |id: &'static str, label: SharedString, keys: &'static str, primary: bool| {
            let (foreground, background, border) = if primary {
                let foreground = theme.primary_foreground;
                (foreground, foreground.opacity(0.16), foreground.opacity(0.24))
            } else {
                (theme.muted_foreground, kit.layer_02, kit.border_muted)
            };
            let button = pill(Button::new(id)).disabled(submitting);
            let button = if primary { button.primary() } else { button };
            button.child(
                h_flex()
                    .items_center()
                    .gap(px(tokens::SPACE_1_5))
                    .child(keycap(keys, foreground, background, border))
                    .child(label),
            )
        };
        if self.confirming_rule {
            let current_scope = self.rule_scope;
            let scopes = [
                (0usize, "1", "approval-scope-session", RuleScope::Session),
                (1, "2", "approval-scope-project", RuleScope::Project),
                (2, "3", "approval-scope-global", RuleScope::Global),
            ];
            let mut scope_row =
                h_flex().p(px(2.)).rounded(px(tokens::RADIUS_LG)).bg(kit.layer_02).gap(px(2.)).flex_wrap();
            for (index, key, label, value) in scopes {
                let selected = current_scope == value;
                scope_row = scope_row.child(
                    pill(Button::new(("approval-scope", index)))
                        .ghost()
                        .when(selected, |button| button.bg(kit.composer_fill).shadow_xs())
                        .toggled(selected)
                        .disabled(submitting)
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(tokens::SPACE_1))
                                .child(keycap(key, theme.muted_foreground, kit.layer_01, kit.border_muted))
                                .child(t(label)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.rule_scope = value;
                            cx.notify();
                        })),
                );
            }
            body = body
                .child(scope_row)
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
                        .child(action("back", t("approval-back"), "Esc", false).on_click(cx.listener(
                            |this, _, window, cx| {
                                this.confirming_rule = false;
                                this.focus_handle.focus(window, cx);
                                cx.notify();
                            },
                        )))
                        .child(
                            action("confirm-rule", t("permission-allow-always"), "Enter", true)
                                .on_click(cx.listener(|this, _, _, cx| this.confirm_rule(cx))),
                        ),
                );
        } else {
            body = body.child(Textarea::new(&self.reason)).child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        action("once", t("permission-allow-once"), "1 / Y", true)
                            .on_click(cx.listener(|this, _, _, cx| this.submit(PermissionReply::AllowOnce, cx))),
                    )
                    .child(action("always", t("permission-allow-always"), "2 / A", false).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.confirming_rule = true;
                            this.focus_handle.focus(window, cx);
                            cx.notify();
                        },
                    )))
                    .child(
                        action("deny", t("permission-deny"), "3 / D", false)
                            .on_click(cx.listener(|this, _, _, cx| this.deny(cx))),
                    ),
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
    use gpui_kit::{AppContext as _, Focusable as _, TestAppContext};
    use kith_client::SessionSnapshot;
    use kith_protocol::ids::{PermissionRequestId, ProjectId, SessionId, ToolCallId};
    use kith_protocol::permission::{PermissionMode, PermissionReply, PermissionRequest, Risk, RuleScope};

    fn request() -> PermissionRequest {
        PermissionRequest {
            id: PermissionRequestId::new("r1"),
            session_id: SessionId::new("s1"),
            tool_call_id: ToolCallId::new("t1"),
            tool: "shell".into(),
            action: "shell.exec".into(),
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
    fn keyboard_shortcuts_resolve_approvals_select_scopes_and_preserve_reason_text(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);

        let (cmd_tx, mut cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();

        let snapshot_for = |id: &str| {
            let mut req = request();
            req.id = PermissionRequestId::new(id);
            req.tool_call_id = ToolCallId::new(format!("t-{id}"));
            let mut snap = snapshot();
            snap.pending_permissions = vec![req];
            snap
        };

        // y and 1 allow once, a enters the scope step, 3 + Enter selects Global and confirms.
        update_tx.unbounded_send((0, UiUpdate::Snapshot(snapshot_for("ry")))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            window.press("y", cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
        match cmd_rx.try_recv().unwrap() {
            UiCmd::Resolve { id, reply, .. } => {
                assert_eq!(id, PermissionRequestId::new("ry"));
                assert_eq!(reply, PermissionReply::AllowOnce);
            }
            other => panic!("expected Resolve, got {other:?}"),
        }

        update_tx.unbounded_send((0, UiUpdate::Snapshot(snapshot_for("r1")))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            window.press("1", cx);
        });
        cx.run_until_parked();
        match cmd_rx.try_recv().unwrap() {
            UiCmd::Resolve { id, reply, .. } => {
                assert_eq!(id, PermissionRequestId::new("r1"));
                assert_eq!(reply, PermissionReply::AllowOnce);
            }
            other => panic!("expected Resolve, got {other:?}"),
        }

        update_tx.unbounded_send((0, UiUpdate::Snapshot(snapshot_for("ra")))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            window.press("a", cx);
            window.render_frame(cx);
            window.press("3", cx);
            window.render_frame(cx);
            window.press("enter", cx);
        });
        cx.run_until_parked();
        match cmd_rx.try_recv().unwrap() {
            UiCmd::Resolve { id, reply, .. } => {
                assert_eq!(id, PermissionRequestId::new("ra"));
                assert_eq!(
                    reply,
                    PermissionReply::AllowAlways { rule_scope: RuleScope::Global, pattern: "cargo test".into() }
                );
            }
            other => panic!("expected Resolve, got {other:?}"),
        }

        // 2 enters the scope step, Escape returns, and d denies without a reason.
        update_tx.unbounded_send((0, UiUpdate::Snapshot(snapshot_for("re")))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            window.press("2", cx);
            window.render_frame(cx);
            window.press("escape", cx);
            window.render_frame(cx);
            window.press("d", cx);
        });
        cx.run_until_parked();
        match cmd_rx.try_recv().unwrap() {
            UiCmd::Resolve { id, reply, .. } => {
                assert_eq!(id, PermissionRequestId::new("re"));
                assert_eq!(reply, PermissionReply::Deny { reason: None });
            }
            other => panic!("expected Resolve, got {other:?}"),
        }

        // Clicking Always allow moves focus to the scope step so Enter still confirms.
        update_tx.unbounded_send((0, UiUpdate::Snapshot(snapshot_for("rm")))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            window.click("always", cx);
            window.render_frame(cx);
            window.press("enter", cx);
        });
        cx.run_until_parked();
        match cmd_rx.try_recv().unwrap() {
            UiCmd::Resolve { id, reply, .. } => {
                assert_eq!(id, PermissionRequestId::new("rm"));
                assert_eq!(
                    reply,
                    PermissionReply::AllowAlways { rule_scope: RuleScope::Project, pattern: "cargo test".into() }
                );
            }
            other => panic!("expected Resolve, got {other:?}"),
        }

        // The focused reason field keeps its keys; 3 still denies with the typed reason.
        update_tx.unbounded_send((0, UiUpdate::Snapshot(snapshot_for("rr")))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            let form = app.read(cx).approval.as_ref().unwrap();
            let reason = form.read(cx).reason.clone();
            let focus = form.read(cx).focus_handle.clone();
            reason.focus_handle(cx).focus(window, cx);
            window.render_frame(cx);
            window.press("d", cx);
            window.render_frame(cx);
            assert_eq!(reason.read(cx).value(), "d");
            assert!(cmd_rx.try_recv().is_err());
            focus.focus(window, cx);
            window.render_frame(cx);
            window.press("3", cx);
        });
        cx.run_until_parked();
        match cmd_rx.try_recv().unwrap() {
            UiCmd::Resolve { id, reply, .. } => {
                assert_eq!(id, PermissionRequestId::new("rr"));
                assert_eq!(reply, PermissionReply::Deny { reason: Some("d".into()) });
            }
            other => panic!("expected Resolve, got {other:?}"),
        }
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
