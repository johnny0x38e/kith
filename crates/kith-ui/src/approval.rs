use super::error_ui;
use super::i18n::t;
use super::live::UiCmd;
use super::settings::action_button;
use super::shortcuts::{action_label, shortcut_key};
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use futures::channel::mpsc::UnboundedSender;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{DiffMode, DiffState};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::config::{DiffChangeStyle, DisplayPrefs};
use kith_protocol::ids::SessionId;
use kith_protocol::permission::{PermissionReply, PermissionRequest, Risk, RuleScope};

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
    has_project: bool,
    pub(super) diff: Option<ApprovalDiff>,
    tx: UnboundedSender<UiCmd>,
    reason: Entity<TextareaState>,
    details_scroll: ScrollHandle,
    focus_handle: FocusHandle,
    submitting: bool,
    failure: Option<SharedString>,
    pub(super) diff_changes: DiffChangeStyle,
    pub(super) diff_soft_wrap: bool,
}

pub(super) struct ApprovalFormParams {
    pub request: PermissionRequest,
    pub session: SessionId,
    pub has_project: bool,
    pub diff: Option<ApprovalDiff>,
    pub display: DisplayPrefs,
    pub tx: UnboundedSender<UiCmd>,
    pub take_focus: bool,
}

impl ApprovalForm {
    pub(super) fn new(params: ApprovalFormParams, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ApprovalFormParams { request, session, has_project, diff, display, tx, take_focus } = params;
        let reason = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 3).placeholder(t("approval-reason")));
        let focus_handle = cx.focus_handle();
        let form = Self {
            request,
            session,
            has_project,
            diff,
            tx,
            reason,
            details_scroll: ScrollHandle::new(),
            focus_handle,
            submitting: false,
            failure: None,
            diff_changes: display.diff_changes,
            diff_soft_wrap: display.diff_soft_wrap,
        };
        if take_focus {
            form.focus(window, cx);
        }
        form
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
    }

    pub(super) fn conversation_focus(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    fn submit(&mut self, reply: PermissionReply, _window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        self.submitting = self
            .tx
            .unbounded_send(UiCmd::Resolve { session: self.session.clone(), id: self.request.id.clone(), reply })
            .is_ok();
        self.failure = (!self.submitting).then(|| t("approval-disconnected"));
        cx.notify();
    }

    fn deny(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reason = self.reason.read(cx).value().trim().to_owned();
        self.submit(PermissionReply::Deny { reason: (!reason.is_empty()).then_some(reason) }, window, cx);
    }

    fn allow_always(&mut self, rule_scope: RuleScope, window: &mut Window, cx: &mut Context<Self>) {
        self.submit(
            PermissionReply::AllowAlways { rule_scope, pattern: self.request.default_allow_pattern() },
            window,
            cx,
        );
    }

    fn handle_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting || event.is_held || self.reason.focus_handle(cx).is_focused(window) {
            return;
        }
        let Some(key) = shortcut_key(event) else { return };
        match key.as_str() {
            "1" | "y" => {
                self.submit(PermissionReply::AllowOnce, window, cx);
                cx.stop_propagation();
            }
            "2" | "s" => {
                self.allow_always(RuleScope::Session, window, cx);
                cx.stop_propagation();
            }
            "3" | "a" if self.has_project => {
                self.allow_always(RuleScope::Project, window, cx);
                cx.stop_propagation();
            }
            "4" | "d" => {
                self.deny(window, cx);
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    pub fn failed(&mut self, error: String, _window: &mut Window, cx: &mut Context<Self>) {
        self.submitting = false;
        self.failure = Some(error.into());
        cx.notify();
    }
}

impl Render for ApprovalForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let compact = crate::mobile::state::is_compact_viewport(f32::from(window.viewport_size().width));

        let req = &self.request;
        let (risk, risk_color) = match req.risk {
            Risk::ReadOnly => ("approval-risk-r0", kit.text_muted),
            Risk::LocalWrite => ("approval-risk-r1", theme.foreground),
            Risk::Exec => ("approval-risk-r2", theme.warning_foreground),
            Risk::Critical => ("approval-risk-r3", theme.danger),
        };
        let meta = h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .items_center()
            .gap(px(tokens::SPACE_1_5))
            .child(
                div()
                    .px(px(tokens::SPACE_1_5))
                    .py(px(tokens::SPACE_0_5))
                    .rounded(px(tokens::BADGE_RADIUS))
                    .border_1()
                    .border_color(kit.border_muted)
                    .bg(kit.layer_02)
                    .font_family(theme.mono_font_family.clone())
                    .text_caption()
                    .text_color(theme.foreground)
                    .child(req.tool.clone()),
            )
            .child(
                div()
                    .px(px(tokens::SPACE_1_5))
                    .py(px(tokens::SPACE_0_5))
                    .rounded(px(tokens::BADGE_RADIUS))
                    .border_1()
                    .border_color(kit.border_muted)
                    .bg(kit.layer_02)
                    .text_caption()
                    .text_color(risk_color)
                    .child(t(risk)),
            )
            .when_some(req.subagent.as_ref(), |el, name| {
                el.child(
                    div()
                        .text_caption()
                        .text_color(kit.text_muted)
                        .child(format!("{} · {name}", t("approval-subagent"))),
                )
            });
        let details = gpui_kit::base::ScrollBounce::new(
            "approval-details-bounce",
            &self.details_scroll,
            div()
                .id("approval-details")
                .track_scroll(&self.details_scroll)
                .w_full()
                .min_w_0()
                .max_h(px(tokens::APPROVAL_DETAILS_MAX_HEIGHT))
                .overflow_y_scroll()
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap_2()
                        .child(meta)
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_ui()
                                .text_color(theme.foreground)
                                .whitespace_normal()
                                .child(req.summary.clone()),
                        )
                        .when(!req.resource.is_empty(), |el| {
                            el.child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .px(px(tokens::SPACE_3))
                                    .py(px(tokens::SPACE_2))
                                    .rounded(px(tokens::CONTROL_RADIUS))
                                    .border_1()
                                    .border_color(kit.border_muted)
                                    .bg(kit.layer_02)
                                    .text_code(&theme)
                                    .text_color(theme.foreground)
                                    .whitespace_normal()
                                    .child(req.resource.clone()),
                            )
                        }),
                ),
        );
        let mut body = v_flex()
            .id("approval-card")
            .test_support()
            .w_full()
            .min_w_0()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| this.handle_key(event, window, cx)))
            .gap_3()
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
                            .child(div().text_ui_small().text_color(theme.kit().text_muted).child(t("diff-preview")))
                            .child(
                                div()
                                    .text_ui_small()
                                    .text_color(theme.success_foreground)
                                    .child(format!("+{}", diff.additions)),
                            )
                            .child(div().text_ui_small().text_color(theme.danger).child(format!("-{}", diff.deletions)))
                            .child(div().flex_1())
                            .child(
                                super::main_tabs::diff_wrap_button("approval-diff-wrap", self.diff_soft_wrap, compact)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.diff_soft_wrap = !this.diff_soft_wrap;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                super::main_tabs::diff_mode_button(
                                    "approval-diff-unified",
                                    DiffMode::Unified,
                                    mode,
                                    compact,
                                )
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    unified_state.update(cx, |s, cx| s.set_mode(DiffMode::Unified, cx));
                                    cx.notify();
                                })),
                            )
                            .child(
                                super::main_tabs::diff_mode_button(
                                    "approval-diff-split",
                                    DiffMode::Split,
                                    mode,
                                    compact,
                                )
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
                            .rounded(px(tokens::CARD_RADIUS))
                            .border_1()
                            .border_color(theme.border)
                            .overflow_hidden()
                            .child(
                                super::main_tabs::styled_diff(&diff.state, self.diff_changes)
                                    .soft_wrap(self.diff_soft_wrap)
                                    .size_full(),
                            ),
                    ),
            );
        }
        if let Some(error) = self.failure.clone() {
            body = body.child(error_ui::error_inline_note("approval-error", error, &theme));
        }
        let submitting = self.submitting;
        let action = |id: &'static str, label: SharedString, keys: &'static str, primary: bool| {
            let button = action_button(Button::new(id)).disabled(submitting);
            let button = if primary { button.primary() } else { button };
            button.child(action_label(label, keys))
        };
        body = body
            .child(crate::focus::blur_on_outside_press(
                &self.reason,
                Textarea::new(&self.reason).rounded(px(tokens::CARD_RADIUS)),
            ))
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(action("once", t("permission-allow-once"), "1 / Y", true).on_click(
                        cx.listener(|this, _, window, cx| this.submit(PermissionReply::AllowOnce, window, cx)),
                    ))
                    .child(
                        action("allow-session", t("permission-allow-session"), "2 / S", false).on_click(
                            cx.listener(|this, _, window, cx| this.allow_always(RuleScope::Session, window, cx)),
                        ),
                    )
                    .when(self.has_project, |row| {
                        row.child(action("allow-project", t("permission-allow-project"), "3 / A", false).on_click(
                            cx.listener(|this, _, window, cx| this.allow_always(RuleScope::Project, window, cx)),
                        ))
                    })
                    .child(
                        action("deny", t("permission-deny"), "4 / D", false)
                            .on_click(cx.listener(|this, _, window, cx| this.deny(window, cx))),
                    ),
            );
        body
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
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
            project_id: Some(ProjectId::new("p1")),
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Ask,
            status: "running".into(),
            leaf_entry_id: None,
            last_event_seq: 1,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![request()],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        }
    }

    #[gpui::test]
    fn keyboard_shortcuts_resolve_approvals_at_each_scope_and_preserve_reason_text(cx: &mut TestAppContext) {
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

        // y and 1 allow once.
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot_for("ry"))))).unwrap();
        cx.run_until_parked();
        while cmd_rx.try_recv().is_ok() {}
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

        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot_for("r1"))))).unwrap();
        cx.run_until_parked();
        while cmd_rx.try_recv().is_ok() {}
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

        // 2 allows always for this session and 3 allows always for this project, both without a confirmation step.
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot_for("rs"))))).unwrap();
        cx.run_until_parked();
        while cmd_rx.try_recv().is_ok() {}
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            window.press("2", cx);
        });
        cx.run_until_parked();
        match cmd_rx.try_recv().unwrap() {
            UiCmd::Resolve { id, reply, .. } => {
                assert_eq!(id, PermissionRequestId::new("rs"));
                assert_eq!(
                    reply,
                    PermissionReply::AllowAlways { rule_scope: RuleScope::Session, pattern: "cargo test".into() }
                );
            }
            other => panic!("expected Resolve, got {other:?}"),
        }

        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot_for("rp"))))).unwrap();
        cx.run_until_parked();
        while cmd_rx.try_recv().is_ok() {}
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            window.press("3", cx);
        });
        cx.run_until_parked();
        match cmd_rx.try_recv().unwrap() {
            UiCmd::Resolve { id, reply, .. } => {
                assert_eq!(id, PermissionRequestId::new("rp"));
                assert_eq!(
                    reply,
                    PermissionReply::AllowAlways { rule_scope: RuleScope::Project, pattern: "cargo test".into() }
                );
            }
            other => panic!("expected Resolve, got {other:?}"),
        }

        // The focused reason field keeps its keys; 4 denies with the typed reason.
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot_for("rr"))))).unwrap();
        cx.run_until_parked();
        while cmd_rx.try_recv().is_ok() {}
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
            window.press("4", cx);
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
    fn no_project_approval_omits_project_button_and_shortcut(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (cmd_tx, mut cmd_rx) = unbounded();
        let (tx, rx) = unbounded();
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, rx), window, cx));
            gpui_kit::base::Root::new(view, window, cx)
        });
        let mut snap = snapshot();
        snap.project_id = None;
        tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snap)))).unwrap();
        cx.run_until_parked();
        while cmd_rx.try_recv().is_ok() {}
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            assert!(window.try_find("allow-project").is_none());
            assert!(window.try_find("allow-session").is_some());
            window.press("3", cx);
        });
        cx.run_until_parked();
        assert!(cmd_rx.try_recv().is_err());
    }

    #[gpui::test]
    fn clicking_always_allow_project_persists_a_project_rule(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);

        let (cmd_tx, mut cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            gpui_kit::base::Root::new(view, window, cx)
        });

        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot())))).unwrap();
        cx.run_until_parked();
        while cmd_rx.try_recv().is_ok() {}

        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            window.click("allow-project", cx);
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

    #[gpui::test]
    fn outside_press_blurs_reason_and_restores_card_shortcuts(cx: &mut TestAppContext) {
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
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot())))).unwrap();
        cx.run_until_parked();
        while cmd_rx.try_recv().is_ok() {}
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            let form = app.read(cx).approval.as_ref().unwrap();
            let reason = form.read(cx).reason.clone();
            let card_focus = form.read(cx).focus_handle.clone();
            reason.focus_handle(cx).focus(window, cx);
            window.render_frame(cx);
            assert!(reason.focus_handle(cx).is_focused(window));
            window.click_at("approval-card", gpui::point(gpui::px(4.), gpui::px(4.)), cx);
            window.render_frame(cx);
            assert!(!reason.focus_handle(cx).is_focused(window));
            assert!(card_focus.is_focused(window));
            window.press("4", cx);
        });
        cx.run_until_parked();
        assert!(matches!(
            cmd_rx.try_recv().unwrap(),
            UiCmd::Resolve { id, reply: PermissionReply::Deny { reason: None }, .. }
                if id == PermissionRequestId::new("r1")
        ));
    }
}
