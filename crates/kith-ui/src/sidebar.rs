use super::app::AppView;
use super::i18n::{t, t_args};
use super::live::UiCmd;
use super::session_actions::{
    DetailRequest, dialog_action_button, dialog_alert_description, dialog_alert_title, dialog_header, session_label,
};
use super::settings_config::SettingsTab;
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::Side;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::sidebar::{Sidebar, SidebarItem, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::v_flex;
use gpui_kit::component::{
    ActiveTheme as _, Collapsible, Icon, IconName, Sizable as _, StyledExt as _, Theme, WindowExt as _, h_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_client::{SessionSummary, WorkMode};
use kith_protocol::ids::{ProjectId, SessionId};
use kith_protocol::model::Project;
use std::collections::HashSet;
use std::rc::Rc;

/// What a session row shows next to its title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SessionBadge {
    Running,
    WaitingApproval,
}

/// Hover text for a session row: the current activity, or the full title when idle.
pub(super) fn session_hover_tip(
    session: &SessionSummary,
    compacting: &HashSet<SessionId>,
    phase: Option<&super::run_status::Phase>,
) -> SharedString {
    if compacting.contains(&session.id) {
        return t("run-compacting");
    }
    if let Some(phase) = phase {
        return match phase {
            super::run_status::Phase::Working => t("run-working"),
            super::run_status::Phase::Thinking => t("run-thinking"),
            super::run_status::Phase::Responding => t("run-responding"),
            super::run_status::Phase::Tool(name) => {
                t_args("run-tool", &[("tool", kith_i18n::FluentValue::from(name.as_str()))])
            }
            super::run_status::Phase::WaitingApproval => t("run-waiting-approval"),
            super::run_status::Phase::WaitingAnswer => t("run-waiting-answer"),
            super::run_status::Phase::Compacting => t("run-compacting"),
            super::run_status::Phase::Retrying => t("run-retrying"),
        };
    }
    match session.status.as_str() {
        "waiting_permission" => t("run-waiting-approval"),
        "running" => t("run-working"),
        _ => session_label(session).into(),
    }
}

pub(super) fn session_badge(session: &SessionSummary, compacting: &HashSet<SessionId>) -> Option<SessionBadge> {
    if compacting.contains(&session.id) {
        return Some(SessionBadge::Running);
    }
    match session.status.as_str() {
        "running" => Some(SessionBadge::Running),
        "waiting_permission" => Some(SessionBadge::WaitingApproval),
        _ => None,
    }
}

/// Counts shown on a collapsed project row: (running, waiting for approval).
pub(super) fn project_badges(
    sessions: &[SessionSummary],
    project: &ProjectId,
    compacting: &HashSet<SessionId>,
) -> (usize, usize) {
    sessions.iter().filter(|session| session.project_id.as_ref() == Some(project)).fold(
        (0, 0),
        |(run, wait), session| match session_badge(session, compacting) {
            Some(SessionBadge::Running) => (run + 1, wait),
            Some(SessionBadge::WaitingApproval) => (run, wait + 1),
            None => (run, wait),
        },
    )
}

pub(super) fn space_badges(sessions: &[SessionSummary], compacting: &HashSet<SessionId>) -> (usize, usize) {
    sessions.iter().filter(|session| session.project_id.is_none()).fold((0, 0), |(run, wait), session| {
        match session_badge(session, compacting) {
            Some(SessionBadge::Running) => (run + 1, wait),
            Some(SessionBadge::WaitingApproval) => (run, wait + 1),
            None => (run, wait),
        }
    })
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

type SectionHeader = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement + 'static>;

#[derive(Clone)]
struct SessionRows {
    rows: Vec<SessionSummary>,
    service: Option<String>,
    view: WeakEntity<AppView>,
}

#[derive(Clone)]
struct SidebarSection {
    header: Option<(SharedString, SidebarMenuItem)>,
    custom_header: Option<SectionHeader>,
    sessions: Option<SessionRows>,
    sessions_collapsed: bool,
}

impl Collapsible for SidebarSection {
    fn collapsed(mut self, collapsed: bool) -> Self {
        self.sessions_collapsed = collapsed;
        self
    }

    fn is_collapsed(&self) -> bool {
        self.sessions.is_some() && self.sessions_collapsed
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
        let header = if let Some(render) = self.custom_header {
            Some(div().id(header_group).w_full().child(render(window, cx)).into_any_element())
        } else {
            self.header.map(|(group, item)| {
                div()
                    .id(header_group)
                    .w_full()
                    .group(group)
                    .child(SidebarMenu::new().child(item).w_full().render(header_menu, window, cx))
                    .into_any_element()
            })
        };
        let sessions = self.sessions.filter(|_| !self.sessions_collapsed).map(|list| {
            let mut column = v_flex().id(sessions_menu).w_full().gap(px(tokens::SIDEBAR_SESSION_GAP));
            if let Some(app) = list.view.upgrade() {
                let app = app.read(cx);
                for session in &list.rows {
                    column = column.child(app.session_item(session, list.service.clone(), &list.view, cx));
                }
            }
            column
        });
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
    show_header: bool,
    blocks: SidebarBlocks,
}

impl SidebarSectionGroup {
    fn new(label: impl Into<SharedString>, blocks: SidebarBlocks) -> Self {
        Self { label: label.into(), suffix: None, collapsed: false, show_header: true, blocks }
    }

    fn hide_header(mut self) -> Self {
        self.show_header = false;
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
        let SidebarSectionGroup { label, suffix, collapsed, show_header, blocks } = self;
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
            .when(show_header && !collapsed, |this| this.child(header))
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
            .pl(px(tokens::SPACE_3))
            .child(super::app_icon::mark(self.ui_prefs.app_icon, theme.is_dark(), 26.))
            .child(mode_trigger)
    }

    pub(super) fn render_sidebar(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        #[cfg(not(feature = "gpui"))]
        let kit = theme.kit();
        let radii = gpui_kit::component::window_corner_radii(window, cx);
        let view = cx.entity().downgrade();
        let groups = self.sidebar_groups(&view, &theme, cx);

        #[cfg(not(feature = "gpui"))]
        let connecting = self.link == t("link-connecting").as_ref();
        #[cfg(not(feature = "gpui"))]
        let dot = if self.link_is_error() {
            kit.status_unreachable
        } else if connecting {
            kit.status_unknown
        } else {
            kit.status_healthy
        };
        #[cfg(not(feature = "gpui"))]
        let server_name = t("app-name").to_string();
        #[cfg(feature = "gpui")]
        let status = {
            let menu_view = view.clone();
            let menu_rows = self.service_menu_rows();
            let current_id = self.server.id.clone();
            let current_row = menu_rows
                .iter()
                .find(|row| row.id.as_deref() == current_id.as_deref())
                .cloned()
                .unwrap_or_else(|| menu_rows[0].clone());
            Button::new("server-status")
                .ghost()
                .w_full()
                .h(px(tokens::SIDEBAR_SERVICE_CARD_HEIGHT))
                .justify_start()
                .px(px(tokens::SPACE_1))
                .rounded(px(tokens::SIDEBAR_SERVICE_CARD_RADIUS))
                .child(service_card("server-footer-card", &current_row, cx.theme(), cx.theme().sidebar))
                .dropdown_menu(move |menu, _, _| server_menu(menu, &menu_view, &menu_rows, current_id.as_deref()))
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
            .text_sm()
            .text_color(theme.foreground)
            .hover(|style| style.bg(theme.sidebar_accent.opacity(0.8)))
            .on_click(cx.listener(|this, _, _, cx| this.new_session(cx)))
            .child(Icon::new(IconName::Plus).size(px(tokens::ICON_SIZE_SMALL)).text_color(theme.muted_foreground))
            .child(t("sidebar-new-session"));
        let header = if super::chrome::SEPARATE_BAR {
            div().w_full().child(new_session)
        } else {
            div().w_full().pt_2().child(
                v_flex()
                    .w_full()
                    .gap(px(tokens::SIDEBAR_WORKSPACE_GAP))
                    .child(self.workspace_mode_header(cx))
                    .child(new_session),
            )
        };
        #[cfg(feature = "gpui")]
        let alerts = self.other_service_alerts();
        #[cfg(feature = "gpui")]
        let alert_card = (!alerts.is_empty()).then(|| self.render_service_alert_card(&alerts, &theme, cx));
        #[cfg(not(feature = "gpui"))]
        let alert_card: Option<AnyElement> = None;
        Sidebar::new("sidebar")
            .border_r_0()
            .w_full()
            .rounded_bl(radii.bottom_left)
            .header(header)
            .children(groups)
            .footer(
                div().w_full().p_2().child(
                    v_flex()
                        .w_full()
                        .gap(px(tokens::SPACE_2))
                        .when_some(alert_card, |footer, card| footer.child(card))
                        .child(
                            h_flex()
                                .w_full()
                                .gap(px(tokens::SPACE_1))
                                .items_center()
                                .child(div().flex_1().min_w_0().child(status))
                                .child(
                                    Button::new("settings")
                                        .ghost()
                                        .rounded(px(tokens::CONTROL_RADIUS))
                                        .h(px(tokens::SIDEBAR_ROW_HEIGHT))
                                        .w(px(tokens::SIDEBAR_ROW_HEIGHT))
                                        .icon(IconName::Settings)
                                        .tooltip(t("sidebar-settings"))
                                        .on_click(cx.listener(|this, _, window, cx| this.show_settings(window, cx))),
                                ),
                        ),
                ),
            )
    }

    fn sidebar_groups(
        &self,
        view: &WeakEntity<Self>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<SidebarSectionGroup> {
        #[cfg(feature = "gpui")]
        {
            let key = super::live::service_key(&self.server);
            return self.project_sidebar_groups(self.server.id.clone(), &key, view, theme, cx);
        }
        #[cfg(not(feature = "gpui"))]
        self.project_sidebar_groups(None, "", view, theme, cx)
    }

    fn lists_for_service(&self, key: &str) -> (Vec<SessionSummary>, Vec<Project>, String) {
        #[cfg(feature = "gpui")]
        {
            let shown = super::live::service_key(&self.server);
            if key == shown || (key.is_empty() && shown.is_empty()) {
                return (self.sessions.clone(), self.projects.clone(), self.link.clone());
            }
            let view = self.service_views.get(key).cloned().unwrap_or_default();
            let sessions = view.sessions.into_iter().filter(|session| session.work_mode == self.workspace).collect();
            return (sessions, view.projects, view.link);
        }
        #[cfg(not(feature = "gpui"))]
        {
            let _ = key;
            (self.sessions.clone(), self.projects.clone(), self.link.clone())
        }
    }

    fn project_collapsed(&self, key: &str, project: &ProjectId) -> bool {
        #[cfg(feature = "gpui")]
        {
            let shown = super::live::service_key(&self.server);
            if key == shown {
                return self.collapsed_projects.contains(project);
            }
            return self.service_views.get(key).is_some_and(|view| view.collapsed_projects.contains(project));
        }
        #[cfg(not(feature = "gpui"))]
        {
            let _ = key;
            self.collapsed_projects.contains(project)
        }
    }

    fn space_collapsed(&self, key: &str) -> bool {
        #[cfg(feature = "gpui")]
        {
            let shown = super::live::service_key(&self.server);
            if key == shown {
                return self.collapsed_space;
            }
            return self.service_views.get(key).is_some_and(|view| view.collapsed_space);
        }
        #[cfg(not(feature = "gpui"))]
        {
            let _ = key;
            self.collapsed_space
        }
    }

    fn project_list_collapsed(&self, key: &str) -> bool {
        #[cfg(feature = "gpui")]
        {
            let shown = super::live::service_key(&self.server);
            if key == shown {
                return self.collapsed_project_list;
            }
            return self.service_views.get(key).is_some_and(|view| view.collapsed_project_list);
        }
        #[cfg(not(feature = "gpui"))]
        {
            let _ = key;
            self.collapsed_project_list
        }
    }

    fn project_sidebar_groups(
        &self,
        service_id: Option<String>,
        key: &str,
        view: &WeakEntity<Self>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<SidebarSectionGroup> {
        let key = key.to_owned();
        let (sessions, projects, _) = self.lists_for_service(&key);
        let mut sections = Vec::new();
        let list_collapsed = self.project_list_collapsed(&key);
        if !list_collapsed {
            for (project_ix, project) in projects.iter().enumerate() {
                let collapsed = self.project_collapsed(&key, &project.id);
                let (running, waiting) = project_badges(&sessions, &project.id, &self.compacting);
                let toggle_id = project.id.clone();
                let toggle_service = service_id.clone();
                let suffix_project = project.clone();
                let menu_project = project.clone();
                let suffix_view = view.clone();
                let menu_view = view.clone();
                let new_service = service_id.clone();
                let menu_service = service_id.clone();
                let suffix_key = key.clone();
                let actions_group: SharedString = format!("project-actions-{key}-{}", project.id).into();
                let suffix_group = actions_group.clone();
                let header_theme = theme.clone();
                let header = SidebarMenuItem::new(project.name.clone())
                    .id(SharedString::from(format!("project-{key}-{}", project.id)))
                    .rounded(px(tokens::NAV_ITEM_RADIUS))
                    .px(px(tokens::SPACE_3))
                    .icon(
                        Icon::new(if collapsed { IconName::FolderClosed } else { IconName::FolderOpen })
                            .text_color(theme.muted_foreground),
                    )
                    .label_style(StyleRefinement::default().text_color(theme.muted_foreground))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_project_on_service(toggle_service.clone(), &toggle_id, cx)
                    }))
                    .suffix(move |_, _| {
                        let new_project = suffix_project.clone();
                        let new_view = suffix_view.clone();
                        let badge_theme = header_theme.clone();
                        let new_service = new_service.clone();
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
                                        Button::new(SharedString::from(format!(
                                            "project-new-session-{suffix_key}-{project_ix}"
                                        )))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Plus)
                                        .tooltip(t("sidebar-new-session"))
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            let project = new_project.clone();
                                            let service = new_service.clone();
                                            let _ = new_view.update(cx, |this, cx| {
                                                #[cfg(feature = "gpui")]
                                                this.focus_service(service, window, cx);
                                                #[cfg(not(feature = "gpui"))]
                                                let _ = (&service, window);
                                                this.new_session_for_project(Some(project), cx);
                                            });
                                        }),
                                    ),
                            )
                    })
                    .context_menu(move |menu, _, _| {
                        project_menu(menu, &menu_view, &menu_project, menu_service.clone())
                    });
                let project_sessions = if collapsed {
                    None
                } else {
                    let rows: Vec<_> = sessions
                        .iter()
                        .filter(|session| session.project_id.as_ref() == Some(&project.id))
                        .cloned()
                        .collect();
                    (!rows.is_empty()).then(|| SessionRows { rows, service: service_id.clone(), view: view.clone() })
                };
                sections.push(SidebarSection {
                    header: Some((actions_group, header)),
                    custom_header: None,
                    sessions: project_sessions,
                    sessions_collapsed: false,
                });
            }
        }
        let unassigned: Vec<SessionSummary> =
            sessions.iter().filter(|session| session.project_id.is_none()).cloned().collect();
        let add_project_view = view.clone();
        let add_service = service_id.clone();
        let add_id = if key.is_empty() { "add-project".to_owned() } else { format!("add-project-{key}") };
        let mut groups = Vec::new();
        if !unassigned.is_empty() {
            let collapsed = self.space_collapsed(&key);
            let (running, waiting) = space_badges(&sessions, &self.compacting);
            let toggle_service = service_id.clone();
            let header_theme = theme.clone();
            let header_id = SharedString::from(format!("space-{key}"));
            let header_view = view.clone();
            let header: SectionHeader = Rc::new(move |_, _| {
                let toggle_view = header_view.clone();
                let toggle_service = toggle_service.clone();
                let badge_theme = header_theme.clone();
                h_flex()
                    .id(header_id.clone())
                    .w_full()
                    .h(px(tokens::SIDEBAR_SECTION_ROW_HEIGHT))
                    .px(px(tokens::SPACE_3))
                    .gap(px(tokens::SPACE_2))
                    .items_center()
                    .cursor_pointer()
                    .text_ui()
                    .text_color(badge_theme.muted_foreground)
                    .on_click(move |_, _, cx| {
                        let _ =
                            toggle_view.update(cx, |this, cx| this.toggle_space_on_service(toggle_service.clone(), cx));
                    })
                    .child(div().min_w_0().truncate().child(t("sidebar-no-project")))
                    .child(
                        Icon::new(if collapsed { IconName::ChevronRight } else { IconName::ChevronDown })
                            .flex_none()
                            .size(px(tokens::ICON_SIZE_SMALL))
                            .text_color(badge_theme.muted_foreground),
                    )
                    .child(div().flex_1())
                    .when(collapsed && running > 0, |row| {
                        row.child(badge_indicator(SessionBadge::Running, Some(running), &badge_theme))
                    })
                    .when(collapsed && waiting > 0, |row| {
                        row.child(badge_indicator(SessionBadge::WaitingApproval, Some(waiting), &badge_theme))
                    })
                    .into_any_element()
            });
            let space_sessions = if collapsed {
                None
            } else {
                Some(SessionRows { rows: unassigned, service: service_id.clone(), view: view.clone() })
            };
            groups.push(
                SidebarSectionGroup::new(
                    t("sidebar-no-project"),
                    SidebarBlocks {
                        sections: vec![SidebarSection {
                            header: None,
                            custom_header: Some(header),
                            sessions: space_sessions,
                            sessions_collapsed: false,
                        }],
                    },
                )
                .hide_header(),
            );
        }
        let toggle_service = service_id.clone();
        let projects_id = SharedString::from(format!("projects-{key}"));
        let projects_view = view.clone();
        let projects_theme = theme.clone();
        let projects_label = t("sidebar-projects");
        let projects_header_label = projects_label.clone();
        let projects_header: SectionHeader = Rc::new(move |_, _| {
            let toggle_view = projects_view.clone();
            let toggle_service = toggle_service.clone();
            let add_view = add_project_view.clone();
            let add_service = add_service.clone();
            let add_id = add_id.clone();
            let theme = projects_theme.clone();
            let collapsed = list_collapsed;
            let projects_label = projects_header_label.clone();
            h_flex()
                .id(projects_id.clone())
                .w_full()
                .h(px(tokens::SIDEBAR_SECTION_ROW_HEIGHT))
                .px(px(tokens::SPACE_3))
                .gap(px(tokens::SPACE_2))
                .items_center()
                .cursor_pointer()
                .text_ui()
                .text_color(theme.muted_foreground)
                .on_click(move |_, _, cx| {
                    let _ = toggle_view
                        .update(cx, |this, cx| this.toggle_project_list_on_service(toggle_service.clone(), cx));
                })
                .child(div().min_w_0().truncate().child(projects_label.clone()))
                .child(
                    Icon::new(if collapsed { IconName::ChevronRight } else { IconName::ChevronDown })
                        .flex_none()
                        .size(px(tokens::ICON_SIZE_SMALL))
                        .text_color(theme.muted_foreground),
                )
                .child(div().flex_1())
                .child(
                    div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(
                        Button::new(add_id)
                            .ghost()
                            .xsmall()
                            .icon(
                                Icon::default()
                                    .data(include_bytes!("../assets/folder-plus-corner.svg"))
                                    .text_color(theme.muted_foreground),
                            )
                            .tooltip(t("sidebar-add-project"))
                            .on_click(move |_, window, cx| {
                                let service = add_service.clone();
                                let _ = add_view.update(cx, |this, cx| {
                                    #[cfg(feature = "gpui")]
                                    this.focus_service(service, window, cx);
                                    #[cfg(not(feature = "gpui"))]
                                    let _ = &service;
                                    this.add_project(window, cx);
                                });
                            }),
                    ),
                )
                .into_any_element()
        });
        let mut project_sections = vec![SidebarSection {
            header: None,
            custom_header: Some(projects_header),
            sessions: None,
            sessions_collapsed: false,
        }];
        project_sections.append(&mut sections);
        groups
            .push(SidebarSectionGroup::new(projects_label, SidebarBlocks { sections: project_sections }).hide_header());
        groups
    }

    fn session_item(
        &self,
        session: &SessionSummary,
        service: Option<String>,
        view: &WeakEntity<Self>,
        cx: &App,
    ) -> impl IntoElement {
        let id = session.id.clone();
        let service_key = service.clone().unwrap_or_default();
        let active = {
            #[cfg(feature = "gpui")]
            {
                service_key == super::live::service_key(&self.server) && self.current.as_ref() == Some(&session.id)
            }
            #[cfg(not(feature = "gpui"))]
            {
                self.current.as_ref() == Some(&session.id)
            }
        };
        let badge = session_badge(session, &self.compacting);
        let phase = active.then_some(self.run_status.phase.as_ref()).flatten();
        let tip = session_hover_tip(session, &self.compacting, phase);
        let theme = cx.theme().clone();
        let menu_session = session.clone();
        let menu_view = view.clone();
        let click_view = view.clone();
        let click_service = service.clone();
        let click_id = id.clone();
        // Keep the title where the old 32px indent put it, and leave a one-icon slot in front.
        let indent = tokens::SIDEBAR_SESSION_INDENT - tokens::ICON_SIZE_SMALL - tokens::SPACE_1_5;
        h_flex()
            .id(SharedString::from(format!("session-{service_key}-{}", session.id)))
            .w_full()
            .h(px(28.))
            .pl(px(indent))
            .pr(px(tokens::SPACE_3))
            .gap(px(tokens::SPACE_1_5))
            .items_center()
            .rounded(px(tokens::NAV_ITEM_RADIUS))
            .cursor_pointer()
            .text_sm()
            .when(active, |row| row.font_medium().bg(theme.sidebar_accent).text_color(theme.sidebar_accent_foreground))
            .hover(|row| row.bg(theme.sidebar_accent.opacity(0.8)).text_color(theme.sidebar_accent_foreground))
            .on_click(move |_, window, cx| {
                let _ = click_view.update(cx, |this, cx| {
                    #[cfg(feature = "gpui")]
                    this.open_session_on_service(click_service.clone(), click_id.clone(), window, cx);
                    #[cfg(not(feature = "gpui"))]
                    {
                        let _ = (&click_service, window);
                        this.open_session(click_id.clone(), cx);
                    }
                });
            })
            .child(
                div()
                    .flex_none()
                    .w(px(tokens::ICON_SIZE_SMALL))
                    .h(px(tokens::ICON_SIZE_SMALL))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when_some(badge, |slot, badge| slot.child(badge_indicator(badge, None, &theme))),
            )
            .child(div().flex_1().min_w_0().truncate().child(session_label(session)))
            .tooltip(move |window, cx| super::tooltip::caption_tooltip(tip.clone(), window, cx))
            .context_menu(move |menu, _, _| session_menu(menu, &menu_view, &menu_session, service.clone()))
    }

    fn toggle_project_on_service(&mut self, service: Option<String>, project: &ProjectId, cx: &mut Context<Self>) {
        #[cfg(feature = "gpui")]
        {
            let shown = super::live::service_key(&self.server);
            let key = service.clone().unwrap_or_default();
            if !key.is_empty() && key != shown {
                let view = self.service_views.entry(key).or_default();
                if !view.collapsed_projects.remove(project) {
                    view.collapsed_projects.insert(project.clone());
                }
                cx.notify();
                return;
            }
        }
        #[cfg(not(feature = "gpui"))]
        let _ = service;
        if !self.collapsed_projects.remove(project) {
            self.collapsed_projects.insert(project.clone());
        }
        cx.notify();
    }

    fn toggle_space_on_service(&mut self, service: Option<String>, cx: &mut Context<Self>) {
        #[cfg(feature = "gpui")]
        {
            let shown = super::live::service_key(&self.server);
            let key = service.clone().unwrap_or_default();
            if !key.is_empty() && key != shown {
                let view = self.service_views.entry(key).or_default();
                view.collapsed_space = !view.collapsed_space;
                cx.notify();
                return;
            }
        }
        #[cfg(not(feature = "gpui"))]
        let _ = service;
        self.collapsed_space = !self.collapsed_space;
        cx.notify();
    }

    fn toggle_project_list_on_service(&mut self, service: Option<String>, cx: &mut Context<Self>) {
        #[cfg(feature = "gpui")]
        {
            let shown = super::live::service_key(&self.server);
            let key = service.clone().unwrap_or_default();
            if !key.is_empty() && key != shown {
                let view = self.service_views.entry(key).or_default();
                view.collapsed_project_list = !view.collapsed_project_list;
                cx.notify();
                return;
            }
        }
        #[cfg(not(feature = "gpui"))]
        let _ = service;
        self.collapsed_project_list = !self.collapsed_project_list;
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
                                dialog_action_button(Button::new("add-project-cancel"))
                                    .ghost()
                                    .label(t("session-checkpoint-cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                dialog_action_button(Button::new("add-project-confirm"))
                                    .primary()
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
                            dialog_action_button(Button::new("rename-cancel"))
                                .ghost()
                                .label(t("session-checkpoint-cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            dialog_action_button(Button::new("rename-confirm"))
                                .primary()
                                .label(t("session-rename"))
                                .on_click(move |_, window, cx| {
                                    let title = submit_input.read(cx).value().trim().to_string();
                                    if title.is_empty() {
                                        return;
                                    }
                                    let _ =
                                        submit_tx.unbounded_send(UiCmd::RenameSession { id: submit_id.clone(), title });
                                    window.close_dialog(cx);
                                }),
                        ),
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
            let confirm_tx = tx.clone();
            let confirm_id = id.clone();
            alert
                .width(px(tokens::DIALOG_WIDTH))
                .rounded(px(tokens::DIALOG_RADIUS))
                .title(dialog_alert_title(t("session-delete-title")))
                .description(dialog_alert_description(format!("{label}\n{}", t("session-delete-hint"))))
                .confirm()
                .footer(
                    DialogFooter::new()
                        .child(
                            dialog_action_button(Button::new("session-delete-cancel"))
                                .label(t("session-checkpoint-cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            dialog_action_button(Button::new("session-delete-confirm"))
                                .danger()
                                .label(t("session-delete"))
                                .on_click(move |_, window, cx| {
                                    let _ = confirm_tx.unbounded_send(UiCmd::DeleteSession(confirm_id.clone()));
                                    window.close_dialog(cx);
                                }),
                        ),
                )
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
            let confirm_tx = tx.clone();
            let confirm_id = id.clone();
            alert
                .width(px(tokens::DIALOG_WIDTH))
                .rounded(px(tokens::DIALOG_RADIUS))
                .title(dialog_alert_title(t("project-delete-title")))
                .description(dialog_alert_description(format!("{name} ({path})\n{}", t("project-delete-hint"))))
                .confirm()
                .footer(
                    DialogFooter::new()
                        .child(
                            dialog_action_button(Button::new("project-delete-cancel"))
                                .label(t("session-checkpoint-cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            dialog_action_button(Button::new("project-delete-confirm"))
                                .danger()
                                .label(t("project-delete"))
                                .on_click(move |_, window, cx| {
                                    let _ = confirm_tx.unbounded_send(UiCmd::DeleteProject(confirm_id.clone()));
                                    window.close_dialog(cx);
                                }),
                        ),
                )
                .on_ok(move |_, _, _| {
                    let _ = tx.unbounded_send(UiCmd::DeleteProject(id.clone()));
                    true
                })
        });
    }

    pub(super) fn link_is_error(&self) -> bool {
        !self.link.is_empty() && self.link != t("link-connecting").as_ref()
    }

    #[cfg(feature = "gpui")]
    pub(super) fn other_service_alerts(&self) -> Vec<ServiceAlert> {
        if self.services.is_empty() {
            return Vec::new();
        }
        let shown = super::live::service_key(&self.server);
        let mut alerts = Vec::new();
        let mut keys = vec![(None, super::live::LOCAL_SERVICE.to_owned())];
        keys.extend(self.services.iter().map(|service| (Some(service.id.clone()), service.id.clone())));
        for (service_id, key) in keys {
            if key == shown {
                continue;
            }
            let (sessions, _, link) = self.cached_service_lists(&key);
            let label = self.service_label(&key);
            if link_failed(&link) {
                alerts.push(ServiceAlert {
                    service_id: service_id.clone(),
                    session: None,
                    label: label.clone().into(),
                    detail: t("server-alert-link-detail"),
                    text: t_args("server-alert-link", &[("service", label.as_str().into())]),
                    tone: ServiceAlertTone::Danger,
                });
            }
            let waiting: Vec<_> =
                sessions.iter().filter(|session| session.status == "waiting_permission").cloned().collect();
            if let Some(session) = waiting.first() {
                alerts.push(ServiceAlert {
                    service_id: service_id.clone(),
                    session: Some(session.id.clone()),
                    label: label.clone().into(),
                    detail: t_args("server-alert-approval-detail", &[("count", (waiting.len() as u32).into())]),
                    text: t_args(
                        "server-alert-approval",
                        &[("service", label.as_str().into()), ("count", (waiting.len() as u32).into())],
                    ),
                    tone: ServiceAlertTone::Warning,
                });
            }
            let failed: Vec<_> = sessions.iter().filter(|session| session.status == "error").cloned().collect();
            if let Some(session) = failed.first() {
                alerts.push(ServiceAlert {
                    service_id,
                    session: Some(session.id.clone()),
                    label: label.clone().into(),
                    detail: t_args("server-alert-session-error-detail", &[("count", (failed.len() as u32).into())]),
                    text: t_args(
                        "server-alert-session-error",
                        &[("service", label.as_str().into()), ("count", (failed.len() as u32).into())],
                    ),
                    tone: ServiceAlertTone::Danger,
                });
            }
        }
        alerts
    }

    #[cfg(feature = "gpui")]
    fn cached_service_lists(&self, key: &str) -> (Vec<SessionSummary>, Vec<Project>, String) {
        let shown = super::live::service_key(&self.server);
        if key == shown {
            return (self.shown_service_sessions(), self.projects.clone(), self.link.clone());
        }
        let view = self.service_views.get(key).cloned().unwrap_or_default();
        (view.sessions, view.projects, view.link)
    }

    #[cfg(feature = "gpui")]
    fn service_menu_rows(&self) -> Vec<ServiceMenuRow> {
        let mut rows = vec![self.service_menu_row(
            None,
            super::live::LOCAL_SERVICE,
            self.service_label(super::live::LOCAL_SERVICE),
        )];
        rows.extend(
            self.services
                .iter()
                .map(|service| self.service_menu_row(Some(service.id.clone()), &service.id, service.label())),
        );
        rows
    }

    #[cfg(feature = "gpui")]
    fn service_menu_row(&self, id: Option<String>, key: &str, label: String) -> ServiceMenuRow {
        let (sessions, projects, link) = self.cached_service_lists(key);
        let view = self.service_views.get(key);
        let endpoint = if key.is_empty() {
            kith_client::Endpoint::default().base_url
        } else {
            self.services
                .iter()
                .find(|service| service.id == key)
                .map(|service| service.url.clone())
                .unwrap_or_default()
        };
        ServiceMenuRow {
            id,
            label,
            link,
            endpoint,
            version: view.map(|view| view.version.clone()).unwrap_or_default(),
            os_id: view.map(|view| view.os_id.clone()).unwrap_or_default(),
            os: view.map(|view| view.os.clone()).unwrap_or_default(),
            running: sessions.iter().filter(|session| session.status == "running").count(),
            waiting: sessions.iter().filter(|session| session.status == "waiting_permission").count(),
            empty: sessions.is_empty() && projects.is_empty(),
        }
    }

    #[cfg(feature = "gpui")]
    pub(super) fn render_service_alert_card(
        &self,
        alerts: &[ServiceAlert],
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kit = theme.kit();
        let mut card = v_flex()
            .id("service-alerts")
            .test_support()
            .w_full()
            .gap(px(tokens::SPACE_0_5))
            .p(px(tokens::SPACE_1))
            .rounded(px(tokens::CARD_RADIUS))
            .border_1()
            .border_color(kit.border_muted)
            .bg(kit.layer_01);
        for (index, alert) in alerts.iter().enumerate() {
            let service_id = alert.service_id.clone();
            let session = alert.session.clone();
            let tone = match alert.tone {
                ServiceAlertTone::Warning => theme.warning_foreground,
                ServiceAlertTone::Danger => theme.danger,
            };
            card = card.child(
                h_flex()
                    .id(("service-alert", index))
                    .test_support()
                    .w_full()
                    .min_h(px(tokens::SIDEBAR_ROW_HEIGHT + tokens::SPACE_4))
                    .px(px(tokens::SPACE_2))
                    .py(px(tokens::SPACE_1))
                    .gap(px(tokens::SPACE_2))
                    .items_center()
                    .rounded(px(tokens::NAV_ITEM_RADIUS))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.sidebar_accent.opacity(0.8)))
                    .aria_label(alert.text.clone())
                    .child(
                        Icon::new(gpui_kit::assets::IconName::CircleAlert)
                            .flex_none()
                            .size(px(tokens::ICON_SIZE_SMALL))
                            .text_color(tone),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_ui_small()
                                    .text_color(theme.foreground)
                                    .child(alert.label.clone()),
                            )
                            .child(div().truncate().text_caption().text_color(tone).child(alert.detail.clone())),
                    )
                    .child(
                        Icon::new(IconName::ChevronRight)
                            .flex_none()
                            .size(px(tokens::ICON_SIZE_SMALL))
                            .text_color(theme.muted_foreground),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_service_alert(service_id.clone(), session.clone(), window, cx);
                    })),
            );
        }
        card.into_any_element()
    }

    #[cfg(feature = "gpui")]
    fn open_service_alert(
        &mut self,
        service_id: Option<String>,
        session: Option<SessionId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = session {
            self.open_session_on_service(service_id, session, window, cx);
        } else {
            self.switch_server(service_id, window, cx);
        }
    }
}

#[cfg(feature = "gpui")]
#[derive(Clone)]
pub(super) struct ServiceAlert {
    service_id: Option<String>,
    session: Option<SessionId>,
    label: SharedString,
    detail: SharedString,
    text: SharedString,
    tone: ServiceAlertTone,
}

#[cfg(feature = "gpui")]
#[derive(Clone, Copy)]
enum ServiceAlertTone {
    Warning,
    Danger,
}

#[cfg(feature = "gpui")]
#[derive(Clone)]
struct ServiceMenuRow {
    id: Option<String>,
    label: String,
    link: String,
    endpoint: String,
    version: String,
    os_id: String,
    os: String,
    running: usize,
    waiting: usize,
    empty: bool,
}

#[cfg(feature = "gpui")]
fn link_failed(link: &str) -> bool {
    !link.is_empty() && link != t("link-connecting").as_ref()
}

#[cfg(feature = "gpui")]
fn service_card_label(row: &ServiceMenuRow) -> String {
    let mut parts = vec![row.label.clone()];
    let url = service_endpoint_url(&row.endpoint);
    if !url.is_empty() {
        parts.push(url);
    }
    if !row.version.is_empty() {
        parts.push(format!("kithd {}", row.version));
    }
    if !row.os.is_empty() {
        parts.push(row.os.clone());
    }
    parts.join(" · ")
}

#[cfg(feature = "gpui")]
fn service_endpoint_url(endpoint: &str) -> String {
    endpoint.trim_end_matches('/').to_owned()
}

#[cfg(feature = "gpui")]
fn service_card(id: impl Into<ElementId>, row: &ServiceMenuRow, theme: &Theme, border: Hsla) -> impl IntoElement {
    let kit = theme.kit();
    let connecting = row.link == t("link-connecting").as_ref();
    let failed = link_failed(&row.link);
    let unknown = connecting || row.link.is_empty() && row.empty;
    let dot = if failed {
        kit.status_unreachable
    } else if unknown {
        kit.status_unknown
    } else {
        kit.status_healthy
    };
    let url = service_endpoint_url(&row.endpoint);
    let os = row.os.clone();
    let version = if row.version.is_empty() { String::new() } else { format!("kithd {}", row.version) };
    h_flex()
        .id(id)
        .w_full()
        .min_w_0()
        .items_center()
        .gap(px(tokens::SPACE_2))
        .when(!url.is_empty() || !os.is_empty(), |card| {
            card.tooltip(move |window, cx| {
                let url = url.clone();
                let os = os.clone();
                super::tooltip::caption_tooltip_element(
                    move |_, cx| {
                        v_flex()
                            .gap(px(tokens::SPACE_0_5))
                            .when(!url.is_empty(), |tip| {
                                tip.child(
                                    div().text_caption().text_color(cx.theme().muted_foreground).child(url.clone()),
                                )
                            })
                            .when(!os.is_empty(), |tip| {
                                tip.child(
                                    div().text_caption().text_color(cx.theme().muted_foreground).child(os.clone()),
                                )
                            })
                            .into_any_element()
                    },
                    window,
                    cx,
                )
            })
        })
        .child(
            div()
                .relative()
                .flex_none()
                .size(px(tokens::SIDEBAR_SERVICE_AVATAR))
                .rounded_full()
                .bg(kit.layer_01)
                .border_1()
                .border_color(kit.border_muted)
                .flex()
                .items_center()
                .justify_center()
                .child(super::os_icon::os_icon(&row.os_id, tokens::SIDEBAR_SERVICE_ICON, theme.foreground))
                .child(
                    div()
                        .absolute()
                        .right(px(-1.))
                        .bottom(px(-1.))
                        .size(px(tokens::SIDEBAR_SERVICE_STATUS))
                        .rounded_full()
                        .border_1()
                        .border_color(border)
                        .bg(dot),
                ),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(tokens::SPACE_1))
                .child(
                    div()
                        .truncate()
                        .text_ui_small()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.foreground)
                        .child(row.label.clone()),
                )
                .when(!version.is_empty(), |text| {
                    text.child(
                        div().min_w_0().truncate().text_caption().text_color(theme.muted_foreground).child(version),
                    )
                }),
        )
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

fn project_menu(menu: PopupMenu, view: &WeakEntity<AppView>, project: &Project, service: Option<String>) -> PopupMenu {
    let new_view = view.clone();
    let new_project = project.clone();
    let new_service = service.clone();
    let menu = menu.item(PopupMenuItem::new(t("sidebar-new-session")).on_click(move |_, window, cx| {
        let project = new_project.clone();
        let service = new_service.clone();
        let _ = new_view.update(cx, |this, cx| {
            #[cfg(feature = "gpui")]
            this.focus_service(service, window, cx);
            #[cfg(not(feature = "gpui"))]
            let _ = (&service, window);
            this.new_session_for_project(Some(project), cx);
        });
    }));
    project_settings_and_remove(menu, view.clone(), project.clone(), service)
}

fn project_settings_and_remove(
    menu: PopupMenu,
    view: WeakEntity<AppView>,
    project: Project,
    service: Option<String>,
) -> PopupMenu {
    let settings_view = view.clone();
    let settings_id = project.id.clone();
    let settings_service = service.clone();
    menu.item(PopupMenuItem::new(t("sidebar-project-settings")).on_click(move |_, window, cx| {
        let project_id = settings_id.clone();
        let service = settings_service.clone();
        let _ = settings_view.update(cx, |this, cx| {
            #[cfg(feature = "gpui")]
            this.focus_service(service, window, cx);
            #[cfg(not(feature = "gpui"))]
            let _ = &service;
            this.open_settings_at(SettingsTab::Projects, Some(project_id), window, cx);
        });
    }))
    .separator()
    .item(PopupMenuItem::new(t("project-delete")).danger().on_click(move |_, window, cx| {
        let project = project.clone();
        let service = service.clone();
        let _ = view.update(cx, |this, cx| {
            #[cfg(feature = "gpui")]
            this.focus_service(service, window, cx);
            #[cfg(not(feature = "gpui"))]
            let _ = &service;
            this.confirm_delete_project(project, window, cx);
        });
    }))
}

fn session_menu(
    menu: PopupMenu,
    view: &WeakEntity<AppView>,
    session: &SessionSummary,
    service: Option<String>,
) -> PopupMenu {
    let rename_view = view.clone();
    let rename_session = session.clone();
    let rename_service = service.clone();
    let delete_view = view.clone();
    let delete_session = session.clone();
    let delete_service = service.clone();
    let id = session.id.clone();
    let archived = session.archived_at.is_some();
    let action = |label, command: UiCmd| {
        let view = view.clone();
        let service = service.clone();
        PopupMenuItem::new(t(label)).on_click(move |_, window, cx| {
            let _ = view.update(cx, |this, cx| {
                #[cfg(feature = "gpui")]
                this.focus_service(service.clone(), window, cx);
                #[cfg(not(feature = "gpui"))]
                let _ = (&service, window);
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
        let service = service.clone();
        PopupMenuItem::new(t(label)).on_click(move |_, window, cx| {
            let _ = view.update(cx, |this, cx| {
                #[cfg(feature = "gpui")]
                this.focus_service(service.clone(), window, cx);
                #[cfg(not(feature = "gpui"))]
                let _ = &service;
                this.show_session_details(&session, request.clone(), window, cx);
            });
        })
    };
    menu.item(PopupMenuItem::new(t("session-rename")).on_click(move |_, window, cx| {
        let _ = rename_view.update(cx, |this, cx| {
            #[cfg(feature = "gpui")]
            this.focus_service(rename_service.clone(), window, cx);
            #[cfg(not(feature = "gpui"))]
            let _ = &rename_service;
            this.rename_session_dialog(rename_session.clone(), window, cx);
        });
    }))
    .item({
        let compact_view = view.clone();
        let compact_service = service.clone();
        let compact_id = id.clone();
        PopupMenuItem::new(t("session-compact")).on_click(move |_, window, cx| {
            let _ = compact_view.update(cx, |this, cx| {
                #[cfg(feature = "gpui")]
                this.focus_service(compact_service.clone(), window, cx);
                #[cfg(not(feature = "gpui"))]
                let _ = (&compact_service, window);
                if this.cmd_tx.unbounded_send(UiCmd::CompactSession(compact_id.clone())).is_err() {
                    this.link = t("settings-link-closed").to_string();
                    cx.notify();
                } else {
                    this.begin_session_compact(&compact_id, cx);
                }
            });
        })
    })
    .item(action("session-fork", UiCmd::ForkSession { id: id.clone(), from_entry: None, before: false, prompt: None }))
    .item(details("session-fork-from", DetailRequest::Entries))
    .item(details("session-checkpoints", DetailRequest::Checkpoints))
    .separator()
    .item(action(
        if archived { "session-unarchive" } else { "session-archive" },
        UiCmd::ArchiveSession { id, archived: !archived },
    ))
    .item(PopupMenuItem::new(t("session-delete")).danger().on_click(move |_, window, cx| {
        let _ = delete_view.update(cx, |this, cx| {
            #[cfg(feature = "gpui")]
            this.focus_service(delete_service.clone(), window, cx);
            #[cfg(not(feature = "gpui"))]
            let _ = &delete_service;
            this.confirm_delete_session(delete_session.clone(), window, cx);
        });
    }))
}

#[cfg(feature = "gpui")]
fn server_menu(
    menu: PopupMenu,
    view: &WeakEntity<AppView>,
    rows: &[ServiceMenuRow],
    current_id: Option<&str>,
) -> PopupMenu {
    let mut menu = menu.min_w(px(320.));
    for row in rows {
        let service_view = view.clone();
        let target = row.id.clone();
        let checked = match &row.id {
            Some(id) => current_id == Some(id.as_str()),
            None => current_id.is_none(),
        };
        let running = row.running;
        let waiting = row.waiting;
        let row_for_card = row.clone();
        let card_id = row.id.as_ref().map(|id| format!("server-menu-card-{id}"));
        let accessibility = service_card_label(row);
        menu = menu.item(
            PopupMenuItem::element(move |_, cx| {
                let theme = cx.theme().clone();
                let card = match card_id.clone() {
                    Some(id) => service_card(id, &row_for_card, &theme, theme.popover).into_any_element(),
                    None => {
                        service_card("server-menu-card-local", &row_for_card, &theme, theme.popover).into_any_element()
                    }
                };
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(tokens::SPACE_2))
                    .py(px(tokens::SPACE_1_5))
                    .child(card)
                    .when(running > 0, |item| item.child(badge_indicator(SessionBadge::Running, Some(running), &theme)))
                    .when(waiting > 0, |item| {
                        item.child(badge_indicator(SessionBadge::WaitingApproval, Some(waiting), &theme))
                    })
            })
            .accessibility_label(accessibility)
            .checked(checked)
            .on_click(move |_, window, cx| {
                let target = target.clone();
                let _ = service_view.update(cx, |this, cx| this.switch_server(target, window, cx));
            }),
        );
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
        let mut section =
            super::SidebarSection { header: None, custom_header: None, sessions: None, sessions_collapsed: false };
        assert_eq!(section.gap_after(), SIDEBAR_SESSION_GAP);
        section.sessions =
            Some(super::SessionRows { rows: Vec::new(), service: None, view: WeakEntity::new_invalid() });
        assert_eq!(section.gap_after(), SIDEBAR_PROJECT_GAP);
    }

    #[test]
    fn compacting_session_shows_running_badge() {
        let session = SessionSummary {
            id: SessionId::new("b"),
            project_id: None,
            title: None,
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
        let mut compacting = std::collections::HashSet::new();
        compacting.insert(session.id.clone());
        assert_eq!(super::session_badge(&session, &compacting), Some(super::SessionBadge::Running));
        assert_eq!(super::session_badge(&session, &std::collections::HashSet::new()), None);
        assert_eq!(super::session_hover_tip(&session, &compacting, None), t("run-compacting"));
        assert_eq!(super::session_hover_tip(&session, &std::collections::HashSet::new(), None), t("session-untitled"));
        let mut running = session.clone();
        running.status = "running".into();
        running.title = Some("Long session title".into());
        assert_eq!(super::session_hover_tip(&running, &std::collections::HashSet::new(), None), t("run-working"));
        assert_eq!(
            super::session_hover_tip(
                &running,
                &std::collections::HashSet::new(),
                Some(&crate::run_status::Phase::Tool("read".into()))
            ),
            t_args("run-tool", &[("tool", kith_i18n::FluentValue::from("read"))])
        );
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
    fn new_session_follows_the_current_project(cx: &mut TestAppContext) {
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
                assert_eq!(view.draft_project.as_ref(), Some(&project));
                view.send_text("with project".into(), cx);
            });
        });
        assert!(matches!(commands.try_recv(), Ok(UiCmd::BrowseWorkspace(_))));
        assert!(matches!(
            commands.try_recv(),
            Ok(UiCmd::StartSession { project: Some(started), mode: kith_client::WorkMode::Coding, .. })
                if started == project
        ));
        cx.update(|_, cx| {
            app.update(cx, |view, cx| {
                view.new_session(cx);
                assert!(view.draft_project.is_none());
                view.send_text("no project".into(), cx);
            });
        });
        let drained: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
        assert!(drained.iter().any(|cmd| matches!(cmd, UiCmd::StartSession { project: None, .. })));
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
