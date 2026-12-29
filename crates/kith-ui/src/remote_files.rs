use super::app::AppView;
use super::i18n::{t, t_args};
use super::live::UiCmd;
use super::session_actions::{dialog_actions, dialog_form, form_dialog_content, titled_dialog};
use super::tabs::{TabKind, is_markdown_path, preview_language};
use super::tooltip::CaptionTooltipExt as _;
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use futures::channel::mpsc::UnboundedSender;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{EditorState, Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::text::TextViewState;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::files::{Browse, Contents};
use kith_protocol::ids::ToolCallId;

pub(super) struct FolderPickerDialog {
    app: WeakEntity<AppView>,
    tx: UnboundedSender<UiCmd>,
    service_label: String,
    os_id: String,
    input: Entity<InputState>,
    requested: Option<String>,
    listing: Option<Contents>,
    loading: bool,
    error: Option<String>,
    show_hidden: bool,
    _enter: Subscription,
}

impl FolderPickerDialog {
    fn new(
        app: WeakEntity<AppView>,
        tx: UnboundedSender<UiCmd>,
        service_label: String,
        os_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).default_value("~"));
        let _enter = cx.subscribe_in(&input, window, |this, input, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                let target = input.read(cx).value().trim().to_owned();
                this.browse(target, window, cx);
            }
        });
        Self {
            app,
            tx,
            service_label,
            os_id,
            input,
            requested: None,
            listing: None,
            loading: false,
            error: None,
            show_hidden: false,
            _enter,
        }
    }

    fn browse(&mut self, path: String, _window: &mut Window, cx: &mut Context<Self>) {
        let path = if path.is_empty() { "~".to_owned() } else { path };
        self.requested = Some(path.clone());
        self.loading = true;
        self.error = None;
        if self.tx.unbounded_send(UiCmd::Browse(Browse::Folders { path }, None)).is_err() {
            self.loading = false;
            let err = t("settings-link-closed").to_string();
            self.error = Some(err);
        }
        cx.notify();
    }

    fn receive(&mut self, path: String, result: Result<Contents, String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.requested.as_ref() != Some(&path) {
            return;
        }
        self.loading = false;
        match result {
            Ok(listing) => {
                if let Contents::Directory { path, .. } = &listing {
                    self.input.update(cx, |state, cx| state.set_value(path.clone(), window, cx));
                }
                self.listing = Some(listing);
                self.error = None;
            }
            Err(err) => {
                self.error = Some(err);
            }
        }
        cx.notify();
    }
}

impl Render for FolderPickerDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let (current_path, parent, entries, truncated) = match &self.listing {
            Some(Contents::Directory { path, parent, entries, truncated, .. }) => {
                (Some(path.clone()), parent.clone(), entries.as_slice(), *truncated)
            }
            _ => (None, None, &[][..], false),
        };
        let visible_entries: Vec<_> =
            entries.iter().filter(|entry| self.show_hidden || !entry.name.starts_with('.')).collect();
        let hidden_count = entries.len().saturating_sub(visible_entries.len());

        let service_banner = h_flex()
            .w_full()
            .items_center()
            .gap(px(tokens::SPACE_2))
            .px(px(tokens::SPACE_3))
            .py(px(tokens::SPACE_1_5))
            .rounded(px(tokens::CONTROL_RADIUS))
            .bg(kit.layer_02)
            .child(super::os_icon::os_icon(&self.os_id, 14., theme.foreground))
            .child(div().flex_none().text_ui_small().font_weight(FontWeight::MEDIUM).child(self.service_label.clone()))
            .when_some(current_path.clone(), |row, path| {
                row.child(div().flex_none().text_caption().text_color(kit.text_faint).child("·")).child(
                    div().flex_1().min_w_0().truncate().text_caption().text_color(theme.kit().text_muted).child(path),
                )
            });

        let up_parent = parent.clone();
        let go_input = self.input.clone();
        let path_bar = h_flex()
            .w_full()
            .items_center()
            .gap(px(tokens::SPACE_1_5))
            .child(
                Button::new("folder-up")
                    .outline()
                    .h(px(tokens::SETTINGS_CONTROL_HEIGHT))
                    .w(px(tokens::SETTINGS_CONTROL_HEIGHT))
                    .rounded(px(tokens::CONTROL_RADIUS))
                    .icon(IconName::ArrowUp)
                    .caption_tooltip(t("server-parent"))
                    .disabled(up_parent.is_none() || self.loading)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(parent) = up_parent.clone() {
                            this.browse(parent, window, cx);
                        }
                    })),
            )
            .child(
                crate::focus::attach_outside_blur(div().flex_1().min_w_0(), &self.input).child(Input::new(&self.input)),
            )
            .child(
                Button::new("folder-go")
                    .outline()
                    .h(px(tokens::SETTINGS_CONTROL_HEIGHT))
                    .rounded(px(tokens::CONTROL_RADIUS))
                    .label(t("server-browse"))
                    .disabled(self.loading)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let target = go_input.read(cx).value().trim().to_owned();
                        this.browse(target, window, cx);
                    })),
            );

        let count_text = if current_path.is_some() {
            let mut text = t_args(
                "files-subfolders-count",
                &[("count", kith_i18n::FluentValue::from(visible_entries.len() as u32))],
            )
            .to_string();
            if truncated {
                text.push_str(" · ");
                text.push_str(t("files-truncated").as_ref());
            }
            text
        } else {
            String::new()
        };
        let sub_bar = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap(px(tokens::SPACE_2))
            .child(div().min_w_0().truncate().text_caption().text_color(kit.text_faint).child(count_text))
            .child(
                h_flex()
                    .flex_none()
                    .items_center()
                    .gap(px(tokens::SPACE_2))
                    .child(div().text_caption().text_color(theme.kit().text_muted).child(t("files-show-hidden")))
                    .child(Switch::new("folder-show-hidden").checked(self.show_hidden).on_click(cx.listener(
                        |this, checked: &bool, _, cx| {
                            this.show_hidden = *checked;
                            cx.notify();
                        },
                    ))),
            );

        let mut list = v_flex().w_full();
        if self.loading {
            list = list.child(
                h_flex()
                    .w_full()
                    .h(px(120.))
                    .items_center()
                    .justify_center()
                    .text_ui_small()
                    .text_color(theme.kit().text_muted)
                    .child(t("files-loading-folders")),
            );
        } else if let Some(error) = &self.error
            && self.listing.is_none()
        {
            list = list.child(div().w_full().p(px(tokens::SPACE_3)).child(super::error_ui::error_card(
                "folder-picker-error",
                None,
                error.clone().into(),
                &theme,
                None,
            )));
        } else if visible_entries.is_empty() {
            let empty_key = if hidden_count > 0 { "files-only-hidden-subfolders" } else { "files-no-subfolders" };
            list =
                list.child(super::empty::empty_state_compact(gpui_kit::component::IconName::FolderOpen, t(empty_key)));
        } else if let Some(path) = &current_path {
            let sep = if path.contains('\\') && !path.starts_with('/') { '\\' } else { '/' };
            for (index, entry) in visible_entries.iter().enumerate() {
                let child = format!("{}{sep}{}", path.trim_end_matches(sep), entry.name);
                list = list.child(
                    h_flex()
                        .id(("folder", index))
                        .test_support()
                        .w_full()
                        .h(px(34.))
                        .px(px(tokens::SPACE_3))
                        .gap(px(tokens::SPACE_2 + 2.))
                        .items_center()
                        .cursor_pointer()
                        .when(index > 0, |row| row.border_t_1().border_color(kit.border_muted))
                        .hover(|style| style.bg(theme.sidebar_accent.opacity(0.65)))
                        .on_click(cx.listener(move |this, _, window, cx| this.browse(child.clone(), window, cx)))
                        .child(
                            Icon::new(IconName::FolderClosed)
                                .size(px(15.))
                                .flex_none()
                                .text_color(theme.kit().text_muted),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_ui_small()
                                .text_color(theme.foreground)
                                .child(entry.name.clone()),
                        )
                        .child(
                            Icon::new(IconName::ChevronRight)
                                .size(px(tokens::ICON_SIZE_SMALL))
                                .flex_none()
                                .text_color(kit.text_faint),
                        ),
                );
            }
        }

        let folder_box = div()
            .id("server-folders")
            .test_support()
            .w_full()
            .h(px(280.))
            .rounded(px(tokens::CARD_RADIUS))
            .border_1()
            .border_color(kit.border_muted)
            .bg(kit.layer_01)
            .overflow_hidden()
            .child(div().size_full().overflow_y_scrollbar().id("server-folders-scroll").child(list));

        let selected = current_path.clone();
        let footer = dialog_actions()
            .child(
                Button::new("folder-cancel")
                    .outline()
                    .h(px(tokens::DIALOG_ACTION_HEIGHT))
                    .rounded(px(tokens::CONTROL_RADIUS))
                    .label(t("server-cancel"))
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            )
            .child(
                Button::new("add-folder")
                    .primary()
                    .h(px(tokens::DIALOG_ACTION_HEIGHT))
                    .rounded(px(tokens::CONTROL_RADIUS))
                    .label(t("server-use"))
                    .disabled(selected.is_none() || self.loading)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let Some(path) = selected.clone() else { return };
                        let _ = this.app.update(cx, |view, cx| view.send_add_project(path, window, cx));
                        window.close_dialog(cx);
                    })),
            );

        let body = v_flex()
            .w_full()
            .gap(px(tokens::SPACE_3))
            .child(service_banner)
            .child(path_bar)
            .child(sub_bar)
            .child(folder_box);
        dialog_form(body, footer)
    }
}

impl AppView {
    pub(super) fn open_remote_folder_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.current_service_row();
        let service_label = current.label;
        let os_id = current.os_id;
        let app = cx.entity().downgrade();
        let tx = self.cmd_tx.clone();
        let dialog_view = cx.new(|cx| {
            let mut picker = FolderPickerDialog::new(app, tx, service_label, os_id, window, cx);
            picker.browse("~".into(), window, cx);
            picker
        });
        self.folder_picker = Some(dialog_view.downgrade());
        window.open_dialog(cx, move |dialog, _, cx| {
            let dialog = titled_dialog(dialog, t("sidebar-add-project"), cx);
            form_dialog_content(dialog, dialog_view.clone())
        });
    }

    pub(super) fn load_tree(&self, path: &str) {
        if let Some(session) = self.current.clone() {
            let _ = self.cmd_tx.unbounded_send(UiCmd::Browse(Browse::Tree { session, path: path.into() }, None));
        }
    }

    pub(super) fn refresh_preview(&mut self) {
        if self.file_tree.remote
            && let Some(TabKind::File { rel_path }) = self.current_tabs().and_then(|tabs| tabs.active_tab())
        {
            self.load_preview(rel_path, None);
        }
    }

    pub(super) fn load_preview(&self, path: &str, tool: Option<ToolCallId>) {
        if let Some(session) = self.current.clone() {
            let _ = self.cmd_tx.unbounded_send(UiCmd::Browse(Browse::Preview { session, path: path.into() }, tool));
        }
    }

    pub(super) fn load_before(&self, tool: &ToolCallId) {
        if let Some(session) = self.current.clone() {
            let _ = self
                .cmd_tx
                .unbounded_send(UiCmd::Browse(Browse::Before { session, tool: tool.clone() }, Some(tool.clone())));
        }
    }

    pub(super) fn receive_files(
        &mut self,
        req: Browse,
        tool: Option<ToolCallId>,
        result: Result<Contents, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match req {
            Browse::Folders { path } => {
                if let Some(picker) = self.folder_picker.clone() {
                    let _ = picker.update(cx, |picker, cx| picker.receive(path, result, window, cx));
                }
            }
            Browse::Tree { session, path } if self.current.as_ref() == Some(&session) => {
                for child in self.file_tree.receive(path, result) {
                    self.load_tree(&child);
                }
            }
            Browse::Before { session, .. } if self.current.as_ref() == Some(&session) => {
                if let Some(id) = tool
                    && let Ok(Contents::Text { text }) = result
                {
                    self.set_before(id, text, cx);
                }
            }
            Browse::Preview { session, path } if self.current.as_ref() == Some(&session) => {
                if let Some(id) = tool {
                    let Ok(Contents::Text { text }) = result else { return };
                    self.set_before(id, text, cx);
                } else if let Some(root) = self.file_tree.root() {
                    let key = self.preview_cache_key(root.join(&path));
                    self.file_previews.remove(&key);
                    self.file_preview_markdown.remove(&key);
                    self.file_preview_mode.remove(&key);
                    if let Ok(Contents::Text { text: Some(text) }) = result {
                        if is_markdown_path(&path) {
                            let markdown = cx.new(|cx| {
                                TextViewState::markdown(crate::markdown_preview::document_text(&text).as_ref(), cx)
                            });
                            self.file_preview_markdown.insert(key.clone(), markdown);
                        }
                        let state = cx.new(|cx| {
                            EditorState::new(window, cx)
                                .language(preview_language(&path))
                                .line_number(true)
                                .default_value(text)
                        });
                        self.file_previews.insert(key, state);
                    }
                }
            }
            _ => {}
        }
    }

    fn set_before(&mut self, id: ToolCallId, text: Option<String>, cx: &mut Context<Self>) {
        if let Some(line) = self.transcript.tools.iter_mut().rev().find(|line| line.id == id) {
            line.before = text;
            line.new_file = line.before.is_none();
        }
        self.forget_tool_diff(&id);
        if let Some(form) = self.approval.clone()
            && form.read(cx).request.tool_call_id == id
        {
            let request = form.read(cx).request.clone();
            let diff = self.build_approval_diff(&request, cx);
            form.update(cx, |form, cx| {
                form.diff = diff;
                cx.notify();
            });
        }
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use crate::app::AppView;
    use crate::live::{UiCmd, UiUpdate};
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, TestAppContext};
    use kith_protocol::files::{Browse, Contents, FileEntry};

    #[gpui::test]
    fn remote_folder_picker_opens_without_reentering_app_view_and_filters_hidden_folders(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (cmd_tx, mut cmd_rx) = unbounded();
        let (_tx, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();

        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.server.remote = true;
                view.server.id = Some("srv-fedora".into());
                view.server.name = "fedora".into();
                view.add_project(window, cx);
            });
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert!(
                std::iter::from_fn(|| cmd_rx.try_recv().ok())
                    .any(|cmd| matches!(cmd, UiCmd::Browse(Browse::Folders { path }, None) if path == "~"))
            );

            let listing = Contents::Directory {
                path: "/home/johnny".into(),
                parent: Some("/home".into()),
                entries: vec![
                    FileEntry {
                        rel_path: ".cache".into(),
                        name: ".cache".into(),
                        is_dir: true,
                        is_hidden: false,
                        ignored: false,
                    },
                    FileEntry {
                        rel_path: "Projects".into(),
                        name: "Projects".into(),
                        is_dir: true,
                        is_hidden: false,
                        ignored: false,
                    },
                ],
                truncated: false,
            };
            app.update(cx, |view, cx| {
                view.apply_update(
                    0,
                    UiUpdate::Browsed(Browse::Folders { path: "~".into() }, None, Ok(listing)),
                    window,
                    cx,
                );
            });
            window.render_frame(cx);

            // Hidden dotfiles are filtered out by default; only "Projects" renders.
            assert!(window.try_find(("folder", 0usize)).is_some());
            assert!(window.try_find(("folder", 1usize)).is_none());

            // Toggling "Show hidden" reveals ".cache" as well.
            window.click("folder-show-hidden", cx);
            window.render_frame(cx);
            assert!(window.try_find(("folder", 1usize)).is_some());

            // Adding the current directory sends AddProject and closes the dialog.
            window.click("add-folder", cx);
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
            assert!(
                std::iter::from_fn(|| cmd_rx.try_recv().ok())
                    .any(|cmd| matches!(cmd, UiCmd::AddProject(path) if path == "/home/johnny"))
            );
        });
    }
}
