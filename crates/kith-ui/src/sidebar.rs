use super::app::AppView;
use super::i18n::t;
use super::live::UiCmd;
use super::session_actions::{DetailRequest, dialog_header, session_label};
use super::settings_config::SettingsTab;
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::Side;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::sidebar::{Sidebar, SidebarItem, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::v_flex;
use gpui_kit::component::{ActiveTheme as _, Collapsible, Icon, IconName, Sizable as _, Theme, WindowExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_client::{SessionSummary, WorkMode};
use kith_protocol::ids::ProjectId;
use kith_protocol::model::Project;
use std::rc::Rc;

/// What a session row shows next to its title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SessionBadge {
    Running,
    WaitingApproval,
}

pub(super) fn session_badge(session: &SessionSummary) -> Option<SessionBadge> {
    match session.status.as_str() {
        "running" => Some(SessionBadge::Running),
        "waiting_permission" => Some(SessionBadge::WaitingApproval),
        _ => None,
    }
}

/// Counts shown on a collapsed project row: (running, waiting for approval).
pub(super) fn project_badges(sessions: &[SessionSummary], project: &ProjectId) -> (usize, usize) {
    sessions.iter().filter(|session| session.project_id.as_ref() == Some(project)).fold(
        (0, 0),
        |(run, wait), session| match session_badge(session) {
            Some(SessionBadge::Running) => (run + 1, wait),
            Some(SessionBadge::WaitingApproval) => (run, wait + 1),
            None => (run, wait),
        },
    )
}

/// Compact status icon matching the run-status line: spinner while running, alert while waiting.
fn badge_indicator(badge: SessionBadge, count: Option<usize>, theme: &Theme) -> AnyElement {
    let icon: AnyElement = match badge {
        SessionBadge::Running => Spinner::new().xsmall().color(theme.muted_foreground).into_any_element(),
        SessionBadge::WaitingApproval => Icon::new(gpui_kit::assets::IconName::CircleAlert)
            .size(px(tokens::ICON_SIZE_SMALL))
            .text_color(theme.warning_foreground)
            .into_any_element(),
    };
    match count {
        Some(n) if n > 0 => h_flex()
            .items_center()
            .gap(px(tokens::SPACE_0_5))
            .child(icon)
            .child(
                div()
                    .text_caption()
                    .text_color(match badge {
                        SessionBadge::Running => theme.muted_foreground,
                        SessionBadge::WaitingApproval => theme.warning_foreground,
                    })
                    .child(n.to_string()),
            )
            .into_any_element(),
        _ => icon,
    }
}

#[derive(Clone)]
struct SidebarSection {
    header: Option<(SharedString, SidebarMenuItem)>,
    sessions: Option<SidebarMenu>,
}

impl Collapsible for SidebarSection {
    fn collapsed(mut self, collapsed: bool) -> Self {
        self.sessions = self.sessions.map(|menu| menu.collapsed(collapsed));
        self
    }

    fn is_collapsed(&self) -> bool {
        self.sessions.as_ref().is_some_and(|menu| menu.is_collapsed())
    }
}

impl SidebarSection {
    fn gap_after(&self) -> f32 {
        if self.sessions.is_some() { tokens::SIDEBAR_PROJECT_GAP } else { tokens::SIDEBAR_SESSION_GAP }
    }

    fn render(self, id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> impl IntoElement + Styled {
        let id: ElementId = id.into();
        let header_group = format!("{id}-group");
        let header_menu = format!("{id}-header");
        let sessions_menu = format!("{id}-sessions");
        let header = self.header.map(|(group, item)| {
            div().id(header_group).w_full().group(group).child(SidebarMenu::new().child(item).w_full().render(
                header_menu,
                window,
                cx,
            ))
        });
        let sessions = self.sessions.map(|menu| menu.w_full().render(sessions_menu, window, cx));
        v_flex()
            .w_full()
            .gap(px(tokens::SIDEBAR_SESSIONS_GAP))
            .when_some(header, |this, header| this.child(header))
            .when_some(sessions, |this, sessions| this.child(sessions))
    }
}

/// Vertical stack of project sections with the sidebar's project-block spacing.
#[derive(Clone)]
struct SidebarBlocks {
    sections: Vec<SidebarSection>,
}

impl Collapsible for SidebarBlocks {
    fn collapsed(mut self, collapsed: bool) -> Self {
        self.sections = self.sections.into_iter().map(|section| section.collapsed(collapsed)).collect();
        self
    }

    fn is_collapsed(&self) -> bool {
        self.sections.iter().all(Collapsible::is_collapsed)
    }
}

impl SidebarItem for SidebarBlocks {
    fn render(self, id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id: ElementId = id.into();
        let mut blocks = v_flex().w_full();
        let mut gap = 0.;
        for (ix, section) in self.sections.into_iter().enumerate() {
            let top = gap;
            gap = section.gap_after();
            blocks = blocks.child(section.render(format!("{id}-{ix}"), window, cx).mt(px(top)));
        }
        blocks
    }
}

type SectionSuffix = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement + 'static>;

/// Sidebar section with a compact header so New session sits closer to Projects.
#[derive(Clone)]
struct SidebarSectionGroup {
    label: SharedString,
    suffix: Option<SectionSuffix>,
    collapsed: bool,
    blocks: SidebarBlocks,
}

impl SidebarSectionGroup {
    fn new(label: impl Into<SharedString>, blocks: SidebarBlocks) -> Self {
        Self { label: label.into(), suffix: None, collapsed: false, blocks }
    }

    fn suffix<F, S>(mut self, builder: F) -> Self
    where
        F: Fn(&mut Window, &mut App) -> S + 'static,
        S: IntoElement,
    {
        self.suffix = Some(Rc::new(move |window, cx| builder(window, cx).into_any_element()));
        self
    }
}

impl Collapsible for SidebarSectionGroup {
    fn collapsed(mut self, collapsed: bool) -> Self {
        self.collapsed = collapsed;
        self
    }

    fn is_collapsed(&self) -> bool {
        self.collapsed
    }
}

impl SidebarItem for SidebarSectionGroup {
    fn render(self, id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id: ElementId = id.into();
        let theme = cx.theme().clone();
        let SidebarSectionGroup { label, suffix, collapsed, blocks } = self;
        let header = h_flex()
            .w_full()
            .h(px(tokens::SIDEBAR_GROUP_HEADER_HEIGHT))
            .px(px(tokens::SPACE_2))
            .items_center()
            .text_caption()
            .text_color(theme.sidebar_foreground.opacity(0.7))
            .map(|row| match suffix {
                Some(suffix) => row
                    .gap(px(tokens::SPACE_2))
                    .justify_between()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(label.clone()),
                    )
                    .child(h_flex().flex_shrink_0().items_center().child(suffix(window, cx))),
                None => row.child(label.clone()),
            });
        v_flex()
            .id(id.clone())
            .test_support()
            .role(Role::Group)
            .aria_label(label)
            .w_full()
            .when(!collapsed, |this| this.child(header))
            .child(blocks.collapsed(collapsed).render(format!("{id}-0"), window, cx))
    }
}

impl AppView {
    pub(super) fn workspace_mode_header(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let view = cx.entity().downgrade();
        let mode = self.workspace;
        let mode_label = t(super::chat::work_mode_key(mode));
        let other_waiting = self.other_waiting();
        let mode_trigger = div().flex_1().min_w_0().child(
            Button::new("workspace-mode")
                .ghost()
                .w_full()
                .h(px(tokens::SIDEBAR_WORKSPACE_HEIGHT))
                .px(px(tokens::SPACE_1_5))
                .rounded(px(tokens::CONTROL_RADIUS))
                .accessibility_label(mode_label)
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(tokens::SPACE_1_5))
                        .child(
                            h_flex()
                                .id(super::chat::work_mode_key(mode))
                                .test_support()
                                .flex_1()
                                .min_w_0()
                                .child(work_mode_mark(mode, theme.foreground)),
                        )
                        .when(other_waiting, |row| {
                            row.child(
                                div()
                                    .flex_none()
                                    .size(px(tokens::SIDEBAR_STATUS_DOT))
                                    .rounded_full()
                                    .bg(kit.status_unknown),
                            )
                        })
                        .child(
                            Icon::new(IconName::ChevronDown)
                                .flex_none()
                                .size(px(tokens::ICON_SIZE_SMALL))
                                .text_color(theme.muted_foreground),
                        ),
                )
                .dropdown_menu_with_anchor(Anchor::TopLeft, move |menu, _, _| work_mode_menu(menu, view.clone(), mode)),
        );
        h_flex()
            .w_full()
            .items_center()
            .gap(px(tokens::SPACE_2))
            .pl(px(tokens::SPACE_1_5))
            .child(super::app_icon::mark(self.owner_config.app_icon, theme.is_dark(), 26.))
            .child(mode_trigger)
    }

    pub(super) fn render_sidebar(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let radii = gpui_kit::component::window_corner_radii(window, cx);
        let view = cx.entity().downgrade();
        let mut sections = Vec::new();
        for (project_ix, project) in self.projects.iter().enumerate() {
            let collapsed = self.collapsed_projects.contains(&project.id);
            let (running, waiting) = project_badges(&self.sessions, &project.id);
            let toggle_id = project.id.clone();
            let suffix_project = project.clone();
            let menu_project = project.clone();
            let suffix_view = view.clone();
            let menu_view = view.clone();
            let actions_group: SharedString = format!("project-actions-{}", project.id).into();
            let suffix_group = actions_group.clone();
            let header_theme = theme.clone();
            let header = SidebarMenuItem::new(project.name.clone())
                .id(SharedString::from(format!("project-{}", project.id)))
                .rounded(px(tokens::NAV_ITEM_RADIUS))
                .px(px(tokens::SPACE_3))
                .icon(
                    Icon::new(if collapsed { IconName::FolderClosed } else { IconName::FolderOpen })
                        .text_color(theme.muted_foreground),
                )
                .label_style(StyleRefinement::default().text_color(theme.muted_foreground))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_project(&toggle_id, cx)))
                .suffix(move |_, _| {
                    let new_project = suffix_project.clone();
                    let new_view = suffix_view.clone();
                    let more_project = suffix_project.clone();
                    let more_view = suffix_view.clone();
                    let badge_theme = header_theme.clone();
                    h_flex()
                        .gap_1()
                        .items_center()
                        .when(collapsed && running > 0, |row| {
                            row.child(badge_indicator(SessionBadge::Running, Some(running), &badge_theme))
                        })
                        .when(collapsed && waiting > 0, |row| {
                            row.child(badge_indicator(SessionBadge::WaitingApproval, Some(waiting), &badge_theme))
                        })
                        .child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .invisible()
                                .group_hover(suffix_group.clone(), |style| style.visible())
                                .child(
                                    Button::new(("project-new-session", project_ix))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Plus)
                                        .tooltip(t("sidebar-new-session"))
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            let project = new_project.clone();
                                            let _ = new_view
                                                .update(cx, |this, cx| this.new_session_for_project(Some(project), cx));
                                        }),
                                )
                                .child(
                                    Button::new(("project-more", project_ix))
                                        .ghost()
                                        .xsmall()
                                        .icon(gpui_kit::assets::IconName::Ellipsis)
                                        .tooltip(t("sidebar-more"))
                                        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                                            project_more_menu(menu, &more_view, &more_project)
                                        }),
                                ),
                        )
                })
                .context_menu(move |menu, _, _| project_menu(menu, &menu_view, &menu_project));
            let sessions = if collapsed {
                None
            } else {
                let mut menu = None;
                for session in self.sessions.iter().filter(|session| session.project_id.as_ref() == Some(&project.id)) {
                    let rows = menu.unwrap_or_else(|| SidebarMenu::new().gap(px(tokens::SIDEBAR_SESSION_GAP)));
                    menu = Some(rows.child(self.session_item(session, &view, cx)));
                }
                menu
            };
            sections.push(SidebarSection { header: Some((actions_group, header)), sessions });
        }
        let unassigned: Vec<SessionSummary> =
            self.sessions.iter().filter(|session| session.project_id.is_none()).cloned().collect();
        let add_project_view = view.clone();
        let mut groups =
            vec![SidebarSectionGroup::new(t("sidebar-projects"), SidebarBlocks { sections }).suffix(move |_, _| {
                let add_view = add_project_view.clone();
                Button::new("add-project")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Plus)
                    .tooltip(t("sidebar-add-project"))
                    .on_click(move |_, window, cx| {
                        let _ = add_view.update(cx, |this, cx| this.add_project(window, cx));
                    })
            })];
        if !unassigned.is_empty() {
            let mut unlisted = SidebarMenu::new().gap(px(tokens::SIDEBAR_SESSION_GAP));
            for session in &unassigned {
                unlisted = unlisted.child(self.session_item(session, &view, cx));
            }
            groups.push(SidebarSectionGroup::new(
                t("sidebar-no-project"),
                SidebarBlocks { sections: vec![SidebarSection { header: None, sessions: Some(unlisted) }] },
            ));
        }

        let connecting = self.link == t("link-connecting").as_ref();
        let dot = if self.link_is_error() {
            kit.status_unreachable
        } else if connecting {
            kit.status_unknown
        } else {
            kit.status_healthy
        };
        #[cfg(feature = "gpui")]
        let server_name = if self.server.remote { self.server.url.clone() } else { t("server-local").to_string() };
        #[cfg(not(feature = "gpui"))]
        let server_name = t("app-name").to_string();
        #[cfg(feature = "gpui")]
        let status = {
            let menu_view = view.clone();
            let remote_url = self.server.remote_profile().map(|server| server.url);
            let current_remote = self.server.remote;
            Button::new("server-status")
                .ghost()
                .w_full()
                .h(px(tokens::SIDEBAR_ROW_HEIGHT))
                .justify_start()
                .px(px(tokens::SPACE_1))
                .rounded(px(tokens::CONTROL_RADIUS))
                .tooltip(if self.link.is_empty() { t("app-connected") } else { self.link.clone().into() })
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .justify_start()
                        .gap(px(tokens::SPACE_2))
                        .items_center()
                        .child(div().flex_none().size(px(tokens::SIDEBAR_STATUS_DOT)).rounded_full().bg(dot))
                        .child(div().min_w_0().truncate().text_ui().child(server_name)),
                )
                .dropdown_menu(move |menu, _, _| server_menu(menu, &menu_view, remote_url.as_deref(), current_remote))
                .into_any_element()
        };
        #[cfg(not(feature = "gpui"))]
        let status = h_flex()
            .w_full()
            .h(px(tokens::SIDEBAR_ROW_HEIGHT))
            .px(px(tokens::SPACE_1))
            .justify_start()
            .gap(px(tokens::SPACE_2))
            .items_center()
            .child(div().flex_none().size(px(tokens::SIDEBAR_STATUS_DOT)).rounded_full().bg(dot))
            .child(div().min_w_0().truncate().text_ui().child(server_name))
            .into_any_element();

        let new_session = h_flex()
            .id("new-session")
            .test_support()
            .w_full()
            .h(px(tokens::SIDEBAR_ROW_HEIGHT))
            .px(px(tokens::SPACE_3))
            .gap(px(tokens::SPACE_2))
            .items_center()
            .rounded(px(tokens::NAV_ITEM_RADIUS))
            .cursor_pointer()
            .text_ui_small()
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.foreground)
            .hover(|style| style.bg(theme.sidebar_accent.opacity(0.8)))
            .on_click(cx.listener(|this, _, _, cx| this.new_session(cx)))
            .child(Icon::new(IconName::Plus).size(px(tokens::ICON_SIZE_SMALL)).text_color(theme.muted_foreground))
            .child(t("sidebar-new-session"));
        let header = if super::chrome::SEPARATE_BAR {
            div().w_full().px_2().child(new_session)
        } else {
            div().w_full().px_2().pt_2().child(
                v_flex()
                    .w_full()
                    .gap(px(tokens::SIDEBAR_WORKSPACE_GAP))
                    .child(self.workspace_mode_header(cx))
                    .child(new_session),
            )
        };
        Sidebar::new("sidebar")
            .border_r_0()
            .w_full()
            .rounded_bl(radii.bottom_left)
            .header(header)
            .children(groups)
            .footer(
                div().w_full().p_2().child(
                    h_flex()
                        .w_full()
                        .gap(px(tokens::SPACE_1))
                        .items_center()
                        .child(div().flex_1().min_w_0().child(status))
                        .child(
                            Button::new("settings")
                                .ghost()
                                .h(px(tokens::SIDEBAR_ROW_HEIGHT))
                                .w(px(tokens::SIDEBAR_ROW_HEIGHT))
                                .icon(IconName::Settings)
                                .tooltip(t("sidebar-settings"))
                                .on_click(cx.listener(|this, _, window, cx| this.show_settings(window, cx))),
                        ),
                ),
            )
    }

    fn session_item(
        &self,
        session: &SessionSummary,
        view: &WeakEntity<Self>,
        cx: &mut Context<Self>,
    ) -> SidebarMenuItem {
        let id = session.id.clone();
        let active = self.current.as_ref() == Some(&session.id);
        let badge = session_badge(session);
        let badge_theme = cx.theme().clone();
        let menu_session = session.clone();
        let menu_view = view.clone();
        SidebarMenuItem::new(session_label(session))
            .id(SharedString::from(format!("session-{}", session.id)))
            .rounded(px(tokens::NAV_ITEM_RADIUS))
            .pl(px(tokens::SIDEBAR_SESSION_INDENT))
            .pr(px(tokens::SPACE_3))
            .active(active)
            .on_click(cx.listener(move |this, _, _, cx| this.open_session(id.clone(), cx)))
            .suffix(move |_, _| {
                h_flex()
                    .gap(px(tokens::SPACE_1))
                    .items_center()
                    .when_some(badge, |row, badge| row.child(badge_indicator(badge, None, &badge_theme)))
            })
            .context_menu(move |menu, _, _| session_menu(menu, &menu_view, &menu_session))
    }

    fn toggle_project(&mut self, project: &ProjectId, cx: &mut Context<Self>) {
        if !self.collapsed_projects.remove(project) {
            self.collapsed_projects.insert(project.clone());
        }
        cx.notify();
    }

    pub(super) fn add_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "gpui")]
        if self.server.remote {
            self.open_settings_at(SettingsTab::Projects, None, window, cx);
            self.browse_folder("~".into());
            return;
        }
        #[cfg(not(target_family = "wasm"))]
        {
            let _ = window;
            let picked = cx.prompt_for_paths(PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some(t("sidebar-add-project")),
            });
            cx.spawn(async move |this, cx| {
                if let Ok(Ok(Some(paths))) = picked.await
                    && let Some(path) = paths.into_iter().next()
                {
                    let path = path.display().to_string();
                    let _ = this.update(cx, |this, cx| this.send_add_project(path, cx));
                }
            })
            .detach();
        }
        #[cfg(target_family = "wasm")]
        {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(t("sidebar-add-project-placeholder")));
            let focus = input.focus_handle(cx);
            let view = cx.entity().downgrade();
            window.open_dialog(cx, move |dialog, _, _| {
                let input = input.clone();
                let view = view.clone();
                let submit_input = input.clone();
                let submit_view = view.clone();
                dialog
                    .w(px(tokens::DIALOG_WIDTH))
                    .rounded(px(tokens::DIALOG_RADIUS))
                    .close_button(false)
                    .title(dialog_header(t("sidebar-add-project")))
                    .child(
                        v_flex()
                            .gap_2()
                            .child(div().text_ui().child(t("sidebar-add-project-hint")))
                            .child(Input::new(&input)),
                    )
                    .footer(
                        DialogFooter::new()
                            .child(
                                Button::new("add-project-cancel")
                                    .ghost()
                                    .small()
                                    .label(t("session-checkpoint-cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("add-project-confirm")
                                    .primary()
                                    .small()
                                    .label(t("sidebar-add-project"))
                                    .on_click(move |_, window, cx| {
                                        let path = submit_input.read(cx).value().trim().to_string();
                                        if path.is_empty() {
                                            return;
                                        }
                                        let _ = submit_view.update(cx, |this, cx| this.send_add_project(path, cx));
                                        window.close_dialog(cx);
                                    }),
                            ),
                    )
                    .on_ok(move |_, _, cx| {
                        let path = input.read(cx).value().trim().to_string();
                        if path.is_empty() {
                            return false;
                        }
                        let _ = view.update(cx, |this, cx| this.send_add_project(path, cx));
                        true
                    })
            });
            focus.focus(window, cx);
        }
    }

    pub(super) fn send_add_project(&mut self, path: String, cx: &mut Context<Self>) {
        if self.cmd_tx.unbounded_send(UiCmd::AddProject(path)).is_err() {
            self.link = t("settings-link-closed").to_string();
        }
        cx.notify();
    }

    pub(super) fn rename_session_dialog(
        &mut self,
        session: SessionSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = session.title.clone().unwrap_or_default();
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("session-title-placeholder")).default_value(title));
        let focus = input.focus_handle(cx);
        let tx = self.cmd_tx.clone();
        let id = session.id;
        window.open_dialog(cx, move |dialog, _, _| {
            let input = input.clone();
            let tx = tx.clone();
            let id = id.clone();
            let submit_input = input.clone();
            let submit_tx = tx.clone();
            let submit_id = id.clone();
            dialog
                .w(px(tokens::DIALOG_WIDTH))
                .rounded(px(tokens::DIALOG_RADIUS))
                .close_button(false)
                .title(dialog_header(t("session-rename")))
                .child(Input::new(&input))
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("rename-cancel")
                                .ghost()
                                .small()
                                .label(t("session-checkpoint-cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(Button::new("rename-confirm").primary().small().label(t("session-rename")).on_click(
                            move |_, window, cx| {
                                let title = submit_input.read(cx).value().trim().to_string();
                                if title.is_empty() {
                                    return;
                                }
                                let _ = submit_tx.unbounded_send(UiCmd::RenameSession { id: submit_id.clone(), title });
                                window.close_dialog(cx);
                            },
                        )),
                )
                .on_ok(move |_, _, cx| {
                    let title = input.read(cx).value().trim().to_string();
                    if title.is_empty() {
                        return false;
                    }
                    let _ = tx.unbounded_send(UiCmd::RenameSession { id: id.clone(), title });
                    true
                })
        });
        focus.focus(window, cx);
    }

    pub(super) fn confirm_delete_session(
        &mut self,
        session: SessionSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tx = self.cmd_tx.clone();
        let label = session_label(&session);
        let id = session.id;
        window.open_alert_dialog(cx, move |alert, _, _| {
            let tx = tx.clone();
            let id = id.clone();
            alert
                .width(px(tokens::DIALOG_WIDTH))
                .rounded(px(tokens::DIALOG_RADIUS))
                .title(t("session-delete-title"))
                .description(format!("{label}\n{}", t("session-delete-hint")))
                .confirm()
                .ok_variant(ButtonVariant::Danger)
                .ok_text(t("session-delete"))
                .cancel_text(t("session-checkpoint-cancel"))
                .on_ok(move |_, _, _| {
                    let _ = tx.unbounded_send(UiCmd::DeleteSession(id.clone()));
                    true
                })
        });
    }

    pub(super) fn confirm_delete_project(&mut self, project: Project, window: &mut Window, cx: &mut Context<Self>) {
        let tx = self.cmd_tx.clone();
        let name = project.name;
        let path = project.root_path;
        let id = project.id;
        window.open_alert_dialog(cx, move |alert, _, _| {
            let tx = tx.clone();
            let id = id.clone();
            alert
                .width(px(tokens::DIALOG_WIDTH))
                .rounded(px(tokens::DIALOG_RADIUS))
                .title(t("project-delete-title"))
                .description(format!("{name} ({path})\n{}", t("project-delete-hint")))
                .confirm()
                .ok_variant(ButtonVariant::Danger)
                .ok_text(t("project-delete"))
                .cancel_text(t("session-checkpoint-cancel"))
                .on_ok(move |_, _, _| {
                    let _ = tx.unbounded_send(UiCmd::DeleteProject(id.clone()));
                    true
                })
        });
    }

    pub(super) fn link_is_error(&self) -> bool {
        !self.link.is_empty() && self.link != t("link-connecting").as_ref()
    }
}

fn work_mode_mark(mode: WorkMode, color: Hsla) -> impl IntoElement {
    let (data, width, height): (&[u8], f32, f32) = match mode {
        WorkMode::Coding => (include_bytes!("../assets/coding.svg"), 120., 20.),
        WorkMode::Office => (include_bytes!("../assets/office.svg"), 110., 30.),
    };
    svg().data(data).w(px(width)).max_w_full().h(px(height)).text_color(color)
}

fn work_mode_menu(menu: PopupMenu, view: WeakEntity<AppView>, current: WorkMode) -> PopupMenu {
    let mut menu = menu.min_w(px(tokens::SIDEBAR_WORKSPACE_MENU_WIDTH)).check_side(Side::Right);
    for mode in WorkMode::ALL {
        let view = view.clone();
        menu = menu.item(
            PopupMenuItem::element(move |_, cx| work_mode_mark(mode, cx.theme().popover_foreground))
                .accessibility_label(t(super::chat::work_mode_key(mode)))
                .checked(mode == current)
                .on_click(move |_, window, cx| {
                    let _ = view.update(cx, |this, cx| this.switch_workspace(mode, window, cx));
                }),
        );
    }
    menu
}

fn project_menu(menu: PopupMenu, view: &WeakEntity<AppView>, project: &Project) -> PopupMenu {
    let new_view = view.clone();
    let new_project = project.clone();
    let menu = menu.item(PopupMenuItem::new(t("sidebar-new-session")).on_click(move |_, _, cx| {
        let project = new_project.clone();
        let _ = new_view.update(cx, |this, cx| this.new_session_for_project(Some(project), cx));
    }));
    project_settings_and_remove(menu, view.clone(), project.clone())
}

fn project_more_menu(menu: PopupMenu, view: &WeakEntity<AppView>, project: &Project) -> PopupMenu {
    project_settings_and_remove(menu, view.clone(), project.clone())
}

fn project_settings_and_remove(menu: PopupMenu, view: WeakEntity<AppView>, project: Project) -> PopupMenu {
    let settings_view = view.clone();
    let settings_id = project.id.clone();
    menu.item(PopupMenuItem::new(t("sidebar-project-settings")).on_click(move |_, window, cx| {
        let project_id = settings_id.clone();
        let _ = settings_view
            .update(cx, |this, cx| this.open_settings_at(SettingsTab::Projects, Some(project_id), window, cx));
    }))
    .separator()
    .item(PopupMenuItem::new(t("project-delete")).danger().on_click(move |_, window, cx| {
        let project = project.clone();
        let _ = view.update(cx, |this, cx| this.confirm_delete_project(project, window, cx));
    }))
}

fn session_menu(menu: PopupMenu, view: &WeakEntity<AppView>, session: &SessionSummary) -> PopupMenu {
    let rename_view = view.clone();
    let rename_session = session.clone();
    let delete_view = view.clone();
    let delete_session = session.clone();
    let id = session.id.clone();
    let archived = session.archived_at.is_some();
    let action = |label, command: UiCmd| {
        let view = view.clone();
        PopupMenuItem::new(t(label)).on_click(move |_, _, cx| {
            let _ = view.update(cx, |this, cx| {
                if this.cmd_tx.unbounded_send(command.clone()).is_err() {
                    this.link = t("settings-link-closed").to_string();
                    cx.notify();
                }
            });
        })
    };
    let details = |label, request: DetailRequest| {
        let view = view.clone();
        let session = session.clone();
        PopupMenuItem::new(t(label)).on_click(move |_, window, cx| {
            let _ = view.update(cx, |this, cx| {
                this.show_session_details(&session, request.clone(), window, cx);
            });
        })
    };
    menu.item(PopupMenuItem::new(t("session-rename")).on_click(move |_, window, cx| {
        let _ = rename_view.update(cx, |this, cx| this.rename_session_dialog(rename_session.clone(), window, cx));
    }))
    .item(action("session-compact", UiCmd::CompactSession(id.clone())))
    .item(action("session-fork", UiCmd::ForkSession { id: id.clone(), from_entry: None }))
    .item(details("session-fork-from", DetailRequest::Entries))
    .item(details("session-checkpoints", DetailRequest::Checkpoints))
    .separator()
    .item(action(
        if archived { "session-unarchive" } else { "session-archive" },
        UiCmd::ArchiveSession { id, archived: !archived },
    ))
    .item(PopupMenuItem::new(t("session-delete")).danger().on_click(move |_, window, cx| {
        let _ = delete_view.update(cx, |this, cx| this.confirm_delete_session(delete_session.clone(), window, cx));
    }))
}

#[cfg(feature = "gpui")]
fn server_menu(
    menu: PopupMenu,
    view: &WeakEntity<AppView>,
    remote_url: Option<&str>,
    current_remote: bool,
) -> PopupMenu {
    let local_view = view.clone();
    let mut menu =
        menu.item(PopupMenuItem::new(t("server-local")).checked(!current_remote).on_click(move |_, window, cx| {
            let _ = local_view.update(cx, |this, cx| this.switch_server(false, window, cx));
        }));
    if let Some(url) = remote_url {
        let label = url.to_string();
        let remote_view = view.clone();
        menu = menu.item(PopupMenuItem::new(label).checked(current_remote).on_click(move |_, window, cx| {
            let _ = remote_view.update(cx, |this, cx| this.switch_server(true, window, cx));
        }));
    }
    let manage_view = view.clone();
    menu.separator().item(PopupMenuItem::new(t("server-manage")).on_click(move |_, window, cx| {
        let _ = manage_view.update(cx, |this, cx| this.open_settings_at(SettingsTab::Connection, None, window, cx));
    }))
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::AppView;
    use crate::live::UiCmd;
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, TestAppContext};
    use kith_client::SessionSummary;
    use kith_protocol::ids::{ProjectId, SessionId};
    use kith_protocol::model::Project;

    #[test]
    fn only_visible_sessions_add_a_project_gap() {
        use crate::theme::tokens::*;
        let mut section = super::SidebarSection { header: None, sessions: None };
        assert_eq!(section.gap_after(), SIDEBAR_SESSION_GAP);
        section.sessions = Some(super::SidebarMenu::new());
        assert_eq!(section.gap_after(), SIDEBAR_PROJECT_GAP);
    }

    #[test]
    fn sidebar_spacing_hierarchy_is_ordered() {
        use crate::theme::tokens::*;
        assert!(SIDEBAR_SESSION_GAP < SIDEBAR_SESSIONS_GAP);
        assert!(SIDEBAR_SESSIONS_GAP < SIDEBAR_PROJECT_GAP);
        assert!(SIDEBAR_GROUP_HEADER_HEIGHT < SIDEBAR_ROW_HEIGHT);
        assert!(SIDEBAR_WORKSPACE_GAP >= SIDEBAR_PROJECT_GAP);
    }

    #[gpui::test]
    fn sidebar_tabs_switch_without_creating_sessions(cx: &mut TestAppContext) {
        use kith_client::WorkMode;
        cx.update(gpui_kit::init);
        let (tx, mut commands) = unbounded();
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
            window.render_frame(cx);
            assert!(window.try_find("new-session").is_some());
        });
        for mode in [WorkMode::Office, WorkMode::Coding] {
            let index = WorkMode::ALL.iter().position(|candidate| *candidate == mode).unwrap();
            cx.update(|window, cx| {
                window.click("workspace-mode", cx);
                window.render_frame(cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.render_frame(cx);
                let trigger = window.find("workspace-mode").bounds();
                let menu = window.find("popup-menu").bounds();
                assert!(menu.top() >= trigger.bottom(), "{menu:?} overlaps {trigger:?}");
                window.within("popup-menu").click(index, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.render_frame(cx);
                assert_eq!(app.read(cx).workspace, mode);
                assert!(window.try_find(crate::chat::work_mode_key(mode)).is_some());
                assert!(matches!(commands.try_recv(), Ok(UiCmd::BrowseWorkspace(_))));
                window.click("workspace-mode", cx);
                window.render_frame(cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.render_frame(cx);
                window.within("popup-menu").click(index, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.render_frame(cx);
                assert!(commands.try_recv().is_err());
            });
        }
    }

    #[gpui::test]
    fn workspace_switch_keeps_drafts_and_rejects_stale_updates(cx: &mut TestAppContext) {
        use crate::live::UiUpdate;
        use kith_client::WorkMode;
        cx.update(gpui_kit::init);
        let (tx, mut commands) = unbounded();
        let (_updates, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        cx.update(|window, cx| {
            app.update(cx, |view, cx| {
                let project = |mode: WorkMode| Project {
                    id: ProjectId::new(mode.as_str()),
                    name: mode.to_string(),
                    root_path: format!("/{mode}"),
                    sandbox: None,
                    memory_enabled: true,
                    use_global_memory: None,
                    created_at: 0,
                    last_used_at: 0,
                };
                let coding = project(WorkMode::Coding);
                let office = project(WorkMode::Office);
                let session = SessionSummary {
                    id: SessionId::new("code"),
                    project_id: Some(coding.id.clone()),
                    title: None,
                    archived_at: None,
                    cwd: None,
                    model: None,
                    permission_mode: Default::default(),
                    work_mode: WorkMode::Coding,
                    status: "waiting_permission".into(),
                    last_event_seq: 0,
                    created_at: 0,
                    updated_at: 0,
                };
                view.apply_update(0, UiUpdate::Projects(vec![office.clone(), coding.clone()]), window, cx);
                view.apply_update(0, UiUpdate::Created(session.id.clone()), window, cx);
                view.apply_update(0, UiUpdate::Sessions(vec![session.clone()]), window, cx);
                assert_eq!(view.projects, vec![office.clone(), coding.clone()]);
                view.prefill_composer("code draft".into(), window, cx);
                view.switch_workspace(WorkMode::Office, window, cx);
                assert!(matches!(commands.try_recv(), Ok(UiCmd::BrowseWorkspace(1))));
                assert!(view.sessions.is_empty() && view.current.is_none() && view.other_waiting());
                assert_eq!(view.projects, vec![office.clone(), coding.clone()]);
                assert!(view.composer.read(cx).value().is_empty());
                view.apply_update(0, UiUpdate::Created(session.id.clone()), window, cx);
                assert!(view.current.is_none());
                view.send_text("office start".into(), cx);
                assert!(matches!(
                    commands.try_recv(),
                    Ok(UiCmd::StartSession { project: None, mode: WorkMode::Office, ref text, .. })
                        if text == "office start"
                ));
                view.prefill_composer("office draft".into(), window, cx);
                view.switch_workspace(WorkMode::Coding, window, cx);
                assert!(matches!(commands.try_recv(),Ok(UiCmd::Open{id,..}) if id == session.id));
                assert_eq!(view.composer.read(cx).value().to_string(), "code draft");
                assert_eq!(view.projects, vec![office.clone(), coding.clone()]);
                view.switch_workspace(WorkMode::Office, window, cx);
                assert_eq!(view.composer.read(cx).value().to_string(), "office draft");
                assert!(matches!(commands.try_recv(), Ok(UiCmd::BrowseWorkspace(_))));
                view.new_session(cx);
                assert!(view.current.is_none());
                assert!(view.draft_project.is_none());
                assert!(matches!(commands.try_recv(), Ok(UiCmd::BrowseWorkspace(_))));
            })
        });
    }

    #[gpui::test]
    fn new_session_only_uses_an_explicitly_selected_project(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (tx, mut commands) = unbounded();
        let (_updates, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let project = Project {
            id: ProjectId::new("project-a"),
            root_path: "/repo/a".into(),
            name: "a".into(),
            sandbox: None,
            memory_enabled: true,
            use_global_memory: None,
            created_at: 0,
            last_used_at: 0,
        };
        cx.update(|_, cx| {
            app.update(cx, |view, cx| {
                view.projects.push(project.clone());
                view.sessions.push(SessionSummary {
                    id: SessionId::new("session-a"),
                    project_id: Some(project.id.clone()),
                    title: None,
                    archived_at: None,
                    cwd: Some(project.root_path.clone()),
                    model: None,
                    permission_mode: Default::default(),
                    work_mode: Default::default(),
                    status: "idle".into(),
                    last_event_seq: 0,
                    created_at: 0,
                    updated_at: 0,
                });
                view.current = Some(SessionId::new("session-a"));
                view.new_session(cx);
                assert!(view.current.is_none());
                assert!(view.draft_project.is_none());
                view.send_text("no project".into(), cx);
            });
        });
        assert!(matches!(commands.try_recv(), Ok(UiCmd::BrowseWorkspace(_))));
        assert!(matches!(
            commands.try_recv(),
            Ok(UiCmd::StartSession { project: None, mode: kith_client::WorkMode::Coding, .. })
        ));
        cx.update(|_, cx| {
            app.update(cx, |view, cx| {
                view.new_session_for_project(Some(project.clone()), cx);
                assert_eq!(view.draft_project.as_ref(), Some(&project));
                view.send_text("with project".into(), cx);
            });
        });
        let drained: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
        assert!(drained.iter().any(|cmd| matches!(cmd, UiCmd::ProjectGitStatus(id) if id == &project.id)));
        assert!(drained.iter().any(|cmd| matches!(cmd, UiCmd::StartSession { project: Some(p), .. } if p == &project)));
    }

    #[gpui::test]
    fn deleting_current_session_removes_it_immediately_and_opens_next(cx: &mut TestAppContext) {
        use crate::live::UiUpdate;
        cx.update(gpui_kit::init);
        let (tx, mut commands) = unbounded();
        let (_updates, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let make = |id: &str, title: &str| SessionSummary {
            id: SessionId::new(id),
            project_id: None,
            title: Some(title.into()),
            archived_at: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            work_mode: Default::default(),
            status: "idle".into(),
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        };
        cx.update(|window, cx| {
            app.update(cx, |view, cx| {
                view.apply_update(0, UiUpdate::Created(SessionId::new("s-fork")), window, cx);
                view.apply_update(
                    0,
                    UiUpdate::Sessions(vec![make("s-fork", "test (fork)"), make("s-orig", "test")]),
                    window,
                    cx,
                );
                assert_eq!(view.current, Some(SessionId::new("s-fork")));
                view.apply_update(0, UiUpdate::SessionDeleted(SessionId::new("s-fork")), window, cx);
                assert_eq!(view.current, Some(SessionId::new("s-orig")));
                assert_eq!(view.sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["s-orig"]);
            });
        });
        assert!(matches!(
            commands.try_recv(),
            Ok(UiCmd::Open { id, .. }) if id == SessionId::new("s-orig")
        ));
    }

    #[gpui::test]
    fn deleting_project_removes_project_its_sessions_and_opens_remaining_session(cx: &mut TestAppContext) {
        use crate::live::UiUpdate;
        cx.update(gpui_kit::init);
        let (tx, mut commands) = unbounded();
        let (_updates, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let project = Project {
            id: ProjectId::new("p1"),
            root_path: "/repo/p1".into(),
            name: "p1".into(),
            sandbox: None,
            memory_enabled: true,
            use_global_memory: None,
            created_at: 0,
            last_used_at: 0,
        };
        let make = |id: &str, pid: Option<&str>| SessionSummary {
            id: SessionId::new(id),
            project_id: pid.map(ProjectId::new),
            title: Some(id.into()),
            archived_at: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            work_mode: Default::default(),
            status: "idle".into(),
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        };
        cx.update(|window, cx| {
            app.update(cx, |view, cx| {
                view.apply_update(0, UiUpdate::Projects(vec![project.clone()]), window, cx);
                view.apply_update(0, UiUpdate::Created(SessionId::new("s-in-p1")), window, cx);
                view.apply_update(
                    0,
                    UiUpdate::Sessions(vec![make("s-in-p1", Some("p1")), make("s-free", None)]),
                    window,
                    cx,
                );
                assert_eq!(view.current, Some(SessionId::new("s-in-p1")));
                view.open_settings_at(super::SettingsTab::Projects, Some(project.id.clone()), window, cx);
                assert_eq!(view.settings.as_ref().and_then(|s| s.project_id.clone()), Some(project.id.clone()));
                view.apply_update(0, UiUpdate::ProjectDeleted(project.id.clone()), window, cx);
                assert!(view.projects.is_empty());
                assert!(view.settings.as_ref().and_then(|s| s.project_id.as_ref()).is_none());
                assert_eq!(view.current, Some(SessionId::new("s-free")));
                assert_eq!(view.sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["s-free"]);
            });
        });
        let opened = std::iter::from_fn(|| commands.try_recv().ok())
            .any(|cmd| matches!(cmd, UiCmd::Open { id, .. } if id == SessionId::new("s-free")));
        assert!(opened);
    }
}
