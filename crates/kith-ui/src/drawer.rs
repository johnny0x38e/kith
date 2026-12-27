use super::app::AppView;
use super::empty::empty_state;
use super::i18n::{t, t_args};
use super::tabs::TabKind;
use super::tooltip::CaptionTooltipExt as _;
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use gpui_kit::base::{ObservedElement, TestSupportExt as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, Theme, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::event::ShellJobStatus;
use kith_protocol::files::GitChange;
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GitSummary {
    added: usize,
    modified: usize,
    deleted: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum GitRow {
    Header { staged: bool, count: usize },
    File { file_index: usize, path: String, code: char, staged: bool, additions: Option<u64>, deletions: Option<u64> },
}

/// Small group header inside the right 「任务」 panel (K-213).
fn panel_group_header(id: &'static str, label: SharedString, theme: &Theme) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .w_full()
        .min_w_0()
        .px(px(tokens::SPACE_2))
        .pt(px(tokens::SPACE_2))
        .pb(px(tokens::SPACE_1))
        .text_ui_small()
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.kit().text_muted)
        .child(label)
        .into_any_element()
}

fn task_status_color(status: super::tasks::TaskStatus, theme: &Theme) -> Hsla {
    match status {
        super::tasks::TaskStatus::Running => theme.primary,
        super::tasks::TaskStatus::Completed => theme.success_foreground,
        super::tasks::TaskStatus::Failed => theme.danger,
        super::tasks::TaskStatus::Stopped => theme.kit().text_muted,
    }
}

fn change_stat(label: impl Into<SharedString>, color: Hsla) -> Div {
    div().flex_none().text_ui_small().text_color(color).child(label.into())
}

fn change_code_color(code: char, theme: &Theme) -> Hsla {
    match code {
        'D' | 'U' => theme.danger,
        'A' | '?' => theme.success_foreground,
        _ => theme.warning_foreground,
    }
}

fn split_change_path(path: &str) -> (Option<String>, String) {
    match path.rsplit_once(['/', '\\']) {
        Some((dir, name)) => (Some(dir.to_owned()), name.to_owned()),
        None => (None, path.to_owned()),
    }
}

fn dir_missing(path: &str) -> bool {
    !path.contains(['/', '\\'])
}

/// Case-insensitive substring match for the Changes bottom-bar search:
/// the full relative path counts, so `src/` finds every file under `src/`.
fn changes_path_matches(path: &str, needle: &str) -> bool {
    needle.is_empty() || path.to_lowercase().contains(needle)
}

fn turn_file_code(file: &kith_protocol::files::TurnFileSummary) -> char {
    match (file.before_exists, file.after_exists) {
        (false, true) => 'A',
        (true, false) => 'D',
        _ => 'M',
    }
}

fn turn_change_stats(turn: Option<&kith_protocol::files::TurnFileResult>, theme: &Theme) -> Div {
    let mut stats = h_flex().flex_1().min_w_0().overflow_hidden().items_center().gap(px(tokens::SPACE_2));
    let Some(turn) = turn.filter(|turn| turn.complete && !turn.files.is_empty()) else {
        return stats;
    };
    stats = stats.child(change_stat(
        t_args("drawer-turn-file-count", &[("count", (turn.files.len() as u32).into())]),
        theme.kit().text_muted,
    ));
    if turn.files.iter().all(|file| file.additions.is_some() && file.deletions.is_some()) {
        let added: u64 = turn.files.iter().filter_map(|file| file.additions).sum();
        let removed: u64 = turn.files.iter().filter_map(|file| file.deletions).sum();
        if added > 0 {
            stats = stats.child(change_stat(format!("+{added}"), theme.success_foreground));
        }
        if removed > 0 {
            stats = stats.child(change_stat(format!("-{removed}"), theme.danger));
        }
    }
    stats
}

fn partition_git_changes(changes: &[GitChange]) -> (GitSummary, Vec<GitRow>) {
    let mut summary = GitSummary { added: 0, modified: 0, deleted: 0 };
    let mut staged_files = Vec::new();
    let mut unstaged_files = Vec::new();

    for change in changes {
        let mut chars = change.status.chars();
        let x = chars.next().unwrap_or('.');
        let y = chars.next().unwrap_or('.');

        if x == 'A' || change.status == "??" {
            summary.added += 1;
        } else if x == 'D' || y == 'D' {
            summary.deleted += 1;
        } else {
            summary.modified += 1;
        }

        if x != '.' && x != '?' {
            staged_files.push((change.path.clone(), x, change.staged_additions, change.staged_deletions));
        }
        if y != '.' {
            unstaged_files.push((change.path.clone(), y, change.additions, change.deletions));
        }
    }

    let mut rows = Vec::with_capacity(staged_files.len() + unstaged_files.len() + 2);
    let mut file_index = 0usize;
    if !staged_files.is_empty() {
        rows.push(GitRow::Header { staged: true, count: staged_files.len() });
        for (path, code, additions, deletions) in staged_files {
            rows.push(GitRow::File { file_index, path, code, staged: true, additions, deletions });
            file_index += 1;
        }
    }
    if !unstaged_files.is_empty() {
        rows.push(GitRow::Header { staged: false, count: unstaged_files.len() });
        for (path, code, additions, deletions) in unstaged_files {
            rows.push(GitRow::File { file_index, path, code, staged: false, additions, deletions });
            file_index += 1;
        }
    }
    (summary, rows)
}

/// Right-click menu on a file row: reference it in the composer, or open it outside Kith.
fn file_menu(menu: PopupMenu, view: &WeakEntity<AppView>, rel_path: &str, remote: bool) -> PopupMenu {
    let reference_view = view.clone();
    let reference_path = rel_path.to_owned();
    let menu = menu.item(PopupMenuItem::new(t("files-reference")).on_click(move |_, window, cx| {
        let path = reference_path.clone();
        let _ = reference_view.update(cx, |this, cx| this.reference_file(&path, window, cx));
    }));
    if cfg!(target_family = "wasm") {
        return menu;
    }
    let _ = remote;
    let external_view = view.clone();
    let external_path = rel_path.to_owned();
    menu.item(PopupMenuItem::new(t("files-open-external")).on_click(move |_, _, cx| {
        let path = external_path.clone();
        let _ = external_view.update(cx, |this, cx| this.open_external(&path, cx));
    }))
}

const CHANGES: usize = 0;
pub(super) const DRAWER_TAB_FILES: usize = 1;
const TASKS: usize = 2;
pub(super) const TERMINAL: usize = 3;
const ARTIFACTS: usize = 4;

/// Shared single-line subheader bar rendered below the drawer icon strip on every tab.
fn drawer_subheader(
    container: Stateful<Div>,
    left: impl IntoElement,
    right: Option<AnyElement>,
    theme: &Theme,
) -> impl IntoElement {
    container
        .test_support()
        .flex_none()
        .w_full()
        .h(px(tokens::DRAWER_SUBHEADER_HEIGHT))
        .min_w_0()
        .items_center()
        .gap(px(tokens::SPACE_2))
        .px(px(tokens::SPACE_3))
        .border_b_1()
        .border_color(theme.border)
        .child(left)
        .children(right)
}

fn drawer_title_left(title: impl Into<SharedString>, count: Option<usize>, theme: &Theme) -> Div {
    h_flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(px(tokens::SPACE_1_5))
        .child(div().min_w_0().truncate().text_ui_small().font_weight(FontWeight::MEDIUM).child(title.into()))
        .when_some(count.filter(|&n| n > 0), |row, n| {
            row.child(div().flex_none().text_caption().text_color(theme.kit().text_muted).child(n.to_string()))
        })
}

fn changes_header(stats: Option<Div>, refresh: Option<AnyElement>, theme: &Theme) -> impl IntoElement {
    drawer_subheader(
        h_flex().id("drawer-changes-header"),
        drawer_title_left(t("drawer-tab-changes"), None, theme).children(stats),
        refresh,
        theme,
    )
}

fn changes_empty(id: &'static str, icon: impl Into<Icon>, key: &'static str) -> ObservedElement<Stateful<Div>> {
    div().id(id).test_support().flex_1().min_h_0().child(empty_state(icon, t(key)))
}

fn drawer_footer(
    id: &'static str,
    state: &Entity<InputState>,
    search: Input,
    filter: impl IntoElement,
    theme: &Theme,
) -> ObservedElement<Stateful<Div>> {
    let suffix = h_flex()
        .items_center()
        .gap(px(tokens::SPACE_1))
        .child(div().w(px(1.)).h(px(16.)).bg(theme.border))
        .child(filter);
    h_flex()
        .id(id)
        .test_support()
        .flex_none()
        .w_full()
        .h(px(tokens::DRAWER_FOOTER_HEIGHT))
        .min_w_0()
        .items_center()
        .px(px(tokens::SPACE_3))
        .border_t_1()
        .border_color(theme.border)
        .child(
            crate::focus::attach_outside_blur(
                div().flex_1().min_w_0().h(px(tokens::DRAWER_FOOTER_CONTROL_HEIGHT)),
                state,
            )
            .child(
                search
                    .small()
                    .size_full()
                    .rounded(px(tokens::CONTROL_RADIUS))
                    .cleanable(true)
                    .prefix(Icon::new(IconName::Search).size(px(16.)).text_color(theme.kit().text_muted))
                    .suffix(suffix),
            ),
        )
}

impl AppView {
    /// Changes tab bottom filter: switch between uncommitted changes and the last turn.
    fn changes_filter_footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let last_turn = self.turn_baseline;
        let label = t(if last_turn { "drawer-baseline-last-turn" } else { "drawer-baseline-uncommitted" });
        let view = cx.entity().downgrade();
        let trigger = Button::new("drawer-baseline-filter")
            .ghost()
            .small()
            .accessibility_label(label.clone())
            .child(
                h_flex()
                    .items_center()
                    .gap(px(tokens::SPACE_1))
                    .text_caption()
                    .child(label)
                    .child(Icon::new(IconName::ChevronDown).size(px(tokens::ICON_SIZE_SMALL))),
            )
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, _, _| {
                let uncommitted_view = view.clone();
                let last_turn_view = view.clone();
                menu.item(PopupMenuItem::new(t("drawer-baseline-uncommitted")).checked(!last_turn).on_click(
                    move |_, _, cx| {
                        let _ = uncommitted_view.update(cx, |this, cx| {
                            this.turn_baseline = false;
                            cx.notify();
                        });
                    },
                ))
                .item(PopupMenuItem::new(t("drawer-baseline-last-turn")).checked(last_turn).on_click(
                    move |_, _, cx| {
                        let _ = last_turn_view.update(cx, |this, cx| {
                            this.turn_baseline = true;
                            if this.turn_files.is_none() {
                                this.refresh_turn_files();
                            }
                            cx.notify();
                        });
                    },
                ))
            });
        let search = Input::new(&self.changes_search)
            .id("changes-search-input")
            .aria_label(t("drawer-changes-search-placeholder"));
        drawer_footer("drawer-changes-footer", &self.changes_search, search, trigger, &theme)
    }

    /// Files tab bottom filter: icon button opening the visibility menu
    /// (show hidden / show ignored), with a dot while either toggle differs
    /// from the defaults. The search box fills the rest of the bar; typing
    /// there switches the body to the flat server results.
    fn files_filter_footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let show_hidden = self.file_tree.show_hidden();
        let show_ignored = self.file_tree.include_ignored();
        let non_default = show_hidden || !show_ignored;
        let view = cx.entity().downgrade();
        let trigger = Button::new("drawer-files-filter")
            .ghost()
            .small()
            .icon(Icon::new(gpui_kit::assets::IconName::SlidersHorizontal).size(px(16.)).text_color(if non_default {
                theme.primary
            } else {
                theme.kit().text_muted
            }))
            .accessibility_label(t("files-filter"))
            .caption_tooltip(t("files-filter"))
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, _, _| {
                let hidden_view = view.clone();
                let ignored_view = view.clone();
                let menu = menu
                    .label(t("files-filter"))
                    .item(PopupMenuItem::new(t("files-show-hidden")).checked(show_hidden).on_click(move |_, _, cx| {
                        let _ = hidden_view.update(cx, |this, cx| {
                            let next = !this.file_tree.show_hidden();
                            this.file_tree.set_show_hidden(next);
                            this.refresh_file_search();
                            cx.notify();
                        });
                    }))
                    .item(PopupMenuItem::new(t("files-show-ignored")).checked(show_ignored).on_click(
                        move |_, _, cx| {
                            let _ = ignored_view.update(cx, |this, cx| {
                                let next = !this.file_tree.include_ignored();
                                this.file_tree.set_include_ignored(next);
                                this.refresh_file_search();
                                cx.notify();
                            });
                        },
                    ));
                if !non_default {
                    return menu;
                }
                let reset = view.clone();
                menu.separator().item(PopupMenuItem::new(t("files-reset-filter")).on_click(move |_, _, cx| {
                    let _ = reset.update(cx, |this, cx| {
                        this.file_tree.set_show_hidden(false);
                        this.file_tree.set_include_ignored(true);
                        this.refresh_file_search();
                        cx.notify();
                    });
                }))
            });
        let trigger = if non_default {
            div()
                .relative()
                .child(trigger)
                .child(div().absolute().top(px(4.)).right(px(4.)).size(px(5.)).rounded_full().bg(theme.primary))
                .into_any_element()
        } else {
            trigger.into_any_element()
        };
        let search = Input::new(&self.file_search).id("files-search-input").aria_label(t("files-search-placeholder"));
        drawer_footer("drawer-files-footer", &self.file_search, search, trigger, &theme)
    }

    /// Flat server search results for the Files tab. Rows mirror the file
    /// tree and the Changes list (same height, radius, spacing): icon, file
    /// name, then the parent directory in muted caption text. Files open
    /// their preview; directories clear the search and expand in the tree.
    /// Ignored hits (only present while the bottom-bar toggle shows them)
    /// are dimmed so they never read as first-class files.
    fn file_search_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        match &self.file_search_results {
            None => div()
                .id("file-search-loading")
                .test_support()
                .flex_1()
                .min_h_0()
                .px(px(tokens::SPACE_2))
                .pt(px(tokens::SPACE_1))
                .text_ui_small()
                .text_color(theme.kit().text_muted)
                .child(t("files-searching"))
                .into_any_element(),
            Some(Err(message)) => div()
                .id("file-search-error-box")
                .test_support()
                .flex_1()
                .min_h_0()
                .px(px(tokens::SPACE_2))
                .pt(px(tokens::SPACE_1))
                .child(super::error_ui::error_inline_note("file-search-error", message.clone().into(), &theme))
                .into_any_element(),
            Some(Ok(outcome)) => {
                let entries = outcome.entries.clone();
                if entries.is_empty() {
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(empty_state(IconName::Search, t("files-search-none")))
                        .into_any_element()
                } else {
                    div()
                        .id("file-search-results")
                        .test_support()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px(px(tokens::SPACE_2))
                        .pt(px(tokens::SPACE_1))
                        .pb(px(tokens::SPACE_3))
                        .child(v_flex().w_full().children(entries.iter().enumerate().map(|(index, entry)| {
                            let path = entry.rel_path.clone();
                            let is_dir = entry.is_dir;
                            let ignored = entry.ignored;
                            let (dir, name) = split_change_path(&entry.rel_path);
                            h_flex()
                                .id(("file-search-row", index))
                                .test_support()
                                .w_full()
                                .min_w_0()
                                .h(px(tokens::DRAWER_FILE_ROW_HEIGHT))
                                .items_center()
                                .gap(px(tokens::SPACE_1_5))
                                .px(px(tokens::SPACE_1_5))
                                .rounded(px(tokens::CONTROL_RADIUS))
                                .cursor_pointer()
                                .hover(|row| row.bg(theme.sidebar_accent))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if is_dir {
                                        this.reveal_search_dir(&path, window, cx);
                                    } else {
                                        this.open_file_tab(&path, cx);
                                    }
                                }))
                                .child(
                                    Icon::new(if is_dir { IconName::FolderClosed } else { IconName::File })
                                        .size(px(tokens::ICON_SIZE_SMALL))
                                        .text_color(theme.kit().text_muted),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .min_w_0()
                                        .max_w(px(tokens::DRAWER_SEARCH_NAME_MAX_WIDTH))
                                        .truncate()
                                        .text_ui_small()
                                        .when(is_dir, |item| item.font_weight(FontWeight::MEDIUM))
                                        .when(ignored, |item| item.text_color(theme.kit().text_muted))
                                        .child(name),
                                )
                                .when_some(dir, |row, dir| {
                                    row.child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_caption()
                                            .text_color(theme.kit().text_muted)
                                            .child(dir),
                                    )
                                })
                                .when(dir_missing(&entry.rel_path), |row| row.child(div().flex_1()))
                        })))
                        .into_any_element()
                }
            }
        }
    }

    pub(super) fn render_drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Session switches clear the search state in `reset_transcript` but
        // cannot touch the input entities (no window there); clear the box
        // text here once per session change so a stale query never lingers.
        if self.drawer_search_session != self.current {
            self.drawer_search_session = self.current.clone();
            if !self.file_search.read(cx).value().is_empty() {
                self.file_search.update(cx, |state, cx| state.set_value("", window, cx));
            }
            if !self.changes_search.read(cx).value().is_empty() {
                self.changes_search.update(cx, |state, cx| state.set_value("", window, cx));
            }
        }
        let theme = cx.theme().clone();
        let tab = self.drawer_tab;
        let content = if tab == CHANGES && self.turn_baseline {
            self.turn_changes(cx)
        } else if tab == CHANGES
            && let Some(status) = self.git_status.as_ref()
        {
            let changes = status.changes.clone();
            self.git_changes(&changes, cx)
        } else if tab == CHANGES {
            v_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(changes_header(None, None, &theme))
                .child(changes_empty("git-unavailable", gpui_kit::assets::IconName::Diff, "drawer-git-unavailable"))
                .into_any_element()
        } else if tab == DRAWER_TAB_FILES {
            self.drawer_files(cx).into_any_element()
        } else {
            self.session_panel(tab, cx).into_any_element()
        };
        let radii = gpui_kit::component::window_corner_radii(window, cx);
        let footer = if tab == CHANGES {
            Some(self.changes_filter_footer(cx).into_any_element())
        } else if tab == DRAWER_TAB_FILES && self.file_tree.root().is_some() {
            Some(self.files_filter_footer(cx).into_any_element())
        } else {
            None
        };
        v_flex()
            .size_full()
            .min_w_0()
            .rounded_br(radii.bottom_right)
            .bg(theme.background)
            .child(self.drawer_bar(window, cx))
            .child(content)
            .children(footer)
    }

    fn turn_changes(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let turn = self.turn_files.as_ref().and_then(|turns| turns.as_ref().ok()).and_then(|turns| turns.last());
        let needle = self.changes_search.read(cx).value().trim().to_lowercase();
        let filtered: Option<Vec<kith_protocol::files::TurnFileSummary>> = turn
            .map(|turn| turn.files.iter().filter(|file| changes_path_matches(&file.path, &needle)).cloned().collect());
        let header = changes_header(
            Some(turn_change_stats(
                turn.map(|turn| kith_protocol::files::TurnFileResult {
                    files: filtered.clone().unwrap_or_default(),
                    ..turn.clone()
                })
                .as_ref(),
                &theme,
            )),
            None,
            &theme,
        );
        let body = match (&self.turn_files, turn) {
            (None, _) if self.current.is_some() => div()
                .id("turn-changes-loading")
                .test_support()
                .flex_1()
                .min_h_0()
                .px(px(tokens::SPACE_3))
                .pt(px(tokens::SPACE_1))
                .text_ui_small()
                .child(t("drawer-turn-loading"))
                .into_any_element(),
            (Some(Err(_)), _) => div()
                .flex_1()
                .min_h_0()
                .px(px(tokens::SPACE_3))
                .pt(px(tokens::SPACE_1))
                .child(super::error_ui::error_inline_note("drawer-turn-error", t("drawer-turn-error"), &theme))
                .into_any_element(),
            (_, None) => changes_empty("turn-changes-none", gpui_kit::assets::IconName::Diff, "drawer-turn-none")
                .into_any_element(),
            (_, Some(turn)) if !turn.complete && !turn.files.is_empty() => {
                changes_empty("turn-changes-incomplete", IconName::CircleAlert, "drawer-turn-incomplete")
                    .into_any_element()
            }
            (_, Some(turn)) if turn.files.is_empty() => {
                changes_empty("turn-changes-empty", gpui_kit::assets::IconName::Diff, "drawer-turn-empty")
                    .into_any_element()
            }
            (_, Some(turn)) => {
                let needle = self.changes_search.read(cx).value().trim().to_lowercase();
                let files: Vec<_> =
                    turn.files.iter().filter(|file| changes_path_matches(&file.path, &needle)).cloned().collect();
                if needle.is_empty() || !files.is_empty() {
                    self.turn_change_list(turn, &files, &theme, cx).into_any_element()
                } else {
                    changes_empty("turn-changes-nomatch", IconName::Search, "drawer-changes-search-none")
                        .into_any_element()
                }
            }
        };
        v_flex().flex_1().min_h_0().w_full().child(header).child(body).into_any_element()
    }

    fn turn_change_list(
        &self,
        turn: &kith_protocol::files::TurnFileResult,
        files: &[kith_protocol::files::TurnFileSummary],
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        v_flex()
            .id("turn-changes-list")
            .test_support()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .px(px(tokens::SPACE_2))
            .pt(px(tokens::SPACE_1))
            .pb(px(tokens::SPACE_3))
            .children(files.iter().enumerate().map(|(index, file)| {
                let path = file.path.clone();
                let turn_id = turn.turn;
                let code = turn_file_code(file);
                let color = change_code_color(code, theme);
                let (dir, name) = split_change_path(&path);
                h_flex()
                    .id(("turn-file", index))
                    .test_support()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(px(tokens::SPACE_1_5))
                    .px(px(tokens::SPACE_1_5))
                    .h(px(tokens::DRAWER_FILE_ROW_HEIGHT))
                    .rounded(px(tokens::CONTROL_RADIUS))
                    .cursor_pointer()
                    .hover(|row| row.bg(theme.sidebar_accent))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_turn_diff_tab(turn_id, &path, cx)))
                    .child(
                        div()
                            .flex_none()
                            .w(px(tokens::GIT_STATUS_WIDTH))
                            .text_ui_small()
                            .text_color(color)
                            .child(code.to_string()),
                    )
                    .child(div().min_w_0().truncate().text_ui_small().child(name))
                    .when_some(dir, |row, dir| {
                        row.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_caption()
                                .text_color(theme.kit().text_muted)
                                .child(dir),
                        )
                    })
                    .when(dir_missing(&file.path), |row| row.child(div().flex_1()))
                    .when_some(file.additions, |row, additions| {
                        row.child(change_stat(format!("+{additions}"), theme.success_foreground))
                    })
                    .when_some(file.deletions, |row, deletions| {
                        row.child(change_stat(format!("-{deletions}"), theme.danger))
                    })
            }))
    }

    fn git_changes(&self, changes: &[GitChange], cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let needle = self.changes_search.read(cx).value().trim().to_lowercase();
        let filtered: Vec<GitChange> =
            changes.iter().filter(|change| changes_path_matches(&change.path, &needle)).cloned().collect();
        let (_summary, rows) = partition_git_changes(&filtered);
        let mut stats = h_flex().flex_1().min_w_0().overflow_hidden().items_center().gap(px(tokens::SPACE_2));
        if !filtered.is_empty() {
            stats = stats.child(change_stat(
                t_args("drawer-turn-file-count", &[("count", (filtered.len() as u32).into())]),
                theme.kit().text_muted,
            ));
            let files: Vec<_> = rows
                .iter()
                .filter_map(|row| match row {
                    GitRow::File { additions, deletions, .. } => Some((*additions, *deletions)),
                    GitRow::Header { .. } => None,
                })
                .collect();
            if !files.is_empty()
                && files.iter().all(|(additions, deletions)| additions.is_some() && deletions.is_some())
            {
                let added: u64 = files.iter().filter_map(|(additions, _)| *additions).sum();
                let removed: u64 = files.iter().filter_map(|(_, deletions)| *deletions).sum();
                if added > 0 {
                    stats = stats.child(change_stat(format!("+{added}"), theme.success_foreground));
                }
                if removed > 0 {
                    stats = stats.child(change_stat(format!("-{removed}"), theme.danger));
                }
            }
        }
        let refresh = Button::new("git-changes-refresh")
            .ghost()
            .xsmall()
            .icon(IconName::RefreshCw)
            .caption_tooltip(t("drawer-git-refresh"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.refresh_git();
                cx.notify();
            }))
            .into_any_element();
        let summary_bar = changes_header(Some(stats), Some(refresh), &theme);
        if rows.is_empty() {
            // An active search with no hits must not read as "working tree clean".
            let empty = if needle.is_empty() {
                changes_empty("git-changes-clean", IconName::Check, "drawer-git-clean")
            } else {
                changes_empty("git-changes-nomatch", IconName::Search, "drawer-changes-search-none")
            };
            return v_flex().flex_1().min_h_0().w_full().child(summary_bar).child(empty).into_any_element();
        }
        let row_count = rows.len();

        let list = uniform_list(
            "git-changes",
            row_count,
            cx.processor(move |this, range: Range<usize>, _, cx| {
                let theme = cx.theme().clone();
                let active_git = match this.current_tabs().and_then(|tabs| tabs.active_tab()) {
                    Some(TabKind::GitDiff { rel_path, staged }) => Some((rel_path.as_str(), *staged)),
                    _ => None,
                };
                let remote = this.file_tree.remote;
                let menu_view = cx.entity().downgrade();
                range
                    .filter_map(|index| match rows.get(index)? {
                        GitRow::Header { staged, count } => {
                            let label = if *staged { t("drawer-git-staged") } else { t("drawer-git-unstaged") };
                            Some(
                                h_flex()
                                    .id(("git-group", usize::from(*staged)))
                                    .test_support()
                                    .w_full()
                                    .h(px(tokens::DRAWER_FILE_ROW_HEIGHT))
                                    .items_center()
                                    .gap(px(tokens::SPACE_1_5))
                                    .px(px(tokens::SPACE_1_5))
                                    .child(
                                        div()
                                            .text_ui_small()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.kit().text_muted)
                                            .child(label),
                                    )
                                    .child(
                                        div()
                                            .text_caption()
                                            .text_color(theme.kit().text_muted)
                                            .child(count.to_string()),
                                    )
                                    .into_any_element(),
                            )
                        }
                        GitRow::File { file_index, path, code, staged, additions, deletions } => {
                            let color = change_code_color(*code, &theme);
                            let selected = active_git == Some((path.as_str(), *staged));
                            let click_path = path.clone();
                            let staged_flag = *staged;
                            let (dir, name) = split_change_path(path);
                            let additions = *additions;
                            let deletions = *deletions;
                            let row = h_flex()
                                .id(("git-file", *file_index))
                                .test_support()
                                .w_full()
                                .min_w_0()
                                .h(px(tokens::DRAWER_FILE_ROW_HEIGHT))
                                .items_center()
                                .gap(px(tokens::SPACE_1_5))
                                .px(px(tokens::SPACE_1_5))
                                .rounded(px(tokens::CONTROL_RADIUS))
                                .cursor_pointer()
                                .when(selected, |row| row.bg(theme.sidebar_accent))
                                .hover(|style| style.bg(theme.sidebar_accent))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_git_diff_tab(&click_path, staged_flag, cx);
                                }))
                                .child(
                                    div()
                                        .flex_none()
                                        .w(px(tokens::GIT_STATUS_WIDTH))
                                        .text_ui_small()
                                        .text_color(color)
                                        .child(code.to_string()),
                                )
                                .child(div().min_w_0().truncate().text_ui_small().child(name))
                                .when_some(dir, |row, dir| {
                                    row.child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_caption()
                                            .text_color(theme.kit().text_muted)
                                            .child(dir),
                                    )
                                })
                                .when(dir_missing(path), |row| row.child(div().flex_1()))
                                .when_some(additions, |row, additions| {
                                    row.child(
                                        div()
                                            .flex_none()
                                            .text_ui_small()
                                            .text_color(theme.success_foreground)
                                            .child(format!("+{additions}")),
                                    )
                                })
                                .when_some(deletions, |row, deletions| {
                                    row.child(
                                        div()
                                            .flex_none()
                                            .text_ui_small()
                                            .text_color(theme.danger)
                                            .child(format!("-{deletions}")),
                                    )
                                });
                            if *code == 'D' {
                                Some(row.into_any_element())
                            } else {
                                let menu_view = menu_view.clone();
                                let menu_path = path.clone();
                                Some(
                                    div()
                                        .id(("git-file-menu", *file_index))
                                        .child(row)
                                        .context_menu(move |menu, _, _| file_menu(menu, &menu_view, &menu_path, remote))
                                        .into_any_element(),
                                )
                            }
                        }
                    })
                    .collect()
            }),
        )
        .flex_1()
        .min_h_0()
        .px(px(tokens::SPACE_2))
        .pt(px(tokens::SPACE_1))
        .pb(px(tokens::SPACE_3));

        v_flex().flex_1().min_h_0().w_full().child(summary_bar).child(list).into_any_element()
    }

    pub(super) fn task_detail(&self, kind: &TabKind) -> Option<(&str, &'static str, Option<&str>)> {
        use kith_protocol::event::TodoStatus;
        match kind {
            TabKind::Todo(id) => {
                let item = self.transcript.todos.iter().find(|item| &item.id == id)?;
                let status = match item.status {
                    TodoStatus::Pending => "drawer-pending",
                    TodoStatus::InProgress => "drawer-running",
                    TodoStatus::Completed => "drawer-done",
                };
                Some((&item.content, status, None))
            }
            _ => None,
        }
    }

    fn session_panel(&self, tab: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let mut rows = Vec::new();
        if tab == TERMINAL {
            rows.push(
                Button::new("open-terminal")
                    .ghost()
                    .icon(IconName::SquareTerminal)
                    .label(t("drawer-tab-terminal"))
                    .on_click(cx.listener(|this, _, _, cx| this.open_content(TabKind::Terminal, cx)))
                    .into_any_element(),
            );
        }
        if tab == TASKS {
            let mut index = 0usize;
            let running_shell: Vec<super::tasks::ShellJobItem> = self
                .transcript
                .shell_jobs
                .iter()
                .filter(|item| item.job.status == ShellJobStatus::Running)
                .cloned()
                .collect();
            let finished_shell: Vec<super::tasks::ShellJobItem> = self
                .transcript
                .shell_jobs
                .iter()
                .rev()
                .filter(|item| item.job.status != ShellJobStatus::Running)
                .cloned()
                .collect();
            if !running_shell.is_empty() || !finished_shell.is_empty() {
                rows.push(super::drawer::panel_group_header("panel-group-shell", t("task-group-shell"), &theme));
                for item in running_shell.into_iter().chain(finished_shell) {
                    let job_id = item.job.id.clone();
                    let label: String = item.job.command.split_whitespace().collect::<Vec<_>>().join(" ");
                    let elapsed = if item.job.status == ShellJobStatus::Running {
                        Some(super::tasks::elapsed_secs(item.job.started_at, crate::time_fmt::now_ms()))
                    } else {
                        None
                    };
                    let color = task_status_color(item.status(), &theme);
                    let mut row = h_flex()
                        .id(("panel-task", index))
                        .test_support()
                        .w_full()
                        .min_w_0()
                        .gap_2()
                        .items_center()
                        .p_2()
                        .rounded(px(tokens::RADIUS_PILL))
                        .cursor_pointer()
                        .hover(|style| style.bg(theme.sidebar_accent))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_content(TabKind::ShellJob(job_id.clone()), cx);
                        }))
                        .child(Icon::new(IconName::SquareTerminal).size(px(14.)).text_color(theme.kit().text_muted))
                        .child(div().flex_1().min_w_0().truncate().text_ui().child(label))
                        .when_some(elapsed, |row, elapsed| {
                            row.child(
                                div()
                                    .flex_none()
                                    .text_ui_small()
                                    .text_color(theme.kit().text_muted)
                                    .child(t_args("task-elapsed", &[("secs", (elapsed as u32).into())])),
                            )
                        })
                        .child(div().flex_none().text_ui_small().text_color(color).child(t(item.status().key())));
                    if item.status().is_running() {
                        let stop_id = item.job.id.clone();
                        row = row.child(
                            Button::new(("panel-task-stop", index))
                                .ghost()
                                .small()
                                .icon(IconName::Square)
                                .caption_tooltip(t("task-stop"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.stop_shell_job(stop_id.clone(), cx);
                                })),
                        );
                    }
                    rows.push(row.into_any_element());
                    index += 1;
                }
            }
            let subagents: Vec<super::tasks::SubagentRun> = self.transcript.subagents.iter().rev().cloned().collect();
            if !subagents.is_empty() {
                rows.push(super::drawer::panel_group_header(
                    "panel-group-subagents",
                    t("task-group-subagents"),
                    &theme,
                ));
                for run in subagents {
                    let child = run.child.clone();
                    let label = if run.task.trim().is_empty() { run.name.clone() } else { run.task.clone() };
                    let elapsed = if run.status.is_running() {
                        Some(super::tasks::elapsed_secs(run.started_at, crate::time_fmt::now_ms()))
                    } else {
                        None
                    };
                    let color = task_status_color(run.status, &theme);
                    let can_stop = run.status.is_running() && !child.as_str().starts_with("pending:");
                    let open_child = child.clone();
                    let mut row = h_flex()
                        .id(("panel-task", index))
                        .test_support()
                        .w_full()
                        .min_w_0()
                        .gap_2()
                        .items_center()
                        .p_2()
                        .rounded(px(tokens::RADIUS_PILL))
                        .cursor_pointer()
                        .hover(|style| style.bg(theme.sidebar_accent))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_content(TabKind::Subagent(open_child.clone()), cx);
                        }))
                        .child(Icon::new(IconName::Bot).size(px(14.)).text_color(theme.kit().text_muted))
                        .child(div().flex_1().min_w_0().truncate().text_ui().child(label))
                        .when_some(elapsed, |row, elapsed| {
                            row.child(
                                div()
                                    .flex_none()
                                    .text_ui_small()
                                    .text_color(theme.kit().text_muted)
                                    .child(t_args("task-elapsed", &[("secs", (elapsed as u32).into())])),
                            )
                        })
                        .child(div().flex_none().text_ui_small().text_color(color).child(t(run.status.key())));
                    if can_stop {
                        let stop_child = child.clone();
                        row = row.child(
                            Button::new(("panel-task-stop", index))
                                .ghost()
                                .small()
                                .icon(IconName::Square)
                                .caption_tooltip(t("task-stop"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.stop_subagent(stop_child.clone(), cx);
                                })),
                        );
                    }
                    rows.push(row.into_any_element());
                    index += 1;
                }
            }
            if !self.transcript.todos.is_empty() {
                rows.push(super::drawer::panel_group_header("panel-group-todos", t("tray-todos"), &theme));
                for item in &self.transcript.todos {
                    let todo_id = item.id.clone();
                    let status = match item.status {
                        kith_protocol::event::TodoStatus::Pending => super::tasks::TaskStatus::Running,
                        kith_protocol::event::TodoStatus::InProgress => super::tasks::TaskStatus::Running,
                        kith_protocol::event::TodoStatus::Completed => super::tasks::TaskStatus::Completed,
                    };
                    let _ = status;
                    let color = match item.status {
                        kith_protocol::event::TodoStatus::Completed => theme.success_foreground,
                        kith_protocol::event::TodoStatus::InProgress => theme.primary,
                        kith_protocol::event::TodoStatus::Pending => theme.kit().text_muted,
                    };
                    let status_key = match item.status {
                        kith_protocol::event::TodoStatus::Pending => "drawer-pending",
                        kith_protocol::event::TodoStatus::InProgress => "drawer-running",
                        kith_protocol::event::TodoStatus::Completed => "drawer-done",
                    };
                    rows.push(
                        h_flex()
                            .id(("panel-task", index))
                            .test_support()
                            .w_full()
                            .min_w_0()
                            .gap_2()
                            .items_center()
                            .p_2()
                            .rounded(px(tokens::RADIUS_PILL))
                            .cursor_pointer()
                            .hover(|style| style.bg(theme.sidebar_accent))
                            .child(Icon::new(IconName::CircleCheck).size(px(14.)).text_color(theme.kit().text_muted))
                            .child(div().flex_1().min_w_0().truncate().text_ui().child(item.content.clone()))
                            .child(div().flex_none().text_ui_small().text_color(color).child(t(status_key)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_content(TabKind::Todo(todo_id.clone()), cx);
                            }))
                            .into_any_element(),
                    );
                    index += 1;
                }
            }
        }
        if tab == ARTIFACTS {
            for (index, artifact) in self.session_artifacts.iter().enumerate() {
                let item = artifact.clone();
                let time = super::artifacts::format_artifact_time(artifact.created_at);
                let row = h_flex()
                    .id(("panel-artifact", index))
                    .test_support()
                    .w_full()
                    .min_w_0()
                    .gap(px(tokens::SPACE_2))
                    .items_center()
                    .px(px(tokens::SPACE_2))
                    .py(px(tokens::SPACE_2))
                    .rounded(px(tokens::CONTROL_RADIUS))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.sidebar_accent.opacity(0.7)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_artifact(&item, window, cx);
                    }))
                    .child(
                        div()
                            .flex_none()
                            .size(px(tokens::SPACE_6))
                            .rounded(px(tokens::CONTROL_RADIUS))
                            .bg(theme.muted)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(super::artifacts::artifact_kind_icon(artifact.kind))
                                    .size(px(tokens::ICON_SIZE_SMALL))
                                    .text_color(theme.kit().text_muted),
                            ),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(div().truncate().text_ui_medium().child(artifact.title.clone()))
                            .child(
                                h_flex()
                                    .min_w_0()
                                    .items_center()
                                    .gap(px(tokens::SPACE_1))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_caption()
                                            .text_color(theme.kit().text_muted)
                                            .child(artifact.target.clone()),
                                    )
                                    .child(
                                        div().flex_none().text_caption().text_color(theme.kit().text_muted).child(time),
                                    ),
                            ),
                    );
                rows.push(row.into_any_element());
            }
        }
        let (header, title_key, count) = match tab {
            CHANGES => (h_flex().id("drawer-changes-header"), "drawer-tab-changes", Some(rows.len())),
            TASKS => (h_flex().id("drawer-tasks-header"), "drawer-tab-tasks", Some(rows.len())),
            TERMINAL => (h_flex().id("drawer-terminal-header"), "drawer-tab-terminal", None),
            _ => (h_flex().id("drawer-artifacts-header"), "drawer-tab-artifacts", Some(rows.len())),
        };
        let header = drawer_subheader(header, drawer_title_left(t(title_key), count, &theme), None, &theme);
        let body = if rows.is_empty() {
            let (icon, key) = match tab {
                CHANGES => (gpui_kit::assets::IconName::Diff, "drawer-changes-empty"),
                TASKS => (gpui_kit::assets::IconName::CircleCheck, "drawer-tasks-empty"),
                _ => (gpui_kit::assets::IconName::Inbox, "drawer-artifacts-empty"),
            };
            div().id(("drawer-scroll", tab)).flex_1().min_h_0().child(empty_state(icon, t(key)))
        } else {
            div()
                .id(("drawer-scroll", tab))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(tokens::SPACE_2))
                .pt(px(tokens::SPACE_1))
                .pb(px(tokens::SPACE_3))
                .child(v_flex().w_full().gap_1().children(rows))
        };
        v_flex().flex_1().min_h_0().w_full().child(header).child(body)
    }

    fn drawer_files(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let Some(root_label) = self.file_tree.root_label() else {
            let header = drawer_subheader(
                h_flex().id("drawer-files-header"),
                drawer_title_left(t("drawer-tab-files"), None, &theme),
                None,
                &theme,
            );
            let body = div().flex_1().min_h_0().child(empty_state(IconName::FolderOpen, t("files-no-cwd")));
            return v_flex().flex_1().min_h_0().w_full().child(header).child(body).into_any_element();
        };
        let root_path = self.file_tree.root().map(|p| p.display().to_string()).unwrap_or_default();
        let error = self.file_tree.error().map(str::to_owned);
        let truncated = self.file_tree.is_truncated();
        let row_count = self.file_tree.rows().len();
        let searching = self.file_search_query.is_some();

        let body = if searching {
            self.file_search_body(cx).into_any_element()
        } else if row_count == 0 && error.is_none() {
            div().flex_1().min_h_0().child(empty_state(IconName::FolderOpen, t("files-empty"))).into_any_element()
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
                                        .size(px(tokens::ICON_SIZE_SMALL))
                                        .text_color(theme.kit().text_muted)
                                        .into_any_element()
                                    } else {
                                        div().w(px(tokens::ICON_SIZE_SMALL)).flex_none().into_any_element()
                                    };
                                    let kind_icon = Icon::new(if is_dir {
                                        if row.expanded { IconName::FolderOpen } else { IconName::FolderClosed }
                                    } else {
                                        IconName::File
                                    })
                                    .size(px(tokens::ICON_SIZE_SMALL))
                                    .text_color(theme.kit().text_muted);

                                    let menu_path = row.rel_path.clone();
                                    let remote = this.file_tree.remote;
                                    let menu_view = cx.entity().downgrade();
                                    let item = ListItem::new(("file-tree-row", index))
                                        .h(px(tokens::DRAWER_FILE_ROW_HEIGHT))
                                        .py_0()
                                        .rounded(px(tokens::CONTROL_RADIUS))
                                        .pl(px(
                                            tokens::FILE_TREE_INDENT + row.depth as f32 * tokens::FILE_TREE_INDENT_STEP
                                        ))
                                        .pr(px(tokens::SPACE_2))
                                        .accessibility_label(row.rel_path)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if is_dir {
                                                this.file_tree.toggle_dir(&rel_path);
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
                                                .gap(px(tokens::SPACE_1_5))
                                                .child(leading)
                                                .child(kind_icon)
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_ui_small()
                                                        .when(is_dir, |item| item.font_weight(FontWeight::MEDIUM))
                                                        .child(row.name),
                                                ),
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
                    .size_full()
                    .px(px(tokens::SPACE_2))
                    .pt(px(tokens::SPACE_1))
                    .pb(px(tokens::SPACE_3)),
                )
                .vertical_scrollbar(&self.file_tree_scroll)
                .into_any_element()
        };

        let show_inline_path = !root_path.is_empty() && root_path != root_label;
        let tooltip_path = root_path.clone();
        let header_left = h_flex()
            .id("drawer-files-path")
            .test_support()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(tokens::SPACE_1_5))
            .when(!tooltip_path.is_empty(), |el| {
                el.tooltip(move |window, cx| crate::tooltip::caption_tooltip(tooltip_path.clone(), window, cx))
            })
            .child(Icon::new(IconName::FolderOpen).size(px(tokens::ICON_SIZE_SMALL)).text_color(theme.kit().text_muted))
            .child(
                div()
                    .flex_none()
                    .max_w(px(tokens::DRAWER_ROOT_LABEL_MAX_WIDTH))
                    .truncate()
                    .text_ui_small()
                    .font_weight(FontWeight::MEDIUM)
                    .child(root_label),
            )
            .when(show_inline_path, |el| {
                el.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_caption()
                        .text_color(theme.kit().text_muted)
                        .child(root_path),
                )
            });
        let refresh = Button::new("files-refresh")
            .ghost()
            .xsmall()
            .icon(IconName::RefreshCw)
            .caption_tooltip(t("files-refresh"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.refresh_file_tree();
                if this.file_tree.remote {
                    this.refresh_preview();
                }
                cx.notify();
            }))
            .into_any_element();
        // The visibility toggles moved to the bottom bar's filter menu; the
        // header only keeps refresh so the root path has room to breathe.
        let header_actions =
            h_flex().id("drawer-files-actions").test_support().flex_none().items_center().gap(px(4.)).child(refresh);
        let header = drawer_subheader(
            h_flex().id("drawer-files-header"),
            header_left,
            Some(header_actions.into_any_element()),
            &theme,
        );

        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(header)
            .when_some(error, |el, msg| {
                el.child(
                    div()
                        .px(px(tokens::SPACE_3))
                        .pt(px(tokens::SPACE_2))
                        .text_ui_small()
                        .text_color(theme.danger)
                        .child(msg),
                )
            })
            .when(truncated, |el| {
                el.child(
                    div()
                        .px(px(tokens::SPACE_3))
                        .pt(px(tokens::SPACE_2))
                        .text_ui_small()
                        .text_color(theme.kit().text_muted)
                        .child(t("files-truncated")),
                )
            })
            .child(body)
            .into_any_element()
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
            project_id: Some(ProjectId::new("coding")),
            title: Some(id.into()),
            title_generating: false,
            archived_at: None,
            cwd: Some(cwd.display().to_string()),
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[gpui::test]
    fn preview_switches_layout_and_title_restores_chat_without_losing_tabs(cx: &mut TestAppContext) {
        use kith_protocol::config::PreviewLayout;
        cx.update(gpui_kit::init);
        let repo = tempfile::tempdir().unwrap();
        fs::write(repo.path().join("hello.md"), "hello").unwrap();
        let (cmd_tx, _cmd_rx) = unbounded();
        let (tx, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        tx.unbounded_send((0, UiUpdate::Created(SessionId::new("s1")))).unwrap();
        tx.unbounded_send((0, UiUpdate::Sessions(vec![session_summary("s1", repo.path())]))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            assert!(window.try_find("conversation-pane").is_some());
            assert!(window.try_find("preview-layout").is_none());
            app.update(cx, |view, cx| {
                view.prefill_composer("unsent".into(), window, cx);
                view.open_file_tab("hello.md", cx);
            });
            window.render_frame(cx);
            assert!(window.try_find("conversation-pane").is_none());
            window.click("preview-layout", cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).preview_layout(), PreviewLayout::Split);
            assert!(window.try_find("conversation-pane").is_some());
            let before = window.find("conversation-pane").bounds();
            let handle = gpui::point(before.right() - gpui::px(1.), before.center().y);
            window.drag(handle, gpui::point(handle.x + gpui::px(36.), handle.y), cx);
            window.render_frame(cx);
            let after = window.find("conversation-pane").bounds();
            assert!(after.size.width > before.size.width, "{before:?} -> {after:?}");
            // Dragging the split handle far left clamps at CONVERSATION_SPLIT_MIN_WIDTH.
            let handle = gpui::point(after.right() - gpui::px(1.), after.center().y);
            window.drag(handle, gpui::point(after.left() + gpui::px(100.), handle.y), cx);
            window.render_frame(cx);
            let clamped = window.find("conversation-pane").bounds();
            assert!(
                clamped.size.width >= gpui::px(crate::theme::tokens::CONVERSATION_SPLIT_MIN_WIDTH - 1.),
                "{clamped:?}"
            );
            // In split mode the conversation is already visible, so clicking its title is a no-op.
            window.click("session-title", cx);
            window.render_frame(cx);
            assert!(window.try_find("preview-layout").is_some());
            assert!(window.try_find("conversation-pane").is_some());
            // In full preview mode, clicking the session title returns to chat without closing tabs.
            window.click("preview-layout", cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).preview_layout(), PreviewLayout::Full);
            window.click("session-title", cx);
            window.render_frame(cx);
            assert!(window.try_find("preview-layout").is_none());
            assert_eq!(app.read(cx).composer.read(cx).value().as_ref(), "unsent");
            window.click(("preview-tab", 0usize), cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).current_tabs().unwrap().tabs.len(), 1);
            window.click(("tab-close", 0usize), cx);
            window.render_frame(cx);
            assert!(window.try_find("preview-layout").is_none());
            assert!(window.try_find("conversation-pane").is_some());
            assert!(app.read(cx).current_tabs().unwrap().tabs.is_empty());
            app.update(cx, |view, cx| {
                view.ui_prefs.display.preview_layout = PreviewLayout::Split;
                view.open_content(TabKind::Terminal, cx);
            });
            window.render_frame(cx);
            assert!(window.try_find("conversation-pane").is_some());
            assert!(window.try_find("preview-layout").is_some());
        });
    }

    #[test]
    fn artifacts_merge_and_deduplicate_by_session_kind_and_target() {
        use crate::artifacts::merge_artifact_list;
        use kith_protocol::artifact::{Artifact, ArtifactKind, ArtifactSource};
        use kith_protocol::ids::ArtifactId;

        let make = |id: &str, kind: ArtifactKind, target: &str, updated_at| Artifact {
            id: ArtifactId::new(id),
            session_id: SessionId::new("s1"),
            project_id: Some(ProjectId::new("p1")),
            kind,
            source: ArtifactSource::Write,
            target: target.into(),
            title: target.into(),
            absolute_path: None,
            tool_call_id: None,
            entry_id: None,
            size_bytes: Some(10),
            created_at: 100,
            updated_at,
        };
        let mut items = vec![make("a1", ArtifactKind::Document, "report.md", 100)];
        merge_artifact_list(
            &mut items,
            vec![
                make("a1", ArtifactKind::Document, "report.md", 200),
                make("a2", ArtifactKind::Image, "chart.png", 300),
            ],
        );
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id.as_str(), "a2");
        assert_eq!(items[1].updated_at, 200);
    }

    #[test]
    fn partition_git_changes_groups_staged_unstaged_and_counts_stats() {
        use kith_protocol::files::GitChange;

        let changes = vec![
            GitChange { path: "added.rs".into(), status: "A.".into(), ..GitChange::default() },
            GitChange { path: "both.rs".into(), status: "MM".into(), ..GitChange::default() },
            GitChange { path: "gone.rs".into(), status: ".D".into(), ..GitChange::default() },
            GitChange { path: "untracked.md".into(), status: "??".into(), ..GitChange::default() },
        ];
        let (summary, rows) = super::partition_git_changes(&changes);
        assert_eq!(summary, super::GitSummary { added: 2, modified: 1, deleted: 1 });
        assert_eq!(
            rows,
            vec![
                super::GitRow::Header { staged: true, count: 2 },
                super::GitRow::File {
                    file_index: 0,
                    path: "added.rs".into(),
                    code: 'A',
                    staged: true,
                    additions: None,
                    deletions: None,
                },
                super::GitRow::File {
                    file_index: 1,
                    path: "both.rs".into(),
                    code: 'M',
                    staged: true,
                    additions: None,
                    deletions: None,
                },
                super::GitRow::Header { staged: false, count: 3 },
                super::GitRow::File {
                    file_index: 2,
                    path: "both.rs".into(),
                    code: 'M',
                    staged: false,
                    additions: None,
                    deletions: None,
                },
                super::GitRow::File {
                    file_index: 3,
                    path: "gone.rs".into(),
                    code: 'D',
                    staged: false,
                    additions: None,
                    deletions: None,
                },
                super::GitRow::File {
                    file_index: 4,
                    path: "untracked.md".into(),
                    code: '?',
                    staged: false,
                    additions: None,
                    deletions: None,
                },
            ]
        );
    }

    #[test]
    fn drawer_tab_order_puts_changes_first_files_second_and_artifacts_last() {
        assert_eq!(
            (super::CHANGES, super::DRAWER_TAB_FILES, super::TASKS, super::TERMINAL, super::ARTIFACTS),
            (0, 1, 2, 3, 4)
        );
    }

    #[gpui::test]
    fn changes_open_diffs_and_artifacts_open_only_the_latest_successful_file(cx: &mut TestAppContext) {
        use crate::transcript::ToolLine;
        use kith_protocol::ids::ToolCallId;
        cx.update(gpui_kit::init);
        let repo = tempfile::tempdir().unwrap();
        fs::write(repo.path().join("report.md"), "result").unwrap();
        let (cmd_tx, _cmd_rx) = unbounded();
        let (tx, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        tx.unbounded_send((0, UiUpdate::Created(SessionId::new("s1")))).unwrap();
        tx.unbounded_send((0, UiUpdate::Sessions(vec![session_summary("s1", repo.path())]))).unwrap();
        cx.run_until_parked();
        cx.update(|window,cx| {
            window.activate_window();
            app.update(cx, |view,cx| {
                view.drawer_open = true;
                view.drawer_tab = super::CHANGES;
                for (i,path) in ["report.md","report.md","failed.md","unfinished.md","src.rs"].into_iter().enumerate() {
                    view.transcript.tools.push(ToolLine {
                        id: ToolCallId::new(format!("call-{i}")), name:"write".into(),detail:String::new(),
                        input:serde_json::json!({"path":path,"content":"result"}),
                        before:None,new_file:true,output:(i!=3).then(String::new),expanded:false,
                        status:(i==2).then_some(kith_protocol::message::ToolResultStatus::Error),classifier:None,
                    });
                }
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("git-unavailable").is_some());
            assert!(window.try_find(("panel-file", 0usize)).is_none());
            app.update(cx, |view, cx| view.open_batch_review(&[ToolCallId::new("call-1")], cx));
            assert!(matches!(app.read(cx).current_tabs().unwrap().active_tab(),Some(TabKind::Diff{..})));
            use kith_protocol::files::{GitChange, GitStatus};
            let git = GitStatus {
                branch: "main".into(),
                changes: vec![GitChange { path: "report.md".into(), status: "??".into(), ..GitChange::default() }],
            };
            app.update(cx, |view,cx| {
                view.apply_update(0, UiUpdate::GitStatus(SessionId::new("other"), Some(git.clone())),window,cx);
                assert!(view.git_status.is_none());
                view.apply_update(0, UiUpdate::GitStatus(SessionId::new("s1"), Some(git)),window,cx);
            });
            window.render_frame(cx);
            assert!(window.try_find("drawer-changes-header").is_some());
            assert!(window.try_find(("git-group", 0usize)).is_some());
            assert_eq!(window.find(("git-file", 0usize)).bounds().size.height, gpui::px(26.));
            assert!(window.try_find(("panel-file",1usize)).is_none());
            window.click(("git-file",0usize),cx);
            assert!(matches!(
                app.read(cx).current_tabs().unwrap().active_tab(),
                Some(TabKind::GitDiff { rel_path, staged: false }) if rel_path == "report.md"
            ));
            use kith_protocol::files::GitDiff;
            app.update(cx, |view, cx| {
                view.apply_update(
                    0,
                    UiUpdate::GitDiff {
                        session: SessionId::new("s1"),
                        path: "report.md".into(),
                        staged: false,
                        diff: Some(GitDiff {
                            path: "report.md".into(),
                            staged: false,
                            patch: "diff --git a/report.md b/report.md\nnew file mode 100644\n--- /dev/null\n+++ b/report.md\n@@ -0,0 +1,1 @@\n+result\n".into(),
                            additions: 1,
                            deletions: 0,
                            binary: false,
                        }),
                    },
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            assert!(window.try_find("tab-diff-unified").is_some());
            assert!(window.try_find("tab-diff-split").is_some());
            assert!(!app.read(cx).diff_soft_wrap);
            window.click("tab-diff-wrap", cx);
            window.render_frame(cx);
            assert!(app.read(cx).diff_soft_wrap);
            window.click("tab-diff-split", cx);
            assert_eq!(app.read(cx).diff_mode, gpui_kit::component::diff::DiffMode::Split);
            window.render_frame(cx);
            assert!(app.read(cx).diff_soft_wrap);
            window.click("tab-diff-wrap", cx);
            assert!(!app.read(cx).diff_soft_wrap);
            app.update(cx, |view,cx| {
                view.apply_update(0, UiUpdate::GitStatus(SessionId::new("s1"), None),window,cx);
            });
            window.render_frame(cx);
            assert!(window.try_find("git-unavailable").is_some());
            for tab in [super::TASKS, super::TERMINAL, super::ARTIFACTS] {
                app.update(cx, |view, cx| {
                    view.drawer_tab = tab;
                    if tab == super::ARTIFACTS {
                        view.session_artifacts = vec![kith_protocol::artifact::Artifact {
                            id: kith_protocol::ids::ArtifactId::new("art_1"),
                            session_id: SessionId::new("s1"),
                            project_id: Some(ProjectId::new("coding")),
                            kind: kith_protocol::artifact::ArtifactKind::Document,
                            source: kith_protocol::artifact::ArtifactSource::Write,
                            target: "report.md".into(),
                            title: "report.md".into(),
                            absolute_path: Some(repo.path().join("report.md").display().to_string()),
                            tool_call_id: Some(ToolCallId::new("call-1")),
                            entry_id: None,
                            size_bytes: Some(6),
                            created_at: 1000,
                            updated_at: 1000,
                        }];
                    }
                    cx.notify();
                });
                window.render_frame(cx);
            }
            for i in [0usize, 2, 3, 4] {
                assert!(window.try_find(("panel-file", i)).is_none());
            }
            assert!(window.try_find(("panel-artifact", 0usize)).is_some());
            // The right-hand Artifacts tab lists only the current session; no project scope switch.
            assert!(window.try_find("drawer-artifacts-footer").is_none());
            assert!(window.try_find("drawer-artifacts-scope").is_none());
            app.update(cx, |view, cx| view.open_file_tab("report.md", cx));
            assert!(matches!(app.read(cx).current_tabs().unwrap().active_tab(), Some(TabKind::File { rel_path }) if rel_path == "report.md"));
            // Open left-side Artifacts page from sidebar entry.
            window.click("sidebar-artifacts", cx);
            window.render_frame(cx);
            assert!(app.read(cx).artifacts_page.is_some());
            assert!(window.try_find("artifacts-close").is_some());
            window.click("artifacts-close", cx);
            window.render_frame(cx);
            assert!(app.read(cx).artifacts_page.is_none());
        });
    }

    #[gpui::test]
    fn artifact_preview_tab_matches_file_preview_layout_on_remote(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let repo = tempfile::tempdir().unwrap();
        let (cmd_tx, _cmd_rx) = unbounded();
        let (_tx, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx.clone(), rx), window, cx));
            view.update(cx, |view, _cx| {
                view.server.remote = true;
                view.current = Some(SessionId::new("remote"));
                view.sessions = vec![session_summary("remote", repo.path())];
            });
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let artifact = kith_protocol::artifact::Artifact {
            id: kith_protocol::ids::ArtifactId::new("art_doc"),
            session_id: SessionId::new("remote"),
            project_id: Some(ProjectId::new("coding")),
            kind: kith_protocol::artifact::ArtifactKind::Document,
            source: kith_protocol::artifact::ArtifactSource::Write,
            target: "docs/spec.md".into(),
            title: "spec.md".into(),
            absolute_path: Some(repo.path().join("docs/spec.md").display().to_string()),
            tool_call_id: None,
            entry_id: None,
            size_bytes: Some(12),
            created_at: 1000,
            updated_at: 1000,
        };
        cx.update(|window, cx| {
            app.update(cx, |view, cx| {
                view.session_artifacts = vec![artifact.clone()];
                view.artifact_previews.insert(
                    artifact.id.clone(),
                    crate::artifacts::ArtifactPreviewState::Text("# Spec\n\nhello".into()),
                );
                view.open_artifact(&artifact, window, cx);
            });
            window.render_frame(cx);
            // Same header/body layout as the file preview tab: path bar on top, full-bleed content.
            assert!(window.try_find("artifact-preview-header").is_some());
            assert!(window.try_find("artifact-preview-path").is_some());
            assert!(window.try_find("artifact-markdown-preview").is_some());
            assert!(window.try_find("artifact-preview-mode").is_some());
            assert!(window.try_find("artifact-text-preview").is_none());
            assert!(window.try_find(("open-artifact", 0usize)).is_none());
            // Switching to source shows the highlighted editor instead of the rendered Markdown.
            window.click("artifact-preview-source", cx);
            window.render_frame(cx);
            assert!(window.try_find("artifact-source-preview").is_some());
            assert!(window.try_find("artifact-markdown-preview").is_none());
        });
    }

    #[gpui::test]
    fn artifacts_page_pages_rows_twenty_at_a_time(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (_tx, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let items: Vec<kith_protocol::artifact::Artifact> = (0..45)
            .map(|i| kith_protocol::artifact::Artifact {
                id: kith_protocol::ids::ArtifactId::new(format!("art_{i}")),
                session_id: SessionId::new("s1"),
                project_id: None,
                kind: kith_protocol::artifact::ArtifactKind::Document,
                source: kith_protocol::artifact::ArtifactSource::Write,
                target: format!("f{i}.md"),
                title: format!("f{i}.md"),
                absolute_path: None,
                tool_call_id: None,
                entry_id: None,
                size_bytes: Some(1),
                created_at: i as i64,
                updated_at: i as i64,
            })
            .collect();
        cx.update(|window, cx| {
            app.update(cx, |view, cx| {
                view.all_artifacts = items;
                view.open_artifacts(window, cx);
            });
            window.render_frame(cx);
            assert!(window.try_find(("artifact-row", 0usize)).is_some());
            assert!(window.try_find(("artifact-row", 19usize)).is_some());
            assert!(window.try_find(("artifact-row", 20usize)).is_none());
            assert_eq!(app.read(cx).artifacts_page.as_ref().unwrap().page, 1);
            app.update(cx, |view, cx| {
                if let Some(page) = &mut view.artifacts_page {
                    page.page = 3;
                }
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find(("artifact-row", 0usize)).is_some());
            assert!(window.try_find(("artifact-row", 4usize)).is_some());
            assert!(window.try_find(("artifact-row", 5usize)).is_none());
        });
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
        tx.unbounded_send((0, UiUpdate::Created(SessionId::new("remote")))).unwrap();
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
        let entry = FileEntry {
            rel_path: "server.rs".into(),
            name: "server.rs".into(),
            is_dir: false,
            is_hidden: false,
            ignored: false,
        };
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
            assert!(
                app.read(cx).file_previews.contains_key(&app.read(cx).preview_cache_key(repo.path().join("server.rs")))
            );
            app.update(cx, |view, cx| view.add_project(window, cx));
            window.render_frame(cx);
            app.update(cx, |view, cx| {
                view.open_settings_at(crate::settings_config::SettingsTab::Connection, None, window, cx);
            });
            window.render_frame(cx);
            app.update(cx, |view, cx| view.switch_server(None, window, cx));
            window.render_frame(cx);
            assert!(!app.read(cx).server.remote);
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

        update_tx.unbounded_send((0, UiUpdate::Created(SessionId::new("s1")))).unwrap();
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
            for index in [0usize, 1] {
                assert_eq!(window.find(("file-tree-row", index)).bounds().size.height, gpui::px(26.));
            }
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

        cx.update(|window, cx| {
            let view = app.read(cx);
            let tabs = view.current_tabs().unwrap();
            assert_eq!(tabs.tabs.len(), 2);
            assert_eq!(tabs.active_tab(), Some(&TabKind::File { rel_path: "src/main.rs".into() }));
            assert!(view.composer.read(cx).value().is_empty());
            // A Markdown preview defaults to rendered; the source toggle
            // switches back to the editor, and non-Markdown files get no toggle.
            assert!(window.try_find("file-preview-markdown").is_none());
            assert!(window.try_find("file-preview-source").is_none());
            let markdown_tab = tabs.tabs.iter().position(|tab| tab.title() == "README.md").unwrap();
            app.update(cx, |view, cx| view.select_tab(markdown_tab, cx));
            window.render_frame(cx);
            assert!(window.try_find("file-preview-markdown").is_some());
            assert!(window.try_find("file-preview-rendered").is_some());
            window.click("file-preview-source", cx);
            window.render_frame(cx);
            assert!(window.try_find("file-preview-markdown").is_none());
            window.click("file-preview-rendered", cx);
            window.render_frame(cx);
            assert!(window.try_find("file-preview-markdown").is_some());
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
        update_tx.unbounded_send((0, UiUpdate::Created(sid.clone()))).unwrap();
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
                            protected: false,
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
                        tool_call_id: None,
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
                            status: kith_protocol::message::ToolResultStatus::Ok,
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
                    session_id: sid.clone(),
                    seq: 6,
                    ts: 0,
                    event: AgentEvent::ItemCompleted {
                        item_id: ItemId::new("item-2"),
                        item: ItemDone::ToolCall {
                            tool_call_id: write_call_id.clone(),
                            is_error: false,
                            status: kith_protocol::message::ToolResultStatus::Ok,
                            summary: "wrote lib.rs".into(),
                        },
                    },
                }),
            ))
            .unwrap();
        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(EventEnvelope {
                    session_id: sid.clone(),
                    seq: 7,
                    ts: 0,
                    event: AgentEvent::TurnFinished { reason: kith_protocol::event::StopReason::EndTurn },
                }),
            ))
            .unwrap();
        cx.run_until_parked();

        // Expand the file groups: each file directly shows its unified, unwrapped diffs.
        cx.update(|window, cx| {
            app.update(cx, |view, _| {
                for id in [&edit_call_id, &write_call_id] {
                    view.stream_groups_open.insert(format!("file:{id}"));
                }
            });
            window.render_frame(cx);
            assert!(app.read(cx).approval.is_none());
            assert!(!app.read(cx).transcript.prompts[0].is_pending());
            assert!(window.try_find(("inline-diff-view", 0usize)).is_some());
            assert!(window.try_find(("inline-diff-view", 1usize)).is_some());
        });
        cx.run_until_parked();

        cx.update(|_, cx| {
            let view = app.read(cx);
            let edit_cached = view.inline_diffs.get(&edit_call_id).unwrap();
            assert_eq!((edit_cached.additions, edit_cached.deletions), (1, 1));
            let write_cached = view.inline_diffs.get(&write_call_id).unwrap();
            assert_eq!((write_cached.additions, write_cached.deletions), (1, 1));
            assert_eq!(write_cached.state.read(cx).mode(), DiffMode::Unified);
            // The card keeps its own state, so the diff tab cache stays empty until the tab opens.
            assert!(view.tool_diffs.is_empty());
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
            project_id: Some(ProjectId::new("coding")),
            title: None,
            title_generating: false,
            cwd: Some(repo.path().display().to_string()),
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 2,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![
                Message::assistant(vec![ContentBlock::ToolUse {
                    id: call.clone(),
                    name: "edit".into(),
                    input: json!({"path": "lib.rs", "old_string": "old", "new_string": "new"}),
                }]),
                Message {
                    role: Role::User,
                    content: vec![ContentBlock::tool_result(
                        call.clone(),
                        "edited",
                        kith_protocol::message::ToolResultStatus::Ok,
                    )],
                },
            ],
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
        };
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![session_summary("s1", repo.path())]))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot.clone())))).unwrap();
        cx.run_until_parked();

        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            assert!(window.try_find(("stream-file", 0usize)).is_some());
            assert!(window.try_find(("stream-file-diff", 0usize)).is_some());
            assert!(window.try_find(("inline-diff-view", 0usize)).is_none());
            window.click(("stream-file", 0usize), cx);
            window.render_frame(cx);
            assert!(window.try_find(("inline-diff-view", 0usize)).is_some());
            window.click(("stream-file", 0usize), cx);
            window.render_frame(cx);
            assert!(window.try_find(("inline-diff-view", 0usize)).is_none());
        });

        // A reconnect replays the snapshot; the excerpt can still be expanded from history.
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(("stream-file", 0usize)).is_some());
            assert!(window.try_find(("stream-file-diff", 0usize)).is_some());
            window.click(("stream-file", 0usize), cx);
            window.render_frame(cx);
            assert!(window.try_find(("inline-diff-view", 0usize)).is_some());
        });
        cx.update(|_, cx| {
            let view = app.read(cx);
            let cached = view.inline_diffs.get(&call).unwrap();
            assert_eq!((cached.additions, cached.deletions), (1, 1));
            assert!(!cached.line_numbers);
            assert!(view.tool_diffs.is_empty());
        });
        cx.update(|window, cx| {
            window.click(("stream-file-diff", 0usize), cx);
            window.render_frame(cx);
            let view = app.read(cx);
            assert_eq!(
                view.current_tabs().and_then(|tabs| tabs.active_tab()),
                Some(&TabKind::Diff { tool: call.clone(), path: "lib.rs".into() }),
            );
            assert!(view.tool_diffs.get(&call).is_some_and(|diff| !diff.line_numbers));
        });
    }

    #[gpui::test]
    fn drawer_tabs_share_subheader_geometry_and_refresh_button_position(cx: &mut TestAppContext) {
        use kith_protocol::files::{GitChange, GitStatus, TurnFileResult, TurnFileSummary};
        cx.update(gpui_kit::init);
        let repo = tempfile::tempdir().unwrap();
        fs::write(repo.path().join("README.md"), "hello").unwrap();

        let (cmd_tx, _cmd_rx) = unbounded();
        let (tx, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let sid = SessionId::new("s1");
        tx.unbounded_send((0, UiUpdate::Created(sid.clone()))).unwrap();
        tx.unbounded_send((0, UiUpdate::Sessions(vec![session_summary("s1", repo.path())]))).unwrap();
        cx.run_until_parked();

        cx.update(|window, cx| {
            window.activate_window();
            let dirty = GitStatus {
                branch: "main".into(),
                changes: vec![GitChange { path: "README.md".into(), status: ".M".into(), ..GitChange::default() }],
            };
            app.update(cx, |view, cx| {
                view.drawer_open = true;
                view.drawer_tab = super::CHANGES;
                view.apply_update(0, UiUpdate::GitStatus(sid.clone(), Some(dirty)), window, cx);
            });
            window.render_frame(cx);
            let expected_header = window.find("drawer-changes-header").bounds();
            let changes_refresh = window.find("git-changes-refresh").bounds();
            assert_eq!(expected_header.size.height, gpui::px(crate::theme::tokens::DRAWER_SUBHEADER_HEIGHT));
            assert!(window.try_find("changes-uncommitted").is_none());
            assert!(window.try_find("changes-last-turn").is_none());
            assert!(window.try_find("drawer-baseline-filter").is_some());
            let changes_footer = window.find("drawer-changes-footer").bounds();
            assert_eq!(changes_footer.size.height, gpui::px(crate::theme::tokens::DRAWER_FOOTER_HEIGHT));
            assert!(changes_footer.top() > expected_header.bottom());
            let filter = window.find("drawer-baseline-filter").bounds();
            let search_box = window.find("changes-search-input").bounds();
            assert_eq!(search_box.size.height, gpui::px(crate::theme::tokens::DRAWER_FOOTER_CONTROL_HEIGHT));
            assert!(search_box.contains(&filter.center()));
            assert!(filter.left() > search_box.center().x);
            assert_eq!(search_box.right(), changes_footer.right() - gpui::px(crate::theme::tokens::SPACE_3));
            assert_eq!(search_box.left(), changes_footer.left() + gpui::px(crate::theme::tokens::SPACE_3));

            // Clean git state keeps the exact same subheader geometry and refresh button position.
            let clean = GitStatus { branch: "main".into(), changes: vec![] };
            app.update(cx, |view, cx| {
                view.apply_update(0, UiUpdate::GitStatus(sid.clone(), Some(clean)), window, cx);
            });
            window.render_frame(cx);
            assert_eq!(window.find("drawer-changes-header").bounds(), expected_header);
            assert_eq!(window.find("git-changes-refresh").bounds(), changes_refresh);
            let empty_bounds = window.find("git-changes-clean").bounds();
            window.click("changes-search-input", cx);
            window.render_frame(cx);
            assert!(app.read(cx).changes_search.focus_handle(cx).is_focused(window));
            window.click("git-changes-clean", cx);
            window.render_frame(cx);
            assert!(!app.read(cx).changes_search.focus_handle(cx).is_focused(window));

            let turn = TurnFileResult {
                turn: 1,
                complete: true,
                duration_ms: 1000,
                model_ms: 500,
                output_tokens: None,
                prompt_entry: None,
                files: vec![],
            };
            app.update(cx, |view, cx| {
                view.turn_baseline = true;
                view.apply_update(0, UiUpdate::TurnFiles(sid.clone(), Ok(vec![turn.clone()])), window, cx);
            });
            window.render_frame(cx);
            assert_eq!(window.find("drawer-changes-header").bounds(), expected_header);
            assert_eq!(window.find("turn-changes-empty").bounds(), empty_bounds);
            assert_eq!(window.find("drawer-changes-footer").bounds(), changes_footer);

            let turn = TurnFileResult {
                files: vec![TurnFileSummary {
                    path: "README.md".into(),
                    before_exists: true,
                    after_exists: true,
                    additions: Some(1),
                    deletions: Some(0),
                }],
                ..turn
            };
            app.update(cx, |view, cx| {
                view.apply_update(0, UiUpdate::TurnFiles(sid.clone(), Ok(vec![turn])), window, cx);
            });
            window.render_frame(cx);
            assert_eq!(window.find("drawer-changes-header").bounds(), expected_header);
            assert!(window.try_find(("turn-file", 0usize)).is_some());
            app.update(cx, |view, cx| {
                view.turn_baseline = false;
                cx.notify();
            });
            window.render_frame(cx);

            // Files tab matches both the subheader geometry and the refresh button placement.
            app.update(cx, |view, cx| {
                view.drawer_tab = super::DRAWER_TAB_FILES;
                view.sync_file_tree_from_session();
                cx.notify();
            });
            window.render_frame(cx);
            let files_header = window.find("drawer-files-header").bounds();
            let files_search = window.find("files-search-input").bounds();
            assert_eq!(files_search, search_box);
            let options = window.find("drawer-files-filter").bounds();
            assert!(files_search.contains(&options.center()));
            assert!(options.left() > files_search.center().x);
            assert_eq!(files_header.size, expected_header.size);
            assert_eq!(window.find("files-refresh").bounds().size, changes_refresh.size);
            assert!(files_header.contains(&window.find("drawer-files-path").bounds().center()));

            // Tasks, Terminal, and Artifacts share the Files subheader bounds.
            app.update(cx, |view, cx| {
                view.apply_update(0, UiUpdate::GitStatus(sid, None), window, cx);
            });
            // Changes tab without Git status keeps the same subheader and the bottom filter bar.
            app.update(cx, |view, cx| {
                view.drawer_tab = super::CHANGES;
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(window.find("git-unavailable").bounds(), empty_bounds);
            assert_eq!(window.find("drawer-changes-header").bounds(), files_header);
            assert_eq!(window.find("drawer-changes-footer").bounds().bottom(), changes_footer.bottom());

            for (tab, header_id) in [
                (super::TASKS, "drawer-tasks-header"),
                (super::TERMINAL, "drawer-terminal-header"),
                (super::ARTIFACTS, "drawer-artifacts-header"),
            ] {
                app.update(cx, |view, cx| {
                    view.drawer_tab = tab;
                    cx.notify();
                });
                window.render_frame(cx);
                assert_eq!(window.find(header_id).bounds(), files_header, "tab {tab} subheader mismatch");
            }
            assert!(window.try_find("drawer-changes-footer").is_none());
        });
    }

    #[gpui::test]
    fn file_tree_auto_refreshes_on_write_turn_finished_and_tab_switch(cx: &mut TestAppContext) {
        use kith_protocol::event::{AgentEvent, EventEnvelope, ItemDone, ItemStart, StopReason};
        use kith_protocol::ids::{ItemId, ToolCallId};
        use serde_json::json;

        cx.update(gpui_kit::init);
        let workspace = tempfile::tempdir().unwrap();
        let (cmd_tx, _cmd_rx) = unbounded();
        let (tx, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let sid = SessionId::new("s1");
        tx.unbounded_send((0, UiUpdate::Created(sid.clone()))).unwrap();
        tx.unbounded_send((0, UiUpdate::Sessions(vec![session_summary("s1", workspace.path())]))).unwrap();
        cx.run_until_parked();

        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| view.show_files(cx));
            window.render_frame(cx);
            assert!(app.read(cx).file_tree.rows().is_empty());
        });

        // A completed write tool refreshes the file tree automatically.
        let call = ToolCallId::new("call-write");
        fs::write(workspace.path().join("notes.md"), "draft").unwrap();
        for (seq, event) in [
            (
                1,
                AgentEvent::ItemStarted {
                    item_id: ItemId::new("item-1"),
                    item: ItemStart::ToolCall {
                        tool_call_id: call.clone(),
                        name: "write".into(),
                        input: json!({"path": "notes.md", "content": "draft"}),
                    },
                },
            ),
            (
                2,
                AgentEvent::ItemCompleted {
                    item_id: ItemId::new("item-1"),
                    item: ItemDone::ToolCall {
                        tool_call_id: call,
                        is_error: false,
                        status: kith_protocol::message::ToolResultStatus::Ok,
                        summary: "wrote notes.md".into(),
                    },
                },
            ),
        ] {
            tx.unbounded_send((0, UiUpdate::Event(EventEnvelope { session_id: sid.clone(), seq, ts: 0, event })))
                .unwrap();
        }
        cx.run_until_parked();
        cx.update(|_, cx| {
            let names: Vec<_> = app.read(cx).file_tree.rows().iter().map(|r| r.name.clone()).collect();
            assert_eq!(names, vec!["notes.md"]);
        });

        // TurnFinished picks up files created by other tools (such as plugins).
        fs::write(workspace.path().join("report.md"), "report").unwrap();
        tx.unbounded_send((
            0,
            UiUpdate::Event(EventEnvelope {
                session_id: sid,
                seq: 3,
                ts: 0,
                event: AgentEvent::TurnFinished { reason: StopReason::EndTurn },
            }),
        ))
        .unwrap();
        cx.run_until_parked();
        cx.update(|_, cx| {
            let names: Vec<_> = app.read(cx).file_tree.rows().iter().map(|r| r.name.clone()).collect();
            assert_eq!(names, vec!["notes.md", "report.md"]);
        });

        // Switching back to the Files tab refreshes external changes even when cwd is unchanged.
        cx.update(|window, cx| {
            window.click(("drawer-tab", super::CHANGES), cx);
            window.render_frame(cx);
        });
        fs::write(workspace.path().join("slides.md"), "slides").unwrap();
        cx.update(|window, cx| {
            window.click(("drawer-tab", super::DRAWER_TAB_FILES), cx);
            window.render_frame(cx);
            let names: Vec<_> = app.read(cx).file_tree.rows().iter().map(|r| r.name.clone()).collect();
            assert_eq!(names, vec!["notes.md", "report.md", "slides.md"]);
        });
    }

    #[gpui::test]
    fn draft_session_last_turn_shows_no_completed_turns_instead_of_loading(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (tx, rx) = unbounded();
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
                view.current = None;
                view.drawer_open = true;
                view.drawer_tab = super::CHANGES;
                view.turn_baseline = true;
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("turn-changes-none").is_some());
            assert!(window.try_find("turn-changes-loading").is_none());
            assert!(window.try_find("drawer-changes-header").is_some());
        });

        let sid = SessionId::new("s-empty");
        tx.unbounded_send((0, UiUpdate::Created(sid.clone()))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            app.update(cx, |view, cx| {
                view.drawer_open = true;
                view.drawer_tab = super::CHANGES;
                view.turn_baseline = true;
                view.turn_files = None;
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("turn-changes-loading").is_some());
            assert!(window.try_find("turn-changes-none").is_none());

            app.update(cx, |view, cx| {
                view.apply_update(0, UiUpdate::TurnFiles(sid, Ok(vec![])), window, cx);
            });
            window.render_frame(cx);
            assert!(window.try_find("turn-changes-none").is_some());
            assert!(window.try_find("turn-changes-loading").is_none());
        });
    }

    #[gpui::test]
    fn markdown_preview_honors_default_mode_width_and_per_tab_toggle(cx: &mut TestAppContext) {
        use crate::ui_prefs::MarkdownPreviewMode;

        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (_tx, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let repo = tempfile::tempdir().unwrap();
        let sid = SessionId::new("s-md");
        let artifact = kith_protocol::artifact::Artifact {
            id: kith_protocol::ids::ArtifactId::new("art_md_prefs"),
            session_id: sid.clone(),
            project_id: None,
            kind: kith_protocol::artifact::ArtifactKind::Document,
            source: kith_protocol::artifact::ArtifactSource::Write,
            target: "docs/guide.md".into(),
            title: "guide.md".into(),
            absolute_path: None,
            tool_call_id: None,
            entry_id: None,
            size_bytes: Some(24),
            created_at: 1000,
            updated_at: 1000,
        };
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(800.)));
        cx.update(|window, cx| {
            app.update(cx, |view, cx| {
                view.server.remote = true;
                view.current = Some(sid.clone());
                view.sessions = vec![session_summary("s-md", repo.path())];
                view.ui_prefs.markdown_default_mode = MarkdownPreviewMode::Source;
                view.ui_prefs.markdown_preview_width = Some(700);
                view.session_artifacts = vec![artifact.clone()];
                view.artifact_previews.insert(
                    artifact.id.clone(),
                    crate::artifacts::ArtifactPreviewState::Text("---\ntitle: Guide\n---\n\n# Guide\n\nBody".into()),
                );
                view.open_artifact(&artifact, window, cx);
            });
            window.render_frame(cx);
            assert!(window.try_find("artifact-source-preview").is_some());
            assert!(window.try_find("artifact-markdown-preview").is_none());

            // Per-tab toggle overrides default Source -> Preview.
            window.click("artifact-preview-rendered", cx);
            window.render_frame(cx);
            assert!(window.try_find("artifact-markdown-preview").is_some());
            let col_700 = window.find("artifact-markdown-preview-column").bounds();
            assert!((f32::from(col_700.size.width) - 700.).abs() <= 2.);

            // Setting width to None lets the column span the available pane width.
            app.update(cx, |view, cx| {
                view.ui_prefs.markdown_preview_width = None;
                cx.notify();
            });
            window.render_frame(cx);
            let col_full = window.find("artifact-markdown-preview-column").bounds();
            assert!(f32::from(col_full.size.width) > f32::from(col_700.size.width) + 100.);
        });
    }

    #[gpui::test]
    fn mobile_drawer_overlay_blurs_changes_search_on_outside_press(cx: &mut TestAppContext) {
        use kith_protocol::files::GitStatus;
        cx.update(gpui_kit::init);
        let repo = tempfile::tempdir().unwrap();
        let (cmd_tx, _cmd_rx) = unbounded();
        let (tx, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let sid = SessionId::new("s-mobile-drawer");
        tx.unbounded_send((0, UiUpdate::Created(sid.clone()))).unwrap();
        tx.unbounded_send((0, UiUpdate::Sessions(vec![session_summary("s-mobile-drawer", repo.path())]))).unwrap();
        cx.run_until_parked();
        cx.simulate_resize(gpui::size(gpui::px(390.), gpui::px(844.)));
        cx.update(|window, cx| {
            window.activate_window();
            let clean = GitStatus { branch: "main".into(), changes: vec![] };
            app.update(cx, |view, cx| {
                view.mobile.open_drawer();
                view.drawer_tab = super::CHANGES;
                view.apply_update(0, UiUpdate::GitStatus(sid.clone(), Some(clean)), window, cx);
            });
            window.render_frame(cx);
            window.click("changes-search-input", cx);
            window.render_frame(cx);
            assert!(app.read(cx).changes_search.focus_handle(cx).is_focused(window));
            window.click("git-changes-clean", cx);
            window.render_frame(cx);
            assert!(!app.read(cx).changes_search.focus_handle(cx).is_focused(window));
        });
    }
}
