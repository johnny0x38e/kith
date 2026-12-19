use super::app::AppView;
use super::i18n::t;
use super::live::UiCmd;
use super::tabs::{TabKind, preview_language};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{EditorState, Input, InputState};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use kith_protocol::files::{Browse, Contents};
use kith_protocol::ids::ToolCallId;

pub(super) struct FolderPicker {
    input: Entity<InputState>,
    requested: Option<String>,
    listing: Option<Contents>,
}

impl FolderPicker {
    pub fn new(window: &mut Window, cx: &mut Context<AppView>) -> Self {
        Self { input: cx.new(|cx| InputState::new(window, cx).default_value("~")), requested: None, listing: None }
    }
}

impl AppView {
    pub(super) fn browse_folder(&mut self, path: String) {
        if let Some(page) = &mut self.settings {
            page.picker.requested = Some(path.clone());
            page.picker.listing = None;
            page.error = None;
            let _ = self.cmd_tx.unbounded_send(UiCmd::Browse(Browse::Folders { path }, None));
        }
    }

    pub(super) fn folder_panel(&self, picker: &FolderPicker, cx: &mut Context<Self>) -> AnyElement {
        let input = picker.input.clone();
        let mut buttons = h_flex().gap_2().child(Button::new("browse").small().label(t("server-browse")).on_click(
            cx.listener(move |this, _, _, cx| {
                this.browse_folder(input.read(cx).value().trim().to_owned());
                cx.notify();
            }),
        ));
        let mut rows = v_flex().gap_1();
        if let Some(Contents::Directory { path, parent, entries, truncated, .. }) = &picker.listing {
            if let Some(parent) = parent.clone() {
                buttons = buttons.child(Button::new("up").small().label(t("server-parent")).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.browse_folder(parent.clone());
                        cx.notify();
                    },
                )));
            }
            let selected = path.clone();
            buttons = buttons.child(Button::new("add-folder").small().primary().label(t("server-use")).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.settings = None;
                    this.send_add_project(selected.clone(), cx);
                }),
            ));
            rows = rows.child(path.clone());
            for (index, entry) in entries.iter().enumerate() {
                let sep = if path.contains('\\') && !path.starts_with('/') { '\\' } else { '/' };
                let child = format!("{}{sep}{}", path.trim_end_matches(sep), entry.name);
                rows = rows.child(Button::new(("folder", index)).small().ghost().label(entry.name.clone()).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.browse_folder(child.clone());
                        cx.notify();
                    }),
                ));
            }
            if *truncated {
                rows = rows.child(t("files-truncated"));
            }
        }
        v_flex()
            .gap_2()
            .child(t("sidebar-add-project"))
            .child(Input::new(&picker.input))
            .child(buttons)
            .child(div().id("server-folders").max_h(px(240.)).overflow_y_scroll().child(rows))
            .into_any_element()
    }

    pub(super) fn load_tree(&self, path: &str) {
        if let Some(session) = self.current.clone() {
            let _ = self.cmd_tx.unbounded_send(UiCmd::Browse(Browse::Tree { session, path: path.into() }, None));
        }
    }

    pub(super) fn refresh_preview(&mut self) {
        if self.server.remote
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
                let Some(page) = self.settings.as_mut() else { return };
                if page.picker.requested.as_ref() != Some(&path) {
                    return;
                }
                match result {
                    Ok(listing) => {
                        if let Contents::Directory { path, .. } = &listing {
                            page.picker.input.update(cx, |s, cx| s.set_value(path.clone(), window, cx));
                        }
                        page.picker.listing = Some(listing);
                    }
                    Err(err) => page.error = Some(err),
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
                    if let Ok(Contents::Text { text: Some(text) }) = result {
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
