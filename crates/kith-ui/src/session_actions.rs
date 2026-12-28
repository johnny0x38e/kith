use super::app::AppView;
use super::error_ui;
use super::i18n::{t, t_args};
use super::live::UiCmd;
use super::tooltip::CaptionTooltipExt as _;
use crate::theme::{KithTextStyle as _, KithTheme as _, KithTokens, tokens};
use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui_kit::base::{InteractiveElementExt as _, ScrollBounce, TestSupportExt as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::dialog::{Dialog, DialogClose};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, Theme, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
#[cfg(not(feature = "gpui"))]
use kith_client::FetchSse as Client;
#[cfg(feature = "gpui")]
use kith_client::HttpSseTransport as Client;
use kith_client::{ClientError, EntrySummary, SessionSummary};
use kith_protocol::checkpoint::{CheckpointFileAction, CheckpointSummary, RestoreCheckpointResult};
use kith_protocol::ids::{CheckpointId, SessionId};
use std::collections::HashSet;
use std::path::Path;

pub(super) fn titled_dialog(dialog: Dialog, title: SharedString, cx: &App) -> Dialog {
    // The dialog body already leaves 8px under the title.
    let header =
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap(px(tokens::SPACE_2))
            .pb(px(tokens::DIALOG_SECTION_GAP - tokens::SPACE_2))
            .child(div().id("dialog-heading").test_support().min_w_0().truncate().text_dialog_title().child(title))
            .child(div().id("dialog-close-button").test_support().flex_none().child(DialogClose::new().trigger(
                |button| button.small().ghost().icon(IconName::Close).accessibility_label(t("settings-close")),
            )));
    dialog
        .w(px(tokens::DIALOG_WIDTH))
        .px(px(tokens::DIALOG_PADDING_X))
        .py(px(tokens::DIALOG_PADDING_Y))
        .rounded(px(tokens::CARD_RADIUS))
        .bg(cx.theme().background)
        .close_button(false)
        .title(header)
}

pub(super) fn form_dialog_content(dialog: Dialog, form: impl IntoElement + Clone + 'static) -> Dialog {
    dialog.content(move |content, window, _| {
        let max_height = (window.viewport_size().height * 0.7).min(px(tokens::DIALOG_FORM_MAX_HEIGHT));
        content.min_h_0().max_h(max_height).child(form.clone())
    })
}

#[derive(IntoElement)]
struct DialogFormViewport {
    body: AnyElement,
}

impl RenderOnce for DialogFormViewport {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scroll = window.use_keyed_state("dialog-form-scroll", cx, |_, _| ScrollHandle::default()).read(cx).clone();
        let focus_gutter = px(tokens::SPACE_1);
        let side_padding = px(tokens::DIALOG_PADDING_X);
        let area = v_flex()
            .id("dialog-form-scroll-area")
            .min_h_0()
            .flex_auto()
            .track_scroll(&scroll)
            .overflow_y_scroll()
            .lock_scroll_axis()
            .child(div().flex_none().p(focus_gutter).pr(side_padding).child(self.body));
        let scrollbar = Scrollbar::vertical(&scroll).viewport_from_layout();

        // Run the viewport up to the border and restore the form's alignment with padding inside it.
        v_flex()
            .id("dialog-scroll-viewport")
            .test_support()
            .relative()
            .min_h_0()
            .flex_auto()
            .overflow_hidden()
            .ml(-focus_gutter)
            .mr(-side_padding)
            .my(-focus_gutter)
            .child(ScrollBounce::new("dialog-form-scroll-bounce", &scroll, area))
            .child(div().absolute().inset_0().child(scrollbar))
    }
}

pub(super) fn dialog_form(body: impl IntoElement, actions: impl IntoElement) -> AnyElement {
    v_flex()
        .w_full()
        .min_h_0()
        .flex_auto()
        .gap(px(tokens::DIALOG_SECTION_GAP))
        .child(DialogFormViewport { body: body.into_any_element() })
        .child(div().flex_none().child(actions))
        .into_any_element()
}

/// Action button sized like Settings controls, for dialog footers and in-dialog actions.
pub(super) fn dialog_action_button(button: Button) -> Button {
    button
        .small()
        .h(px(tokens::DIALOG_ACTION_HEIGHT))
        .px(px(tokens::SPACE_3 + tokens::SPACE_0_5))
        .rounded(px(tokens::CONTROL_RADIUS))
}

/// Compact 30x30 ghost icon button for repetitive rows in session detail dialogs.
pub(super) fn dialog_icon_button(
    id: impl Into<ElementId>,
    icon: gpui_kit::assets::IconName,
    tooltip: SharedString,
    color: Hsla,
) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .size(px(tokens::DIALOG_ACTION_HEIGHT))
        .p_0()
        .rounded(px(tokens::CONTROL_RADIUS))
        .icon(Icon::new(icon).size(px(tokens::ICON_SIZE_SMALL)).text_color(color))
        .accessibility_label(tooltip.clone())
        .caption_tooltip(tooltip)
}

pub(super) fn dialog_actions() -> Div {
    h_flex().w_full().items_center().justify_end().flex_wrap().gap(px(tokens::SPACE_2))
}

/// Extra space under an alert title. AlertDialog already leaves 4px; this brings the gap to
/// [`tokens::DIALOG_SECTION_GAP`].
pub(super) fn dialog_alert_description(text: impl Into<SharedString>) -> impl IntoElement {
    div().pt(px(tokens::DIALOG_SECTION_GAP - tokens::SPACE_1)).child(text.into())
}

/// Alert titles use the shared overlay title style instead of the kit's 16px default.
pub(super) fn dialog_alert_title(title: SharedString) -> impl IntoElement {
    div().text_dialog_title().child(title)
}

/// Shared empty-state placeholder for dialogs and panels.
pub(super) fn empty_placeholder(icon: IconName, text: SharedString) -> impl IntoElement {
    super::empty::empty_state_compact(icon, text)
}

/// Session name shown under a detail-dialog title, set off from the list below.
fn dialog_session_banner(name: String, theme: &Theme, kit: KithTokens) -> impl IntoElement {
    h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap(px(tokens::SPACE_2))
        .px(px(tokens::SPACE_2))
        .py(px(tokens::SPACE_1_5))
        .rounded(px(tokens::CONTROL_RADIUS))
        .bg(kit.layer_01)
        .child(div().flex_none().text_caption().text_color(theme.kit().text_muted).child(t("session-dialog-session")))
        .child(div().min_w_0().truncate().text_ui_small().text_color(theme.foreground).child(name))
}

pub(super) fn session_label(session: &SessionSummary) -> String {
    session
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| t("session-untitled").to_string(), str::to_owned)
}

/// Show a checkpoint path relative to the session directory when it sits inside that directory.
fn display_checkpoint_path(path: &str, cwd: Option<&str>) -> String {
    let Some(cwd) = cwd.map(str::trim).filter(|value| !value.is_empty()) else {
        return path.to_owned();
    };
    Path::new(path)
        .strip_prefix(cwd)
        .ok()
        .filter(|relative| !relative.as_os_str().is_empty())
        .map(|relative| relative.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_owned())
}

/// History fork lists user prompts only. Tool results are stored as user entries.
fn fork_entry_visible(entry: &EntrySummary) -> bool {
    entry.kind == "user" && entry.preview != "[tool result]"
}

fn fork_prompt(entry: &EntrySummary) -> String {
    if !entry.text.trim().is_empty() {
        entry.text.clone()
    } else if entry.preview == "[image]" {
        String::new()
    } else {
        entry.preview.clone()
    }
}

fn checkpoint_file_row(
    id: impl Into<ElementId>,
    path: impl Into<String>,
    cwd: Option<String>,
    color: Hsla,
    prefix: Option<SharedString>,
) -> impl IntoElement {
    let full = path.into();
    let label = display_checkpoint_path(&full, cwd.as_deref());
    h_flex()
        .id(id)
        .w_full()
        .min_w_0()
        .gap(px(tokens::SPACE_2))
        .tooltip(move |window, cx| crate::tooltip::caption_tooltip(full.clone(), window, cx))
        .when_some(prefix, |row, prefix| row.child(div().flex_none().text_ui_small().text_color(color).child(prefix)))
        .child(div().min_w_0().truncate().text_ui_small().text_color(color).child(label))
}

#[derive(Clone, Debug)]
pub(super) enum DetailRequest {
    Entries,
    Checkpoints,
    Restore { checkpoint: CheckpointId, dry_run: bool },
}

#[derive(Debug)]
pub(super) enum SessionDetails {
    Entries(Vec<EntrySummary>),
    Checkpoints(Vec<CheckpointSummary>),
    Restore(RestoreCheckpointResult),
}

impl DetailRequest {
    pub(super) async fn load(self, client: &Client, id: &SessionId) -> Result<SessionDetails, ClientError> {
        match self {
            Self::Entries => Ok(SessionDetails::Entries(client.get_session(id).await?.entries)),
            Self::Checkpoints => client.list_checkpoints(id).await.map(SessionDetails::Checkpoints),
            Self::Restore { checkpoint, dry_run } => {
                client.restore_checkpoint(id, &checkpoint, dry_run).await.map(SessionDetails::Restore)
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct PendingEditAfterRestore {
    pub(super) entry_id: kith_protocol::ids::EntryId,
    pub(super) text: String,
}

struct DetailDialog {
    app: WeakEntity<AppView>,
    session: SessionId,
    cwd: Option<String>,
    tx: UnboundedSender<UiCmd>,
    data: Option<SessionDetails>,
    loading: bool,
    error: Option<String>,
    status: Option<SharedString>,
    expanded_checkpoints: HashSet<CheckpointId>,
    direct_restore: bool,
    after_restore: Option<PendingEditAfterRestore>,
}

impl AppView {
    pub(super) fn show_session_details(
        &self,
        session: &SessionSummary,
        request: DetailRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = match request {
            DetailRequest::Entries => t("session-fork-from"),
            DetailRequest::Checkpoints => t("session-checkpoints"),
            DetailRequest::Restore { .. } => return,
        };
        let name = session_label(session);
        let app = cx.entity().downgrade();
        let content = cx.new(|cx| {
            let mut dialog = DetailDialog {
                app,
                session: session.id.clone(),
                cwd: session.cwd.clone(),
                tx: self.cmd_tx.clone(),
                data: None,
                loading: false,
                error: None,
                status: None,
                expanded_checkpoints: HashSet::new(),
                direct_restore: false,
                after_restore: None,
            };
            dialog.request(request, window, cx);
            dialog
        });
        window.open_dialog(cx, move |dialog, _, cx| {
            titled_dialog(dialog, title.clone(), cx)
                .child(div().pb(px(tokens::SPACE_3)).child(dialog_session_banner(name.clone(), cx.theme(), cx.kit())))
                .child(content.clone())
        });
    }

    pub(super) fn open_checkpoint_rewind_dialog(
        &self,
        checkpoint: CheckpointId,
        after_restore: Option<PendingEditAfterRestore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.current_session() else { return };
        let title = t("session-checkpoints");
        let name = session_label(session);
        let app = cx.entity().downgrade();
        let session_id = session.id.clone();
        let cwd = session.cwd.clone();
        let tx = self.cmd_tx.clone();
        let content = cx.new(|cx| {
            let mut dialog = DetailDialog {
                app,
                session: session_id,
                cwd,
                tx,
                data: None,
                loading: false,
                error: None,
                status: None,
                expanded_checkpoints: HashSet::new(),
                direct_restore: true,
                after_restore,
            };
            dialog.request(DetailRequest::Restore { checkpoint, dry_run: true }, window, cx);
            dialog
        });
        window.open_dialog(cx, move |dialog, _, cx| {
            titled_dialog(dialog, title.clone(), cx)
                .child(div().pb(px(tokens::SPACE_3)).child(dialog_session_banner(name.clone(), cx.theme(), cx.kit())))
                .child(content.clone())
        });
    }
}

impl DetailDialog {
    fn request(&mut self, request: DetailRequest, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let (reply, mut rx) = unbounded();
        let cmd = UiCmd::SessionDetails { id: self.session.clone(), request, reply };
        if self.tx.unbounded_send(cmd).is_err() {
            self.error = Some(t("settings-link-closed").to_string());
            cx.notify();
            return;
        }
        self.loading = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let result = rx.next().await.unwrap_or_else(|| Err(t("settings-link-closed").to_string()));
            let _ = view.update_in(cx, |this, window, cx| {
                this.loading = false;
                match result {
                    Ok(SessionDetails::Restore(result)) if result.applied => {
                        let _ = this.app.update(cx, |app, _| app.refresh_checkpoints());
                        if this.direct_restore {
                            error_ui::push_success_toast(t("session-checkpoint-restored"), None, window, cx);
                            window.close_dialog(cx);
                        } else {
                            this.status = Some(t("session-checkpoint-restored"));
                            this.data = None;
                            this.request(DetailRequest::Checkpoints, window, cx);
                        }
                    }
                    Ok(data) => this.data = Some(data),
                    Err(message) => this.error = Some(message),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn request_checkpoint_restore(
        &mut self,
        checkpoint: CheckpointId,
        dry_run: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.status = None;
        if !dry_run && let Some(edit) = self.after_restore.as_ref() {
            if self.loading {
                return;
            }
            let (reply, mut rx) = unbounded();
            let cmd = UiCmd::EditMessage {
                id: self.session.clone(),
                entry_id: edit.entry_id.clone(),
                text: edit.text.clone(),
                restore_checkpoint: Some(checkpoint),
                reply: Some(reply),
            };
            if self.tx.unbounded_send(cmd).is_err() {
                self.error = Some(t("settings-link-closed").to_string());
                cx.notify();
                return;
            }
            self.loading = true;
            self.error = None;
            cx.notify();
            cx.spawn_in(window, async move |view, cx| {
                let result = rx.next().await.unwrap_or_else(|| Err(t("settings-link-closed").to_string()));
                let _ = view.update_in(cx, |this, window, cx| {
                    this.loading = false;
                    match result {
                        Ok(()) => {
                            this.after_restore = None;
                            let _ = this.app.update(cx, |app, cx| {
                                app.editing_message = None;
                                app.refresh_checkpoints();
                                cx.notify();
                            });
                            window.close_dialog(cx);
                        }
                        Err(message) => {
                            this.error = Some(message);
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        self.request(DetailRequest::Restore { checkpoint, dry_run }, window, cx);
    }

    fn toggle_checkpoint(&mut self, checkpoint: CheckpointId, cx: &mut Context<Self>) {
        if !self.expanded_checkpoints.remove(&checkpoint) {
            self.expanded_checkpoints.insert(checkpoint);
        }
        cx.notify();
    }
}

impl Render for DetailDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let max_list_height = (window.viewport_size().height * 0.55).min(px(tokens::DIALOG_FORM_MAX_HEIGHT));
        let body = v_flex()
            .w_full()
            .gap_3()
            .when_some(self.status.clone(), |body, text| body.child(div().text_ui_small().child(text)))
            .when_some(self.error.clone(), |body, error| {
                body.child(error_ui::error_inline_note("checkpoint-error", error.into(), &theme))
            });
        if self.loading {
            return body.child(div().text_empty().text_color(kit.text_muted).child(t("session-details-loading")));
        }
        match self.data.as_ref() {
            None => body,
            Some(SessionDetails::Entries(entries)) => {
                let visible: Vec<_> = entries.iter().filter(|entry| fork_entry_visible(entry)).collect();
                if visible.is_empty() {
                    return body.child(empty_placeholder(IconName::Inbox, t("session-entries-empty")));
                }
                let list = v_flex().w_full().gap(px(tokens::SPACE_1)).children(visible.into_iter().enumerate().map(
                    |(idx, entry)| {
                        let entry_id = entry.id.clone();
                        let prompt = fork_prompt(entry);
                        let preview: SharedString = if entry.preview.trim().is_empty() {
                            t("session-untitled")
                        } else {
                            entry.preview.clone().into()
                        };
                        let tooltip = if prompt.trim().is_empty() { preview.clone() } else { prompt.clone().into() };
                        let time_label =
                            (entry.created_at > 0).then(|| crate::time_fmt::format_datetime_hm(entry.created_at));
                        h_flex()
                            .id(("fork-row", idx))
                            .w_full()
                            .min_w_0()
                            .px(px(tokens::SPACE_2))
                            .py(px(tokens::SPACE_1_5))
                            .gap(px(tokens::SPACE_2))
                            .items_center()
                            .rounded(px(tokens::CONTROL_RADIUS))
                            .hover(|style| style.bg(kit.overlay_hover))
                            .child(
                                div()
                                    .flex_none()
                                    .min_w(px(24.))
                                    .text_caption()
                                    .text_color(kit.text_muted)
                                    .font_features(crate::time_fmt::tabular_numerals())
                                    .child(format!("#{}", idx + 1)),
                            )
                            .child(
                                v_flex()
                                    .id(("fork-preview", idx))
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(2.))
                                    .tooltip(move |window, cx| {
                                        crate::tooltip::caption_tooltip(tooltip.clone(), window, cx)
                                    })
                                    .child(div().w_full().min_w_0().truncate().text_ui().child(preview))
                                    .when_some(time_label, |col, time| {
                                        col.child(
                                            div()
                                                .text_caption()
                                                .text_color(kit.text_muted)
                                                .font_features(crate::time_fmt::tabular_numerals())
                                                .child(time),
                                        )
                                    }),
                            )
                            .child(
                                dialog_icon_button(
                                    ("fork-entry", idx),
                                    gpui_kit::assets::IconName::GitFork,
                                    t("chat-fork-from-here"),
                                    kit.text_muted,
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let cmd = UiCmd::ForkSession {
                                        id: this.session.clone(),
                                        from_entry: Some(entry_id.clone()),
                                        before: true,
                                        prompt: Some(prompt.clone()),
                                    };
                                    if this.tx.unbounded_send(cmd).is_ok() {
                                        window.close_dialog(cx);
                                    } else {
                                        this.error = Some(t("settings-link-closed").to_string());
                                        cx.notify();
                                    }
                                })),
                            )
                    },
                ));
                body.child(
                    div().w_full().max_h(max_list_height).child(DialogFormViewport { body: list.into_any_element() }),
                )
            }
            Some(SessionDetails::Checkpoints(checkpoints)) => {
                let cwd = self.cwd.clone();
                let muted = kit.text_muted;
                if checkpoints.is_empty() {
                    return body.child(empty_placeholder(IconName::Inbox, t("session-checkpoints-empty")));
                }
                let list = v_flex().w_full().gap(px(tokens::SPACE_1)).children(checkpoints.iter().enumerate().map(
                    |(idx, cp)| {
                        let toggle_id = cp.id.clone();
                        let rewind_id = cp.id.clone();
                        let open = self.expanded_checkpoints.contains(&cp.id);
                        let cwd = cwd.clone();
                        let prompt: SharedString = if cp.prompt_preview.trim().is_empty() {
                            t("session-untitled")
                        } else {
                            cp.prompt_preview.clone().into()
                        };
                        let file_count = t_args(
                            "session-checkpoint-file-count",
                            &[("count", kith_i18n::FluentValue::from(cp.files.len() as u64))],
                        );
                        let meta = if cp.created_at > 0 {
                            format!("{file_count} · {}", crate::time_fmt::format_datetime_hm(cp.created_at))
                        } else {
                            file_count.to_string()
                        };
                        Collapsible::new()
                            .w_full()
                            .open(open)
                            .child(
                                h_flex()
                                    .w_full()
                                    .min_w_0()
                                    .px(px(tokens::SPACE_2))
                                    .py(px(tokens::SPACE_1_5))
                                    .gap(px(tokens::SPACE_2))
                                    .items_center()
                                    .rounded(px(tokens::CONTROL_RADIUS))
                                    .hover(|style| style.bg(kit.overlay_hover))
                                    .child(
                                        h_flex()
                                            .id(("checkpoint-toggle", idx))
                                            .flex_1()
                                            .min_w_0()
                                            .gap(px(tokens::SPACE_1_5))
                                            .items_center()
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.toggle_checkpoint(toggle_id.clone(), cx);
                                            }))
                                            .child(
                                                Icon::new(if open {
                                                    IconName::ChevronDown
                                                } else {
                                                    IconName::ChevronRight
                                                })
                                                .flex_none()
                                                .size(px(tokens::ICON_SIZE_SMALL))
                                                .text_color(muted),
                                            )
                                            .child(
                                                v_flex()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .gap(px(2.))
                                                    .child(div().min_w_0().truncate().text_ui().child(prompt))
                                                    .child(
                                                        div()
                                                            .text_caption()
                                                            .text_color(muted)
                                                            .font_features(crate::time_fmt::tabular_numerals())
                                                            .child(meta),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        dialog_icon_button(
                                            ("rewind-checkpoint", idx),
                                            gpui_kit::assets::IconName::RotateCcw,
                                            t("session-checkpoint-rewind"),
                                            muted,
                                        )
                                        .on_click(cx.listener(
                                            move |this, _, window, cx| {
                                                this.request_checkpoint_restore(rewind_id.clone(), true, window, cx);
                                            },
                                        )),
                                    ),
                            )
                            .content(
                                v_flex()
                                    .w_full()
                                    .gap(px(tokens::SPACE_1))
                                    .pt(px(tokens::SPACE_1_5))
                                    .pl(px(tokens::SPACE_2 + tokens::ICON_SIZE_SMALL + tokens::SPACE_1_5))
                                    .children(cp.files.iter().enumerate().map(|(file_idx, path)| {
                                        checkpoint_file_row(
                                            ("checkpoint-file", idx * 1000 + file_idx),
                                            path.clone(),
                                            cwd.clone(),
                                            muted,
                                            None,
                                        )
                                    })),
                            )
                    },
                ));
                body.child(
                    div().w_full().max_h(max_list_height).child(DialogFormViewport { body: list.into_any_element() }),
                )
            }
            Some(SessionDetails::Restore(result)) => {
                let preview = result.clone();
                let cp_id = preview.checkpoint_id.clone();
                let has_conflicts = !preview.conflicts.is_empty();
                let cwd = self.cwd.clone();
                let muted = kit.text_muted;
                let danger = theme.danger;
                let direct_restore = self.direct_restore;
                let has_after_restore = self.after_restore.is_some();
                let heading =
                    if has_conflicts { t("session-checkpoint-conflict") } else { t("session-checkpoint-preview") };
                let confirm_label = if has_after_restore {
                    t("session-checkpoint-confirm-and-send")
                } else {
                    t("session-checkpoint-confirm")
                };
                body.child(
                    v_flex()
                        .p_3()
                        .gap_2()
                        .border_1()
                        .border_color(if has_conflicts { theme.danger } else { theme.border })
                        .rounded(px(tokens::CARD_RADIUS))
                        .child(
                            div()
                                .text_ui_small()
                                .font_semibold()
                                .text_color(if has_conflicts { theme.danger } else { theme.foreground })
                                .child(heading),
                        )
                        .children(preview.conflicts.into_iter().enumerate().map(|(idx, conflict)| {
                            v_flex()
                                .gap(px(tokens::SPACE_0_5))
                                .child(checkpoint_file_row(
                                    ("checkpoint-conflict", idx),
                                    conflict.path,
                                    cwd.clone(),
                                    danger,
                                    None,
                                ))
                                .child(div().text_caption().text_color(danger).child(conflict.detail))
                        }))
                        .when(!has_conflicts, |box_el| {
                            let cwd = cwd.clone();
                            box_el
                                .children(preview.planned.into_iter().enumerate().map(|(idx, item)| {
                                    let tag = match item.action {
                                        CheckpointFileAction::Restore => t("session-restore-file"),
                                        CheckpointFileAction::Delete => t("session-delete"),
                                    };
                                    checkpoint_file_row(
                                        ("checkpoint-plan", idx),
                                        item.path,
                                        cwd.clone(),
                                        muted,
                                        Some(tag),
                                    )
                                }))
                                .when(!preview.uncommitted_warnings.is_empty(), |w_el| {
                                    let cwd = cwd.clone();
                                    w_el.child(
                                        div()
                                            .text_ui_small()
                                            .font_semibold()
                                            .child(t("session-checkpoint-uncommitted-warning")),
                                    )
                                    .children(
                                        preview.uncommitted_warnings.into_iter().enumerate().map(|(idx, path)| {
                                            checkpoint_file_row(
                                                ("checkpoint-uncommitted", idx),
                                                path,
                                                cwd.clone(),
                                                muted,
                                                None,
                                            )
                                        }),
                                    )
                                })
                        })
                        .child(
                            dialog_actions()
                                .mt(px(tokens::DIALOG_SECTION_GAP - tokens::SPACE_2))
                                .justify_start()
                                .when(!has_conflicts, |row| {
                                    row.child(
                                        dialog_action_button(Button::new("confirm-checkpoint-rewind"))
                                            .danger()
                                            .label(confirm_label)
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.request_checkpoint_restore(cp_id.clone(), false, window, cx);
                                            })),
                                    )
                                })
                                .when(has_conflicts && has_after_restore, |row| {
                                    row.child(
                                        dialog_action_button(Button::new("edit-without-rewind"))
                                            .primary()
                                            .label(t("chat-edit-send-without-rewind"))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                if let Some(edit) = this.after_restore.take() {
                                                    let cmd = UiCmd::EditMessage {
                                                        id: this.session.clone(),
                                                        entry_id: edit.entry_id,
                                                        text: edit.text,
                                                        restore_checkpoint: None,
                                                        reply: None,
                                                    };
                                                    if this.tx.unbounded_send(cmd).is_ok() {
                                                        let _ = this.app.update(cx, |app, cx| {
                                                            app.editing_message = None;
                                                            cx.notify();
                                                        });
                                                        window.close_dialog(cx);
                                                    } else {
                                                        this.error = Some(t("settings-link-closed").to_string());
                                                        cx.notify();
                                                    }
                                                }
                                            })),
                                    )
                                })
                                .child(
                                    dialog_action_button(Button::new("cancel-checkpoint-rewind"))
                                        .ghost()
                                        .label(t("session-checkpoint-cancel"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if direct_restore {
                                                window.close_dialog(cx);
                                            } else {
                                                this.request(DetailRequest::Checkpoints, window, cx);
                                            }
                                        })),
                                ),
                        ),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::display_checkpoint_path;
    use kith_client::EntrySummary;

    #[test]
    fn checkpoint_paths_inside_the_session_directory_are_shown_relative() {
        assert_eq!(
            display_checkpoint_path(
                "/Users/johnny/code/personal/kith/docs/plan/TASKS.md",
                Some("/Users/johnny/code/personal/kith")
            ),
            "docs/plan/TASKS.md"
        );
        assert_eq!(display_checkpoint_path("/tmp/other.md", Some("/Users/johnny/code/personal/kith")), "/tmp/other.md");
        assert_eq!(display_checkpoint_path("/tmp/other.md", None), "/tmp/other.md");
    }

    #[test]
    fn fork_list_hides_tool_and_thinking_entries() {
        let entry = |kind: &str, preview: &str| EntrySummary {
            id: kith_protocol::ids::EntryId::new("e1"),
            kind: kind.into(),
            preview: preview.into(),
            text: preview.into(),
            created_at: 0,
        };
        assert!(!super::fork_entry_visible(&entry("user", "[tool result]")));
        assert!(!super::fork_entry_visible(&entry("assistant", "确认了")));
        assert!(super::fork_entry_visible(&entry("user", "请继续")));
    }
}
