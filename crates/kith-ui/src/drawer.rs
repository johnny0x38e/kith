use super::app::AppView;
use super::i18n::t;
use super::live::UiCmd;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{Diff, DiffMode};
use gpui_kit::component::input::Input;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::ops::Range;

/// Right-click menu on a file row: reference it in the composer, or open it outside Kith.
fn file_menu(menu: PopupMenu, view: &WeakEntity<AppView>, rel_path: &str, remote: bool) -> PopupMenu {
    let reference_view = view.clone();
    let reference_path = rel_path.to_owned();
    let menu = menu.item(PopupMenuItem::new(t("files-reference")).on_click(move |_, window, cx| {
        let path = reference_path.clone();
        let _ = reference_view.update(cx, |this, cx| this.reference_file(&path, window, cx));
    }));
    if cfg!(target_family = "wasm") || remote {
        return menu;
    }
    let external_view = view.clone();
    let external_path = rel_path.to_owned();
    menu.item(PopupMenuItem::new(t("files-open-external")).on_click(move |_, _, cx| {
        let path = external_path.clone();
        let _ = external_view.update(cx, |this, cx| this.open_external(&path, cx));
    }))
}

pub(super) const DRAWER_TAB_TOOLS: usize = 0;
pub(super) const DRAWER_TAB_FILES: usize = 1;
pub(super) const DRAWER_TAB_APPROVALS: usize = 2;
pub(super) const DRAWER_TAB_MEMORY: usize = 3;

impl AppView {
    pub(super) fn render_drawer(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let tab = self.drawer_tab.min(DRAWER_TAB_MEMORY);
        let pending = self.transcript.pending.len();

        let content = if tab == DRAWER_TAB_FILES {
            self.drawer_files(cx).into_any_element()
        } else {
            let body = match tab {
                DRAWER_TAB_TOOLS => self.drawer_tools(cx).into_any_element(),
                DRAWER_TAB_APPROVALS => self.drawer_approvals(cx).into_any_element(),
                _ => self.drawer_memory(cx).into_any_element(),
            };
            div()
                .id("drawer-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px_4()
                .pb_4()
                .child(body)
                .into_any_element()
        };

        v_flex()
            .size_full()
            .min_w_0()
            .bg(theme.sidebar)
            .child(
                h_flex()
                    .h(px(48.))
                    .flex_none()
                    .px_4()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().text_sm().font_semibold().child(t("drawer-title")))
                    .child(
                        Button::new("drawer-close")
                            .ghost()
                            .small()
                            .icon(IconName::Close)
                            .tooltip(t("toolbar-drawer-hide"))
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_drawer(cx))),
                    ),
            )
            .child(
                div().px_3().pb_2().child(
                    TabBar::new("drawer-tabs")
                        .underline()
                        .small()
                        .selected_index(tab)
                        .on_click(cx.listener(|this, ix: &usize, _, cx| {
                            this.drawer_tab = *ix;
                            if *ix == DRAWER_TAB_FILES {
                                this.sync_file_tree_from_session();
                            }
                            if *ix == DRAWER_TAB_MEMORY {
                                let _ = this.cmd_tx.unbounded_send(super::live::UiCmd::RefreshMemory);
                            }
                            cx.notify();
                        }))
                        .child(Tab::new().label(t("drawer-tab-tools")))
                        .child(Tab::new().label(t("drawer-tab-files")))
                        .child(Tab::new().label(if pending > 0 {
                            format!("{} {pending}", t("drawer-tab-approvals"))
                        } else {
                            t("drawer-tab-approvals").to_string()
                        }))
                        .child(Tab::new().label(t("drawer-tab-memory"))),
                ),
            )
            .child(content)
    }

    fn drawer_files(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let Some(root_label) = self.file_tree.root_label() else {
            return div()
                .flex_1()
                .min_h_0()
                .px_4()
                .pb_4()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(t("files-no-cwd"))
                .into_any_element();
        };
        let root_path = self.file_tree.root().map(|p| p.display().to_string()).unwrap_or_default();
        let error = self.file_tree.error().map(str::to_owned);
        let truncated = self.file_tree.is_truncated();
        let row_count = self.file_tree.rows().len();

        let body = if row_count == 0 && error.is_none() {
            div()
                .flex_1()
                .min_h_0()
                .px_1()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(t("files-empty"))
                .into_any_element()
        } else {
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(
                    uniform_list(
                        "file-tree-rows",
                        row_count,
                        cx.processor(|this, range: Range<usize>, _, cx| {
                            let theme = cx.theme().clone();
                            range
                                .filter_map(|index| {
                                    let row = this.file_tree.rows().get(index)?.clone();
                                    let rel_path = row.rel_path.clone();
                                    let is_dir = row.is_dir;
                                    let leading = if is_dir {
                                        Icon::new(if row.expanded {
                                            IconName::ChevronDown
                                        } else {
                                            IconName::ChevronRight
                                        })
                                        .size(px(14.))
                                        .text_color(theme.muted_foreground)
                                        .into_any_element()
                                    } else {
                                        div().w(px(14.)).flex_none().into_any_element()
                                    };
                                    let kind_icon = Icon::new(if is_dir {
                                        if row.expanded { IconName::FolderOpen } else { IconName::FolderClosed }
                                    } else {
                                        IconName::File
                                    })
                                    .size(px(14.))
                                    .text_color(theme.muted_foreground);

                                    let menu_path = row.rel_path.clone();
                                    let remote = this.file_tree.remote;
                                    let menu_view = cx.entity().downgrade();
                                    let item = ListItem::new(("file-tree-row", index))
                                        .h(px(26.))
                                        .rounded(theme.radius)
                                        .pl(px(6. + row.depth as f32 * 14.))
                                        .pr_2()
                                        .accessibility_label(row.rel_path)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if is_dir {
                                                this.file_tree.toggle_dir(&rel_path);
                                                #[cfg(feature = "gpui")]
                                                if this.file_tree.needs_load(&rel_path) {
                                                    this.load_tree(&rel_path);
                                                }
                                                cx.notify();
                                            } else {
                                                let _ = window;
                                                this.open_file_tab(&rel_path, cx);
                                            }
                                        }))
                                        .child(
                                            h_flex()
                                                .w_full()
                                                .min_w_0()
                                                .items_center()
                                                .gap_1p5()
                                                .child(leading)
                                                .child(kind_icon)
                                                .child(div().flex_1().min_w_0().truncate().text_sm().child(row.name)),
                                        );
                                    if is_dir {
                                        return Some(div().child(item).into_any_element());
                                    }
                                    Some(
                                        div()
                                            .id(("file-tree-menu", index))
                                            .child(item)
                                            .context_menu(move |menu, _, _| {
                                                file_menu(menu, &menu_view, &menu_path, remote)
                                            })
                                            .into_any_element(),
                                    )
                                })
                                .collect()
                        }),
                    )
                    .track_scroll(&self.file_tree_scroll)
                    .size_full(),
                )
                .vertical_scrollbar(&self.file_tree_scroll)
                .into_any_element()
        };

        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .px_3()
            .pb_3()
            .gap_1p5()
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .px_1()
                    .items_center()
                    .gap_1()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().text_xs().font_semibold().child(root_label))
                            .child(div().truncate().text_xs().text_color(theme.muted_foreground).child(root_path)),
                    )
                    .child(
                        Button::new("files-refresh")
                            .ghost()
                            .small()
                            .icon(IconName::RefreshCw)
                            .tooltip(t("files-refresh"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.file_tree.refresh();
                                #[cfg(feature = "gpui")]
                                if this.file_tree.remote {
                                    this.load_tree("");
                                    this.refresh_preview();
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(div().px_1().text_xs().text_color(theme.muted_foreground).child(t("files-hint")))
            .when_some(error, |el, msg| el.child(div().px_1().text_xs().text_color(theme.danger_foreground).child(msg)))
            .when(truncated, |el| {
                el.child(div().px_1().text_xs().text_color(theme.muted_foreground).child(t("files-truncated")))
            })
            .child(body)
            .into_any_element()
    }

    fn drawer_tools(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let todos = self.transcript.todos.clone();
        let lines = self.transcript.tools.clone();
        if lines.is_empty() && todos.is_empty() {
            return div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(t("drawer-tools-empty"))
                .into_any_element();
        }
        let mut col = v_flex().gap_2();
        if !todos.is_empty() {
            let mut todo_box =
                v_flex().w_full().gap_1().p_2().rounded(theme.radius).border_1().border_color(theme.border).child(
                    div().text_xs().font_semibold().text_color(theme.muted_foreground).child(t("drawer-todos-title")),
                );
            for item in &todos {
                let (marker, color) = match item.status {
                    kith_protocol::event::TodoStatus::Pending => (t("todo-status-pending"), theme.muted_foreground),
                    kith_protocol::event::TodoStatus::InProgress => (t("todo-status-in-progress"), theme.primary),
                    kith_protocol::event::TodoStatus::Completed => {
                        (t("todo-status-completed"), theme.success_foreground)
                    }
                };
                todo_box = todo_box.child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().min_w_0().truncate().text_xs().child(item.content.clone()))
                        .child(div().flex_none().text_xs().text_color(color).child(marker)),
                );
            }
            col = col.child(todo_box);
        }
        for (index, line) in lines.iter().enumerate() {
            let status = if line.output.is_none() {
                t("tool-status-running")
            } else if line.error {
                t("tool-status-error")
            } else {
                t("tool-status-done")
            };
            let mut card = v_flex().w_full().gap_1().child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new(("tool-details", index))
                            .ghost()
                            .small()
                            .icon(if line.expanded { IconName::ChevronDown } else { IconName::ChevronRight })
                            .tooltip(if line.expanded { t("tool-collapse") } else { t("tool-expand") })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(line) = this.transcript.tools.get_mut(index) {
                                    line.expanded = !line.expanded;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(div().flex_1().min_w_0().truncate().text_sm().child(line.name.clone()))
                    .when(line.name == "edit" || line.name == "write", |row| {
                        let id = line.id.clone();
                        row.child(
                            Button::new(("tool-open-tab", index))
                                .ghost()
                                .xsmall()
                                .icon(IconName::ExternalLink)
                                .tooltip(t("tab-open-diff"))
                                .on_click(cx.listener(move |this, _, _, cx| this.open_diff_tab(&id, cx))),
                        )
                    })
                    .child(div().text_xs().text_color(theme.muted_foreground).child(status)),
            );
            if line.expanded {
                if let Some(diff) = self.tool_diff(&line.id, cx) {
                    let mode = diff.state.read(cx).mode();
                    let unified_state = diff.state.clone();
                    let split_state = diff.state.clone();
                    let height = (diff.line_count as f32 * 22.0 + 48.0).clamp(120.0, 260.0);
                    card = card
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .gap_2()
                                .child(div().text_xs().text_color(theme.muted_foreground).child(t("diff-preview")))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.success_foreground)
                                        .child(format!("+{}", diff.additions)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.danger_foreground)
                                        .child(format!("-{}", diff.deletions)),
                                )
                                .child(div().flex_1())
                                .child(
                                    Button::new(("tool-diff-unified", index))
                                        .ghost()
                                        .xsmall()
                                        .selected(mode == DiffMode::Unified)
                                        .label(t("diff-mode-unified"))
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            unified_state.update(cx, |s, cx| s.set_mode(DiffMode::Unified, cx));
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new(("tool-diff-split", index))
                                        .ghost()
                                        .xsmall()
                                        .selected(mode == DiffMode::Split)
                                        .label(t("diff-mode-split"))
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            split_state.update(cx, |s, cx| s.set_mode(DiffMode::Split, cx));
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .id(("tool-diff-view", index))
                                .w_full()
                                .h(px(height))
                                .rounded(theme.radius)
                                .border_1()
                                .border_color(theme.border)
                                .overflow_hidden()
                                .child(Diff::new(&diff.state).soft_wrap(true).size_full()),
                        );
                } else {
                    card = card
                        .child(div().text_xs().text_color(theme.muted_foreground).child(t("tool-input")))
                        .child(div().text_sm().child(format!("{:#}", line.input)));
                }
                if let Some(output) = &line.output {
                    card = card
                        .child(div().text_xs().text_color(theme.muted_foreground).child(t("tool-output")))
                        .child(div().text_sm().child(output.clone()));
                }
            } else {
                card = card
                    .child(div().truncate().text_xs().text_color(theme.muted_foreground).child(line.detail.clone()));
            }
            col = col.child(card);
        }
        col.into_any_element()
    }

    fn drawer_approvals(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let pending = self.transcript.pending.clone();
        if pending.is_empty() {
            return div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(t("drawer-approvals-empty"))
                .into_any_element();
        }
        let mut col = v_flex().gap_2();
        for request in pending {
            col = col.child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(div().text_sm().child(request.tool))
                    .child(div().text_xs().text_color(theme.muted_foreground).child(request.summary)),
            );
        }
        col.into_any_element()
    }

    fn drawer_memory(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let mut column =
            v_flex().gap_2().child(div().text_xs().text_color(theme.muted_foreground).child(t("drawer-memory-hint")));
        if let Some(error) = &self.memory_error {
            column = column.child(div().text_xs().text_color(theme.danger_foreground).child(error.clone()));
        }
        if self.pending_memories.is_empty() {
            column = column.child(div().text_sm().child(t("memory-pending-empty")));
        }
        for (index, memory) in self.pending_memories.iter().enumerate() {
            let id = memory.id.clone();
            let content = memory.content.clone();
            let editing = self.editing_memory.as_ref() == Some(&id);
            let scope = match memory.scope {
                kith_protocol::memory::MemoryScope::Global => t("memory-scope-global"),
                kith_protocol::memory::MemoryScope::Project => t("memory-scope-project"),
            };
            let mut card = v_flex()
                .gap_1()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.border)
                .p_2()
                .child(div().text_xs().text_color(theme.muted_foreground).child(scope));
            if editing {
                let save_id = id.clone();
                card = card.child(Input::new(&self.memory_edit)).child(
                    h_flex()
                        .gap_1()
                        .child(Button::new(("memory-save", index)).small().primary().label(t("memory-save")).on_click(
                            cx.listener(move |this, _, _, cx| {
                                let content = this.memory_edit.read(cx).value().trim().to_owned();
                                if this
                                    .cmd_tx
                                    .unbounded_send(UiCmd::UpdateMemory { id: save_id.clone(), content })
                                    .is_err()
                                {
                                    this.memory_error = Some(t("settings-link-closed").to_string());
                                }
                                cx.notify();
                            }),
                        ))
                        .child(Button::new(("memory-cancel", index)).small().label(t("memory-cancel")).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.editing_memory = None;
                                cx.notify();
                            }),
                        )),
                );
            } else {
                let confirm_id = id.clone();
                let edit_id = id.clone();
                let edit_content = content.clone();
                let reject_id = id.clone();
                card = card.child(div().text_sm().child(content)).child(
                    h_flex()
                        .gap_1()
                        .child(
                            Button::new(("memory-confirm", index))
                                .small()
                                .primary()
                                .label(t("memory-confirm"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if this.cmd_tx.unbounded_send(UiCmd::ConfirmMemory(confirm_id.clone())).is_err() {
                                        this.memory_error = Some(t("settings-link-closed").to_string());
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(Button::new(("memory-edit", index)).small().label(t("memory-edit")).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.editing_memory = Some(edit_id.clone());
                                this.memory_edit.update(cx, |state, cx| {
                                    state.set_value(edit_content.clone(), window, cx);
                                });
                                cx.notify();
                            }),
                        ))
                        .child(Button::new(("memory-reject", index)).small().label(t("memory-reject")).on_click(
                            cx.listener(move |this, _, _, cx| {
                                if this.cmd_tx.unbounded_send(UiCmd::RejectMemory(reject_id.clone())).is_err() {
                                    this.memory_error = Some(t("settings-link-closed").to_string());
                                }
                                cx.notify();
                            }),
                        )),
                );
            }
            column = column.child(card);
        }
        column
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::AppView;
    use crate::live::UiUpdate;
    use crate::tabs::TabKind;
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, Focusable as _, TestAppContext};
    use kith_client::SessionSummary;
    use kith_protocol::ids::{ProjectId, SessionId};
    use std::fs;

    fn session_summary(id: &str, cwd: &std::path::Path) -> SessionSummary {
        SessionSummary {
            id: SessionId::new(id),
            project_id: ProjectId::new("coding"),
            title: Some(id.into()),
            archived_at: None,
            cwd: Some(cwd.display().to_string()),
            model: None,
            permission_mode: Default::default(),
            work_mode: Default::default(),
            status: "idle".into(),
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[gpui::test]
    fn remote_tree_ignores_local_files_and_old_connection_updates(cx: &mut TestAppContext) {
        use kith_protocol::files::{Browse, Contents, FileEntry};
        cx.update(gpui_kit::init);
        let repo = tempfile::tempdir().unwrap();
        fs::write(repo.path().join("local-only"), "B").unwrap();
        let (cmd_tx, _cmd_rx) = unbounded();
        let (old_tx, old_rx) = unbounded();
        let (tx, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx.clone(), old_rx), window, cx));
            view.update(cx, |view, cx| {
                *view = AppView::init_view((cmd_tx, rx), false, window, cx);
                view.server.remote = true;
            });
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        tx.unbounded_send((0, UiUpdate::Sessions(vec![session_summary("remote", repo.path())]))).unwrap();
        cx.run_until_parked();
        let _ = old_tx.unbounded_send((0, UiUpdate::Sessions(vec![session_summary("stale", repo.path())])));
        cx.run_until_parked();
        cx.update(|_, cx| {
            let view = app.read(cx);
            assert_eq!(view.current.as_ref().unwrap().as_str(), "remote");
            assert!(view.file_tree.rows().is_empty());
        });
        let session = SessionId::new("remote");
        let entry = FileEntry { rel_path: "server.rs".into(), name: "server.rs".into(), is_dir: false };
        let tree = Contents::Directory {
            path: repo.path().display().to_string(),
            parent: None,
            entries: vec![entry],
            truncated: false,
        };
        let req = Browse::Tree { session: session.clone(), path: String::new() };
        tx.unbounded_send((0, UiUpdate::Browsed(req, None, Ok(tree)))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert_eq!(app.read(cx).file_tree.rows()[0].name, "server.rs");
            app.update(cx, |view, cx| view.open_file_tab("server.rs", cx));
            window.render_frame(cx);
        });
        let req = Browse::Preview { session, path: "server.rs".into() };
        let preview = Contents::Text { text: Some("fn remote() {}".into()) };
        tx.unbounded_send((0, UiUpdate::Browsed(req, None, Ok(preview)))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(app.read(cx).file_previews.contains_key(&repo.path().join("server.rs")));
            app.update(cx, |view, cx| view.add_project(window, cx));
            window.render_frame(cx);
            app.update(cx, |view, cx| {
                view.open_settings_at(crate::settings_config::SettingsTab::Connection, None, window, cx);
            });
            window.render_frame(cx);
            window.click("server-local", cx);
            window.render_frame(cx);
            assert!(app.read(cx).server.remote);
        });
    }

    #[gpui::test]
    fn clicking_tree_rows_expands_directories_and_opens_preview_tabs(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);

        let repo_a = tempfile::tempdir().unwrap();
        fs::create_dir(repo_a.path().join("src")).unwrap();
        fs::write(repo_a.path().join("src/main.rs"), "fn main() {}\n").unwrap();
        fs::write(repo_a.path().join("README.md"), "# Repo A\n").unwrap();

        let repo_b = tempfile::tempdir().unwrap();
        fs::write(repo_b.path().join("notes.txt"), "hello\n").unwrap();

        let (cmd_tx, _cmd_rx) = unbounded();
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
                UiUpdate::Sessions(vec![session_summary("s1", repo_a.path()), session_summary("s2", repo_b.path())]),
            ))
            .unwrap();
        cx.run_until_parked();

        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| view.show_files(cx));
            window.render_frame(cx);
        });
        cx.run_until_parked();

        // Top level: index 0 is `src/` (dir), index 1 is `README.md` (file).
        cx.update(|window, cx| {
            window.click(("file-tree-row", 0usize), cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();

        cx.update(|_, cx| {
            let paths: Vec<String> = app.read(cx).file_tree.rows().iter().map(|r| r.rel_path.clone()).collect();
            assert_eq!(paths, vec!["src", "src/main.rs", "README.md"]);
        });

        // Clicking `src/main.rs` (index 1) opens a preview tab; clicking it again reuses that tab.
        for row in [1usize, 2, 1] {
            cx.update(|window, cx| {
                window.click(("file-tree-row", row), cx);
                window.render_frame(cx);
            });
            cx.run_until_parked();
        }

        cx.update(|_, cx| {
            let view = app.read(cx);
            let tabs = view.current_tabs().unwrap();
            assert_eq!(tabs.tabs.len(), 2);
            assert_eq!(tabs.active_tab(), Some(&TabKind::File { rel_path: "src/main.rs".into() }));
            assert!(view.composer.read(cx).value().is_empty());
        });

        // The context-menu action still references a file in the composer.
        cx.update(|window, cx| {
            app.update(cx, |view, cx| view.reference_file("README.md", window, cx));
        });
        cx.update(|window, cx| {
            let view = app.read(cx);
            assert_eq!(view.composer.read(cx).value().as_ref(), "@README.md ");
            assert!(view.composer.focus_handle(cx).is_focused(window));
        });

        // Switching to another session refreshes the tree and swaps in that session's (empty) tab set.
        cx.update(|window, cx| {
            app.update(cx, |view, cx| view.open_session(SessionId::new("s2"), cx));
            window.render_frame(cx);
        });
        cx.run_until_parked();

        cx.update(|_, cx| {
            let paths: Vec<String> = app.read(cx).file_tree.rows().iter().map(|r| r.rel_path.clone()).collect();
            assert_eq!(paths, vec!["notes.txt"]);
            assert!(app.read(cx).current_tabs().is_none_or(|tabs| tabs.tabs.is_empty()));
        });

        // Adding a file on disk and clicking refresh picks it up.
        fs::write(repo_b.path().join("added.rs"), "pub fn ok() {}\n").unwrap();
        cx.update(|window, cx| {
            window.click("files-refresh", cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();

        cx.update(|_, cx| {
            let paths: Vec<String> = app.read(cx).file_tree.rows().iter().map(|r| r.rel_path.clone()).collect();
            assert_eq!(paths, vec!["added.rs", "notes.txt"]);
        });
    }

    #[gpui::test]
    fn approval_card_and_tool_cards_render_edit_and_write_diffs(cx: &mut TestAppContext) {
        use gpui_kit::component::WindowExt as _;
        use gpui_kit::component::diff::DiffMode;
        use kith_protocol::event::{AgentEvent, EventEnvelope, ItemDone, ItemStart, ResolvedBy};
        use kith_protocol::ids::{ItemId, PermissionRequestId, ToolCallId};
        use kith_protocol::permission::{PermissionRequest, Risk};
        use serde_json::json;

        cx.update(gpui_kit::init);

        let repo = tempfile::tempdir().unwrap();
        fs::write(repo.path().join("lib.rs"), "pub fn greet() -> &'static str {\n    \"old\"\n}\n").unwrap();

        let (cmd_tx, _cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();

        let sid = SessionId::new("s1");
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![session_summary("s1", repo.path())]))).unwrap();

        let edit_call_id = ToolCallId::new("call-edit");
        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(EventEnvelope {
                    session_id: sid.clone(),
                    seq: 1,
                    ts: 0,
                    event: AgentEvent::ItemStarted {
                        item_id: ItemId::new("item-1"),
                        item: ItemStart::ToolCall {
                            tool_call_id: edit_call_id.clone(),
                            name: "edit".into(),
                            input: json!({
                                "path": "lib.rs",
                                "old_string": "\"old\"",
                                "new_string": "\"new\"",
                            }),
                        },
                    },
                }),
            ))
            .unwrap();

        let perm_id = PermissionRequestId::new("perm-1");
        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(EventEnvelope {
                    session_id: sid.clone(),
                    seq: 2,
                    ts: 0,
                    event: AgentEvent::PermissionRequested {
                        request: PermissionRequest {
                            id: perm_id.clone(),
                            session_id: sid.clone(),
                            tool_call_id: edit_call_id.clone(),
                            tool: "edit".into(),
                            action: "fs.write".into(),
                            resource: repo.path().join("lib.rs").display().to_string(),
                            risk: Risk::LocalWrite,
                            summary: "Edit lib.rs".into(),
                            subagent: None,
                        },
                    },
                }),
            ))
            .unwrap();
        cx.run_until_parked();

        // The approval card renders inline with the embedded diff and allows switching to Split mode.
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
            assert!(window.try_find("once").is_some());
            assert!(window.try_find("approval-diff-unified").is_some());
            assert!(window.try_find("approval-diff-split").is_some());
            window.click("approval-diff-split", cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();

        // Resolve the approval and complete the edit, then send a write call that overwrites `lib.rs`.
        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(EventEnvelope {
                    session_id: sid.clone(),
                    seq: 3,
                    ts: 0,
                    event: AgentEvent::PermissionResolved {
                        request_id: perm_id,
                        allowed: true,
                        by: ResolvedBy::Human,
                        reply: None,
                    },
                }),
            ))
            .unwrap();
        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(EventEnvelope {
                    session_id: sid.clone(),
                    seq: 4,
                    ts: 0,
                    event: AgentEvent::ItemCompleted {
                        item_id: ItemId::new("item-1"),
                        item: ItemDone::ToolCall {
                            tool_call_id: edit_call_id.clone(),
                            is_error: false,
                            summary: "edited lib.rs".into(),
                        },
                    },
                }),
            ))
            .unwrap();

        let write_call_id = ToolCallId::new("call-write");
        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(EventEnvelope {
                    session_id: sid.clone(),
                    seq: 5,
                    ts: 0,
                    event: AgentEvent::ItemStarted {
                        item_id: ItemId::new("item-2"),
                        item: ItemStart::ToolCall {
                            tool_call_id: write_call_id.clone(),
                            name: "write".into(),
                            input: json!({
                                "path": "lib.rs",
                                "content": "pub fn greet() -> &'static str {\n    \"rewritten\"\n}\n",
                            }),
                        },
                    },
                }),
            ))
            .unwrap();
        cx.run_until_parked();

        // Simulate disk mutation after ItemStarted; the captured before snapshot keeps the overwrite diff intact.
        fs::write(repo.path().join("lib.rs"), "pub fn greet() -> &'static str {\n    \"rewritten\"\n}\n").unwrap();
        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(EventEnvelope {
                    session_id: sid,
                    seq: 6,
                    ts: 0,
                    event: AgentEvent::ItemCompleted {
                        item_id: ItemId::new("item-2"),
                        item: ItemDone::ToolCall {
                            tool_call_id: write_call_id.clone(),
                            is_error: false,
                            summary: "wrote lib.rs".into(),
                        },
                    },
                }),
            ))
            .unwrap();
        cx.run_until_parked();

        // Expand both tool cards in the activity drawer and verify diff rendering and mode toggle.
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(app.read(cx).approval.is_none());
            assert!(!app.read(cx).transcript.prompts[0].is_pending());
            window.click(("tool-details", 0usize), cx);
            window.click(("tool-details", 1usize), cx);
            window.render_frame(cx);
            assert!(window.try_find(("tool-diff-split", 0usize)).is_some());
            assert!(window.try_find(("tool-diff-split", 1usize)).is_some());
            window.click(("tool-diff-split", 1usize), cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();

        cx.update(|_, cx| {
            let view = app.read(cx);
            let edit_cached = view.tool_diffs.get(&edit_call_id).unwrap();
            assert_eq!((edit_cached.additions, edit_cached.deletions), (1, 1));
            let write_cached = view.tool_diffs.get(&write_call_id).unwrap();
            assert_eq!((write_cached.additions, write_cached.deletions), (1, 1));
            assert_eq!(write_cached.state.read(cx).mode(), DiffMode::Split);
        });
    }

    #[gpui::test]
    fn inline_diff_starts_collapsed_expands_and_survives_snapshot_restore(cx: &mut TestAppContext) {
        use kith_client::SessionSnapshot;
        use kith_protocol::ids::ToolCallId;
        use kith_protocol::message::{ContentBlock, Message, Role};
        use serde_json::json;

        cx.update(gpui_kit::init);
        let repo = tempfile::tempdir().unwrap();
        let (cmd_tx, _cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let call = ToolCallId::new("call-edit");
        let snapshot = SessionSnapshot {
            id: SessionId::new("s1"),
            project_id: ProjectId::new("coding"),
            title: None,
            cwd: Some(repo.path().display().to_string()),
            model: None,
            permission_mode: Default::default(),
            work_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 2,
            messages: vec![
                Message::assistant(vec![ContentBlock::ToolUse {
                    id: call.clone(),
                    name: "edit".into(),
                    input: json!({"path": "lib.rs", "old_string": "old", "new_string": "new"}),
                }]),
                Message {
                    role: Role::User,
                    content: vec![ContentBlock::ToolResult {
                        tool_use_id: call.clone(),
                        content: "edited".into(),
                        is_error: false,
                    }],
                },
            ],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            resolved_prompts: vec![],
        };
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![session_summary("s1", repo.path())]))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::Snapshot(snapshot.clone()))).unwrap();
        cx.run_until_parked();

        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            assert!(window.try_find(("file-card-header", 0usize)).is_some());
            assert!(window.try_find(("inline-diff-split", 0usize)).is_none());
            window.click(("file-card-header", 0usize), cx);
            window.render_frame(cx);
            assert!(window.try_find(("inline-diff-split", 0usize)).is_some());
            window.click(("file-card-header", 0usize), cx);
            window.render_frame(cx);
            assert!(window.try_find(("inline-diff-split", 0usize)).is_none());
        });

        // A reconnect replays the snapshot; the card is rebuilt from history and can open its diff tab.
        update_tx.unbounded_send((0, UiUpdate::Snapshot(snapshot))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(("file-card-header", 0usize)).is_some());
            window.click(("file-card-tab", 0usize), cx);
            window.render_frame(cx);
        });
        cx.update(|_, cx| {
            let view = app.read(cx);
            assert!(matches!(view.current_tabs().and_then(|t| t.active_tab()), Some(TabKind::Diff { tool, .. }) if *tool == call));
            let cached = view.tool_diffs.get(&call).unwrap();
            assert_eq!((cached.additions, cached.deletions), (1, 1));
        });
    }
}
