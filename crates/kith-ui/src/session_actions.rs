use super::app::AppView;
use super::i18n::t;
use super::live::UiCmd;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::ids::{EntryId, SessionId};

pub(super) struct SessionActionsPage {
    pub(super) session: SessionId,
    pub(super) title: Entity<InputState>,
    pub(super) archived: bool,
    pub(super) confirm_delete: bool,
    pub(super) error: Option<String>,
}

impl AppView {
    pub(super) fn show_session_actions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.current_session() else { return };
        let session_id = session.id.clone();
        let title = session.title.clone().unwrap_or_default();
        let archived = session.archived_at.is_some();
        let title =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("session-title-placeholder")).default_value(title));
        self.settings = None;
        self.session_actions =
            Some(SessionActionsPage { session: session_id, title, archived, confirm_delete: false, error: None });
        cx.notify();
    }

    fn save_session_title(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &self.session_actions else { return };
        let title = page.title.read(cx).value().trim().to_owned();
        if title.is_empty() {
            if let Some(page) = &mut self.session_actions {
                page.error = Some(t("session-title-required").to_string());
            }
        } else if self.cmd_tx.unbounded_send(UiCmd::RenameSession { id: page.session.clone(), title }).is_err()
            && let Some(page) = &mut self.session_actions
        {
            page.error = Some(t("settings-link-closed").to_string());
        }
        cx.notify();
    }

    fn archive_session(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &self.session_actions else { return };
        let archived = !page.archived;
        if self.cmd_tx.unbounded_send(UiCmd::ArchiveSession { id: page.session.clone(), archived }).is_err()
            && let Some(page) = &mut self.session_actions
        {
            page.error = Some(t("settings-link-closed").to_string());
        }
        cx.notify();
    }

    fn delete_session(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &mut self.session_actions else { return };
        if !page.confirm_delete {
            page.confirm_delete = true;
            cx.notify();
            return;
        }
        if self.cmd_tx.unbounded_send(UiCmd::DeleteSession(page.session.clone())).is_err() {
            page.error = Some(t("settings-link-closed").to_string());
        }
        cx.notify();
    }

    fn compact_session(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &self.session_actions else { return };
        if self.cmd_tx.unbounded_send(UiCmd::CompactSession(page.session.clone())).is_err()
            && let Some(page) = &mut self.session_actions
        {
            page.error = Some(t("settings-link-closed").to_string());
        }
        cx.notify();
    }

    fn fork_session(&mut self, from_entry: Option<EntryId>, cx: &mut Context<Self>) {
        let Some(page) = &self.session_actions else { return };
        if self.cmd_tx.unbounded_send(UiCmd::ForkSession { id: page.session.clone(), from_entry }).is_err()
            && let Some(page) = &mut self.session_actions
        {
            page.error = Some(t("settings-link-closed").to_string());
        }
        cx.notify();
    }

    pub(super) fn render_session_actions(&self, page: &SessionActionsPage, cx: &mut Context<Self>) -> AnyElement {
        let entries = self.transcript.entries.clone();
        let body = v_flex()
            .p_5()
            .gap_3()
            .child(div().font_semibold().child(t("session-actions")))
            .child(t("session-title"))
            .child(Input::new(&page.title))
            .when_some(page.error.as_ref(), |el, error| {
                el.child(div().text_color(cx.theme().danger).child(error.clone()))
            })
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("save-session-title")
                            .small()
                            .primary()
                            .label(t("session-rename"))
                            .on_click(cx.listener(|this, _, _, cx| this.save_session_title(cx))),
                    )
                    .child(
                        Button::new("compact-session")
                            .small()
                            .label(t("session-compact"))
                            .on_click(cx.listener(|this, _, _, cx| this.compact_session(cx))),
                    )
                    .child(
                        Button::new("fork-session")
                            .small()
                            .label(t("session-fork"))
                            .on_click(cx.listener(|this, _, _, cx| this.fork_session(None, cx))),
                    )
                    .child(
                        Button::new("archive-session")
                            .small()
                            .label(t(if page.archived { "session-unarchive" } else { "session-archive" }))
                            .on_click(cx.listener(|this, _, _, cx| this.archive_session(cx))),
                    )
                    .child(
                        Button::new("delete-session")
                            .small()
                            .label(t(if page.confirm_delete { "session-delete-confirm" } else { "session-delete" }))
                            .on_click(cx.listener(|this, _, _, cx| this.delete_session(cx))),
                    )
                    .child(Button::new("close-session-actions").small().label(t("settings-close")).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.session_actions = None;
                            cx.notify();
                        }),
                    )),
            )
            .when(page.confirm_delete, |el| el.child(div().text_xs().child(t("session-delete-hint"))))
            .when(!entries.is_empty(), |el| {
                el.child(div().font_semibold().pt_2().child(t("session-fork-from"))).children(
                    entries.into_iter().enumerate().map(|(idx, entry)| {
                        let entry_id = entry.id.clone();
                        let label = if entry.preview.is_empty() {
                            format!("[{}] {}", entry.kind, entry.id)
                        } else {
                            format!("[{}] {}", entry.kind, entry.preview)
                        };
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(Button::new(("fork-entry", idx)).small().label(t("session-fork")).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.fork_session(Some(entry_id.clone()), cx);
                                }),
                            ))
                            .child(div().text_xs().child(label))
                    }),
                )
            });
        body.into_any_element()
    }
}
