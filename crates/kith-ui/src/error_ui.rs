//! Unified error toast notifications and copyable inline error surfaces.
//!
//! Error toasts stay open at the top-center until dismissed and always expose a copy action.
//! Success and info toasts auto-dismiss after [`TOAST_SUCCESS_DURATION`].

use super::i18n::t;
use super::tooltip::clipboard_caption_tooltip;
use crate::theme::{KithTextStyle as _, tokens};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, Theme, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::atomic::{AtomicUsize, Ordering};

struct KithToast;
struct KithErrorToast;

static NEXT_TOAST_ID: AtomicUsize = AtomicUsize::new(1);

pub(super) const TOAST_SUCCESS_DURATION: std::time::Duration = std::time::Duration::from_millis(2500);

/// Deterministic FNV-1a key so identical error toasts replace each other instead of stacking.
pub(super) fn error_toast_key(title: Option<&str>, message: &str) -> usize {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in title.unwrap_or_default().bytes().chain([0]).chain(message.bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash as usize
}

fn format_copy_payload(title: Option<&SharedString>, message: &SharedString) -> SharedString {
    match title {
        Some(title) if !title.trim().is_empty() => format!("{title}\n{message}").into(),
        _ => message.clone(),
    }
}

fn push_auto_toast(
    mut notification: Notification,
    title: Option<SharedString>,
    duration: std::time::Duration,
    window: &mut Window,
    cx: &mut App,
) {
    let id = NEXT_TOAST_ID.fetch_add(1, Ordering::Relaxed);
    if let Some(title) = title {
        notification = notification.title(title);
    }
    window.push_notification(notification.id1::<KithToast>(id), cx);
    window
        .spawn(cx, async move |cx| {
            cx.background_executor().timer(duration).await;
            let _ = cx.update(|window, cx| {
                window.remove_notification1::<KithToast>(id, cx);
            });
        })
        .detach();
}

/// Show a top-center success toast that auto-dismisses after [`TOAST_SUCCESS_DURATION`].
pub(super) fn push_success_toast(
    message: impl Into<SharedString>,
    title: Option<SharedString>,
    window: &mut Window,
    cx: &mut App,
) {
    push_auto_toast(Notification::success(message), title, TOAST_SUCCESS_DURATION, window, cx);
}

/// Show a top-center informational toast that auto-dismisses after [`TOAST_SUCCESS_DURATION`].
#[cfg(any(target_os = "macos", test))]
pub(super) fn push_info_toast(
    message: impl Into<SharedString>,
    title: Option<SharedString>,
    window: &mut Window,
    cx: &mut App,
) {
    push_auto_toast(Notification::info(message), title, TOAST_SUCCESS_DURATION, window, cx);
}

/// Show a persistent top-center error toast with visible copy and close buttons.
///
/// Empty or whitespace-only messages are ignored. Identical title/message pairs share a key so
/// repeated failures replace the existing toast rather than stacking duplicates.
pub(super) fn push_error_toast(
    message: impl Into<SharedString>,
    title: Option<SharedString>,
    window: &mut Window,
    cx: &mut App,
) {
    let message = message.into();
    if message.trim().is_empty() {
        return;
    }
    let title = title.filter(|text| !text.trim().is_empty());
    let key = error_toast_key(title.as_deref(), message.as_ref());
    let copy_payload = format_copy_payload(title.as_ref(), &message);
    let border = cx.theme().danger.opacity(0.35);
    let notification = Notification::new()
        .with_type(NotificationType::Error)
        .autohide(false)
        .id1::<KithErrorToast>(key)
        .border_color(border)
        .content(move |_, _window, cx| {
            let theme = cx.theme().clone();
            v_flex()
                .id(("kith-error-toast", key))
                .test_support()
                .w_full()
                .min_w_0()
                .gap(px(tokens::SPACE_1_5))
                .when_some(title.clone(), |col, title| {
                    col.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .pr(px(tokens::SPACE_5))
                            .text_ui_medium()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .whitespace_normal()
                            .child(title),
                    )
                })
                .child(
                    div()
                        .id(("error-toast-body", key))
                        .w_full()
                        .min_w_0()
                        .max_h(px(tokens::ERROR_TOAST_MAX_HEIGHT))
                        .overflow_y_scroll()
                        .pr(px(tokens::SPACE_5))
                        .text_ui_small()
                        .text_color(theme.foreground)
                        .whitespace_normal()
                        .child(message.clone()),
                )
                .child(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .items_center()
                        .gap(px(tokens::SPACE_1))
                        .pt(px(tokens::SPACE_1))
                        .child(
                            Clipboard::new(("error-toast-copy", key))
                                .xsmall()
                                .label(t("menu-copy"))
                                .accessibility_label(t("error-copy"))
                                .value(copy_payload.clone()),
                        )
                        .child(
                            Button::new(("error-toast-close", key))
                                .ghost()
                                .xsmall()
                                .label(t("settings-close"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.dismiss(window, cx);
                                })),
                        ),
                )
                .into_any_element()
        });
    window.push_notification(notification, cx);
}

/// Convenience wrapper for an untitled persistent error toast.
pub(super) fn push_error(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    push_error_toast(message, None, window, cx);
}

/// Convenience wrapper for a titled persistent error toast.
pub(super) fn push_titled_error(
    title: impl Into<SharedString>,
    message: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) {
    push_error_toast(message, Some(title.into()), window, cx);
}

/// Copyable card for persistent contextual errors (conversation notices, link failures, remote access).
pub(super) fn error_card(
    id: impl Into<SharedString>,
    title: Option<SharedString>,
    message: SharedString,
    theme: &Theme,
    extra_action: Option<AnyElement>,
) -> AnyElement {
    let id_str: SharedString = id.into();
    let title = title.filter(|text| !text.trim().is_empty());
    let copy_payload = format_copy_payload(title.as_ref(), &message);
    let bg = theme.danger.opacity(if theme.is_dark() { 0.12 } else { 0.06 });
    let copy_btn = clipboard_caption_tooltip(
        Clipboard::new(SharedString::from(format!("{id_str}-copy"))).xsmall().value(copy_payload),
        SharedString::from(format!("{id_str}-copy-tip")),
        t("error-copy"),
    );
    h_flex()
        .id(id_str)
        .test_support()
        .w_full()
        .min_w_0()
        .items_start()
        .gap(px(tokens::SPACE_2))
        .px(px(tokens::SPACE_3))
        .py(px(tokens::SPACE_2))
        .rounded(px(tokens::CARD_RADIUS))
        .border_1()
        .border_color(theme.danger.opacity(0.32))
        .bg(bg)
        .child(
            Icon::new(IconName::CircleX)
                .flex_none()
                .mt(px(2.))
                .size(px(tokens::ICON_SIZE_SMALL))
                .text_color(theme.danger),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(tokens::SPACE_0_5))
                .when_some(title, |col, title| {
                    col.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_ui_small()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.danger)
                            .whitespace_normal()
                            .child(title),
                    )
                })
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_ui_small()
                        .text_color(theme.danger)
                        .whitespace_normal()
                        .child(message),
                ),
        )
        .child(
            h_flex()
                .flex_none()
                .items_center()
                .gap(px(tokens::SPACE_1))
                .when_some(extra_action, |row, action| row.child(action))
                .child(copy_btn),
        )
        .into_any_element()
}

/// Compact copyable error strip for tight rows (plugins, MCP servers, services, previews, drawer).
pub(super) fn error_inline_note(id: impl Into<SharedString>, message: SharedString, theme: &Theme) -> AnyElement {
    let id_str: SharedString = id.into();
    let bg = theme.danger.opacity(if theme.is_dark() { 0.10 } else { 0.05 });
    let copy_btn = clipboard_caption_tooltip(
        Clipboard::new(SharedString::from(format!("{id_str}-copy"))).xsmall().value(message.clone()),
        SharedString::from(format!("{id_str}-copy-tip")),
        t("error-copy"),
    );
    h_flex()
        .id(id_str)
        .test_support()
        .w_full()
        .min_w_0()
        .items_start()
        .gap(px(tokens::SPACE_2))
        .px(px(tokens::SPACE_2))
        .py(px(tokens::SPACE_1_5))
        .rounded(px(tokens::CONTROL_RADIUS))
        .border_1()
        .border_color(theme.danger.opacity(0.28))
        .bg(bg)
        .child(div().flex_1().min_w_0().text_caption().text_color(theme.danger).whitespace_normal().child(message))
        .child(div().flex_none().child(copy_btn))
        .into_any_element()
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::{TOAST_SUCCESS_DURATION, error_toast_key, push_error, push_success_toast, push_titled_error};
    use crate::app::AppView;
    use crate::live::{UiCmd, UiUpdate};
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::Entity;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, TestAppContext};
    use kith_client::SessionSnapshot;
    use kith_protocol::event::{AgentEvent, EventEnvelope};
    use kith_protocol::ids::SessionId;
    use std::time::Duration;

    struct TestApp<'a> {
        app: Entity<AppView>,
        _update_tx: futures::channel::mpsc::UnboundedSender<(u64, UiUpdate)>,
        _cmd_rx: futures::channel::mpsc::UnboundedReceiver<UiCmd>,
        visual: &'a mut gpui::VisualTestContext,
    }

    fn open_test_app(cx: &mut TestAppContext) -> TestApp<'_> {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
        });
        let (cmd_tx, cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, visual) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let Some(app) = app else { panic!("AppView was not constructed") };
        TestApp { app, _update_tx: update_tx, _cmd_rx: cmd_rx, visual }
    }

    fn snapshot(id: &str) -> SessionSnapshot {
        SessionSnapshot {
            id: SessionId::new(id),
            project_id: None,
            title: Some("Error test".into()),
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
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

    #[gpui::test]
    fn error_toast_persists_while_success_toast_autohides(cx: &mut TestAppContext) {
        let test = open_test_app(cx);
        test.visual.update(|window, cx| {
            window.activate_window();
            push_error("Persistent failure", window, cx);
            push_success_toast("Saved", None, window, cx);
            window.render_frame(cx);
            assert_eq!(window.notifications(cx).len(), 2);
        });
        test.visual.background_executor.advance_clock(TOAST_SUCCESS_DURATION + Duration::from_secs(1));
        test.visual.run_until_parked();
        test.visual.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.notifications(cx).len(), 1);
        });
        test.visual.background_executor.advance_clock(Duration::from_secs(10));
        test.visual.run_until_parked();
        test.visual.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.notifications(cx).len(), 1);
        });
    }

    #[gpui::test]
    fn error_toast_copy_and_close_buttons_work(cx: &mut TestAppContext) {
        let test = open_test_app(cx);
        let key = error_toast_key(Some("Request failed"), "HTTP 502 Bad Gateway");
        test.visual.update(|window, cx| {
            window.activate_window();
            push_titled_error("Request failed", "HTTP 502 Bad Gateway", window, cx);
            window.render_frame(cx);
            assert_eq!(window.notifications(cx).len(), 1);
            window.click(("error-toast-copy", key), cx);
            window.render_frame(cx);
            let copied = cx.read_from_clipboard().and_then(|item| item.text());
            assert_eq!(copied.as_deref(), Some("Request failed\nHTTP 502 Bad Gateway"));
            window.click(("error-toast-close", key), cx);
        });
        test.visual.background_executor.advance_clock(Duration::from_secs(1));
        test.visual.run_until_parked();
        test.visual.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.notifications(cx).is_empty());
        });
    }

    #[gpui::test]
    fn identical_errors_deduplicate_and_distinct_errors_stack(cx: &mut TestAppContext) {
        let test = open_test_app(cx);
        test.visual.update(|window, cx| {
            window.activate_window();
            push_error("same failure", window, cx);
            push_error("same failure", window, cx);
            push_error("   ", window, cx);
            window.render_frame(cx);
            assert_eq!(window.notifications(cx).len(), 1);
            push_error("other failure", window, cx);
            window.render_frame(cx);
            assert_eq!(window.notifications(cx).len(), 2);
        });
    }

    #[gpui::test]
    fn agent_error_shows_toast_and_copyable_conversation_card(cx: &mut TestAppContext) {
        let test = open_test_app(cx);
        let app = test.app;
        test.visual.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.apply_update(0, UiUpdate::Snapshot(Box::new(snapshot("s-err"))), window, cx);
                view.apply_update(
                    0,
                    UiUpdate::Event(EventEnvelope {
                        session_id: SessionId::new("s-err"),
                        seq: 1,
                        ts: 0,
                        event: AgentEvent::Error { message: "rate limit exceeded".into() },
                    }),
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            assert_eq!(window.notifications(cx).len(), 1);
            assert!(window.try_find("conversation-notice").is_some());
            window.click("conversation-notice-copy", cx);
            let copied = cx.read_from_clipboard().and_then(|item| item.text());
            assert_eq!(copied.as_deref(), Some("rate limit exceeded"));
        });
    }
}
