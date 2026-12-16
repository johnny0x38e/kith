use super::i18n::t;
use super::live::UiCmd;
use crate::theme::{KithTextStyle as _, tokens};
use futures::channel::mpsc::UnboundedSender;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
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
    submitting: bool,
    error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl QuestionForm {
    pub fn new(
        question: UserQuestion,
        session: SessionId,
        tx: UnboundedSender<UiCmd>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let answer =
            cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 4).placeholder(t("question-answer-placeholder")));
        let enter = cx.subscribe_in(&answer, window, |this, _, event: &InputEvent, _, cx| {
            if let InputEvent::PressEnter { secondary: false, .. } = event {
                this.submit_free_text(cx);
            }
        });
        Self { question, session, tx, answer, submitting: false, error: None, _subscriptions: vec![enter] }
    }

    fn send_cmd(&mut self, cmd: UiCmd, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        self.submitting = self.tx.unbounded_send(cmd).is_ok();
        self.error = (!self.submitting).then(|| t("question-disconnected").to_string());
        cx.notify();
    }

    fn submit_answer(&mut self, answer: String, cx: &mut Context<Self>) {
        self.send_cmd(
            UiCmd::AnswerQuestion { session: self.session.clone(), id: self.question.id.clone(), answer },
            cx,
        );
    }

    fn submit_free_text(&mut self, cx: &mut Context<Self>) {
        if self.submitting || !allows_free_text(&self.question) {
            return;
        }
        let text = self.answer.read(cx).value().trim().to_owned();
        if text.is_empty() {
            self.error = Some(t("question-answer-required").to_string());
            cx.notify();
            return;
        }
        self.submit_answer(text, cx);
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.send_cmd(UiCmd::CancelQuestion { session: self.session.clone(), id: self.question.id.clone() }, cx);
    }

    pub fn failed(&mut self, error: String, cx: &mut Context<Self>) {
        self.submitting = false;
        self.error = Some(error);
        cx.notify();
    }
}

impl Render for QuestionForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let free_text = allows_free_text(&self.question);
        let prompt = div()
            .id("question-details")
            .text_ui()
            .max_h(px(tokens::QUESTION_PROMPT_MAX_HEIGHT))
            .overflow_y_scroll()
            .text_ui()
            .child(self.question.question.clone());

        let mut body = v_flex().gap_3().child(prompt);

        if !self.question.options.is_empty() {
            let mut options = v_flex().gap_2();
            for (index, option) in self.question.options.iter().enumerate() {
                let value = option.clone();
                options = options.child(
                    Button::new(("question-option", index))
                        .small()
                        .w_full()
                        .disabled(self.submitting)
                        .child(
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .justify_start()
                                .child(div().min_w_0().truncate().child(option.clone())),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| this.submit_answer(value.clone(), cx))),
                );
            }
            body = body.child(options);
        }

        if free_text {
            body = body.child(Textarea::new(&self.answer));
        }

        let mut actions = h_flex().gap_2().flex_wrap();
        if free_text {
            actions = actions.child(
                Button::new("question-submit")
                    .small()
                    .primary()
                    .disabled(self.submitting)
                    .label(t("question-submit"))
                    .on_click(cx.listener(|this, _, _, cx| this.submit_free_text(cx))),
            );
        }
        actions = actions.child(
            Button::new("question-cancel")
                .small()
                .disabled(self.submitting)
                .label(t("question-cancel"))
                .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
        );

        body.child(actions).when_some(self.error.as_ref(), |el, err| {
            el.child(div().text_ui().text_color(cx.theme().danger).child(err.clone()))
        })
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::allows_free_text;
    use crate::app::AppView;
    use crate::live::{UiCmd, UiUpdate};
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, TestAppContext};
    use kith_client::SessionSnapshot;
    use kith_protocol::event::{AgentEvent, EventEnvelope, UserQuestion};
    use kith_protocol::ids::{ProjectId, QuestionId, SessionId};
    use kith_protocol::permission::PermissionMode;

    fn snapshot_with_questions(session: &str, questions: Vec<UserQuestion>) -> SessionSnapshot {
        SessionSnapshot {
            id: SessionId::new(session),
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
            pending_permissions: vec![],
            pending_questions: questions,
            resolved_prompts: vec![],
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
        update_tx.unbounded_send((0, UiUpdate::Snapshot(snapshot_with_questions("s1", vec![question])))).unwrap();
        cx.run_until_parked();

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

        update_tx.unbounded_send((0, UiUpdate::Snapshot(snapshot_with_questions("s1", vec![])))).unwrap();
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
            assert!(form.read(cx).error.is_some());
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
            assert_eq!(form.read(cx).error.as_deref(), Some("offline"));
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
                UiUpdate::Snapshot(snapshot_with_questions("s1", vec![make_question("q3", &["Yes", "No"], false)])),
            ))
            .unwrap();
        cx.run_until_parked();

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
        update_tx.unbounded_send((0, UiUpdate::Snapshot(snap))).unwrap();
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
        update_tx.unbounded_send((0, UiUpdate::Snapshot(snapshot_with_questions("s2", vec![])))).unwrap();
        cx.run_until_parked();

        cx.update(|_, cx| assert!(app.read(cx).question.is_none()));
    }
}
