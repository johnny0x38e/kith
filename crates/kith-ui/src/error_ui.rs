//! Unified error toast notifications and copyable inline error surfaces.
//!
//! Technical failures stay available for inspection. Short validation hints expire unless selected.

use super::i18n::t;
use super::tooltip::clipboard_caption_tooltip;
use crate::theme::{KithTextStyle as _, tokens};
use gpui_kit::base::{SelectableText, TestSupportExt as _, TextSelection};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::input::{Input, InputEvent, InputGroup, InputState};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, Theme, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};

struct KithToast;

/// Only display and copy the sanitized value. Never interpret diagnostics as markup.
pub(super) fn diagnostic(raw: &str) -> SharedString {
    static SECRETS: LazyLock<Result<regex::Regex, regex::Error>> = LazyLock::new(|| {
        regex::Regex::new(
            r#"(?ix)(?:https?://)[^/\s@]+@|(?:authorization|(?:set-)?cookie)\s*:\s*[^\r\n]+|(?:bearer|basic)\s+[\w.+/=-]+|(?:api[_-]?key|password|secret|token|signature|credential)["']?\s*[:=]\s*(?:"[^"\r\n]*"|'[^'\r\n]*'|[^&\s,;]+)|\bsk-[\w-]{8,}"#,
        )
    });
    let Ok(pattern) = &*SECRETS else { return "[redacted]".into() };
    pattern.replace_all(raw, "[redacted]").into_owned().into()
}

pub(super) fn selectable(id: &'static str, text: impl Into<SharedString>) -> AnyElement {
    use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};

    let text = text.into();
    div()
        .id(id)
        .min_w_0()
        .whitespace_normal()
        .child(SelectableText::new("run", text.clone()))
        .context_menu(move |menu, window, cx| {
            let selected = TextSelection::selected_text(window, cx);
            let value =
                if !selected.is_empty() && text.contains(selected.as_str()) { selected } else { text.to_string() };
            menu.item(PopupMenuItem::new(t("menu-copy")).on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
            }))
        })
        .into_any_element()
}

pub(super) fn field_message(id: &str, message: SharedString, theme: &Theme) -> AnyElement {
    h_flex()
        .id(SharedString::from(format!("{id}-error")))
        .test_support()
        .items_start()
        .gap(px(tokens::SPACE_1))
        .text_caption()
        .text_color(theme.danger)
        .child(Icon::new(IconName::CircleX).size(px(14.)).flex_none())
        .child(div().min_w_0().flex_1().whitespace_normal().child(selectable("reason", message)))
        .into_any_element()
}

#[derive(Default)]
pub(super) struct FieldErrors {
    issues: std::collections::HashMap<EntityId, (SharedString, Subscription)>,
}

impl FieldErrors {
    pub(super) fn report<T: Focusable + EventEmitter<InputEvent> + 'static>(
        &mut self,
        field: &Entity<T>,
        message: SharedString,
        window: &mut Window,
        cx: &mut Context<super::app::AppView>,
    ) {
        let id = field.entity_id();
        let on_edit = cx.subscribe(field, move |view, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(page) = &mut view.settings
            {
                page.errors.issues.remove(&id);
                cx.notify();
            }
        });
        self.issues.insert(id, (message, on_edit));
        field.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn note<T: 'static>(&self, field: &Entity<T>, theme: &Theme) -> Option<AnyElement> {
        let (message, _) = self.issues.get(&field.entity_id())?;
        Some(field_message(&format!("field-{:?}", field.entity_id()), message.clone(), theme))
    }

    pub(super) fn input(&self, field: &Entity<InputState>, input: Input, theme: &Theme) -> AnyElement {
        let Some((message, _)) = self.issues.get(&field.entity_id()) else {
            return crate::focus::blur_on_outside_press(field, input).into_any_element();
        };
        let id = format!("field-{:?}", field.entity_id());
        v_flex()
            .min_w_0()
            .gap(px(tokens::SPACE_1))
            .child(crate::focus::blur_on_outside_press(
                field,
                InputGroup::new(SharedString::from(id.clone())).invalid(true).input(input),
            ))
            .child(field_message(&id, message.clone(), theme))
            .into_any_element()
    }
}

#[derive(IntoElement)]
struct DiagnosticBody(SharedString);

impl RenderOnce for DiagnosticBody {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let text = self.0;
        let long = text.contains('\n') || text.chars().count() > 160;
        if !long {
            return div().whitespace_normal().child(selectable("message", text)).into_any_element();
        }
        let key = error_toast_key(None, &text);
        let state = window.use_keyed_state(("diagnostic", key), cx, |_, _| false);
        let expanded = *state.read(cx);
        let summary = text.lines().find(|s| !s.trim().is_empty()).unwrap_or_default();
        let mut preview: String = summary.chars().take(120).collect();
        if preview.len() < summary.len() {
            preview.push('…');
        }
        v_flex()
            .w_full()
            .min_w_0()
            .gap(px(tokens::SPACE_1))
            .child(selectable("summary", preview))
            .child(
                Button::new(("details", key))
                    .ghost()
                    .xsmall()
                    .label(t(if expanded { "error-hide-details" } else { "error-show-details" }))
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        state.update(cx, |open, _| *open = !*open);
                        window.refresh();
                    }),
            )
            .when(expanded, |col| {
                col.child(
                    div()
                        .id("diagnostic-scroll")
                        .test_support()
                        .max_h(px(tokens::ERROR_TOAST_MAX_HEIGHT))
                        .overflow_y_scroll()
                        .text_code(cx.theme())
                        .whitespace_normal()
                        .child(selectable("detail", text)),
                )
            })
            .into_any_element()
    }
}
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

/// Show a top-center error toast with visible copy and close buttons.
///
/// Empty or whitespace-only messages are ignored. Identical title/message pairs share a key so
/// repeated failures replace the existing toast rather than stacking duplicates.
fn push_error_toast(
    message: impl Into<SharedString>,
    title: Option<SharedString>,
    transient: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let message: SharedString = message.into();
    let message = diagnostic(&message);
    if message.trim().is_empty() {
        return;
    }
    let title = title.filter(|text| !text.trim().is_empty());
    let title = title.map(|text| diagnostic(&text));
    let key = error_toast_key(title.as_deref(), message.as_ref());
    let copy_payload = format_copy_payload(title.as_ref(), &message);
    let hover = Rc::new(Cell::new(false));
    let started = Rc::new(Cell::new(false));
    let simple = transient && !message.contains('\n') && message.chars().count() <= 100;
    let border = cx.theme().danger.opacity(0.24);
    let notification = Notification::new()
        .with_type(NotificationType::Error)
        .autohide(false)
        .id1::<KithErrorToast>(key)
        .border_color(border)
        .content(move |_, window, cx| {
            if simple && !started.replace(true) {
                let toast = cx.weak_entity();
                let paused = hover.clone();
                window
                    .spawn(cx, async move |cx| {
                        let mut ticks = 0;
                        loop {
                            cx.background_executor().timer(std::time::Duration::from_millis(250)).await;
                            let keep = cx.update(|window, cx| {
                                let Some(toast) = toast.upgrade() else { return false };
                                if TextSelection::has_selection(window, cx) {
                                    return false;
                                }
                                if !paused.get() {
                                    ticks += 1;
                                }
                                if ticks >= 24 {
                                    toast.update(cx, |note, cx| note.dismiss(window, cx));
                                    return false;
                                }
                                true
                            });
                            if !matches!(keep, Ok(true)) {
                                break;
                            }
                        }
                    })
                    .detach();
            }
            let hover = hover.clone();
            let theme = cx.theme().clone();
            v_flex()
                .id(("kith-error-toast", key))
                .test_support()
                .on_hover(move |over, _, _| hover.set(*over))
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
                            .child(selectable("title", title)),
                    )
                })
                .child(
                    div()
                        .id(("error-toast-body", key))
                        .w_full()
                        .min_w_0()
                        .pr(px(tokens::SPACE_5))
                        .text_ui_small()
                        .text_color(theme.foreground)
                        .whitespace_normal()
                        .child(DiagnosticBody(message.clone())),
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

pub(super) fn push_brief_error(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    push_error_toast(message, None, true, window, cx);
}

/// Convenience wrapper for an untitled persistent error toast.
pub(super) fn push_error(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    push_error_toast(message, None, false, window, cx);
}

/// Convenience wrapper for a titled persistent error toast.
pub(super) fn push_titled_error(
    title: impl Into<SharedString>,
    message: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) {
    push_error_toast(message, Some(title.into()), false, window, cx);
}

pub(super) fn request_hint(message: &str) -> Option<&'static str> {
    let message = message.to_ascii_lowercase();
    if message.contains("invalid_api_key") || message.contains("http 401") {
        Some("error-auth-hint")
    } else if message.contains("context_length_exceeded") {
        Some("error-context-hint")
    } else if message.contains("rate_limit_exceeded") || message.contains("http 429") {
        Some("error-limit-hint")
    } else if message.contains("request timed out") || message.contains("connection timed out") {
        Some("error-timeout-hint")
    } else {
        None
    }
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
    let message = diagnostic(&message);
    let title = title.map(|text| diagnostic(&text)).filter(|text| !text.trim().is_empty());
    let copy_payload = format_copy_payload(title.as_ref(), &message);
    let bg = theme.danger.opacity(if theme.is_dark() { 0.06 } else { 0.03 });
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
        .border_color(theme.danger.opacity(0.22))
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
                            .text_color(theme.foreground)
                            .whitespace_normal()
                            .child(selectable("title", title)),
                    )
                })
                .when_some(request_hint(&message), |col, hint| {
                    col.child(div().text_ui_small().text_color(theme.foreground).child(selectable("hint", t(hint))))
                })
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_ui_small()
                        .text_color(theme.foreground)
                        .whitespace_normal()
                        .child(DiagnosticBody(message)),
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
    let message = diagnostic(&message);
    let bg = theme.danger.opacity(if theme.is_dark() { 0.06 } else { 0.03 });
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
        .border_color(theme.danger.opacity(0.22))
        .bg(bg)
        .child(Icon::new(IconName::CircleX).size(px(14.)).text_color(theme.danger).flex_none())
        .child(div().flex_1().min_w_0().text_caption().text_color(theme.foreground).child(DiagnosticBody(message)))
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

    #[test]
    fn diagnostic_filters_credentials_and_keeps_request_ids() {
        let text = super::diagnostic(
            "HTTP 401\nAuthorization: Bearer sample-key\nCookie: sid=abc\nhttps://u:pw@host?token=value\nrequest_id=123",
        );
        for secret in ["sample-key", "sid=abc", "u:pw", "value"] {
            assert!(!text.contains(secret));
        }
        assert!(text.contains("request_id=123"));
        assert_eq!(super::request_hint(&text), Some("error-auth-hint"));
        assert_eq!(super::request_hint("unrecognized failure"), None);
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

    #[gpui::test]
    fn error_toast_persists_while_success_toast_autohides(cx: &mut TestAppContext) {
        let test = open_test_app(cx);
        test.visual.update(|window, cx| {
            window.activate_window();
            push_titled_error("Request failed", "Persistent failure", window, cx);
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
    fn collapsed_diagnostic_copies_the_complete_sanitized_error(cx: &mut TestAppContext) {
        let test = open_test_app(cx);
        let raw = "HTTP 502\nAuthorization: Bearer sample-key\nrequest_id=123";
        let safe = super::diagnostic(raw);
        let key = error_toast_key(None, &safe);
        test.visual.update(|window, cx| {
            window.activate_window();
            push_error(raw, window, cx);
            window.render_frame(cx);
            window.click(("error-toast-copy", key), cx);
            assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()), Some(safe.to_string()));
            window.click(("details", key), cx);
            window.render_frame(cx);
            assert!(window.try_find("diagnostic-scroll").is_some());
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
    fn agent_error_only_shows_copyable_conversation_card(cx: &mut TestAppContext) {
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
            assert!(window.notifications(cx).is_empty());
            assert!(window.try_find("conversation-notice").is_some());
            window.click("conversation-notice-copy", cx);
            let copied = cx.read_from_clipboard().and_then(|item| item.text());
            let expected = format!("{}\nrate limit exceeded", super::t("notification-turn-error"));
            assert_eq!(copied.as_deref(), Some(expected.as_str()));
        });
    }
}
