//! Desktop window controls live above the workspace on Windows and Linux.
#[cfg(feature = "gpui")]
mod window_bar;

pub(super) const SEPARATE_BAR: bool = cfg!(all(feature = "gpui", any(windows, target_os = "linux")));

use super::app::AppView;
use super::drawer::{DRAWER_TAB_FILES, TERMINAL};
use super::i18n::t;
use super::session_actions::session_label;
use super::tabs::TabKind;
use super::tooltip::CaptionTooltipExt as _;
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use gpui_kit::assets::IconName;
use gpui_kit::base::{InteractiveElementExt as _, TestSupportExt as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableMask;
use gpui_kit::component::shimmer::ShimmerText;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Icon, Selectable as _, Sizable as _, Theme, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::config::PreviewLayout;

pub(super) fn column_bar(
    container: Stateful<Div>,
    background: Hsla,
    first: bool,
    last: bool,
    window: &Window,
    content: impl IntoElement,
) -> AnyElement {
    let inset =
        if cfg!(target_os = "macos") && first && !window.is_fullscreen() { tokens::TRAFFIC_LIGHT_INSET } else { 0. };
    let row = container
        .test_support()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .flex_none()
        .overflow_hidden()
        .h(px(tokens::TITLE_BAR_HEIGHT));
    #[cfg(feature = "gpui")]
    let row = if SEPARATE_BAR {
        // Let the parent pane's background and rounded corner show through on Windows and Linux.
        let _ = (inset, last, background);
        row.child(content)
    } else {
        // Keep the intrinsic width of long tab lists out of the native caption layout.
        let content = div().absolute().top_0().left_0().size_full().overflow_hidden().child(content);
        row.bg(background).child(
            super::title_bar()
                .w_full()
                .min_w_0()
                .window_controls(last)
                .pl(px(inset))
                .bg(background)
                .rounded_none()
                .child(content),
        )
    };
    #[cfg(not(feature = "gpui"))]
    let row = {
        let _ = (inset, last);
        row.bg(background).child(content)
    };
    row.into_any_element()
}

fn strip(container: Stateful<Div>, scroll: &ScrollHandle, items: Vec<AnyElement>) -> impl IntoElement {
    div()
        .relative()
        .w_0()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .child(
            container
                .w_full()
                .min_w_0()
                .items_center()
                .gap(px(2.))
                .overflow_x_scroll()
                .track_scroll(scroll)
                .children(items),
        )
        .child(ScrollableMask::vertical_wheel(scroll))
}

fn tab(container: Stateful<Div>, selected: bool, theme: &Theme) -> Stateful<Div> {
    let kit = theme.kit();
    container
        .flex_none()
        .h(px(tokens::TAB_HEIGHT))
        .items_center()
        .gap_1()
        .rounded(px(tokens::CONTROL_RADIUS))
        .px(px(tokens::SPACE_3))
        .cursor_pointer()
        .text_ui()
        .text_color(if selected { theme.foreground } else { theme.kit().text_muted })
        .when(selected, |el| el.bg(kit.row_active).text_title())
        .when(!selected, |el| el.hover(|style| style.bg(kit.overlay_hover).text_color(theme.foreground)))
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_double_click(|_, _, cx| cx.stop_propagation())
}

fn tool(button: Button, icon: impl Into<Icon>, hint: &'static str) -> Button {
    button
        .ghost()
        .small()
        .icon(icon)
        .caption_tooltip(t(hint))
        .h(px(tokens::TAB_HEIGHT))
        .w(px(tokens::TAB_HEIGHT))
        .rounded(px(tokens::RADIUS_PILL))
}

pub(super) fn preview_tab_menu(
    menu: PopupMenu,
    view: &WeakEntity<AppView>,
    index: usize,
    tab_count: usize,
) -> PopupMenu {
    let close_view = view.clone();
    let others_view = view.clone();
    let left_view = view.clone();
    let right_view = view.clone();
    let all_view = view.clone();
    menu.item(PopupMenuItem::new(t("tab-close-this")).on_click(move |_, _, cx| {
        let _ = close_view.update(cx, |this, cx| this.close_tab(index, cx));
    }))
    .item(PopupMenuItem::new(t("tab-close-others")).disabled(tab_count < 2).on_click(move |_, _, cx| {
        let _ = others_view.update(cx, |this, cx| this.close_other_tabs(index, cx));
    }))
    .item(PopupMenuItem::new(t("tab-close-left")).disabled(index == 0).on_click(move |_, _, cx| {
        let _ = left_view.update(cx, |this, cx| this.close_tabs_to_left(index, cx));
    }))
    .item(PopupMenuItem::new(t("tab-close-right")).disabled(index + 1 >= tab_count).on_click(move |_, _, cx| {
        let _ = right_view.update(cx, |this, cx| this.close_tabs_to_right(index, cx));
    }))
    .separator()
    .item(PopupMenuItem::new(t("tab-close-all")).on_click(move |_, _, cx| {
        let _ = all_view.update(cx, |this, cx| this.close_all_tabs(cx));
    }))
}

fn content_icon(kind: &TabKind) -> IconName {
    match kind {
        TabKind::Terminal => IconName::SquareTerminal,
        TabKind::Todo(_) => IconName::CircleCheck,
        TabKind::ShellJob(_) => IconName::SquareTerminal,
        TabKind::Subagent(_) => IconName::Bot,
        TabKind::Diff { .. } | TabKind::GitDiff { .. } | TabKind::TurnDiff { .. } => IconName::FileDiff,
        TabKind::Artifact { .. } => IconName::Inbox,
        TabKind::File { rel_path } => match rel_path.rsplit('.').next() {
            Some("md" | "txt" | "rst") => IconName::BookOpen,
            Some("toml" | "json" | "yaml" | "yml") => IconName::Settings,
            Some("sh" | "bash" | "zsh") => IconName::SquareTerminal,
            _ => IconName::FileText,
        },
    }
}

impl AppView {
    fn sidebar_toggle(&self, cx: &mut Context<Self>) -> Button {
        tool(Button::new("sidebar-toggle"), IconName::PanelLeft, self.sidebar_hint())
            .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx)))
    }

    fn sidebar_hint(&self) -> &'static str {
        if self.sidebar_open { "toolbar-sidebar-hide" } else { "toolbar-sidebar-show" }
    }

    fn drawer_hint(&self) -> &'static str {
        if self.drawer_open { "toolbar-drawer-hide" } else { "toolbar-drawer-show" }
    }

    fn navigation_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex().items_center().flex_none().gap(px(2.)).child(self.sidebar_toggle(cx)).child(
            tool(Button::new("workspace-search"), IconName::Search, "toolbar-search")
                .on_click(cx.listener(|this, _, window, cx| this.open_palette(window, cx))),
        )
    }

    pub(super) fn navigation_bar(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if SEPARATE_BAR {
            return None;
        }
        let bar_bg = if self.has_wallpaper() || self.sidebar_blur_active() {
            gpui_kit::transparent_black()
        } else {
            cx.theme().sidebar
        };
        let content = h_flex().w_full().h_full().items_center().px_2().child(self.navigation_controls(cx));
        Some(column_bar(div().id("navigation-bar"), bar_bg, true, false, window, content))
    }

    fn drawer_toggle(&self, cx: &mut Context<Self>) -> Button {
        tool(Button::new("drawer"), IconName::PanelRight, self.drawer_hint())
            .on_click(cx.listener(|this, _, _, cx| this.toggle_drawer(cx)))
    }

    fn session_title_contents(&self, theme: &Theme, compact: bool) -> Div {
        let row = h_flex().min_w_0().items_center().gap(px(tokens::SPACE_2));
        let session = self.current_session();
        let project = match session {
            Some(session) => {
                session.project_id.as_ref().and_then(|id| self.projects.iter().find(|project| &project.id == id))
            }
            None => self.draft_project.as_ref(),
        };
        let space = match session {
            Some(session) => session.project_id.is_none(),
            None => self.draft_project.is_none(),
        };
        let branch =
            session.and(self.git_status.as_ref()).map(|status| status.branch.as_str()).filter(|name| !name.is_empty());
        let context = |icon: IconName, name: &str| {
            h_flex()
                .min_w_0()
                .gap_1()
                .text_ui_small()
                .text_color(theme.kit().text_muted)
                .child(Icon::new(icon).size(px(13.)))
                .child(div().min_w_0().max_w(px(112.)).truncate().child(name.to_owned()))
        };
        let space_label = t("draft-no-project");
        row.when(space, |row| row.child(context(IconName::House, space_label.as_ref())))
            .when_some(project, |row, project| row.child(context(IconName::Folder, &project.name)))
            .children(branch.map(|name| context(IconName::GitBranch, name)))
            .when_some(session, |row, session| {
                let regenerating = self.is_summary_title_generating(session);
                let title_el: AnyElement = if regenerating {
                    h_flex()
                        .min_w_0()
                        .items_center()
                        .gap(px(tokens::SPACE_1_5))
                        .child(
                            div()
                                .id("header-title-spinner")
                                .test_support()
                                .flex_none()
                                .child(Spinner::new().xsmall().color(theme.kit().text_muted)),
                        )
                        .child(
                            div()
                                .id("header-title-shimmer")
                                .test_support()
                                .min_w_0()
                                .when(compact, |title| title.max_w(px(154.)))
                                .child(
                                    ShimmerText::new(session_label(session))
                                        .spread(0.55)
                                        .highlight_color(theme.foreground)
                                        .text_color(theme.kit().text_muted)
                                        .truncate(),
                                ),
                        )
                        .into_any_element()
                } else {
                    div()
                        .min_w_0()
                        .when(compact, |title| title.max_w(px(154.)))
                        .truncate()
                        .child(session_label(session))
                        .into_any_element()
                };
                row.child(div().flex_none().size(px(3.)).rounded_full().bg(theme.kit().text_muted)).child(title_el)
            })
    }

    fn session_title_tab(&self, theme: &Theme, visible: bool, cx: &mut Context<Self>) -> impl IntoElement {
        tab(h_flex().id("session-title"), !visible, theme)
            .test_support()
            .flex_shrink_1()
            .min_w_0()
            .child(self.session_title_contents(theme, true))
            .on_click(cx.listener(|this, _, _, cx| this.show_conversation(cx)))
    }

    fn session_title_static(&self, theme: &Theme) -> impl IntoElement {
        h_flex()
            .id("session-title")
            .test_support()
            .flex_shrink_1()
            .min_w_0()
            .h(px(tokens::TAB_HEIGHT))
            .items_center()
            .px(px(tokens::SPACE_2))
            .text_title()
            .text_color(theme.foreground)
            .child(self.session_title_contents(theme, false))
    }

    fn layout_toggle(&self, cx: &mut Context<Self>) -> Button {
        let split = self.preview_layout() == PreviewLayout::Split;
        let (icon, hint): (Icon, &'static str) = if split {
            (Icon::new(IconName::Maximize2), "preview-use-full")
        } else {
            (Icon::new(IconName::SquareSplitHorizontal), "preview-use-split")
        };
        tool(Button::new("preview-layout"), icon, hint)
            .on_click(cx.listener(|this, _, _, cx| this.toggle_preview_layout(cx)))
    }

    pub(super) fn workspace_bar(&self, window: &Window, drawer_open: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let mut row = h_flex()
            .w_full()
            .h_full()
            .min_w_0()
            .px_2()
            .gap_1()
            .items_center()
            .when(!self.sidebar_open && !SEPARATE_BAR, |row| row.child(self.navigation_controls(cx)));
        if self.current.is_none() {
            row = row.child(self.session_title_static(&theme)).child(div().flex_1());
        } else {
            let visible = self.current_tabs().is_some_and(|tabs| tabs.visible);
            let has_tabs = self.current_tabs().is_some_and(|tabs| !tabs.tabs.is_empty());
            row = if has_tabs {
                row.child(self.session_title_tab(&theme, visible, cx))
                    .child(
                        div()
                            .flex_none()
                            .h(px(tokens::SPACE_4))
                            .w(px(1.))
                            .mx(px(tokens::SPACE_1))
                            .rounded_full()
                            .bg(theme.border),
                    )
                    .child(self.preview_tabs(cx))
            } else {
                row.child(self.session_title_static(&theme)).child(div().flex_1())
            };
            if visible {
                row = row.child(self.layout_toggle(cx));
            }
        }
        if !drawer_open {
            row = row.child(self.drawer_toggle(cx));
        }
        column_bar(
            div().id("workspace-bar"),
            self.workspace_surface_color(&theme),
            !self.sidebar_open,
            !drawer_open,
            window,
            row,
        )
    }

    pub(super) fn conversation_bar(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let row = h_flex()
            .w_full()
            .h_full()
            .min_w_0()
            .px_2()
            .gap_1()
            .items_center()
            .when(!self.sidebar_open && !SEPARATE_BAR, |row| row.child(self.navigation_controls(cx)))
            .child(self.session_title_static(&theme))
            .child(div().flex_1());
        column_bar(
            div().id("conversation-bar"),
            self.workspace_surface_color(&theme),
            !self.sidebar_open,
            false,
            window,
            row,
        )
    }

    pub(super) fn preview_bar(&self, window: &Window, drawer_open: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let mut row = h_flex()
            .w_full()
            .h_full()
            .min_w_0()
            .px_2()
            .gap_1()
            .items_center()
            .child(self.preview_tabs(cx))
            .child(self.layout_toggle(cx));
        if !drawer_open {
            row = row.child(self.drawer_toggle(cx));
        }
        column_bar(div().id("preview-bar"), self.workspace_surface_color(&theme), false, !drawer_open, window, row)
    }

    fn preview_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let menu_view = cx.entity().downgrade();
        let mut items = vec![];
        if let Some(tabs) = self.current_tabs() {
            let tab_count = tabs.tabs.len();
            for (index, kind) in tabs.tabs.iter().enumerate() {
                let label = match kind {
                    TabKind::Terminal => t("drawer-tab-terminal").to_string(),
                    TabKind::Todo(id) => self
                        .transcript
                        .todos
                        .iter()
                        .find(|item| &item.id == id)
                        .and_then(|item| item.content.lines().next())
                        .map(|line| line.chars().take(48).collect())
                        .unwrap_or_else(|| kind.title()),
                    TabKind::ShellJob(id) => self
                        .transcript
                        .shell_jobs
                        .iter()
                        .find(|item| &item.job.id == id)
                        .map(|item| {
                            item.job.command.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(48).collect()
                        })
                        .unwrap_or_else(|| kind.title()),
                    TabKind::Subagent(id) => self
                        .transcript
                        .subagents
                        .iter()
                        .find(|run| &run.child == id)
                        .map(|run| {
                            let text = if run.task.trim().is_empty() { &run.name } else { &run.task };
                            text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(48).collect()
                        })
                        .unwrap_or_else(|| kind.title()),
                    _ => kind.title(),
                };
                let group: SharedString = format!("preview-{index}").into();
                let close = Button::new(("tab-close", index))
                    .ghost()
                    .xsmall()
                    .icon(IconName::Close)
                    .caption_tooltip(t("tab-close"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.close_tab(index, cx);
                    }));
                items.push(
                    tab(h_flex().id(("preview-tab", index)), tabs.visible && tabs.active == index, &theme)
                        .test_support()
                        .max_w(px(tokens::TAB_MAX_WIDTH))
                        .pr(px(3.))
                        .group(group.clone())
                        .child(Icon::new(content_icon(kind)).size(px(15.)))
                        .child(div().min_w_0().truncate().child(label))
                        .child(div().flex_none().opacity(0.).group_hover(group, |style| style.opacity(1.)).child(close))
                        .on_click(cx.listener(move |this, _, _, cx| this.select_tab(index, cx)))
                        .context_menu({
                            let menu_view = menu_view.clone();
                            move |menu, _, _| preview_tab_menu(menu, &menu_view, index, tab_count)
                        })
                        .into_any_element(),
                );
            }
        }
        strip(h_flex().id("preview-tabs"), &self.preview_scroll, items)
    }

    pub(super) fn drawer_bar(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let tabs = [
            ("drawer-tab-changes", IconName::Diff),
            ("drawer-tab-files", IconName::FolderOpen),
            ("drawer-tab-tasks", IconName::CircleCheck),
            ("drawer-tab-terminal", IconName::SquareTerminal),
            ("drawer-tab-artifacts", IconName::Inbox),
        ];
        let items = tabs
            .into_iter()
            .enumerate()
            .map(|(index, (key, icon))| {
                let selected = self.drawer_tab == index;
                let label = t(key);
                tool(Button::new(("drawer-tab", index)), icon, key)
                    .selected(selected)
                    .toggled(selected)
                    .accessibility_label(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.drawer_tab = index;
                        this.drawer_scroll.scroll_to_item(index);
                        match index {
                            DRAWER_TAB_FILES => this.sync_and_refresh_file_tree(),
                            TERMINAL => this.open_content(TabKind::Terminal, cx),
                            _ => {}
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        column_bar(
            div().id("drawer-bar"),
            self.workspace_surface_color(&theme),
            false,
            true,
            window,
            h_flex()
                .w_full()
                .min_w_0()
                .h_full()
                .items_center()
                .gap_1()
                .px_2()
                .child(strip(h_flex().id("drawer-tabs"), &self.drawer_scroll, items))
                .child(self.drawer_toggle(cx)),
        )
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::{AppView, SEPARATE_BAR, tokens};
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, TestAppContext, px};
    use kith_client::SessionSummary;
    use kith_protocol::ids::{ProjectId, SessionId};

    #[gpui::test]
    fn controls_follow_visible_columns_and_tabs_share_one_row(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (tx, _rx) = unbounded();
        let (_updates, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.current = Some(SessionId::new("chrome"));
                view.open_file_tab("notes.md", cx);
            });
            window.render_frame(cx);
            let center = window.find("workspace-bar").bounds();
            let expected_top = if SEPARATE_BAR { tokens::WINDOW_BAR_HEIGHT } else { 0. };
            assert_eq!(center.top(), px(expected_top));
            assert_eq!(center.size.height, px(tokens::TITLE_BAR_HEIGHT));
            if !SEPARATE_BAR {
                let left = window.find("navigation-bar").bounds();
                assert_eq!(left.top(), center.top());
                assert_eq!(left.size.height, px(tokens::TITLE_BAR_HEIGHT));
                assert_eq!(center.center().y, left.center().y);
            }
            assert_eq!(tokens::TITLE_BAR_HEIGHT, 46.);
            assert_eq!(tokens::TITLE_BAR_TOP_PADDING, 8.);
            for bounds in [
                window.find("session-title").bounds(),
                window.find(("preview-tab", 0usize)).bounds(),
                window.find("preview-layout").bounds(),
            ] {
                assert_eq!(bounds.top(), center.top() + px(tokens::TITLE_BAR_TOP_PADDING));
                assert_eq!(bounds.center().y, center.center().y);
            }
            let search = window.find("workspace-search").bounds();
            if SEPARATE_BAR {
                let bar = window.find("window-bar").bounds();
                assert!(bar.contains(&search.center()));
                assert!((f32::from(search.center().x) - f32::from(bar.center().x)).abs() <= 0.5);
                assert_eq!(search.center().y, bar.center().y);
            } else {
                assert_eq!(search.top(), center.top() + px(tokens::TITLE_BAR_TOP_PADDING));
                assert_eq!(search.center().y, center.center().y);
                assert!(window.find("navigation-bar").bounds().contains(&search.center()));
            }
            assert!(center.contains(&window.find("session-title").bounds().center()));
            assert!(center.contains(&window.find(("preview-tab", 0usize)).bounds().center()));
            app.update(cx, |view, cx| {
                for index in 1..=20 {
                    view.open_file_tab(&format!("long-preferences-file-{index}.toml"), cx);
                }
            });
            window.render_frame(cx);
            let last = window.find(("preview-tab", 20usize)).bounds();
            let layout = window.find("preview-layout").bounds();
            assert!(last.right() <= layout.left() && center.contains(&layout.center()), "{last:?} {layout:?}");
            window.hover(("preview-tab", 20usize), cx);
            window.click(("tab-close", 20usize), cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).current_tabs().unwrap().active, 19);
            window.click("session-title", cx);
            window.render_frame(cx);
            assert!(window.try_find("preview-layout").is_none());
            window.click(("preview-tab", 19usize), cx);
            window.render_frame(cx);
            assert!(window.try_find("preview-layout").is_some());
            window.click("sidebar-toggle", cx);
            window.render_frame(cx);
            assert!(window.try_find("navigation-bar").is_none());
            let workspace = window.find("workspace-bar").bounds();
            let sidebar = window.find("sidebar-toggle").bounds();
            let search = window.find("workspace-search").bounds();
            if SEPARATE_BAR {
                let bar = window.find("window-bar").bounds();
                assert_eq!(bar.size.height, px(tokens::WINDOW_BAR_HEIGHT));
                assert_eq!(bar.bottom(), workspace.top());
                assert_eq!(sidebar.center().y, bar.center().y);
                assert!((f32::from(search.center().x) - f32::from(bar.center().x)).abs() <= 0.5);
                assert_eq!(search.center().y, bar.center().y);
                assert!(bar.contains(&search.center()));
                for id in ["menu-file", "menu-edit", "menu-view", "menu-help"] {
                    assert!(bar.contains(&window.find(id).bounds().center()));
                }
            } else {
                assert!(workspace.contains(&search.center()));
                assert!(workspace.contains(&sidebar.center()));
                assert_eq!(sidebar.center().y, center.center().y);
            }
            window.click("drawer", cx);
            window.render_frame(cx);
            let right = window.find("drawer-bar").bounds();
            assert_eq!(right.top(), center.top());
            assert_eq!(right.size.height, px(tokens::TITLE_BAR_HEIGHT));
            assert_eq!(right.center().y, center.center().y);
            let toggle = window.find("drawer").bounds();
            assert_eq!(toggle.top(), center.top() + px(tokens::TITLE_BAR_TOP_PADDING));
            assert_eq!(toggle.center().y, center.center().y);
            assert_eq!(
                window.find(("drawer-tab", 0usize)).bounds().top(),
                center.top() + px(tokens::TITLE_BAR_TOP_PADDING)
            );
            assert!(right.contains(&toggle.center()), "right={right:?} toggle={toggle:?}");
            window.click(("drawer-tab", 1usize), cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).drawer_tab, 1);
            window.click("drawer", cx);
            window.render_frame(cx);
            assert!(window.try_find("drawer-bar").is_none());
            window.click("sidebar-toggle", cx);
            window.render_frame(cx);
            assert!(window.try_find("workspace-search").is_some());
            if SEPARATE_BAR {
                window.click("menu-view", cx);
                window.render_frame(cx);
                window.within("popup-menu").click(2usize, cx);
                window.render_frame(cx);
                assert!(app.read(cx).drawer_open);
            }
            window.click("workspace-search", cx);
            window.render_frame(cx);
            use gpui_kit::component::WindowExt as _;
            assert!(window.has_active_dialog(cx));
        });
    }

    #[gpui::test]
    fn split_preview_splits_the_top_bar_with_the_panes(cx: &mut TestAppContext) {
        use kith_protocol::config::PreviewLayout;

        cx.update(gpui_kit::init);
        let (tx, _rx) = unbounded();
        let (_updates, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                let session = SessionSummary {
                    id: SessionId::new("split"),
                    project_id: Some(ProjectId::new("split-project")),
                    title: Some("磁盘备份，在备份完成后继续处理后续任务".into()),
                    title_generating: false,
                    archived_at: None,
                    pinned_at: None,
                    cwd: None,
                    model: None,
                    permission_mode: Default::default(),
                    status: "idle".into(),
                    pending_attention: false,
                    last_event_seq: 0,
                    created_at: 0,
                    updated_at: 0,
                };
                view.current = Some(session.id.clone());
                view.sessions.push(session);
                view.open_file_tab("notes.md", cx);
            });
            window.render_frame(cx);
            window.click("preview-layout", cx);
            window.render_frame(cx);

            assert!(window.try_find("workspace-bar").is_none());
            let conversation_pane = window.find("conversation-pane").bounds();
            let preview_pane = window.find("preview-pane").bounds();
            let conversation_bar = window.find("conversation-bar").bounds();
            let preview_bar = window.find("preview-bar").bounds();
            if SEPARATE_BAR {
                let window_bar = window.find("window-bar").bounds();
                assert_eq!(conversation_bar.top(), window_bar.bottom());
            } else {
                let navigation = window.find("navigation-bar").bounds();
                assert_eq!(conversation_bar.top(), navigation.top());
                assert_eq!(conversation_bar.center().y, navigation.center().y);
            }
            assert_eq!(preview_bar.top(), conversation_bar.top());
            assert_eq!(preview_bar.center().y, conversation_bar.center().y);
            assert_eq!(conversation_bar.size.width, conversation_pane.size.width);
            assert_eq!(preview_bar.size.width, preview_pane.size.width);
            assert!(conversation_bar.contains(&window.find("session-title").bounds().center()));
            assert!(window.find("session-title").bounds().size.width > px(154.));
            assert!(!preview_bar.contains(&window.find("session-title").bounds().center()));
            assert!(preview_bar.contains(&window.find(("preview-tab", 0usize)).bounds().center()));
            assert!(!conversation_bar.contains(&window.find(("preview-tab", 0usize)).bounds().center()));
            assert!(preview_bar.contains(&window.find("preview-layout").bounds().center()));
            assert!(preview_bar.contains(&window.find("drawer").bounds().center()));

            window.click("sidebar-toggle", cx);
            window.render_frame(cx);
            assert!(window.try_find("navigation-bar").is_none());
            let conversation_bar = window.find("conversation-bar").bounds();
            let host = if SEPARATE_BAR { window.find("window-bar").bounds() } else { conversation_bar };
            assert!(host.contains(&window.find("sidebar-toggle").bounds().center()));
            assert!(host.contains(&window.find("workspace-search").bounds().center()));
            assert_eq!(conversation_bar.center().y, window.find("preview-bar").bounds().center().y);

            window.click("drawer", cx);
            window.render_frame(cx);
            let preview_bar = window.find("preview-bar").bounds();
            let drawer_bar = window.find("drawer-bar").bounds();
            assert_eq!(preview_bar.center().y, drawer_bar.center().y);
            assert!(drawer_bar.contains(&window.find("drawer").bounds().center()));
            assert!(!preview_bar.contains(&window.find("drawer").bounds().center()));
            window.click("drawer", cx);
            window.render_frame(cx);

            window.click("preview-layout", cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).preview_layout(), PreviewLayout::Full);
            assert!(window.try_find("workspace-bar").is_some());
            assert!(window.try_find("conversation-bar").is_none());
            assert!(window.try_find("preview-bar").is_none());
            assert!(window.try_find("conversation-pane").is_none());
            let shared = window.find("workspace-bar").bounds();
            assert!(shared.contains(&window.find("session-title").bounds().center()));
            assert!(shared.contains(&window.find(("preview-tab", 0usize)).bounds().center()));
            assert!(shared.contains(&window.find("preview-layout").bounds().center()));
        });
    }
}
