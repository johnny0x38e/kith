use super::app::AppView;
use super::i18n::t;
use super::tabs::{SessionTabs, TabKind, preview_language};
use crate::theme::{KithTextStyle as _, tokens};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{Diff, DiffMode};
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, IconName, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use kith_protocol::ids::ToolCallId;

impl AppView {
    pub(super) fn current_tabs(&self) -> Option<&SessionTabs> {
        self.current.as_ref().and_then(|id| self.tabs.get(id))
    }

    fn current_tabs_mut(&mut self) -> Option<&mut SessionTabs> {
        let id = self.current.clone()?;
        Some(self.tabs.entry(id).or_default())
    }

    /// Open (or jump to) the diff tab for an `edit` / `write` call in the current session.
    pub(super) fn open_diff_tab(&mut self, tool: &ToolCallId, cx: &mut Context<Self>) {
        let Some(line) = self.transcript.tool_by_id(tool) else { return };
        let path = line.input.get("path").and_then(serde_json::Value::as_str).unwrap_or(&line.name).to_owned();
        let kind = TabKind::Diff { tool: tool.clone(), path };
        self.session_actions = None;
        if let Some(tabs) = self.current_tabs_mut() {
            tabs.open(kind);
        }
        cx.notify();
    }

    /// Open (or jump to) a read-only preview of `rel_path` under the session's working directory.
    pub(super) fn open_file_tab(&mut self, rel_path: &str, cx: &mut Context<Self>) {
        let kind = TabKind::File { rel_path: rel_path.to_owned() };
        self.session_actions = None;
        if let Some(tabs) = self.current_tabs_mut() {
            tabs.open(kind);
        }
        #[cfg(feature = "gpui")]
        self.refresh_preview();
        cx.notify();
    }

    pub(super) fn select_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(tabs) = self.current_tabs_mut() {
            tabs.select(index);
        }
        #[cfg(feature = "gpui")]
        self.refresh_preview();
        cx.notify();
    }

    pub(super) fn close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(tabs) = self.current_tabs_mut() {
            tabs.close(index);
        }
        cx.notify();
    }

    /// Open a file from the tree with the system's default application (desktop only).
    pub(super) fn open_external(&self, rel_path: &str, cx: &mut Context<Self>) {
        if self.file_tree.remote {
            return;
        }
        if let Some(root) = self.file_tree.root() {
            cx.open_with_system(&root.join(rel_path));
        }
    }

    pub(super) fn render_tab_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = self.current_tabs().cloned().unwrap_or_default();
        let mut bar = TabBar::new("main-tabs")
            .small()
            .selected_index(tabs.active)
            .on_click(cx.listener(|this, ix: &usize, _, cx| this.select_tab(*ix, cx)))
            .child(Tab::new().label(t("tab-conversation")));
        for (ix, kind) in tabs.tabs.iter().enumerate() {
            let index = ix + 1;
            bar = bar.child(
                Tab::new().label(kind.title()).suffix(
                    Button::new(("tab-close", index))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .tooltip(t("tab-close"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.close_tab(index, cx);
                        })),
                ),
            );
        }
        bar
    }

    /// Body of the active non-conversation tab.
    pub(super) fn render_tab_content(
        &mut self,
        kind: &TabKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        match kind {
            TabKind::Diff { tool, .. } => {
                let Some(diff) = self.tool_diff(tool, cx) else {
                    return unavailable(cx);
                };
                let mode = diff.state.read(cx).mode();
                let unified = diff.state.clone();
                let split = diff.state.clone();
                v_flex()
                    .size_full()
                    .min_h_0()
                    .p(px(tokens::SPACE_3))
                    .gap(px(tokens::SPACE_2))
                    .child(
                        h_flex()
                            .gap(px(tokens::SPACE_2))
                            .items_center()
                            .child(
                                div()
                                    .text_ui_small()
                                    .text_color(theme.success_foreground)
                                    .child(format!("+{}", diff.additions)),
                            )
                            .child(
                                div()
                                    .text_ui_small()
                                    .text_color(theme.danger_foreground)
                                    .child(format!("-{}", diff.deletions)),
                            )
                            .child(div().flex_1())
                            .child(
                                Button::new("tab-diff-unified")
                                    .ghost()
                                    .xsmall()
                                    .selected(mode == DiffMode::Unified)
                                    .label(t("diff-mode-unified"))
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        unified.update(cx, |s, cx| s.set_mode(DiffMode::Unified, cx));
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("tab-diff-split")
                                    .ghost()
                                    .xsmall()
                                    .selected(mode == DiffMode::Split)
                                    .label(t("diff-mode-split"))
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        split.update(cx, |s, cx| s.set_mode(DiffMode::Split, cx));
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .rounded(px(tokens::RADIUS_LG))
                            .border_1()
                            .border_color(theme.border)
                            .overflow_hidden()
                            .child(Diff::new(&diff.state).soft_wrap(true).size_full()),
                    )
                    .into_any_element()
            }
            TabKind::File { rel_path } => {
                let Some(state) = self.file_preview(rel_path, window, cx) else {
                    return unavailable(cx);
                };
                div()
                    .size_full()
                    .min_h_0()
                    .p(px(tokens::SPACE_2))
                    .child(Editor::new(&state).readonly(true).h_full())
                    .into_any_element()
            }
        }
    }

    fn file_preview(
        &mut self,
        rel_path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<EditorState>> {
        let root = self.file_tree.root()?.to_path_buf();
        let key = root.join(rel_path);
        if let Some(state) = self.file_previews.get(&key) {
            return Some(state.clone());
        }
        if self.file_tree.remote {
            return None;
        }
        let text = super::diff::read_local_file(rel_path, Some(&root))?;
        let language = preview_language(rel_path);
        let state = cx.new(|cx| EditorState::new(window, cx).language(language).line_number(true).default_value(text));
        self.file_previews.insert(key, state.clone());
        Some(state)
    }
}

fn unavailable(cx: &mut Context<AppView>) -> AnyElement {
    div()
        .p(px(tokens::SPACE_4))
        .text_ui()
        .text_color(cx.theme().muted_foreground)
        .child(t("files-preview-unavailable"))
        .into_any_element()
}
