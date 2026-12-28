//! Desktop notifications for finished turns and requests that need input (K-154).

use super::app::AppView;
use super::i18n::{t, t_args};
use super::ui_prefs::TurnFinishNotify;
use gpui_kit::{App, Context, SharedString, SystemNotification, Window};
use kith_client::SessionSummary;
use kith_i18n::FluentValue;
use kith_protocol::event::{AgentEvent, EventEnvelope, StopReason};
use kith_protocol::ids::SessionId;

/// Matches the bundle identifier in `packaging/macos/Info.plist` and the Windows
/// AppUserModelID set before opening windows.
pub(super) const APP_ID: &str = "com.github.johnny0x38e.kith";

pub(super) fn init(cx: &mut App) {
    cx.set_app_identity(APP_ID, "Kith");
}

/// Register the system-notification click handler for a view. Called from
/// `AppView::init_view` on the first window; later registrations replace it,
/// which is harmless because the handler only needs the newest weak view.
pub(super) fn register_click_handler(
    view: gpui_kit::WeakEntity<AppView>,
    handle: gpui_kit::AnyWindowHandle,
    cx: &mut App,
) {
    cx.on_system_notification_response(move |response, cx| {
        let known: Vec<String> = view
            .upgrade()
            .map(|app| app.read(cx).services.iter().map(|service| service.id.clone()).collect())
            .unwrap_or_default();
        let Some((service, session)) = parse_notification_tag(response.tag.as_ref(), &known) else {
            return;
        };
        let view = view.clone();
        cx.defer(move |cx| {
            // Prefer the active window: the one registered at startup may have
            // been closed since, and clicking a notification should open the
            // session in whatever window is currently in front.
            let target = cx.active_window().filter(|active| *active == handle).unwrap_or(handle);
            let _ = target.update(cx, |_, window, cx| {
                window.activate_window();
                let service_id = if service.is_empty() { None } else { Some(service) };
                let _ = view.update(cx, |this, cx| {
                    this.open_session_on_service(service_id, session, window, cx);
                });
            });
        });
    });
}

fn session_tag(id: &SessionId) -> String {
    format!("kith-session-{}", id.as_str())
}

/// What a desktop notification is about. Completion timing is governed by the
/// three-way `TurnFinishNotify` setting; approval/question have their own switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NotifyKind {
    TurnFinished,
    Approval,
    Question,
}

/// Separator between service id and session id in a notification tag. UUID
/// session ids contain `-`, so `-` cannot delimit the two parts.
const TAG_SEPARATOR: &str = "::";

fn notification_tag(service: &str, session: &SessionId) -> String {
    if service.is_empty() { session_tag(session) } else { format!("kith-service-{service}{TAG_SEPARATOR}{session}") }
}

/// Inverse of `notification_tag`: `(service, session)` for a clicked tag.
/// Legacy tags used `-` between the two parts; with UUID session ids that is
/// ambiguous, so they are accepted only when the prefix matches a known
/// service id, otherwise ignored rather than misreported.
fn parse_notification_tag(tag: &str, known_services: &[String]) -> Option<(String, SessionId)> {
    if let Some(rest) = tag.strip_prefix("kith-service-") {
        if let Some((service, session)) = rest.split_once(TAG_SEPARATOR) {
            if service.is_empty() || session.is_empty() {
                return None;
            }
            return Some((service.to_owned(), SessionId::new(session)));
        }
        // Legacy format: only accept a prefix that names a known service.
        for service in known_services {
            let prefix = format!("{service}-");
            if let Some(session) = rest.strip_prefix(&prefix)
                && !session.is_empty()
            {
                return Some((service.clone(), SessionId::new(session)));
            }
        }
        return None;
    }
    let session = tag.strip_prefix("kith-session-")?;
    if session.is_empty() {
        return None;
    }
    Some((String::new(), SessionId::new(session)))
}

fn title_or_app(title: Option<&str>) -> String {
    title
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| t("app-name").to_string())
}

fn stop_body(reason: StopReason) -> SharedString {
    match reason {
        StopReason::EndTurn => t("notification-turn-finished"),
        StopReason::Error => t("notification-turn-error"),
        StopReason::Interrupted => t("notification-turn-stopped"),
        StopReason::MaxSteps | StopReason::MaxTokens | StopReason::BudgetExceeded | StopReason::Denied => {
            t("notification-turn-ended")
        }
    }
}

fn approval_body(summary: &str) -> SharedString {
    let summary = summary.trim();
    if summary.is_empty() {
        t("notification-approval-fallback")
    } else {
        t_args("notification-approval", &[("summary", FluentValue::from(summary))])
    }
}

fn status_notify(previous: &SessionSummary, row: &SessionSummary) -> Option<(NotifyKind, SharedString)> {
    if row.needs_attention() && !previous.needs_attention() {
        return Some(if row.status == "waiting_permission" {
            (NotifyKind::Approval, t("notification-approval-fallback"))
        } else {
            (NotifyKind::Question, t("notification-attention"))
        });
    }
    match (previous.status.as_str(), row.status.as_str()) {
        ("running" | "waiting_permission", "idle") => Some((NotifyKind::TurnFinished, t("notification-turn-finished"))),
        ("running" | "waiting_permission", "error") => Some((NotifyKind::TurnFinished, t("notification-turn-error"))),
        ("running" | "waiting_permission", "interrupted") => {
            Some((NotifyKind::TurnFinished, t("notification-turn-stopped")))
        }
        _ => None,
    }
}

/// One desktop notification to post: which session, what kind, and its text.
struct SessionNotice<'a> {
    session: &'a SessionId,
    title: Option<&'a str>,
    kind: NotifyKind,
    body: SharedString,
}

impl AppView {
    fn notify_session(&self, service: &str, notice: SessionNotice<'_>, window: &mut Window, cx: &mut Context<Self>) {
        let SessionNotice { session, title, kind, body } = notice;
        // The window being active counts as focused, whatever session is shown.
        let focused = window.is_window_active();
        let allowed = match kind {
            NotifyKind::TurnFinished => match self.ui_prefs.turn_finish_notify {
                TurnFinishNotify::Never => false,
                TurnFinishNotify::UnfocusedOnly => !focused,
                TurnFinishNotify::Always => true,
            },
            NotifyKind::Approval => self.ui_prefs.notify_approval,
            NotifyKind::Question => self.ui_prefs.notify_question,
        };
        if !allowed {
            return;
        }
        // Never notify for the session already on screen while focused.
        let shown = super::live::service_key(&self.server) == service;
        if focused && shown && self.current.as_ref() == Some(session) {
            return;
        }
        let title = title_or_app(title);
        let title =
            if shown && service.is_empty() { title } else { format!("{} · {title}", self.service_label(service)) };
        cx.show_system_notification(SystemNotification {
            tag: notification_tag(service, session).into(),
            title: title.into(),
            body,
            actions: Vec::new(),
        });
    }

    pub(super) fn notify_event(&self, env: &EventEnvelope, window: &mut Window, cx: &mut Context<Self>) {
        let (kind, body) = match &env.event {
            AgentEvent::TurnFinished { reason } => (NotifyKind::TurnFinished, stop_body(*reason)),
            AgentEvent::PermissionRequested { request } => (NotifyKind::Approval, approval_body(&request.summary)),
            AgentEvent::UserQuestionAsked { .. } | AgentEvent::MemoryProposalAsked { .. } => {
                (NotifyKind::Question, t("notification-attention"))
            }
            _ => return,
        };
        // The event belongs to the shown service's stream; prefer that
        // session's own title, falling back to the currently open one.
        let title = self
            .sessions
            .iter()
            .find(|row| row.id == env.session_id)
            .and_then(|row| row.title.as_deref())
            .or_else(|| self.current_session().and_then(|session| session.title.as_deref()));
        let service = super::live::service_key(&self.server);
        self.notify_session(&service, SessionNotice { session: &env.session_id, title, kind, body }, window, cx);
    }

    /// Notify from list transitions when a summary stream is unavailable.
    pub(super) fn notify_status_changes(&self, rows: &[SessionSummary], window: &mut Window, cx: &mut Context<Self>) {
        let service = super::live::service_key(&self.server);
        for row in rows {
            if self.current.as_ref() == Some(&row.id) {
                continue;
            }
            let Some(previous) = self.sessions.iter().find(|session| session.id == row.id) else { continue };
            if let Some((kind, body)) = status_notify(previous, row) {
                self.notify_session(
                    &service,
                    SessionNotice { session: &row.id, title: row.title.as_deref(), kind, body },
                    window,
                    cx,
                );
            }
        }
    }

    /// Background services have no open session stream; notify from their summary list updates.
    #[cfg(feature = "gpui")]
    pub(super) fn notify_service_status_changes(
        &self,
        service: &str,
        rows: &[SessionSummary],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = self.service_views.get(service).map(|view| view.sessions.as_slice()).unwrap_or(&[]);
        for row in rows {
            let Some(before) = previous.iter().find(|session| session.id == row.id) else { continue };
            let Some((kind, body)) = status_notify(before, row) else { continue };
            self.notify_session(
                service,
                SessionNotice { session: &row.id, title: row.title.as_deref(), kind, body },
                window,
                cx,
            );
        }
    }

    pub(super) fn notify_summary_change(
        &self,
        service: &str,
        session: &SessionId,
        kind: kith_client::SummaryChangeKind,
        stop_reason: Option<StopReason>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use kith_client::SummaryChangeKind;
        let shown = super::live::service_key(&self.server) == service;
        if shown && self.current.as_ref() == Some(session) {
            return;
        }
        let (notify_kind, body) = match kind {
            SummaryChangeKind::Approval => (NotifyKind::Approval, t("notification-attention")),
            SummaryChangeKind::TurnFinished => {
                (NotifyKind::TurnFinished, stop_reason.map_or_else(|| t("notification-turn-ended"), stop_body))
            }
            _ => return,
        };
        let rows = if shown {
            self.sessions.as_slice()
        } else {
            self.service_views.get(service).map(|view| view.sessions.as_slice()).unwrap_or(&[])
        };
        let title = rows.iter().find(|row| &row.id == session).and_then(|row| row.title.as_deref());
        self.notify_session(service, SessionNotice { session, title, kind: notify_kind, body }, window, cx);
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;
    use crate::live::{UiCmd, UiUpdate};
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::{AppContext as _, TestAppContext};
    use kith_client::{SessionSnapshot, SessionSummary};
    use kith_protocol::event::EventEnvelope;
    use kith_protocol::ids::{PermissionRequestId, ProjectId, ToolCallId};
    use kith_protocol::permission::{PermissionRequest, Risk};

    fn summary(id: &str, title: &str, status: &str) -> SessionSummary {
        SessionSummary {
            id: SessionId::new(id),
            project_id: Some(ProjectId::new("p-notify")),
            title: Some(title.into()),
            title_generating: false,
            archived_at: None,
            pinned_at: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: status.into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        }
    }

    fn snapshot(id: &str, title: &str, status: &str) -> SessionSnapshot {
        SessionSnapshot {
            id: SessionId::new(id),
            project_id: Some(ProjectId::new("p-notify")),
            title: Some(title.into()),
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: status.into(),
            leaf_entry_id: None,
            last_event_seq: 0,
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
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        }
    }

    fn event(session: &str, seq: u64, event: AgentEvent) -> EventEnvelope {
        EventEnvelope { session_id: SessionId::new(session), seq, ts: 0, event }
    }

    #[test]
    fn parses_notification_tags_with_uuid_session_ids() {
        let session = "019a2b3c-4d5e-7f80-9abc-def012345678";
        let known = vec!["s1".to_owned(), "home".to_owned()];

        assert_eq!(
            parse_notification_tag(&notification_tag("", &SessionId::new(session)), &known),
            Some((String::new(), SessionId::new(session),))
        );
        assert_eq!(
            parse_notification_tag(&notification_tag("s1", &SessionId::new(session)), &known),
            Some(("s1".to_owned(), SessionId::new(session),))
        );

        // Legacy tag with a known service prefix still resolves.
        let legacy = format!("kith-service-home-{session}");
        assert_eq!(parse_notification_tag(&legacy, &known), Some(("home".to_owned(), SessionId::new(session))));

        // Legacy tag whose prefix is not a known service is ignored, not misparsed.
        assert_eq!(parse_notification_tag(&format!("kith-service-s1-{session}"), &[]), None);
    }

    #[gpui::test]
    fn notifications_are_sent_when_unfocused_and_can_be_disabled(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (cmd_tx, _commands) = unbounded::<UiCmd>();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        cx.update(|window, cx| {
            window.activate_window();
            crate::notifications::init(cx);
        });
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![summary("s-notify", "Long task", "running")]))).unwrap();
        update_tx
            .unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot("s-notify", "Long task", "running")))))
            .unwrap();
        cx.run_until_parked();

        // Focused window: the default (unfocused-only) completion timing stays
        // silent for the session already on screen.
        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(event("s-notify", 1, AgentEvent::TurnFinished { reason: StopReason::EndTurn })),
            ))
            .unwrap();
        cx.run_until_parked();
        assert!(cx.shown_system_notifications().is_empty());

        cx.deactivate_window();
        let request = PermissionRequest {
            id: PermissionRequestId::new("perm-1"),
            session_id: SessionId::new("s-notify"),
            tool_call_id: ToolCallId::new("call-1"),
            tool: "shell".into(),
            action: "shell.exec".into(),
            resource: "cargo test".into(),
            risk: Risk::Exec,
            protected: false,
            summary: "Run cargo test".into(),
            subagent: None,
        };
        update_tx
            .unbounded_send((0, UiUpdate::Event(event("s-notify", 2, AgentEvent::PermissionRequested { request }))))
            .unwrap();
        cx.run_until_parked();
        let shown = cx.shown_system_notifications();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].title.as_ref(), "Long task");
        assert_eq!(shown[0].tag.as_ref(), "kith-session-s-notify");
        assert_eq!(shown[0].body, t_args("notification-approval", &[("summary", FluentValue::from("Run cargo test"))]));

        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(event("s-notify", 3, AgentEvent::TurnFinished { reason: StopReason::EndTurn })),
            ))
            .unwrap();
        cx.run_until_parked();
        let shown = cx.shown_system_notifications();
        assert_eq!(shown.len(), 2);
        assert_eq!(shown[1].body, t("notification-turn-finished"));
        let delivered = cx.delivered_system_notifications();
        assert_eq!(delivered.len(), 1);
        assert_eq!(delivered[0].tag.as_ref(), "kith-session-s-notify");

        // Completion timing "Never" silences turn-finished notifications.
        app.update(cx, |view, cx| {
            view.ui_prefs.turn_finish_notify = crate::ui_prefs::TurnFinishNotify::Never;
            cx.notify();
        });
        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(event("s-notify", 4, AgentEvent::TurnFinished { reason: StopReason::Error })),
            ))
            .unwrap();
        cx.run_until_parked();
        assert_eq!(cx.shown_system_notifications().len(), 2);

        // Approval switch off silences permission notifications but not completions.
        app.update(cx, |view, cx| {
            view.ui_prefs.turn_finish_notify = crate::ui_prefs::TurnFinishNotify::Always;
            view.ui_prefs.notify_approval = false;
            cx.notify();
        });
        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(event(
                    "s-notify",
                    5,
                    AgentEvent::PermissionRequested {
                        request: PermissionRequest {
                            id: PermissionRequestId::new("perm-2"),
                            session_id: SessionId::new("s-notify"),
                            tool_call_id: ToolCallId::new("call-2"),
                            tool: "shell".into(),
                            action: "shell.exec".into(),
                            resource: "cargo test".into(),
                            risk: Risk::Exec,
                            protected: false,
                            summary: "Run cargo test again".into(),
                            subagent: None,
                        },
                    },
                )),
            ))
            .unwrap();
        cx.run_until_parked();
        assert_eq!(cx.shown_system_notifications().len(), 2, "approval switch off must stay silent");
    }

    #[gpui::test]
    fn background_session_status_changes_notify_once(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (cmd_tx, _commands) = unbounded::<UiCmd>();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let _app = app.unwrap();
        cx.update(|window, cx| {
            window.activate_window();
            crate::notifications::init(cx);
        });
        cx.deactivate_window();
        update_tx
            .unbounded_send((
                0,
                UiUpdate::Sessions(vec![
                    summary("s-current", "Current", "running"),
                    summary("s-bg", "Background", "running"),
                ]),
            ))
            .unwrap();
        update_tx
            .unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot("s-current", "Current", "running")))))
            .unwrap();
        cx.run_until_parked();
        assert!(cx.shown_system_notifications().is_empty());

        update_tx
            .unbounded_send((
                0,
                UiUpdate::Sessions(vec![
                    summary("s-current", "Current", "running"),
                    summary("s-bg", "Background", "idle"),
                ]),
            ))
            .unwrap();
        cx.run_until_parked();
        let shown = cx.shown_system_notifications();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].title.as_ref(), "Background");
        assert_eq!(shown[0].body, t("notification-turn-finished"));

        update_tx
            .unbounded_send((
                0,
                UiUpdate::Sessions(vec![
                    summary("s-current", "Current", "running"),
                    summary("s-bg", "Background", "idle"),
                ]),
            ))
            .unwrap();
        cx.run_until_parked();
        assert_eq!(cx.shown_system_notifications().len(), 1);

        update_tx
            .unbounded_send((
                0,
                UiUpdate::Sessions(vec![
                    summary("s-current", "Current", "running"),
                    summary("s-bg", "Background", "waiting_permission"),
                ]),
            ))
            .unwrap();
        cx.run_until_parked();
        let shown = cx.shown_system_notifications();
        assert_eq!(shown.len(), 2);
        assert_eq!(shown[1].body, t("notification-approval-fallback"));
    }

    #[gpui::test]
    fn other_remote_service_notifies_via_system_notification_while_window_is_active(cx: &mut TestAppContext) {
        use crate::connection::SavedService;
        use kith_client::SummaryChangeKind;

        cx.update(gpui_kit::init);
        let (cmd_tx, _commands) = unbounded::<UiCmd>();
        let (_updates, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        cx.update(|window, cx| {
            window.activate_window();
            crate::notifications::init(cx);
            app.update(cx, |view, cx| {
                let first = SavedService::for_test("first", "First", "https://first.test");
                let second = SavedService::for_test("second", "Second", "https://second.test");
                view.server = first.server();
                view.services = vec![first, second];
                // A different id than the remote session: the foreground shortcut in
                // notify_session must not suppress the remote notification.
                view.current = Some(SessionId::new("local-session-id"));
                view.ui_prefs.turn_finish_notify = crate::ui_prefs::TurnFinishNotify::Always;

                let mut apply = |update: UiUpdate| {
                    view.apply_update(0, UiUpdate::FromService("second".into(), Box::new(update)), window, cx);
                };
                apply(UiUpdate::SummaryAvailable(true));
                let row = summary("same-session-id", "Remote task", "running");
                apply(UiUpdate::Sessions(vec![row.clone()]));
                apply(UiUpdate::SummaryChange {
                    session: row.id.clone(),
                    kind: SummaryChangeKind::Approval,
                    stop_reason: None,
                });
                apply(UiUpdate::Sessions(vec![SessionSummary { pending_attention: true, ..row.clone() }]));
                assert_eq!(view.other_service_alerts().len(), 1);
                // Remote approval goes to the system notification center even
                // while the window is active; no in-app toast is posted.
                assert!(window.notifications(cx).is_empty());

                view.apply_update(
                    0,
                    UiUpdate::FromService(
                        "second".into(),
                        Box::new(UiUpdate::SummaryChange {
                            session: row.id.clone(),
                            kind: SummaryChangeKind::TurnFinished,
                            stop_reason: Some(StopReason::EndTurn),
                        }),
                    ),
                    window,
                    cx,
                );
                view.apply_update(
                    0,
                    UiUpdate::FromService(
                        "second".into(),
                        Box::new(UiUpdate::Sessions(vec![SessionSummary { status: "idle".into(), ..row }])),
                    ),
                    window,
                    cx,
                );
                assert!(view.other_service_alerts().is_empty());
                assert!(window.notifications(cx).is_empty());
            });
        });
        let shown = cx.shown_system_notifications();
        assert_eq!(shown.len(), 2, "remote approval + completion must post system notifications: {shown:?}");
        assert!(shown.iter().all(|n| n.tag.as_ref().contains("second")), "tags must carry the service: {shown:?}");
    }
}
