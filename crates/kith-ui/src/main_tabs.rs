use super::app::{AppView, CachedGitDiff, CachedToolDiff};
use super::i18n::t;
use super::tabs::{SessionTabs, TabKind, preview_language};
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{Diff, DiffChangeIndicator, DiffMode, DiffState};
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::{ActiveTheme as _, IconName, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use kith_protocol::ids::ToolCallId;
use kith_protocol::owner::{DiffChangeStyle, PreviewLayout};

fn diff_button(id: impl Into<ElementId>, icon: gpui_kit::assets::IconName, hint: &str, selected: bool) -> Button {
    let label = t(hint);
    Button::new(id)
        .ghost()
        .small()
        .icon(icon)
        .w(px(tokens::SPACE_6))
        .h(px(tokens::SPACE_6))
        .rounded(px(tokens::RADIUS_PILL))
        .selected(selected)
        .toggled(selected)
        .accessibility_label(label.clone())
        .tooltip(label)
}

pub(super) fn diff_wrap_button(id: impl Into<ElementId>, enabled: bool) -> Button {
    diff_button(id, gpui_kit::assets::IconName::TextWrap, "diff-soft-wrap", enabled)
}

pub(super) fn diff_mode_button(id: impl Into<ElementId>, target: DiffMode, mode: DiffMode) -> Button {
    let (icon, hint) = if target == DiffMode::Unified {
        (gpui_kit::assets::IconName::Rows2, "diff-mode-unified")
    } else {
        (gpui_kit::assets::IconName::Columns2, "diff-mode-split")
    };
    diff_button(id, icon, hint, target == mode)
}

/// Build a diff view with the user's selected change-marker style.
pub(super) fn styled_diff(state: &Entity<DiffState>, style: DiffChangeStyle) -> Diff {
    let (indicator, background) = match style {
        DiffChangeStyle::Both => (DiffChangeIndicator::Signs, true),
        DiffChangeStyle::Color => (DiffChangeIndicator::Bars, true),
        DiffChangeStyle::Signs => (DiffChangeIndicator::Signs, false),
    };
    Diff::new(state).change_indicator(indicator).change_background(background)
}

impl AppView {
    pub(super) fn current_tabs(&self) -> Option<&SessionTabs> {
        self.current.as_ref().and_then(|id| self.tabs.get(id))
    }

    fn current_tabs_mut(&mut self) -> Option<&mut SessionTabs> {
        let id = self.current.clone()?;
        Some(self.tabs.entry(id).or_default())
    }

    pub(super) fn preview_layout(&self) -> PreviewLayout {
        self.current_tabs().and_then(|tabs| tabs.layout).unwrap_or(self.owner_config.display.preview_layout)
    }

    pub(super) fn toggle_preview_layout(&mut self, cx: &mut Context<Self>) {
        let next = match self.preview_layout() {
            PreviewLayout::Full => PreviewLayout::Split,
            PreviewLayout::Split => PreviewLayout::Full,
        };
        if let Some(tabs) = self.current_tabs_mut() {
            tabs.layout = Some(next);
        }
        cx.notify();
    }

    pub(super) fn show_conversation(&mut self, cx: &mut Context<Self>) {
        if let Some(tabs) = self.current_tabs_mut() {
            tabs.visible = false;
        }
        self.settings = None;
        cx.notify();
    }

    pub(super) fn reveal_tab(&self) {
        if let Some(tabs) = self.current_tabs().filter(|tabs| tabs.visible) {
            self.preview_scroll.scroll_to_item(tabs.active);
        }
    }

    pub(super) fn open_content(&mut self, kind: TabKind, cx: &mut Context<Self>) {
        if let Some(tabs) = self.current_tabs_mut() {
            tabs.open(kind);
        }
        self.reveal_tab();
        #[cfg(feature = "gpui")]
        self.refresh_preview();
        cx.notify();
    }

    /// Open (or jump to) the diff tab for an `edit` / `write` call in the current session.
    pub(super) fn open_diff_tab(&mut self, tool: &ToolCallId, cx: &mut Context<Self>) {
        let Some(line) = self.transcript.tool_by_id(tool) else { return };
        let path = line.input.get("path").and_then(serde_json::Value::as_str).unwrap_or(&line.name).to_owned();
        self.open_content(TabKind::Diff { tool: tool.clone(), path }, cx);
    }

    /// Open (or jump to) the Git diff tab for a staged or unstaged file in the session repo.
    pub(super) fn open_git_diff_tab(&mut self, rel_path: &str, staged: bool, cx: &mut Context<Self>) {
        self.open_content(TabKind::GitDiff { rel_path: rel_path.to_owned(), staged }, cx);
        self.request_git_diff(rel_path, staged);
    }

    /// Open (or jump to) a read-only preview of `rel_path` under the session's working directory.
    pub(super) fn open_file_tab(&mut self, rel_path: &str, cx: &mut Context<Self>) {
        self.open_content(TabKind::File { rel_path: rel_path.to_owned() }, cx);
    }

    pub(super) fn select_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(tabs) = self.current_tabs_mut() {
            tabs.select(index);
        }
        self.reveal_tab();
        if let Some(TabKind::GitDiff { rel_path, staged }) =
            self.current_tabs().and_then(|tabs| tabs.active_tab()).cloned()
            && !self.git_diffs.contains_key(&(rel_path.clone(), staged))
        {
            self.request_git_diff(&rel_path, staged);
        }
        #[cfg(feature = "gpui")]
        self.refresh_preview();
        cx.notify();
    }

    pub(super) fn close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(tabs) = self.current_tabs_mut() {
            tabs.close(index);
        }
        self.reveal_tab();
        #[cfg(feature = "gpui")]
        self.refresh_preview();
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

    /// Body of the active non-conversation tab.
    pub(super) fn render_tab_content(
        &mut self,
        kind: &TabKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        match kind {
            TabKind::Terminal => div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .text_ui()
                .text_color(theme.muted_foreground)
                .child(IconName::SquareTerminal)
                .child(t("drawer-terminal-empty"))
                .into_any_element(),
            TabKind::Artifact { rel_path } => {
                let mut body = v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .p_4()
                    .child(IconName::File)
                    .child(div().text_ui_medium().child(rel_path.clone()));
                if !cfg!(target_family = "wasm") && !self.file_tree.remote {
                    let path = rel_path.clone();
                    body = body.child(
                        Button::new("open-artifact")
                            .label(t("files-open-external"))
                            .on_click(cx.listener(move |this, _, _, cx| this.open_external(&path, cx))),
                    );
                } else {
                    body = body.child(
                        div().text_ui().text_color(theme.muted_foreground).child(t("files-preview-unavailable")),
                    );
                }
                body.into_any_element()
            }
            TabKind::Task(_) | TabKind::Todo(_) => {
                let Some((label, state, output)) = self.task_detail(kind) else {
                    return unavailable(cx);
                };
                div()
                    .id("task-detail")
                    .size_full()
                    .overflow_y_scroll()
                    .p_4()
                    .child(
                        v_flex()
                            .gap_3()
                            .child(div().text_ui_medium().text_color(theme.muted_foreground).child(t(state)))
                            .child(div().text_body().child(label.to_owned()))
                            .children(output.map(|text| {
                                div().border_t_1().border_color(theme.border).pt_3().text_body().child(text.to_owned())
                            })),
                    )
                    .into_any_element()
            }
            TabKind::Diff { tool, path } => {
                let Some(diff) = self.tool_diff(tool, cx) else {
                    return unavailable(cx);
                };
                self.render_diff_pane(path, None, &diff, cx)
            }
            TabKind::GitDiff { rel_path, staged } => {
                let key = (rel_path.clone(), *staged);
                match self.git_diffs.get(&key).cloned() {
                    Some(CachedGitDiff::Ready(diff)) => self.render_diff_pane(rel_path, Some(*staged), &diff, cx),
                    Some(CachedGitDiff::Loading) => diff_status_message("diff-loading", cx),
                    Some(CachedGitDiff::Binary) => diff_status_message("diff-binary", cx),
                    Some(CachedGitDiff::Empty) => diff_status_message("diff-empty", cx),
                    Some(CachedGitDiff::Unavailable) => unavailable(cx),
                    None => {
                        self.request_git_diff(rel_path, *staged);
                        diff_status_message("diff-loading", cx)
                    }
                }
            }
            TabKind::File { rel_path } => {
                let Some(state) = self.file_preview(rel_path, window, cx) else {
                    return unavailable(cx);
                };
                v_flex()
                    .size_full()
                    .min_h_0()
                    .min_w_0()
                    .px(px(tokens::SPACE_4))
                    .pt(px(tokens::SPACE_3))
                    .pb(px(tokens::SPACE_2))
                    .gap(px(tokens::SPACE_2))
                    .child(
                        div()
                            .id("file-preview-path")
                            .test_support()
                            .flex_none()
                            .w_full()
                            .min_w_0()
                            .truncate()
                            .text_ui_small()
                            .text_color(theme.muted_foreground)
                            .child(rel_path.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .overflow_hidden()
                            .child(Editor::new(&state).text_size(tokens::code_size(&theme)).readonly(true).h_full()),
                    )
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
    fn render_diff_pane(
        &self,
        path: &str,
        staged: Option<bool>,
        diff: &CachedToolDiff,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let mode = diff.state.read(cx).mode();
        let unified = diff.state.clone();
        let split = diff.state.clone();
        let mut header = h_flex().w_full().min_w_0().gap(px(tokens::SPACE_2)).items_center();
        if let Some(staged) = staged {
            let badge_key = if staged { "drawer-git-staged" } else { "drawer-git-unstaged" };
            let badge_color = if staged { theme.success_foreground } else { theme.warning_foreground };
            header = header.child(
                div()
                    .flex_none()
                    .px(px(tokens::SPACE_1_5))
                    .py(px(1.))
                    .rounded(px(tokens::BADGE_RADIUS))
                    .bg(kit.layer_01)
                    .text_caption()
                    .text_color(badge_color)
                    .child(t(badge_key)),
            );
        }
        header = header
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_ui_small()
                    .text_color(theme.muted_foreground)
                    .child(path.to_owned()),
            )
            .child(
                div()
                    .flex_none()
                    .text_ui_small()
                    .text_color(theme.success_foreground)
                    .child(format!("+{}", diff.additions)),
            )
            .child(
                div()
                    .flex_none()
                    .text_ui_small()
                    .text_color(theme.danger_foreground)
                    .child(format!("-{}", diff.deletions)),
            )
            .child(diff_wrap_button("tab-diff-wrap", self.diff_soft_wrap).on_click(cx.listener(|this, _, _, cx| {
                this.diff_soft_wrap = !this.diff_soft_wrap;
                cx.notify();
            })))
            .child(diff_mode_button("tab-diff-unified", DiffMode::Unified, mode).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.diff_mode = DiffMode::Unified;
                    unified.update(cx, |s, cx| s.set_mode(DiffMode::Unified, cx));
                    cx.notify();
                },
            )))
            .child(diff_mode_button("tab-diff-split", DiffMode::Split, mode).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.diff_mode = DiffMode::Split;
                    split.update(cx, |s, cx| s.set_mode(DiffMode::Split, cx));
                    cx.notify();
                },
            )));
        v_flex()
            .size_full()
            .min_h_0()
            .p(px(tokens::SPACE_3))
            .gap(px(tokens::SPACE_2))
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .rounded(px(tokens::CODE_BLOCK_RADIUS))
                    .border_1()
                    .border_color(theme.border)
                    .overflow_hidden()
                    .child(
                        styled_diff(&diff.state, self.owner_config.display.diff_changes)
                            .soft_wrap(self.diff_soft_wrap)
                            .size_full(),
                    ),
            )
            .into_any_element()
    }
}

fn unavailable(cx: &mut Context<AppView>) -> AnyElement {
    diff_status_message("files-preview-unavailable", cx)
}

fn diff_status_message(key: &str, cx: &mut Context<AppView>) -> AnyElement {
    div().p(px(tokens::SPACE_4)).text_ui().text_color(cx.theme().muted_foreground).child(t(key)).into_any_element()
}
