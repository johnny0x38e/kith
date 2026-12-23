//! Desktop system notifications for finished turns and pending approvals (K-154).

use super::app::AppView;
use super::i18n::{t, t_args};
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

fn session_tag(id: &SessionId) -> String {
    format!("kith-session-{}", id.as_str())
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

impl AppView {
    fn show_notification(
        &self,
        title: String,
        body: SharedString,
        tag: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.ui_prefs.notifications || window.is_window_active() {
            return;
        }
        cx.show_system_notification(SystemNotification {
            tag: tag.into(),
            title: title.into(),
            body,
            actions: Vec::new(),
        });
    }

    pub(super) fn notify_event(&self, env: &EventEnvelope, window: &Window, cx: &mut Context<Self>) {
        let body = match &env.event {
            AgentEvent::TurnFinished { reason } => stop_body(*reason),
            AgentEvent::PermissionRequested { request } => approval_body(&request.summary),
            _ => return,
        };
        let title = self
            .current_session()
            .map(|session| title_or_app(session.title.as_deref()))
            .unwrap_or_else(|| title_or_app(None));
        self.show_notification(title, body, session_tag(&env.session_id), window, cx);
    }

    /// Sessions other than the open one have no event stream; notify from their
    /// status transitions in the periodic session list refresh.
    pub(super) fn notify_status_changes(&self, rows: &[SessionSummary], window: &Window, cx: &mut Context<Self>) {
        if !self.ui_prefs.notifications || window.is_window_active() {
            return;
        }
        for row in rows {
            if self.current.as_ref() == Some(&row.id) {
                continue;
            }
            let Some(previous) = self.session_status(&row.id) else { continue };
            let body = match (previous, row.status.as_str()) {
                (_, "waiting_permission") if previous != "waiting_permission" => t("notification-approval-fallback"),
                ("running", "idle") => t("notification-turn-finished"),
                ("running", "error") => t("notification-turn-error"),
                ("running", "interrupted") => t("notification-turn-stopped"),
                _ => continue,
            };
            self.show_notification(title_or_app(row.title.as_deref()), body, session_tag(&row.id), window, cx);
        }
    }

    /// Background services have no open session stream; notify from their summary list updates.
    #[cfg(feature = "gpui")]
    pub(super) fn notify_service_status_changes(
        &self,
        service: &str,
        rows: &[SessionSummary],
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.ui_prefs.notifications || window.is_window_active() {
            return;
        }
        let previous = self.service_views.get(service).map(|view| view.sessions.as_slice()).unwrap_or(&[]);
        let service_label = self.service_label(service);
        for row in rows {
            let Some(before) =
                previous.iter().find(|session| session.id == row.id).map(|session| session.status.as_str())
            else {
                continue;
            };
            let body = match (before, row.status.as_str()) {
                (_, "waiting_permission") if before != "waiting_permission" => t("notification-approval-fallback"),
                ("running", "idle") => t("notification-turn-finished"),
                ("running", "error") => t("notification-turn-error"),
                ("running", "interrupted") => t("notification-turn-stopped"),
                _ => continue,
            };
            let title = format!("{service_label} · {}", title_or_app(row.title.as_deref()));
            let tag = format!("kith-service-{service}-{}", row.id.as_str());
            self.show_notification(title, body, tag, window, cx);
        }
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;
    use crate::live::{UiCmd, UiUpdate};
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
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
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: status.into(),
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
        }
    }

    fn event(session: &str, seq: u64, event: AgentEvent) -> EventEnvelope {
        EventEnvelope { session_id: SessionId::new(session), seq, ts: 0, event }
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

        app.update(cx, |view, cx| {
            view.ui_prefs.notifications = false;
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
}
