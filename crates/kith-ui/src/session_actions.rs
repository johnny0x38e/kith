use super::app::AppView;
use super::i18n::{t, t_args};
use super::live::UiCmd;
use crate::theme::{KithTextStyle as _, tokens};
use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
#[cfg(not(feature = "gpui"))]
use kith_client::FetchSse as Client;
#[cfg(feature = "gpui")]
use kith_client::HttpSseTransport as Client;
use kith_client::{ClientError, EntrySummary, SessionSummary};
use kith_i18n::FluentValue;
use kith_protocol::checkpoint::{CheckpointFileAction, CheckpointSummary, RestoreCheckpointResult};
use kith_protocol::ids::{CheckpointId, SessionId};

/// Dialog header row that keeps the title and close icon vertically centered on one baseline.
pub(super) fn dialog_header(title: SharedString) -> impl IntoElement {
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(tokens::SPACE_2))
        .child(div().min_w_0().truncate().child(title))
        .child(
            Button::new("dialog-close")
                .small()
                .ghost()
                .icon(IconName::Close)
                .on_click(|_, window, cx| window.close_dialog(cx)),
        )
}

pub(super) fn session_label(session: &SessionSummary) -> String {
    session
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| t("session-untitled").to_string(), str::to_owned)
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

struct DetailDialog {
    session: SessionId,
    tx: UnboundedSender<UiCmd>,
    data: Option<SessionDetails>,
    loading: bool,
    error: Option<String>,
    status: Option<SharedString>,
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
        let content = cx.new(|cx| {
            let mut dialog = DetailDialog {
                session: session.id.clone(),
                tx: self.cmd_tx.clone(),
                data: None,
                loading: false,
                error: None,
                status: None,
            };
            dialog.request(request, cx);
            dialog
        });
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .w(px(tokens::SESSION_DETAIL_WIDTH))
                .rounded(px(tokens::DIALOG_RADIUS))
                .close_button(false)
                .title(dialog_header(title.clone()))
                .child(div().truncate().text_ui_small().child(name.clone()))
                .child(content.clone())
        });
    }
}

impl DetailDialog {
    fn request(&mut self, request: DetailRequest, cx: &mut Context<Self>) {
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
        cx.spawn(async move |view, cx| {
            let result = rx.next().await.unwrap_or_else(|| Err(t("settings-link-closed").to_string()));
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                match result {
                    Ok(SessionDetails::Restore(result)) if result.applied => {
                        this.status = Some(t_args("session-checkpoint-restored", &[("turn", result.turn.into())]));
                        this.data = None;
                        this.request(DetailRequest::Checkpoints, cx);
                    }
                    Ok(data) => this.data = Some(data),
                    Err(message) => this.error = Some(message),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn request_checkpoint_restore(&mut self, checkpoint: CheckpointId, dry_run: bool, cx: &mut Context<Self>) {
        self.status = None;
        self.request(DetailRequest::Restore { checkpoint, dry_run }, cx);
    }
}

impl Render for DetailDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = v_flex()
            .w_full()
            .gap_3()
            .when_some(self.status.clone(), |body, text| body.child(div().text_ui_small().child(text)))
            .when_some(self.error.clone(), |body, error| body.child(div().text_color(cx.theme().danger).child(error)));
        if self.loading {
            return body.child(t("session-details-loading"));
        }
        match self.data.as_ref() {
            None => body,
            Some(SessionDetails::Entries(entries)) => body
                .when(entries.is_empty(), |body| body.child(t("session-entries-empty")))
                .children(entries.iter().enumerate().map(|(idx, entry)| {
                    let entry_id = entry.id.clone();
                    let label = format!("{} · {}  {}", idx + 1, entry.kind, entry.preview);
                    h_flex().gap_2().items_center().child(div().flex_1().min_w_0().truncate().child(label)).child(
                        Button::new(("fork-entry", idx)).small().label(t("session-fork")).on_click(cx.listener(
                            move |this, _, window, cx| {
                                let cmd =
                                    UiCmd::ForkSession { id: this.session.clone(), from_entry: Some(entry_id.clone()) };
                                if this.tx.unbounded_send(cmd).is_ok() {
                                    window.close_dialog(cx);
                                } else {
                                    this.error = Some(t("settings-link-closed").to_string());
                                    cx.notify();
                                }
                            },
                        )),
                    )
                })),
            Some(SessionDetails::Checkpoints(checkpoints)) => body
                .when(checkpoints.is_empty(), |body| body.child(t("session-checkpoints-empty")))
                .children(checkpoints.iter().enumerate().map(|(idx, cp)| {
                    let cp_id = cp.id.clone();
                    let turn = t_args("session-checkpoint-turn", &[("turn", cp.turn.into())]);
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(div().truncate().child(format!("{turn}  {}", cp.prompt_preview)))
                                .child(
                                    div()
                                        .text_ui_small()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(cp.files.join(", ")),
                                ),
                        )
                        .child(
                            Button::new(("rewind-checkpoint", idx))
                                .small()
                                .label(t("session-checkpoint-rewind"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.request_checkpoint_restore(cp_id.clone(), true, cx);
                                })),
                        )
                })),
            Some(SessionDetails::Restore(result)) => {
                let preview = result.clone();
                let cp_id = preview.checkpoint_id.clone();
                let has_conflicts = !preview.conflicts.is_empty();
                let heading = if has_conflicts {
                    t("session-checkpoint-conflict")
                } else {
                    t_args("session-checkpoint-preview", &[("turn", FluentValue::from(u64::from(preview.turn)))])
                };
                body.child(
                    v_flex()
                        .p_3()
                        .gap_2()
                        .border_1()
                        .border_color(if has_conflicts { cx.theme().danger } else { cx.theme().border })
                        .rounded(px(tokens::CARD_RADIUS))
                        .child(
                            div()
                                .text_ui_small()
                                .font_semibold()
                                .text_color(if has_conflicts { cx.theme().danger } else { cx.theme().foreground })
                                .child(heading),
                        )
                        .children(preview.conflicts.into_iter().map(|c| {
                            div()
                                .text_ui_small()
                                .text_color(cx.theme().danger)
                                .child(format!("- {}: {}", c.path, c.detail))
                        }))
                        .when(!has_conflicts, |box_el| {
                            box_el
                                .children(preview.planned.into_iter().map(|item| {
                                    let tag = match item.action {
                                        CheckpointFileAction::Restore => t("session-restore-file"),
                                        CheckpointFileAction::Delete => t("session-delete"),
                                    };
                                    div().text_ui_small().child(format!("[{tag}] {}", item.path))
                                }))
                                .when(!preview.uncommitted_warnings.is_empty(), |w_el| {
                                    w_el.child(
                                        div()
                                            .text_ui_small()
                                            .font_semibold()
                                            .child(t("session-checkpoint-uncommitted-warning")),
                                    )
                                    .children(
                                        preview
                                            .uncommitted_warnings
                                            .into_iter()
                                            .map(|path| div().text_ui_small().child(format!("- {path}"))),
                                    )
                                })
                        })
                        .child(
                            h_flex()
                                .gap_2()
                                .when(!has_conflicts, |row| {
                                    row.child(
                                        Button::new("confirm-checkpoint-rewind")
                                            .small()
                                            .danger()
                                            .label(t("session-checkpoint-confirm"))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.request_checkpoint_restore(cp_id.clone(), false, cx);
                                            })),
                                    )
                                })
                                .child(
                                    Button::new("cancel-checkpoint-rewind")
                                        .small()
                                        .label(t("session-checkpoint-cancel"))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.request(DetailRequest::Checkpoints, cx)),
                                        ),
                                ),
                        ),
                )
            }
        }
    }
}
