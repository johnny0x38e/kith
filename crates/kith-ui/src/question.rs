use super::error_ui;
use super::i18n::t;
use super::live::UiCmd;
use super::settings::action_button;
use super::shortcuts::{action_label, keycap, shortcut_key};
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use futures::channel::mpsc::UnboundedSender;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::event::UserQuestion;
use kith_protocol::ids::SessionId;

/// Allow free-text entry whenever requested or when no preset options are supplied so a prompt is
/// never unanswerable.
pub(super) fn allows_free_text(question: &UserQuestion) -> bool {
    question.allow_free_text || question.options.is_empty()
}

pub(super) struct QuestionForm {
    pub question: UserQuestion,
    pub session: SessionId,
    tx: UnboundedSender<UiCmd>,
    answer: Entity<TextareaState>,
    prompt_scroll: ScrollHandle,
    focus_handle: FocusHandle,
    submitting: bool,
    failure: Option<SharedString>,
    required: bool,
    _subscriptions: Vec<Subscription>,
}

impl QuestionForm {
    pub fn new(
        question: UserQuestion,
        session: SessionId,
        tx: UnboundedSender<UiCmd>,
        take_focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let answer =
            cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 4).placeholder(t("question-answer-placeholder")));
        let enter = cx.subscribe_in(&answer, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) && this.required {
                this.required = false;
                cx.notify();
            }
            if let InputEvent::PressEnter { secondary: false, .. } = event {
                this.submit_free_text(window, cx);
            }
        });
        let focus_handle = cx.focus_handle();
        let form = Self {
            question,
            session,
            tx,
            answer,
            prompt_scroll: ScrollHandle::new(),
            focus_handle,
            submitting: false,
            failure: None,
            required: false,
            _subscriptions: vec![enter],
        };
        if take_focus {
            form.focus(window, cx);
        }
        form
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.question.options.is_empty() {
            self.answer.focus_handle(cx).focus(window, cx);
        } else {
            self.focus_handle.focus(window, cx);
        }
    }

    pub(super) fn conversation_focus(&self, cx: &App) -> FocusHandle {
        if self.question.options.is_empty() { self.answer.focus_handle(cx) } else { self.focus_handle.clone() }
    }

    fn send_cmd(&mut self, cmd: UiCmd, _window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        self.submitting = self.tx.unbounded_send(cmd).is_ok();
        self.failure = (!self.submitting).then(|| t("question-disconnected"));
        cx.notify();
    }

    fn submit_answer(&mut self, answer: String, window: &mut Window, cx: &mut Context<Self>) {
        self.send_cmd(
            UiCmd::AnswerQuestion { session: self.session.clone(), id: self.question.id.clone(), answer },
            window,
            cx,
        );
    }

    fn submit_free_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting || !allows_free_text(&self.question) {
            return;
        }
        let text = self.answer.read(cx).value().trim().to_owned();
        if text.is_empty() {
            self.required = true;
            self.failure = None;
            self.answer.focus_handle(cx).focus(window, cx);
            cx.notify();
            return;
        }
        self.submit_answer(text, window, cx);
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.send_cmd(
            UiCmd::CancelQuestion { session: self.session.clone(), id: self.question.id.clone() },
            window,
            cx,
        );
    }

    fn handle_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting || event.is_held || self.answer.focus_handle(cx).is_focused(window) {
            return;
        }
        let Some(key) = shortcut_key(event) else { return };
        if key == "escape" {
            self.cancel(window, cx);
            cx.stop_propagation();
            return;
        }
        let Ok(number) = key.parse::<usize>() else { return };
        let Some(index) = number.checked_sub(1) else { return };
        if index >= 9 {
            return;
        }
        let Some(answer) = self.question.options.get(index).cloned() else { return };
        self.submit_answer(answer, window, cx);
        cx.stop_propagation();
    }

    pub fn failed(&mut self, error: String, _window: &mut Window, cx: &mut Context<Self>) {
        self.submitting = false;
        self.failure = Some(error.into());
        cx.notify();
    }
}

impl Render for QuestionForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let free_text = allows_free_text(&self.question);
        let prompt = gpui_kit::base::ScrollBounce::new(
            "question-details-bounce",
            &self.prompt_scroll,
            div()
                .id("question-details")
                .track_scroll(&self.prompt_scroll)
                .w_full()
                .min_w_0()
                .max_h(px(tokens::QUESTION_PROMPT_MAX_HEIGHT))
                .overflow_y_scroll()
                .text_ui()
                .whitespace_normal()
                .child(self.question.question.clone()),
        );

        let mut body = v_flex()
            .id("question-card")
            .test_support()
            .w_full()
            .min_w_0()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| this.handle_key(event, window, cx)))
            .gap_3()
            .child(prompt);

        if !self.question.options.is_empty() {
            let mut options = v_flex().w_full().min_w_0().gap_2();
            for (index, option) in self.question.options.iter().enumerate() {
                let value = option.clone();
                options = options.child(
                    h_flex()
                        .id(("question-option", index))
                        .test_support()
                        .w_full()
                        .min_w_0()
                        .min_h(px(tokens::QUESTION_OPTION_HEIGHT))
                        .px(px(tokens::SPACE_3))
                        .py(px(tokens::SPACE_2))
                        .items_start()
                        .gap(px(tokens::SPACE_2))
                        .rounded(px(tokens::CONTROL_RADIUS))
                        .border_1()
                        .border_color(kit.border_muted)
                        .bg(kit.layer_02)
                        .overflow_hidden()
                        .when(!self.submitting, |row| {
                            row.cursor_pointer().hover(|s| s.bg(kit.layer_03)).active(|s| s.bg(kit.layer_04)).on_click(
                                cx.listener(move |this, _, window, cx| this.submit_answer(value.clone(), window, cx)),
                            )
                        })
                        .when(self.submitting, |row| row.opacity(0.5))
                        .when(index < 9, |row| {
                            row.child(
                                div()
                                    .flex_none()
                                    .h(rems(tokens::UI_LINE_HEIGHT / tokens::BASE_REM))
                                    .flex()
                                    .items_center()
                                    .child(keycap(
                                        (index + 1).to_string(),
                                        theme.kit().text_muted,
                                        kit.layer_01,
                                        kit.border_muted,
                                    )),
                            )
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_ui()
                                .text_color(theme.foreground)
                                .whitespace_normal()
                                .child(option.clone()),
                        ),
                );
            }
            body = body.child(options);
        }

        if free_text {
            body = body.child(crate::focus::blur_on_outside_press(
                &self.answer,
                Textarea::new(&self.answer).rounded(px(tokens::CARD_RADIUS)),
            ));
            if self.required {
                body = body.child(error_ui::field_message("question-answer", t("question-answer-required"), &theme));
            }
        }

        let mut actions = h_flex().gap_2().flex_wrap();
        if free_text {
            actions = actions.child(
                action_button(Button::new("question-submit"))
                    .primary()
                    .disabled(self.submitting)
                    .child(action_label(t("question-submit"), "Enter"))
                    .on_click(cx.listener(|this, _, window, cx| this.submit_free_text(window, cx))),
            );
        }
        actions = actions.child(
            action_button(Button::new("question-cancel"))
                .disabled(self.submitting)
                .child(action_label(t("question-cancel"), "Esc"))
                .on_click(cx.listener(|this, _, window, cx| this.cancel(window, cx))),
        );

        body.when_some(self.failure.clone(), |body, message| {
            body.child(error_ui::error_inline_note("question-error", message, &theme))
        })
        .child(actions)
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::allows_free_text;
    use crate::app::AppView;
    use crate::live::{UiCmd, UiUpdate};
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, Focusable as _, TestAppContext};
    use kith_client::SessionSnapshot;
    use kith_protocol::event::{AgentEvent, EventEnvelope, UserQuestion};
    use kith_protocol::ids::{ProjectId, QuestionId, SessionId};
    use kith_protocol::permission::PermissionMode;

    fn snapshot_with_questions(session: &str, questions: Vec<UserQuestion>) -> SessionSnapshot {
        SessionSnapshot {
            id: SessionId::new(session),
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
            pending_permissions: vec![],
            pending_questions: questions,
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        }
    }

    fn make_question(id: &str, options: &[&str], allow_free_text: bool) -> UserQuestion {
        UserQuestion {
            id: QuestionId::new(id),
            session_id: SessionId::new("s1"),
            question: "Pick a target?".into(),
            options: options.iter().map(|s| (*s).to_owned()).collect(),
            allow_free_text,
        }
    }

    #[test]
    fn allows_free_text_falls_back_when_options_are_empty() {
        assert!(allows_free_text(&make_question("q1", &[], false)));
        assert!(allows_free_text(&make_question("q2", &[], true)));
        assert!(!allows_free_text(&make_question("q3", &["A"], false)));
        assert!(allows_free_text(&make_question("q4", &["A"], true)));
    }

    #[gpui::test]
    fn snapshot_recovery_opens_question_and_clicking_option_submits_answer(cx: &mut TestAppContext) {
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

        let question = make_question("q1", &["Rust", "Go"], true);
        update_tx
            .unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot_with_questions("s1", vec![question])))))
            .unwrap();
        cx.run_until_parked();
        while cmd_rx.try_recv().is_ok() {}

        cx.update(|window, cx| {
            assert!(app.read(cx).question.is_some());
            window.activate_window();
            window.render_frame(cx);
            window.click(("question-option", 0usize), cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();

        match cmd_rx.try_recv().unwrap() {
            UiCmd::AnswerQuestion { session, id, answer } => {
                assert_eq!(session, SessionId::new("s1"));
                assert_eq!(id, QuestionId::new("q1"));
                assert_eq!(answer, "Rust");
            }
            other => panic!("expected AnswerQuestion, got {other:?}"),
        }

        update_tx.unbounded_send((0, UiUpdate::QuestionResult { id: QuestionId::new("q1"), result: Ok(()) })).unwrap();
        cx.run_until_parked();

        cx.update(|_, cx| {
            assert!(app.read(cx).question.is_none());
            assert!(app.read(cx).transcript.pending_questions.is_empty());
        });
    }

    #[gpui::test]
    fn keyboard_shortcuts_answer_options_and_leave_text_entry_alone(cx: &mut TestAppContext) {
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

        let first = make_question("qk1", &["Rust", "Go", "Zig"], true);
        update_tx
            .unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot_with_questions("s1", vec![first])))))
            .unwrap();
        cx.run_until_parked();
        while cmd_rx.try_recv().is_ok() {}

        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            window.press("2", cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
        match cmd_rx.try_recv().unwrap() {
            UiCmd::AnswerQuestion { id, answer, .. } => {
                assert_eq!(id, QuestionId::new("qk1"));
                assert_eq!(answer, "Go");
            }
            other => panic!("expected AnswerQuestion, got {other:?}"),
        }

        // With the free-text field focused, digits and Escape belong to the textarea.
        let second = make_question("qk2", &["Rust", "Go"], true);
        update_tx
            .unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot_with_questions("s1", vec![second])))))
            .unwrap();
        cx.run_until_parked();
        while cmd_rx.try_recv().is_ok() {}
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            let answer = app.read(cx).question.as_ref().unwrap().read(cx).answer.clone();
            answer.focus_handle(cx).focus(window, cx);
            window.render_frame(cx);
            window.press("2", cx);
            window.render_frame(cx);
            assert_eq!(answer.read(cx).value(), "2");
            assert!(cmd_rx.try_recv().is_err());
            window.press("escape", cx);
            window.render_frame(cx);
            assert!(app.read(cx).question.is_some());
            assert!(cmd_rx.try_recv().is_err());
        });

        // Escape on the card itself cancels the question.
        let third = make_question("qk3", &["Yes", "No"], false);
        update_tx
            .unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot_with_questions("s1", vec![third])))))
            .unwrap();
        cx.run_until_parked();
        while cmd_rx.try_recv().is_ok() {}
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            window.press("escape", cx);
        });
        cx.run_until_parked();
        match cmd_rx.try_recv().unwrap() {
            UiCmd::CancelQuestion { id, .. } => assert_eq!(id, QuestionId::new("qk3")),
            other => panic!("expected CancelQuestion, got {other:?}"),
        }
    }

    #[gpui::test]
    fn free_text_question_validates_empty_handles_error_and_submits(cx: &mut TestAppContext) {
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

        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot_with_questions("s1", vec![]))))).unwrap();
        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(EventEnvelope {
                    session_id: SessionId::new("s1"),
                    seq: 2,
                    ts: 1,
                    event: AgentEvent::UserQuestionAsked { question: make_question("q2", &[], true) },
                }),
            ))
            .unwrap();
        cx.run_until_parked();
        while cmd_rx.try_recv().is_ok() {}

        // Empty submit is rejected locally without sending a command.
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            window.click("question-submit", cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
        assert!(cmd_rx.try_recv().is_err());

        cx.update(|window, cx| {
            let form = app.read(cx).question.as_ref().unwrap().clone();
            assert!(window.notifications(cx).is_empty());
            assert!(window.try_find("question-answer-error").is_some());
            let input = form.read(cx).answer.clone();
            input.update(cx, |state, cx| state.set_value("  SQLite  ", window, cx));
            window.render_frame(cx);
            window.click("question-submit", cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();

        match cmd_rx.try_recv().unwrap() {
            UiCmd::AnswerQuestion { session, id, answer } => {
                assert_eq!(session, SessionId::new("s1"));
                assert_eq!(id, QuestionId::new("q2"));
                assert_eq!(answer, "SQLite");
            }
            other => panic!("expected AnswerQuestion, got {other:?}"),
        }

        // Failure re-enables the form and displays the error so the user can retry.
        update_tx
            .unbounded_send((0, UiUpdate::QuestionResult { id: QuestionId::new("q2"), result: Err("offline".into()) }))
            .unwrap();
        cx.run_until_parked();

        cx.update(|window, cx| {
            let form = app.read(cx).question.as_ref().unwrap().clone();
            assert!(!form.read(cx).submitting);
            assert!(window.notifications(cx).is_empty());
            window.render_frame(cx);
            assert!(window.try_find("question-error").is_some());
            window.render_frame(cx);
            window.click("question-submit", cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
        assert!(matches!(cmd_rx.try_recv().unwrap(), UiCmd::AnswerQuestion { .. }));

        // Server event closes the dialog cleanly.
        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(EventEnvelope {
                    session_id: SessionId::new("s1"),
                    seq: 3,
                    ts: 2,
                    event: AgentEvent::UserQuestionAnswered {
                        question_id: QuestionId::new("q2"),
                        answer: Some("SQLite".into()),
                    },
                }),
            ))
            .unwrap();
        cx.run_until_parked();

        cx.update(|_, cx| assert!(app.read(cx).question.is_none()));
    }

    #[gpui::test]
    fn options_only_question_can_be_cancelled(cx: &mut TestAppContext) {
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

        update_tx
            .unbounded_send((
                0,
                UiUpdate::Snapshot(Box::new(snapshot_with_questions(
                    "s1",
                    vec![make_question("q3", &["Yes", "No"], false)],
                ))),
            ))
            .unwrap();
        cx.run_until_parked();
        while cmd_rx.try_recv().is_ok() {}

        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            window.click("question-cancel", cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();

        match cmd_rx.try_recv().unwrap() {
            UiCmd::CancelQuestion { session, id } => {
                assert_eq!(session, SessionId::new("s1"));
                assert_eq!(id, QuestionId::new("q3"));
            }
            other => panic!("expected CancelQuestion, got {other:?}"),
        }

        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(EventEnvelope {
                    session_id: SessionId::new("s1"),
                    seq: 2,
                    ts: 1,
                    event: AgentEvent::UserQuestionAnswered { question_id: QuestionId::new("q3"), answer: None },
                }),
            ))
            .unwrap();
        cx.run_until_parked();

        cx.update(|_, cx| assert!(app.read(cx).question.is_none()));
    }

    #[gpui::test]
    fn approval_takes_precedence_over_question_and_session_switch_closes_stale_prompt(cx: &mut TestAppContext) {
        use kith_protocol::event::ResolvedBy;
        use kith_protocol::ids::{PermissionRequestId, ToolCallId};
        use kith_protocol::permission::{PermissionRequest, Risk};

        cx.update(gpui_kit::init);

        let (cmd_tx, _cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();

        let approval = PermissionRequest {
            id: PermissionRequestId::new("p1"),
            session_id: SessionId::new("s1"),
            tool_call_id: ToolCallId::new("tc1"),
            tool: "write".into(),
            action: "fs.write".into(),
            resource: "a.txt".into(),
            risk: Risk::LocalWrite,
            protected: false,
            summary: "Write a.txt".into(),
            subagent: None,
        };
        let mut snap = snapshot_with_questions("s1", vec![make_question("q4", &["A"], true)]);
        snap.pending_permissions = vec![approval.clone()];
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snap)))).unwrap();
        cx.run_until_parked();

        // While an approval modal is active, the question waits instead of stacking dialogs.
        cx.update(|_, cx| assert!(app.read(cx).question.is_none()));

        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(EventEnvelope {
                    session_id: SessionId::new("s1"),
                    seq: 2,
                    ts: 1,
                    event: AgentEvent::PermissionResolved {
                        request_id: approval.id,
                        tool_call_id: None,
                        allowed: true,
                        by: ResolvedBy::Human,
                        reply: None,
                    },
                }),
            ))
            .unwrap();
        cx.run_until_parked();

        // Once the approval closes, the queued question opens immediately.
        cx.update(|_, cx| assert!(app.read(cx).question.is_some()));

        // Opening another session without pending questions closes the previous prompt.
        let next_epoch = cx.update(|_, cx| {
            app.update(cx, |view, cx| {
                view.open_session(SessionId::new("s2"), cx);
                view.epoch
            })
        });
        update_tx
            .unbounded_send((next_epoch, UiUpdate::Snapshot(Box::new(snapshot_with_questions("s2", vec![])))))
            .unwrap();
        cx.run_until_parked();

        cx.update(|_, cx| assert!(app.read(cx).question.is_none()));
    }

    #[gpui::test]
    fn long_question_options_wrap_inside_card(cx: &mut TestAppContext) {
        use gpui_kit::{px, size};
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

        let long_option =
            format!("先做 1/2/3 并保持现有接口不变，随后再拆出独立任务处理剩余部分：{}", "detail/".repeat(16));
        let question = make_question("q-wrap", &[&long_option, "暂缓"], false);
        update_tx
            .unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot_with_questions("s1", vec![question])))))
            .unwrap();
        cx.simulate_resize(size(px(390.), px(800.)));
        cx.run_until_parked();
        while cmd_rx.try_recv().is_ok() {}

        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.sidebar_open = false;
                cx.notify();
            });
            window.render_frame(cx);
            let card = window.find("question-card").bounds();
            let option = window.find(("question-option", 0usize)).bounds();
            assert!(
                option.right() <= card.right() + px(0.5),
                "option right {} > card right {}",
                f32::from(option.right()),
                f32::from(card.right()),
            );
            assert!(
                option.size.height > px(crate::theme::tokens::QUESTION_OPTION_HEIGHT),
                "expected wrapped option height > {}, got {}",
                crate::theme::tokens::QUESTION_OPTION_HEIGHT,
                f32::from(option.size.height),
            );
            window.click(("question-option", 0usize), cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();

        match cmd_rx.try_recv().unwrap() {
            UiCmd::AnswerQuestion { id, answer, .. } => {
                assert_eq!(id, QuestionId::new("q-wrap"));
                assert_eq!(answer, long_option);
            }
            other => panic!("expected AnswerQuestion, got {other:?}"),
        }
    }
}
