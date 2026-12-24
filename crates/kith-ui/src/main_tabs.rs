use super::app::{AppView, CachedGitDiff, CachedToolDiff};
use super::empty::empty_state;
use super::i18n::t;
#[cfg(not(target_family = "wasm"))]
use super::i18n::t_args;
#[cfg(not(target_family = "wasm"))]
use super::live::UiCmd;
use super::tabs::{SessionTabs, TabKind, preview_language};
use super::tooltip::CaptionTooltipExt as _;
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{Diff, DiffChangeIndicator, DiffMode, DiffState};
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _, h_flex, v_flex,
};
use gpui_kit::*;
use kith_protocol::config::{DiffChangeStyle, PreviewLayout};
use kith_protocol::ids::ToolCallId;

struct TurnDiffNav {
    turn: u32,
    index: usize,
    total: usize,
    prev: Option<String>,
    next: Option<String>,
}

fn diff_button(
    id: impl Into<ElementId>,
    icon: gpui_kit::assets::IconName,
    hint: &str,
    selected: bool,
    compact: bool,
) -> Button {
    let label = t(hint);
    let size = if compact { tokens::MOBILE_SMALL_BUTTON } else { tokens::SPACE_6 };
    Button::new(id)
        .ghost()
        .small()
        .icon(icon)
        .w(px(size))
        .h(px(size))
        .rounded(px(tokens::RADIUS_PILL))
        .selected(selected)
        .toggled(selected)
        .accessibility_label(label.clone())
        .caption_tooltip(label)
}

pub(super) fn diff_wrap_button(id: impl Into<ElementId>, enabled: bool, compact: bool) -> Button {
    diff_button(id, gpui_kit::assets::IconName::TextWrap, "diff-soft-wrap", enabled, compact)
}

pub(super) fn diff_mode_button(id: impl Into<ElementId>, target: DiffMode, mode: DiffMode, compact: bool) -> Button {
    let (icon, hint) = if target == DiffMode::Unified {
        (gpui_kit::assets::IconName::Rows2, "diff-mode-unified")
    } else {
        (gpui_kit::assets::IconName::Columns2, "diff-mode-split")
    };
    diff_button(id, icon, hint, target == mode, compact)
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
        self.current_tabs().and_then(|tabs| tabs.layout).unwrap_or(self.ui_prefs.display.preview_layout)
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
        self.mobile.dismiss_overlay();
        if let Some(tabs) = self.current_tabs_mut() {
            tabs.open(kind);
        }
        self.reveal_tab();
        self.refresh_preview();
        cx.notify();
    }

    /// Open every diff in an inline file batch as its own tab, then focus the first.
    pub(super) fn open_batch_review(&mut self, tools: &[ToolCallId], cx: &mut Context<Self>) {
        let items: Vec<(ToolCallId, String)> = tools
            .iter()
            .filter_map(|tool| {
                let line = self.transcript.tool_by_id(tool)?;
                let path = line.input.get("path").and_then(serde_json::Value::as_str).unwrap_or(&line.name).to_owned();
                Some((tool.clone(), path))
            })
            .collect();
        let Some((first_tool, first_path)) = items.first().cloned() else { return };
        self.mobile.dismiss_overlay();
        if let Some(tabs) = self.current_tabs_mut() {
            for (tool, path) in items {
                tabs.open(TabKind::Diff { tool, path });
            }
            if let Some(index) = tabs.tabs.iter().position(
                |tab| matches!(tab, TabKind::Diff { tool, path } if tool == &first_tool && path == &first_path),
            ) {
                tabs.select(index);
            }
        }
        self.reveal_tab();
        self.refresh_preview();
        cx.notify();
    }

    /// Open (or jump to) the Git diff tab for a staged or unstaged file in the session repo.
    pub(super) fn open_git_diff_tab(&mut self, rel_path: &str, staged: bool, cx: &mut Context<Self>) {
        self.open_content(TabKind::GitDiff { rel_path: rel_path.to_owned(), staged }, cx);
        self.request_git_diff(rel_path, staged);
    }

    pub(super) fn open_turn_diff_tab(&mut self, turn: u32, rel_path: &str, cx: &mut Context<Self>) {
        self.open_content(TabKind::TurnDiff { turn, rel_path: rel_path.to_owned() }, cx);
        self.request_turn_diff(turn, rel_path);
    }

    /// Open every changed file from `turn` as its own diff tab, then focus the first.
    pub(super) fn open_turn_review(&mut self, turn: u32, paths: &[String], cx: &mut Context<Self>) {
        let Some(first) = paths.first().cloned() else { return };
        self.mobile.dismiss_overlay();
        if let Some(tabs) = self.current_tabs_mut() {
            for path in paths {
                tabs.open(TabKind::TurnDiff { turn, rel_path: path.clone() });
            }
            if let Some(index) = tabs.tabs.iter().position(|tab| {
                matches!(tab, TabKind::TurnDiff { turn: tab_turn, rel_path } if *tab_turn == turn && rel_path == &first)
            }) {
                tabs.select(index);
            }
        }
        for path in paths {
            self.request_turn_diff(turn, path);
        }
        self.reveal_tab();
        self.refresh_preview();
        cx.notify();
    }

    fn turn_file_paths(&self, turn: u32) -> Vec<String> {
        self.turn_files
            .as_ref()
            .and_then(|turns| turns.as_ref().ok())
            .and_then(|turns| turns.iter().find(|result| result.turn == turn))
            .map(|result| result.files.iter().map(|file| file.path.clone()).collect())
            .unwrap_or_default()
    }

    fn turn_diff_nav(&self, turn: u32, rel_path: &str) -> Option<TurnDiffNav> {
        let paths = self.turn_file_paths(turn);
        if paths.len() < 2 {
            return None;
        }
        let index = paths.iter().position(|path| path == rel_path)?;
        Some(TurnDiffNav {
            turn,
            index,
            total: paths.len(),
            prev: index.checked_sub(1).map(|prev| paths[prev].clone()),
            next: paths.get(index + 1).cloned(),
        })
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
        match self.current_tabs().and_then(|tabs| tabs.active_tab()).cloned() {
            Some(TabKind::GitDiff { rel_path, staged })
                if !self.git_diffs.contains_key(&(rel_path.clone(), staged)) =>
            {
                self.request_git_diff(&rel_path, staged);
            }
            Some(TabKind::TurnDiff { turn, rel_path }) if !self.turn_diffs.contains_key(&(turn, rel_path.clone())) => {
                self.request_turn_diff(turn, &rel_path);
            }
            _ => {}
        }
        self.refresh_preview();
        cx.notify();
    }

    pub(super) fn close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(tabs) = self.current_tabs_mut() {
            tabs.close(index);
        }
        self.reveal_tab();
        self.refresh_preview();
        cx.notify();
    }

    pub(super) fn close_other_tabs(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(tabs) = self.current_tabs_mut() {
            tabs.close_others(index);
        }
        self.reveal_tab();
        self.refresh_preview();
        cx.notify();
    }

    pub(super) fn close_tabs_to_left(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(tabs) = self.current_tabs_mut() {
            tabs.close_left(index);
        }
        self.reveal_tab();
        self.refresh_preview();
        cx.notify();
    }

    pub(super) fn close_tabs_to_right(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(tabs) = self.current_tabs_mut() {
            tabs.close_right(index);
        }
        self.reveal_tab();
        self.refresh_preview();
        cx.notify();
    }

    pub(super) fn close_all_tabs(&mut self, cx: &mut Context<Self>) {
        if let Some(tabs) = self.current_tabs_mut() {
            tabs.close_all();
        }
        self.refresh_preview();
        cx.notify();
    }

    /// Open a file from the tree with the system's default application.
    /// Local trees open in place; remote trees download the bytes first and
    /// open the local copy (see the `FileDownloaded` update in `app.rs`).
    pub(super) fn open_external(&self, rel_path: &str, _cx: &mut Context<Self>) {
        #[cfg(target_family = "wasm")]
        let _ = rel_path;
        #[cfg(not(target_family = "wasm"))]
        {
            let cx = _cx;
            if self.file_tree.remote {
                if let Some(session) = self.current.clone() {
                    let _ = self.cmd_tx.unbounded_send(UiCmd::DownloadFile { session, path: rel_path.to_owned() });
                }
                return;
            }
            if let Some(root) = self.file_tree.root() {
                let path = root.join(rel_path);
                if path.exists() {
                    cx.open_with_system(&path);
                } else if let Some(handle) = cx.active_window() {
                    let _ = handle.update(cx, |_, window, cx| {
                        super::error_ui::push_error(
                            t_args("files-open-missing", &[("path", rel_path.into())]),
                            window,
                            cx,
                        );
                    });
                }
            }
        }
    }

    pub(super) fn render_in_chat_artifacts(
        &self,
        artifacts: &[&kith_protocol::artifact::Artifact],
        theme: &gpui_kit::component::Theme,
        kit: &crate::theme::KithTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .gap(px(tokens::SPACE_1))
            .children(artifacts.iter().map(|artifact| {
                let item = (*artifact).clone();
                let click_item = item.clone();
                h_flex()
                    .id(SharedString::from(format!("chat-artifact-{}", item.id.as_str())))
                    .test_support()
                    .items_center()
                    .gap(px(tokens::SPACE_1_5))
                    .px(px(tokens::SPACE_2))
                    .py(px(tokens::SPACE_1))
                    .rounded(px(tokens::CONTROL_RADIUS))
                    .border_1()
                    .border_color(kit.border_muted)
                    .bg(kit.layer_01)
                    .cursor_pointer()
                    .hover(|style| style.bg(kit.overlay_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_artifact(&click_item, window, cx);
                    }))
                    .child(
                        Icon::new(super::artifacts::artifact_kind_icon(item.kind))
                            .size(px(tokens::ICON_SIZE_SMALL))
                            .text_color(theme.kit().text_muted),
                    )
                    .child(
                        div()
                            .max_w(px(280.))
                            .truncate()
                            .text_ui_small()
                            .text_color(theme.foreground)
                            .child(item.title.clone()),
                    )
                    .into_any_element()
            }))
            .into_any_element()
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
            TabKind::Terminal => empty_state(IconName::SquareTerminal, t("drawer-terminal-empty")).into_any_element(),
            TabKind::Artifact { artifact_id, rel_path } => {
                let art = artifact_id.as_ref().and_then(|id| {
                    self.session_artifacts
                        .iter()
                        .chain(self.project_artifacts.iter())
                        .chain(self.all_artifacts.iter())
                        .find(|a| &a.id == id)
                        .cloned()
                });
                let state = artifact_id.as_ref().and_then(|id| self.artifact_previews.get(id).cloned());
                let local = self.is_local_desktop();
                let mut column = v_flex()
                    .size_full()
                    .min_h_0()
                    .min_w_0()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .p_4()
                    .child(Icon::new(
                        art.as_ref()
                            .map_or(gpui_kit::assets::IconName::File, |a| super::artifacts::artifact_kind_icon(a.kind)),
                    ))
                    .child(div().text_ui_medium().child(rel_path.clone()));
                if let Some(a) = art.as_ref() {
                    let meta = format!(
                        "{} · {}",
                        t(super::artifacts::artifact_kind_key(a.kind)),
                        super::artifacts::format_artifact_time(a.created_at),
                    );
                    column = column.child(div().text_caption().text_color(theme.kit().text_muted).child(meta));
                }
                match state {
                    Some(super::artifacts::ArtifactPreviewState::Image(image)) => {
                        column = column.child(
                            img(image)
                                .max_w_full()
                                .max_h(px(480.))
                                .rounded(px(tokens::CONTROL_RADIUS))
                                .object_fit(ObjectFit::Contain),
                        );
                    }
                    Some(super::artifacts::ArtifactPreviewState::Text(text)) => {
                        column = column.child(
                            div()
                                .id("artifact-text-preview")
                                .w_full()
                                .max_h(px(420.))
                                .overflow_y_scroll()
                                .p_3()
                                .rounded(px(tokens::CONTROL_RADIUS))
                                .border_1()
                                .border_color(theme.border)
                                .bg(theme.kit().layer_01)
                                .text_body()
                                .child(text),
                        );
                    }
                    Some(super::artifacts::ArtifactPreviewState::Binary { file_name, size }) => {
                        column = column.child(
                            div()
                                .text_caption()
                                .text_color(theme.kit().text_muted)
                                .child(format!("{file_name} · {}", super::artifacts::format_file_size(size as u64))),
                        );
                    }
                    Some(super::artifacts::ArtifactPreviewState::Error(err)) => {
                        column = column.child(super::error_ui::error_inline_note(
                            "artifact-preview-error",
                            err.into(),
                            &theme,
                        ));
                    }
                    Some(super::artifacts::ArtifactPreviewState::Loading) => {
                        column = column
                            .child(div().text_caption().text_color(theme.kit().text_muted).child(t("diff-loading")));
                    }
                    None => {
                        if !local {
                            column = column.child(super::empty::empty_state_compact(
                                IconName::File,
                                t("files-preview-unavailable"),
                            ));
                        }
                    }
                }
                let mut actions = h_flex().items_center().gap_2();
                if local {
                    let path = rel_path.clone();
                    actions = actions.child(
                        Button::new("open-artifact")
                            .label(t("files-open-external"))
                            .on_click(cx.listener(move |this, _, _, cx| this.open_external(&path, cx))),
                    );
                    if let Some(a) = art.clone() {
                        actions = actions.child(
                            Button::new("reveal-artifact")
                                .label(t("artifacts-reveal-folder"))
                                .on_click(cx.listener(move |this, _, _, cx| this.reveal_artifact_dir(&a, cx))),
                        );
                    }
                } else if let Some(a) = art.clone() {
                    actions = actions.child(
                        Button::new("download-artifact")
                            .label(t("artifacts-download"))
                            .on_click(cx.listener(move |this, _, _, cx| this.download_artifact(&a, cx))),
                    );
                }
                column.child(actions).into_any_element()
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
                            .child(div().text_ui_medium().text_color(theme.kit().text_muted).child(t(state)))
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
                self.render_diff_pane(path, None, None, &diff, window, cx)
            }
            TabKind::GitDiff { rel_path, staged } => {
                let key = (rel_path.clone(), *staged);
                match self.git_diffs.get(&key).cloned() {
                    Some(CachedGitDiff::Ready(diff)) => {
                        self.render_diff_pane(rel_path, Some(*staged), None, &diff, window, cx)
                    }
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
            TabKind::TurnDiff { turn, rel_path } => {
                let nav = self.turn_diff_nav(*turn, rel_path);
                let key = (*turn, rel_path.clone());
                match self.turn_diffs.get(&key).cloned() {
                    Some(CachedGitDiff::Ready(diff)) => {
                        self.render_diff_pane(rel_path, None, nav.as_ref(), &diff, window, cx)
                    }
                    Some(CachedGitDiff::Loading) => {
                        self.render_turn_diff_status(rel_path, nav.as_ref(), "diff-loading", window, cx)
                    }
                    Some(CachedGitDiff::Binary) => {
                        self.render_turn_diff_status(rel_path, nav.as_ref(), "diff-binary", window, cx)
                    }
                    Some(CachedGitDiff::Empty) => {
                        self.render_turn_diff_status(rel_path, nav.as_ref(), "diff-empty", window, cx)
                    }
                    Some(CachedGitDiff::Unavailable) => {
                        self.render_turn_diff_status(rel_path, nav.as_ref(), "files-preview-unavailable", window, cx)
                    }
                    None => {
                        self.request_turn_diff(*turn, rel_path);
                        self.render_turn_diff_status(rel_path, nav.as_ref(), "diff-loading", window, cx)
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
                            .text_color(theme.kit().text_muted)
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
        let key = self.preview_cache_key(root.join(rel_path));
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

    fn render_turn_diff_status(
        &self,
        path: &str,
        nav: Option<&TurnDiffNav>,
        key: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(nav) = nav else {
            return if key == "files-preview-unavailable" { unavailable(cx) } else { diff_status_message(key, cx) };
        };
        let compact = crate::mobile::state::is_compact_viewport(f32::from(window.viewport_size().width));
        v_flex()
            .size_full()
            .min_h_0()
            .p(px(tokens::SPACE_3))
            .gap(px(tokens::SPACE_2))
            .child(self.diff_header(path, None, Some(nav), None, compact, cx))
            .child(if key == "files-preview-unavailable" { unavailable(cx) } else { diff_status_message(key, cx) })
            .into_any_element()
    }

    fn diff_header(
        &self,
        path: &str,
        staged: Option<bool>,
        nav: Option<&TurnDiffNav>,
        diff: Option<&CachedToolDiff>,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let mut header = h_flex().w_full().min_w_0().gap(px(tokens::SPACE_2)).items_center();
        if let Some(nav) = nav {
            header = header.child(self.turn_diff_nav_controls(nav, compact, &theme, cx));
        }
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
        header = header.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_ui_small()
                .text_color(theme.kit().text_muted)
                .child(path.to_owned()),
        );
        if let Some(diff) = diff {
            header = header
                .child(
                    div()
                        .flex_none()
                        .text_ui_small()
                        .text_color(theme.success_foreground)
                        .child(format!("+{}", diff.additions)),
                )
                .child(
                    div().flex_none().text_ui_small().text_color(theme.danger).child(format!("-{}", diff.deletions)),
                );
            let mode = diff.state.read(cx).mode();
            let unified = diff.state.clone();
            let split = diff.state.clone();
            header = header
                .child(diff_wrap_button("tab-diff-wrap", self.diff_soft_wrap, compact).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.diff_soft_wrap = !this.diff_soft_wrap;
                        cx.notify();
                    },
                )))
                .child(diff_mode_button("tab-diff-unified", DiffMode::Unified, mode, compact).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.diff_mode = DiffMode::Unified;
                        unified.update(cx, |s, cx| s.set_mode(DiffMode::Unified, cx));
                        cx.notify();
                    },
                )))
                .child(diff_mode_button("tab-diff-split", DiffMode::Split, mode, compact).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.diff_mode = DiffMode::Split;
                        split.update(cx, |s, cx| s.set_mode(DiffMode::Split, cx));
                        cx.notify();
                    },
                )));
        }
        header.into_any_element()
    }

    fn turn_diff_nav_controls(
        &self,
        nav: &TurnDiffNav,
        compact: bool,
        theme: &gpui_kit::component::Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let prev = nav.prev.clone();
        let next = nav.next.clone();
        let turn = nav.turn;
        let mut previous =
            diff_button("turn-diff-prev", gpui_kit::assets::IconName::ChevronLeft, "diff-prev-file", false, compact)
                .disabled(prev.is_none());
        if let Some(path) = prev {
            previous = previous.on_click(cx.listener(move |this, _, _, cx| this.open_turn_diff_tab(turn, &path, cx)));
        }
        let mut following =
            diff_button("turn-diff-next", gpui_kit::assets::IconName::ChevronRight, "diff-next-file", false, compact)
                .disabled(next.is_none());
        if let Some(path) = next {
            following = following.on_click(cx.listener(move |this, _, _, cx| this.open_turn_diff_tab(turn, &path, cx)));
        }
        h_flex()
            .flex_none()
            .items_center()
            .gap(px(tokens::SPACE_1))
            .child(previous)
            .child(div().flex_none().text_ui_small().text_color(theme.kit().text_muted).child(format!(
                "{} / {}",
                nav.index + 1,
                nav.total
            )))
            .child(following)
            .into_any_element()
    }

    fn render_diff_pane(
        &self,
        path: &str,
        staged: Option<bool>,
        nav: Option<&TurnDiffNav>,
        diff: &CachedToolDiff,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let compact = crate::mobile::state::is_compact_viewport(f32::from(window.viewport_size().width));
        let theme = cx.theme().clone();
        v_flex()
            .size_full()
            .min_h_0()
            .p(px(tokens::SPACE_3))
            .gap(px(tokens::SPACE_2))
            .child(self.diff_header(path, staged, nav, Some(diff), compact, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .rounded(px(tokens::CARD_RADIUS))
                    .border_1()
                    .border_color(theme.border)
                    .overflow_hidden()
                    .child(
                        styled_diff(&diff.state, self.ui_prefs.display.diff_changes)
                            .line_number(diff.line_numbers)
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
    if key == "diff-loading" {
        return div()
            .p(px(tokens::SPACE_4))
            .text_empty()
            .text_color(cx.theme().kit().text_muted)
            .child(t(key))
            .into_any_element();
    }
    empty_state(IconName::File, t(key)).into_any_element()
}
