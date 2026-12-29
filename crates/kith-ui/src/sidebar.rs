use super::app::AppView;
use super::i18n::{t, t_args};
use super::live::UiCmd;
use super::session_actions::{
    DetailRequest, dialog_action_button, dialog_alert_description, dialog_alert_title, session_label, titled_dialog,
};
use super::settings_config::SettingsTab;
use super::time_fmt::{
    TimeBucket, format_datetime_hm, format_relative_short, local_offset, now_ms, tabular_numerals, time_bucket_at,
};
use super::tooltip::CaptionTooltipExt as _;
use super::ui_prefs::{SidebarGroupBy, SidebarSortBy, SidebarSortOrder};
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::shimmer::ShimmerText;
use gpui_kit::component::sidebar::{Sidebar, SidebarItem, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::v_flex;
use gpui_kit::component::{
    ActiveTheme as _, Collapsible, Icon, IconName, Sizable as _, StyledExt as _, Theme, WindowExt as _, h_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_client::SessionSummary;
use kith_protocol::ids::{ProjectId, SessionId};
use kith_protocol::model::Project;
use std::collections::HashSet;
use std::rc::Rc;

/// Maximum sessions shown per sidebar group before collapsing behind "Show N more".
pub(super) const SIDEBAR_GROUP_PREVIEW_LIMIT: usize = 6;

fn session_sort_timestamp(session: &SessionSummary, sort_by: SidebarSortBy) -> i64 {
    if sort_by == SidebarSortBy::Created { session.created_at } else { session.updated_at }
}

fn session_activity_tip(
    session: &SessionSummary,
    compacting: &HashSet<SessionId>,
    regenerating: bool,
    phase: Option<&super::run_status::Phase>,
) -> Option<(SharedString, bool)> {
    if compacting.contains(&session.id) {
        return Some((t("run-compacting"), false));
    }
    if let Some(phase) = phase {
        return Some(match phase {
            super::run_status::Phase::Working => (t("run-working"), false),
            super::run_status::Phase::Thinking => (t("run-thinking"), false),
            super::run_status::Phase::Responding => (t("run-responding"), false),
            super::run_status::Phase::Tool(name) => {
                (t_args("run-tool", &[("tool", kith_i18n::FluentValue::from(name.as_str()))]), false)
            }
            super::run_status::Phase::WaitingApproval => (t("run-waiting-approval"), true),
            super::run_status::Phase::WaitingAnswer => (t("run-waiting-answer"), true),
            super::run_status::Phase::Compacting => (t("run-compacting"), false),
            super::run_status::Phase::Retrying => (t("run-retrying"), true),
        });
    }
    match session.status.as_str() {
        "waiting_permission" => Some((t("run-waiting-approval"), true)),
        _ if session.pending_attention => Some((t("notification-attention"), true)),
        "running" => Some((t("run-working"), false)),
        _ if regenerating => Some((t("session-regenerating-title"), false)),
        _ => None,
    }
}

fn session_detail_tooltip(
    session: &SessionSummary,
    compacting: &HashSet<SessionId>,
    regenerating: bool,
    phase: Option<&super::run_status::Phase>,
    project_name: Option<&str>,
    sort_by: SidebarSortBy,
    theme: &Theme,
) -> super::tooltip::DetailTooltip {
    use super::tooltip::{DetailLeading, DetailTooltip, DetailTooltipRow};

    let kit = theme.kit();
    let mut rows = Vec::new();
    if let Some((activity, is_warning)) = session_activity_tip(session, compacting, regenerating, phase) {
        let dot = if is_warning { theme.warning_foreground } else { kit.status_healthy };
        rows.push(DetailTooltipRow { leading: DetailLeading::Dot(dot), text: activity, tabular: false });
    }
    if let Some(project) = project_name.filter(|name| !name.is_empty()) {
        rows.push(DetailTooltipRow {
            leading: DetailLeading::Icon(gpui_kit::assets::IconName::Folder),
            text: project.to_owned().into(),
            tabular: false,
        });
    }
    let ts = session_sort_timestamp(session, sort_by);
    if ts > 0 {
        let formatted = format_datetime_hm(ts);
        if !formatted.is_empty() {
            let key =
                if sort_by == SidebarSortBy::Created { "sidebar-tooltip-created" } else { "sidebar-tooltip-updated" };
            rows.push(DetailTooltipRow {
                leading: DetailLeading::Icon(gpui_kit::assets::IconName::Clock),
                text: t_args(key, &[("time", kith_i18n::FluentValue::from(formatted))]),
                tabular: true,
            });
        }
    }
    DetailTooltip { title: Some(session_label(session).into()), rows }
}

pub(super) fn sort_pinned_sessions(sessions: &mut [SessionSummary]) {
    sessions.sort_by(|a, b| {
        b.pinned_at
            .cmp(&a.pinned_at)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
            .then_with(|| a.id.as_str().cmp(b.id.as_str()))
    });
}

pub(super) fn sort_sessions(sessions: &mut [SessionSummary], sort_by: SidebarSortBy, order: SidebarSortOrder) {
    sessions.sort_by(|a, b| {
        let cmp = match sort_by {
            SidebarSortBy::Updated => a.updated_at.cmp(&b.updated_at).then_with(|| a.created_at.cmp(&b.created_at)),
            SidebarSortBy::Created => a.created_at.cmp(&b.created_at).then_with(|| a.updated_at.cmp(&b.updated_at)),
            SidebarSortBy::Name => session_label(a).to_lowercase().cmp(&session_label(b).to_lowercase()),
        };
        let ordered = match order {
            SidebarSortOrder::Desc => cmp.reverse(),
            SidebarSortOrder::Asc => cmp,
        };
        ordered.then_with(|| a.id.as_str().cmp(b.id.as_str()))
    });
}

pub(super) fn sort_projects(
    projects: &mut [Project],
    sessions: &[SessionSummary],
    sort_by: SidebarSortBy,
    order: SidebarSortOrder,
) {
    projects.sort_by(|a, b| {
        match (a.pinned_at, b.pinned_at) {
            (Some(ap), Some(bp)) => {
                return bp
                    .cmp(&ap)
                    .then_with(|| b.last_used_at.cmp(&a.last_used_at))
                    .then_with(|| a.id.as_str().cmp(b.id.as_str()));
            }
            (Some(_), None) => return std::cmp::Ordering::Less,
            (None, Some(_)) => return std::cmp::Ordering::Greater,
            (None, None) => {}
        }
        let cmp = match sort_by {
            SidebarSortBy::Updated => {
                let latest = |project: &Project| {
                    sessions
                        .iter()
                        .filter(|s| s.project_id.as_ref() == Some(&project.id))
                        .map(|s| s.updated_at)
                        .max()
                        .unwrap_or(0)
                        .max(project.last_used_at)
                };
                latest(a).cmp(&latest(b))
            }
            SidebarSortBy::Created => a.created_at.cmp(&b.created_at),
            SidebarSortBy::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        };
        let ordered = match order {
            SidebarSortOrder::Desc => cmp.reverse(),
            SidebarSortOrder::Asc => cmp,
        };
        ordered.then_with(|| a.id.as_str().cmp(b.id.as_str()))
    });
}

pub(super) fn group_sessions_by_time(
    sessions: Vec<SessionSummary>,
    sort_by: SidebarSortBy,
    order: SidebarSortOrder,
    now: i64,
    offset: time::UtcOffset,
) -> Vec<(TimeBucket, Vec<SessionSummary>)> {
    let mut bucket_order = TimeBucket::ALL;
    if sort_by != SidebarSortBy::Name && order == SidebarSortOrder::Asc {
        bucket_order.reverse();
    }
    let mut groups: Vec<(TimeBucket, Vec<SessionSummary>)> =
        bucket_order.into_iter().map(|bucket| (bucket, Vec::new())).collect();
    for session in sessions {
        let ts = session_sort_timestamp(&session, sort_by);
        let bucket = time_bucket_at(ts, now, offset);
        if let Some((_, rows)) = groups.iter_mut().find(|(b, _)| *b == bucket) {
            rows.push(session);
        }
    }
    groups.retain(|(_, rows)| !rows.is_empty());
    for (_, rows) in &mut groups {
        sort_sessions(rows, sort_by, order);
    }
    groups
}

/// Counts shown on a collapsed group header: (running, waiting for approval).
fn list_badges(sessions: &[SessionSummary], compacting: &HashSet<SessionId>) -> (usize, usize) {
    sessions.iter().fold((0, 0), |(run, wait), session| match session_badge(session, compacting) {
        Some(SessionBadge::Running) => (run + 1, wait),
        Some(SessionBadge::WaitingApproval) => (run, wait + 1),
        None => (run, wait),
    })
}

/// What a session row shows next to its title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SessionBadge {
    Running,
    WaitingApproval,
}

/// Hover text for a session row: the current activity, or the full title when idle.
#[cfg(test)]
pub(super) fn session_hover_tip(
    session: &SessionSummary,
    compacting: &HashSet<SessionId>,
    regenerating: bool,
    phase: Option<&super::run_status::Phase>,
) -> SharedString {
    session_activity_tip(session, compacting, regenerating, phase)
        .map_or_else(|| session_label(session).into(), |(text, _)| text)
}

pub(super) fn session_badge(session: &SessionSummary, compacting: &HashSet<SessionId>) -> Option<SessionBadge> {
    if session.needs_attention() {
        return Some(SessionBadge::WaitingApproval);
    }
    if compacting.contains(&session.id) {
        return Some(SessionBadge::Running);
    }
    match session.status.as_str() {
        "running" => Some(SessionBadge::Running),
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
        SessionBadge::Running => Spinner::new().xsmall().color(theme.kit().text_muted).into_any_element(),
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
                        SessionBadge::Running => theme.kit().text_muted,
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
    service_key: String,
    group_key: Option<String>,
    show_project_in_tip: bool,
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
                let app_ref = app.read(cx);
                let total = list.rows.len();
                let collapsible = list.group_key.is_some() && total > SIDEBAR_GROUP_PREVIEW_LIMIT;
                let expanded =
                    list.group_key.as_deref().is_some_and(|gk| app_ref.session_group_expanded(&list.service_key, gk));
                let visible = if collapsible && !expanded { SIDEBAR_GROUP_PREVIEW_LIMIT } else { total };
                for session in list.rows.iter().take(visible) {
                    let project_name = if list.show_project_in_tip {
                        session
                            .project_id
                            .as_ref()
                            .and_then(|pid| app_ref.projects.iter().find(|p| &p.id == pid).map(|p| p.name.clone()))
                    } else {
                        None
                    };
                    column = column.child(app_ref.session_item(
                        session,
                        list.service.clone(),
                        project_name.as_deref(),
                        &list.view,
                        cx,
                    ));
                }
                if collapsible && let Some(group_key) = list.group_key {
                    let theme = cx.theme().clone();
                    let label = if expanded {
                        t("sidebar-show-less")
                    } else {
                        t_args("sidebar-show-more", &[("count", ((total - visible) as u32).into())])
                    };
                    let toggle_view = list.view.clone();
                    let toggle_service = list.service.clone();
                    let toggle_id = SharedString::from(format!("sidebar-show-more-{}-{group_key}", list.service_key));
                    column = column.child(
                        h_flex()
                            .id(toggle_id)
                            .test_support()
                            .w_full()
                            .h(px(28.))
                            .pl(px(tokens::SIDEBAR_SESSION_INDENT))
                            .pr(px(tokens::SPACE_3))
                            .items_center()
                            .rounded(px(tokens::CONTROL_RADIUS))
                            .cursor_pointer()
                            .text_ui_small()
                            .text_color(theme.kit().text_muted)
                            .hover(|row| row.bg(theme.sidebar_accent.opacity(0.6)).text_color(theme.foreground))
                            .on_click(move |_, _, cx| {
                                let group_key = group_key.clone();
                                let service = toggle_service.clone();
                                let _ = toggle_view.update(cx, |this, cx| {
                                    this.toggle_session_group_expanded_on_service(service, &group_key, cx);
                                });
                            })
                            .child(label),
                    );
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
    pub(super) fn render_sidebar(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let radii = gpui_kit::component::window_corner_radii(window, cx);
        let view = cx.entity().downgrade();
        let groups = self.sidebar_groups(&view, &theme, cx);

        let menu_rows = self.service_menu_rows();
        #[cfg(feature = "gpui")]
        let current_id = self.server.id.clone();
        #[cfg(not(feature = "gpui"))]
        let current_id = self.web_active_service.clone();
        #[cfg(not(feature = "gpui"))]
        let web_local_session = self.web_local_session;
        let current_row = self.current_service_row();

        let status_button = Button::new("server-status")
            .ghost()
            .w_full()
            .h(px(tokens::SIDEBAR_SERVICE_CARD_HEIGHT))
            .justify_start()
            .px(px(tokens::SPACE_1))
            .rounded(px(tokens::CARD_RADIUS))
            .child(service_card(
                "server-footer-card",
                &current_row,
                cx.theme(),
                cx.theme().sidebar,
                if cx.theme().is_dark() { cx.theme().kit().layer_01 } else { cx.theme().background },
            ));
        let menu_view = view.clone();
        #[cfg(feature = "gpui")]
        let status = status_button
            .dropdown_menu(move |menu, _, _| server_menu(menu, &menu_view, &menu_rows, current_id.as_deref()))
            .into_any_element();
        #[cfg(not(feature = "gpui"))]
        let status = status_button
            .dropdown_menu(move |menu, _, _| {
                web_server_menu(menu, &menu_view, &menu_rows, current_id.as_deref(), web_local_session)
            })
            .into_any_element();

        let new_session = h_flex()
            .id("new-session")
            .test_support()
            .w_full()
            .h(px(tokens::SIDEBAR_ROW_HEIGHT))
            .px(px(tokens::SPACE_3))
            .gap(px(tokens::SPACE_2))
            .items_center()
            .rounded(px(tokens::CONTROL_RADIUS))
            .cursor_pointer()
            .text_sm()
            .text_color(theme.foreground)
            .hover(|style| style.bg(theme.sidebar_accent.opacity(0.8)))
            .on_click(cx.listener(|this, _, _, cx| this.new_session(cx)))
            .child(Icon::new(IconName::Plus).size(px(tokens::ICON_SIZE_SMALL)).text_color(theme.kit().text_muted))
            .child(t("sidebar-new-session"));
        let artifacts_active = self.artifacts_page.is_some();
        let artifacts_entry = h_flex()
            .id("sidebar-artifacts")
            .test_support()
            .w_full()
            .h(px(tokens::SIDEBAR_ROW_HEIGHT))
            .px(px(tokens::SPACE_3))
            .gap(px(tokens::SPACE_2))
            .items_center()
            .rounded(px(tokens::CONTROL_RADIUS))
            .cursor_pointer()
            .text_sm()
            .when(artifacts_active, |row| row.bg(theme.sidebar_accent).font_weight(FontWeight::SEMIBOLD))
            .when(!artifacts_active, |row| {
                row.text_color(theme.foreground).hover(|style| style.bg(theme.sidebar_accent.opacity(0.8)))
            })
            .on_click(cx.listener(|this, _, window, cx| this.open_artifacts(window, cx)))
            .child(Icon::new(IconName::Inbox).size(px(tokens::ICON_SIZE_SMALL)).text_color(if artifacts_active {
                theme.foreground
            } else {
                theme.kit().text_muted
            }))
            .child(t("artifacts-title"));
        let header = v_flex().w_full().gap(px(2.)).child(new_session).child(artifacts_entry);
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
                div().w_full().px_2().pt_2().child(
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
                                .child({
                                    #[cfg(feature = "gpui")]
                                    let update_version = self.visible_update().map(|u| u.version.clone());
                                    #[cfg(not(feature = "gpui"))]
                                    let update_version: Option<String> = None;
                                    let tooltip = match update_version.as_deref() {
                                        Some(version) => {
                                            t_args("sidebar-settings-update", &[("version", version.into())])
                                        }
                                        None => t("sidebar-settings"),
                                    };
                                    let button = Button::new("settings")
                                        .ghost()
                                        .rounded(px(tokens::CONTROL_RADIUS))
                                        .h(px(tokens::SIDEBAR_ROW_HEIGHT))
                                        .w(px(tokens::SIDEBAR_ROW_HEIGHT))
                                        .icon(IconName::Settings)
                                        .caption_tooltip(tooltip)
                                        .on_click(cx.listener(|this, _, window, cx| this.show_settings(window, cx)));
                                    if update_version.is_some() {
                                        div()
                                            .relative()
                                            .child(button)
                                            .child(
                                                div()
                                                    .id("sidebar-update-dot")
                                                    .test_support()
                                                    .absolute()
                                                    .top(px(3.))
                                                    .right(px(3.))
                                                    .size(px(5.))
                                                    .rounded_full()
                                                    .bg(theme.primary),
                                            )
                                            .into_any_element()
                                    } else {
                                        button.into_any_element()
                                    }
                                }),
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
            self.project_sidebar_groups(self.server.id.clone(), &key, view, theme, cx)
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
            let sessions = view.sessions;
            (sessions, view.projects, view.link)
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
            self.service_views.get(key).is_some_and(|view| view.collapsed_projects.contains(project))
        }
        #[cfg(not(feature = "gpui"))]
        {
            let _ = key;
            self.collapsed_projects.contains(project)
        }
    }

    fn pinned_collapsed(&self, key: &str) -> bool {
        #[cfg(feature = "gpui")]
        {
            let shown = super::live::service_key(&self.server);
            if key == shown {
                return self.collapsed_pinned;
            }
            self.service_views.get(key).is_some_and(|view| view.collapsed_pinned)
        }
        #[cfg(not(feature = "gpui"))]
        {
            let _ = key;
            self.collapsed_pinned
        }
    }

    fn space_collapsed(&self, key: &str) -> bool {
        #[cfg(feature = "gpui")]
        {
            let shown = super::live::service_key(&self.server);
            if key == shown {
                return self.collapsed_space;
            }
            self.service_views.get(key).is_some_and(|view| view.collapsed_space)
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
            self.service_views.get(key).is_some_and(|view| view.collapsed_project_list)
        }
        #[cfg(not(feature = "gpui"))]
        {
            let _ = key;
            self.collapsed_project_list
        }
    }

    fn time_bucket_collapsed(&self, key: &str, bucket_key: &str) -> bool {
        #[cfg(feature = "gpui")]
        {
            let shown = super::live::service_key(&self.server);
            if key == shown {
                return self.collapsed_time_buckets.contains(bucket_key);
            }
            self.service_views.get(key).is_some_and(|view| view.collapsed_time_buckets.contains(bucket_key))
        }
        #[cfg(not(feature = "gpui"))]
        {
            let _ = key;
            self.collapsed_time_buckets.contains(bucket_key)
        }
    }

    pub(super) fn session_group_expanded(&self, key: &str, group_key: &str) -> bool {
        #[cfg(feature = "gpui")]
        {
            let shown = super::live::service_key(&self.server);
            if key == shown {
                return self.expanded_session_groups.contains(group_key);
            }
            self.service_views.get(key).is_some_and(|view| view.expanded_session_groups.contains(group_key))
        }
        #[cfg(not(feature = "gpui"))]
        {
            let _ = key;
            self.expanded_session_groups.contains(group_key)
        }
    }

    /// Ensure the active session is visible if its sidebar group is collapsed or past the preview limit.
    pub(super) fn reveal_session_in_sidebar(&mut self, id: &SessionId) {
        let Some(target) = self.sessions.iter().find(|s| &s.id == id).cloned() else {
            return;
        };
        if target.pinned_at.is_some() {
            self.collapsed_pinned = false;
            return;
        }
        let group_by = self.ui_prefs.sidebar_group_by;
        let sort_by = self.ui_prefs.sidebar_sort_by;
        let order = self.ui_prefs.sidebar_sort_order;
        let (group_key, mut rows): (String, Vec<SessionSummary>) = match group_by {
            SidebarGroupBy::None => return,
            SidebarGroupBy::Project => {
                if let Some(pid) = target.project_id.clone() {
                    (
                        format!("project:{pid}"),
                        self.sessions
                            .iter()
                            .filter(|s| s.pinned_at.is_none() && s.project_id.as_ref() == Some(&pid))
                            .cloned()
                            .collect(),
                    )
                } else {
                    (
                        "space".to_owned(),
                        self.sessions
                            .iter()
                            .filter(|s| s.pinned_at.is_none() && s.project_id.is_none())
                            .cloned()
                            .collect(),
                    )
                }
            }
            SidebarGroupBy::Time => {
                let offset = local_offset();
                let now = now_ms();
                let bucket = time_bucket_at(session_sort_timestamp(&target, sort_by), now, offset);
                let rows = self
                    .sessions
                    .iter()
                    .filter(|s| {
                        s.pinned_at.is_none()
                            && time_bucket_at(session_sort_timestamp(s, sort_by), now, offset) == bucket
                    })
                    .cloned()
                    .collect();
                (format!("bucket:{}", bucket.key()), rows)
            }
        };
        if rows.len() <= SIDEBAR_GROUP_PREVIEW_LIMIT {
            return;
        }
        sort_sessions(&mut rows, sort_by, order);
        if rows.iter().position(|s| &s.id == id).is_some_and(|idx| idx >= SIDEBAR_GROUP_PREVIEW_LIMIT) {
            self.expanded_session_groups.insert(group_key);
        }
    }

    fn sidebar_view_options_button(
        view: &WeakEntity<AppView>,
        key: &str,
        group_by: SidebarGroupBy,
        sort_by: SidebarSortBy,
        order: SidebarSortOrder,
        non_default: bool,
        theme: &Theme,
    ) -> AnyElement {
        let id = if key.is_empty() { "sidebar-view-options".to_owned() } else { format!("sidebar-view-options-{key}") };
        let menu_view = view.clone();
        let trigger = Button::new(id)
            .ghost()
            .xsmall()
            .icon(Icon::new(gpui_kit::assets::IconName::SlidersHorizontal).text_color(theme.kit().text_muted))
            .caption_tooltip(t("sidebar-view-options"))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                sidebar_view_menu(menu, &menu_view, group_by, sort_by, order)
            });
        let button = if non_default {
            div()
                .relative()
                .child(trigger)
                .child(div().absolute().top(px(3.)).right(px(3.)).size(px(5.)).rounded_full().bg(theme.primary))
                .into_any_element()
        } else {
            trigger.into_any_element()
        };
        div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(button).into_any_element()
    }

    fn pinned_sidebar_group(
        &self,
        pinned: Vec<SessionSummary>,
        service_id: Option<String>,
        key: &str,
        view: &WeakEntity<Self>,
        theme: &Theme,
    ) -> SidebarSectionGroup {
        let collapsed = self.pinned_collapsed(key);
        let (running, waiting) = list_badges(&pinned, &self.compacting);
        let toggle_service = service_id.clone();
        let header_theme = theme.clone();
        let header_id = SharedString::from(format!("pinned-{key}"));
        let header_view = view.clone();
        let header: SectionHeader = Rc::new(move |_, _| {
            let toggle_view = header_view.clone();
            let toggle_service = toggle_service.clone();
            let badge_theme = header_theme.clone();
            h_flex()
                .id(header_id.clone())
                .test_support()
                .w_full()
                .h(px(tokens::SIDEBAR_SECTION_ROW_HEIGHT))
                .px(px(tokens::SPACE_3))
                .gap(px(tokens::SPACE_2))
                .items_center()
                .cursor_pointer()
                .text_ui()
                .text_color(badge_theme.kit().text_muted)
                .on_click(move |_, _, cx| {
                    let _ =
                        toggle_view.update(cx, |this, cx| this.toggle_pinned_on_service(toggle_service.clone(), cx));
                })
                .child(div().min_w_0().truncate().child(t("sidebar-pinned")))
                .child(
                    Icon::new(if collapsed { IconName::ChevronRight } else { IconName::ChevronDown })
                        .flex_none()
                        .size(px(tokens::ICON_SIZE_SMALL))
                        .text_color(badge_theme.kit().text_muted),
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
        let pinned_sessions = (!collapsed).then(|| SessionRows {
            rows: pinned,
            service: service_id,
            service_key: key.to_owned(),
            group_key: None,
            show_project_in_tip: true,
            view: view.clone(),
        });
        SidebarSectionGroup::new(
            t("sidebar-pinned"),
            SidebarBlocks {
                sections: vec![SidebarSection {
                    header: None,
                    custom_header: Some(header),
                    sessions: pinned_sessions,
                    sessions_collapsed: false,
                }],
            },
        )
        .hide_header()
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
        let (all_sessions, mut projects, _) = self.lists_for_service(&key);
        let group_by = self.ui_prefs.sidebar_group_by;
        let sort_by = self.ui_prefs.sidebar_sort_by;
        let order = self.ui_prefs.sidebar_sort_order;
        // Compute project recency from all sessions (including pinned) so pinning does not lower a project's rank.
        sort_projects(&mut projects, &all_sessions, sort_by, order);
        let (mut pinned, mut sessions): (Vec<SessionSummary>, Vec<SessionSummary>) =
            all_sessions.into_iter().partition(|session| session.pinned_at.is_some());
        sort_pinned_sessions(&mut pinned);
        sort_sessions(&mut sessions, sort_by, order);
        let pinned_group =
            (!pinned.is_empty()).then(|| self.pinned_sidebar_group(pinned, service_id.clone(), &key, view, theme));

        let add_project_view = view.clone();
        let add_service = service_id.clone();
        let add_id = if key.is_empty() { "add-project".to_owned() } else { format!("add-project-{key}") };
        let options_non_default = !self.ui_prefs.sidebar_view_is_default();
        let options_view = view.clone();
        let options_key = key.clone();

        if group_by != SidebarGroupBy::Project {
            let mut body_sections = Vec::new();
            match group_by {
                SidebarGroupBy::Time => {
                    let grouped = group_sessions_by_time(sessions, sort_by, order, now_ms(), local_offset());
                    for (bucket, rows) in grouped {
                        let bucket_key = bucket.key().to_owned();
                        let collapsed = self.time_bucket_collapsed(&key, &bucket_key);
                        let (running, waiting) = list_badges(&rows, &self.compacting);
                        let toggle_view = view.clone();
                        let toggle_service = service_id.clone();
                        let toggle_bucket = bucket_key.clone();
                        let header_theme = theme.clone();
                        let header_id = SharedString::from(format!("time-bucket-{key}-{bucket_key}"));
                        let label = t(bucket.label_key());
                        let header: SectionHeader = Rc::new(move |_, _| {
                            let toggle_view = toggle_view.clone();
                            let toggle_service = toggle_service.clone();
                            let toggle_bucket = toggle_bucket.clone();
                            let theme = header_theme.clone();
                            h_flex()
                                .id(header_id.clone())
                                .test_support()
                                .w_full()
                                .h(px(tokens::SIDEBAR_ROW_HEIGHT))
                                .px(px(tokens::SPACE_3))
                                .gap(px(tokens::SPACE_1_5))
                                .items_center()
                                .cursor_pointer()
                                .text_ui_small()
                                .text_color(theme.kit().text_muted)
                                .on_click(move |_, _, cx| {
                                    let _ = toggle_view.update(cx, |this, cx| {
                                        this.toggle_time_bucket_on_service(toggle_service.clone(), &toggle_bucket, cx);
                                    });
                                })
                                .child(
                                    Icon::new(if collapsed { IconName::ChevronRight } else { IconName::ChevronDown })
                                        .flex_none()
                                        .size(px(tokens::ICON_SIZE_SMALL))
                                        .text_color(theme.kit().text_muted),
                                )
                                .child(div().min_w_0().truncate().child(label.clone()))
                                .child(div().flex_1())
                                .when(collapsed && running > 0, |row| {
                                    row.child(badge_indicator(SessionBadge::Running, Some(running), &theme))
                                })
                                .when(collapsed && waiting > 0, |row| {
                                    row.child(badge_indicator(SessionBadge::WaitingApproval, Some(waiting), &theme))
                                })
                                .into_any_element()
                        });
                        let bucket_sessions = (!collapsed).then(|| SessionRows {
                            rows,
                            service: service_id.clone(),
                            service_key: key.clone(),
                            group_key: Some(format!("bucket:{bucket_key}")),
                            show_project_in_tip: true,
                            view: view.clone(),
                        });
                        body_sections.push(SidebarSection {
                            header: None,
                            custom_header: Some(header),
                            sessions: bucket_sessions,
                            sessions_collapsed: false,
                        });
                    }
                }
                SidebarGroupBy::None => {
                    if !sessions.is_empty() {
                        body_sections.push(SidebarSection {
                            header: None,
                            custom_header: None,
                            sessions: Some(SessionRows {
                                rows: sessions,
                                service: service_id.clone(),
                                service_key: key.clone(),
                                group_key: None,
                                show_project_in_tip: true,
                                view: view.clone(),
                            }),
                            sessions_collapsed: false,
                        });
                    }
                }
                SidebarGroupBy::Project => {}
            }
            let header_label = t("sidebar-sessions");
            let header_theme = theme.clone();
            let header_id = SharedString::from(format!("sessions-header-{key}"));
            let header_label_clone = header_label.clone();
            let header: SectionHeader = Rc::new(move |_, _| {
                let add_view = add_project_view.clone();
                let add_service = add_service.clone();
                let add_id = add_id.clone();
                let theme = header_theme.clone();
                let options = Self::sidebar_view_options_button(
                    &options_view,
                    &options_key,
                    group_by,
                    sort_by,
                    order,
                    options_non_default,
                    &theme,
                );
                h_flex()
                    .id(header_id.clone())
                    .w_full()
                    .h(px(tokens::SIDEBAR_SECTION_ROW_HEIGHT))
                    .px(px(tokens::SPACE_3))
                    .gap(px(tokens::SPACE_1_5))
                    .items_center()
                    .text_ui()
                    .text_color(theme.kit().text_muted)
                    .child(div().min_w_0().truncate().child(header_label_clone.clone()))
                    .child(div().flex_1())
                    .child(
                        div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(
                            Button::new(add_id)
                                .ghost()
                                .xsmall()
                                .icon(
                                    Icon::default()
                                        .data(include_bytes!("../assets/folder-plus-corner.svg"))
                                        .text_color(theme.kit().text_muted),
                                )
                                .caption_tooltip(t("sidebar-add-project"))
                                .on_click(move |_, window, cx| {
                                    let service = add_service.clone();
                                    let _ = add_view.update(cx, |this, cx| {
                                        this.focus_service(service, window, cx);
                                        this.add_project(window, cx);
                                    });
                                }),
                        ),
                    )
                    .child(options)
                    .into_any_element()
            });
            let mut all_sections = vec![SidebarSection {
                header: None,
                custom_header: Some(header),
                sessions: None,
                sessions_collapsed: false,
            }];
            all_sections.append(&mut body_sections);
            let mut groups = Vec::new();
            if let Some(group) = pinned_group {
                groups.push(group);
            }
            groups.push(SidebarSectionGroup::new(header_label, SidebarBlocks { sections: all_sections }).hide_header());
            return groups;
        }

        let mut sections = Vec::new();
        let list_collapsed = self.project_list_collapsed(&key);
        if !list_collapsed {
            for (project_ix, project) in projects.iter().enumerate() {
                let collapsed = self.project_collapsed(&key, &project.id);
                let (running, waiting) = project_badges(&sessions, &project.id, &self.compacting);
                let is_pinned = project.pinned_at.is_some();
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
                let pin_id = SharedString::from(format!("project-pin-icon-{key}-{}", project.id));
                let header = SidebarMenuItem::new(project.name.clone())
                    .id(SharedString::from(format!("project-{key}-{}", project.id)))
                    .rounded(px(tokens::CONTROL_RADIUS))
                    .px(px(tokens::SPACE_3))
                    .icon(
                        Icon::new(if collapsed { IconName::FolderClosed } else { IconName::FolderOpen })
                            .text_color(theme.kit().text_muted),
                    )
                    .label_style(StyleRefinement::default().text_color(theme.kit().text_muted))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_project_on_service(toggle_service.clone(), &toggle_id, cx)
                    }))
                    .suffix(move |_, _| {
                        let new_project = suffix_project.clone();
                        let new_view = suffix_view.clone();
                        let badge_theme = header_theme.clone();
                        let new_service = new_service.clone();
                        let pin_id = pin_id.clone();
                        h_flex()
                            .gap_1()
                            .items_center()
                            .when(is_pinned, |row| {
                                row.child(
                                    div().id(pin_id).test_support().flex_none().child(
                                        Icon::new(gpui_kit::assets::IconName::Pin)
                                            .size(px(tokens::ICON_SIZE_SMALL))
                                            .text_color(badge_theme.kit().text_faint),
                                    ),
                                )
                            })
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
                                        .caption_tooltip(t("sidebar-new-session"))
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            let project = new_project.clone();
                                            let service = new_service.clone();
                                            let _ = new_view.update(cx, |this, cx| {
                                                this.focus_service(service, window, cx);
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
                    (!rows.is_empty()).then(|| SessionRows {
                        rows,
                        service: service_id.clone(),
                        service_key: key.clone(),
                        group_key: Some(format!("project:{}", project.id)),
                        show_project_in_tip: false,
                        view: view.clone(),
                    })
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
        let mut groups = Vec::new();
        if let Some(group) = pinned_group {
            groups.push(group);
        }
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
                    .text_color(badge_theme.kit().text_muted)
                    .on_click(move |_, _, cx| {
                        let _ =
                            toggle_view.update(cx, |this, cx| this.toggle_space_on_service(toggle_service.clone(), cx));
                    })
                    .child(div().min_w_0().truncate().child(t("sidebar-no-project")))
                    .child(
                        Icon::new(if collapsed { IconName::ChevronRight } else { IconName::ChevronDown })
                            .flex_none()
                            .size(px(tokens::ICON_SIZE_SMALL))
                            .text_color(badge_theme.kit().text_muted),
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
                Some(SessionRows {
                    rows: unassigned,
                    service: service_id.clone(),
                    service_key: key.clone(),
                    group_key: Some("space".to_owned()),
                    show_project_in_tip: false,
                    view: view.clone(),
                })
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
            let options = Self::sidebar_view_options_button(
                &options_view,
                &options_key,
                group_by,
                sort_by,
                order,
                options_non_default,
                &theme,
            );
            h_flex()
                .id(projects_id.clone())
                .w_full()
                .h(px(tokens::SIDEBAR_SECTION_ROW_HEIGHT))
                .px(px(tokens::SPACE_3))
                .gap(px(tokens::SPACE_1_5))
                .items_center()
                .cursor_pointer()
                .text_ui()
                .text_color(theme.kit().text_muted)
                .on_click(move |_, _, cx| {
                    let _ = toggle_view
                        .update(cx, |this, cx| this.toggle_project_list_on_service(toggle_service.clone(), cx));
                })
                .child(div().min_w_0().truncate().child(projects_label.clone()))
                .child(
                    Icon::new(if collapsed { IconName::ChevronRight } else { IconName::ChevronDown })
                        .flex_none()
                        .size(px(tokens::ICON_SIZE_SMALL))
                        .text_color(theme.kit().text_muted),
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
                                    .text_color(theme.kit().text_muted),
                            )
                            .caption_tooltip(t("sidebar-add-project"))
                            .on_click(move |_, window, cx| {
                                let service = add_service.clone();
                                let _ = add_view.update(cx, |this, cx| {
                                    this.focus_service(service, window, cx);
                                    this.add_project(window, cx);
                                });
                            }),
                    ),
                )
                .child(options)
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
        project_name: Option<&str>,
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
        let regenerating = self.is_summary_title_generating(session);
        let phase = active.then_some(self.run_status.phase.as_ref()).flatten();
        let sort_by = self.ui_prefs.sidebar_sort_by;
        let theme = cx.theme().clone();
        let tip = session_detail_tooltip(session, &self.compacting, regenerating, phase, project_name, sort_by, &theme);
        let ts = session_sort_timestamp(session, sort_by);
        let rel_time = (ts > 0 && badge.is_none() && !regenerating).then(|| format_relative_short(ts));
        let menu_session = session.clone();
        let menu_view = view.clone();
        let click_view = view.clone();
        let click_service = service.clone();
        let click_id = id.clone();
        let title_el: AnyElement = if regenerating {
            div()
                .id(SharedString::from(format!("title-regen-shimmer-{service_key}-{}", session.id)))
                .test_support()
                .flex_1()
                .min_w_0()
                .child(
                    ShimmerText::new(session_label(session))
                        .id(SharedString::from(format!("title-shimmer-{service_key}-{}", session.id)))
                        .spread(0.55)
                        .highlight_color(theme.foreground)
                        .text_color(theme.kit().text_muted)
                        .truncate(),
                )
                .into_any_element()
        } else {
            div().flex_1().min_w_0().truncate().child(session_label(session)).into_any_element()
        };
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
            .rounded(px(tokens::CONTROL_RADIUS))
            .cursor_pointer()
            .text_sm()
            .when(active, |row| row.font_medium().bg(theme.sidebar_accent).text_color(theme.sidebar_accent_foreground))
            .hover(|row| row.bg(theme.sidebar_accent.opacity(0.8)).text_color(theme.sidebar_accent_foreground))
            .on_click(move |_, window, cx| {
                let _ = click_view.update(cx, |this, cx| {
                    this.open_session_on_service(click_service.clone(), click_id.clone(), window, cx);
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
                    .map(|slot| {
                        if let Some(badge) = badge {
                            slot.child(badge_indicator(badge, None, &theme))
                        } else if regenerating {
                            slot.child(
                                div()
                                    .id(SharedString::from(format!("title-regen-spinner-{service_key}-{}", session.id)))
                                    .test_support()
                                    .child(Spinner::new().xsmall().color(theme.kit().text_muted)),
                            )
                        } else if session.pinned_at.is_some() {
                            slot.child(
                                div()
                                    .id(SharedString::from(format!("session-pin-icon-{service_key}-{}", session.id)))
                                    .test_support()
                                    .child(
                                        Icon::new(gpui_kit::assets::IconName::Pin)
                                            .size(px(tokens::ICON_SIZE_SMALL))
                                            .text_color(theme.kit().text_faint),
                                    ),
                            )
                        } else {
                            slot
                        }
                    }),
            )
            .child(title_el)
            .when_some(rel_time, |row, rel| {
                row.child(
                    div()
                        .id(SharedString::from(format!("session-time-{service_key}-{}", session.id)))
                        .test_support()
                        .flex_none()
                        .text_caption()
                        .text_color(theme.kit().text_faint)
                        .font_features(tabular_numerals())
                        .child(rel),
                )
            })
            .tooltip(move |window, cx| super::tooltip::detail_tooltip(tip.clone(), window, cx))
            .context_menu(move |menu, _, _| {
                session_menu(menu, &menu_view, &menu_session, service.clone(), regenerating)
            })
    }

    fn toggle_time_bucket_on_service(&mut self, service: Option<String>, bucket_key: &str, cx: &mut Context<Self>) {
        #[cfg(feature = "gpui")]
        {
            let shown = super::live::service_key(&self.server);
            let key = service.clone().unwrap_or_default();
            if !key.is_empty() && key != shown {
                let view = self.service_views.entry(key).or_default();
                if !view.collapsed_time_buckets.remove(bucket_key) {
                    view.collapsed_time_buckets.insert(bucket_key.to_owned());
                }
                cx.notify();
                return;
            }
        }
        #[cfg(not(feature = "gpui"))]
        let _ = service;
        if !self.collapsed_time_buckets.remove(bucket_key) {
            self.collapsed_time_buckets.insert(bucket_key.to_owned());
        }
        cx.notify();
    }

    fn toggle_session_group_expanded_on_service(
        &mut self,
        service: Option<String>,
        group_key: &str,
        cx: &mut Context<Self>,
    ) {
        #[cfg(feature = "gpui")]
        {
            let shown = super::live::service_key(&self.server);
            let key = service.clone().unwrap_or_default();
            if !key.is_empty() && key != shown {
                let view = self.service_views.entry(key).or_default();
                if !view.expanded_session_groups.remove(group_key) {
                    view.expanded_session_groups.insert(group_key.to_owned());
                }
                cx.notify();
                return;
            }
        }
        #[cfg(not(feature = "gpui"))]
        let _ = service;
        if !self.expanded_session_groups.remove(group_key) {
            self.expanded_session_groups.insert(group_key.to_owned());
        }
        cx.notify();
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

    fn toggle_pinned_on_service(&mut self, service: Option<String>, cx: &mut Context<Self>) {
        #[cfg(feature = "gpui")]
        {
            let shown = super::live::service_key(&self.server);
            let key = service.clone().unwrap_or_default();
            if !key.is_empty() && key != shown {
                let view = self.service_views.entry(key).or_default();
                view.collapsed_pinned = !view.collapsed_pinned;
                cx.notify();
                return;
            }
        }
        #[cfg(not(feature = "gpui"))]
        let _ = service;
        self.collapsed_pinned = !self.collapsed_pinned;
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
        if cfg!(target_family = "wasm") || self.is_saved_remote_service() {
            self.open_remote_folder_picker(window, cx);
        } else {
            #[cfg(not(target_family = "wasm"))]
            {
                let _ = window;
                let picked = cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some(t("sidebar-add-project")),
                });
                cx.spawn_in(window, async move |this, cx| {
                    if let Ok(Ok(Some(paths))) = picked.await
                        && let Some(path) = paths.into_iter().next()
                    {
                        let path = path.display().to_string();
                        let _ = this.update_in(cx, |this, window, cx| this.send_add_project(path, window, cx));
                    }
                })
                .detach();
            }
        }
    }

    pub(super) fn send_add_project(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.cmd_tx.unbounded_send(UiCmd::AddProject(path)).is_err() {
            super::error_ui::push_error(t("settings-link-closed"), window, cx);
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
        let view = cx.entity().downgrade();
        let submit_view = view.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let input = input.clone();
            let tx = tx.clone();
            let id = id.clone();
            let view = view.clone();
            let submit_input = input.clone();
            let submit_tx = tx.clone();
            let submit_id = id.clone();
            let submit_view = submit_view.clone();
            titled_dialog(dialog, t("session-rename"), cx)
                .gap(px(tokens::DIALOG_SECTION_GAP))
                .child(crate::focus::blur_on_outside_press(&input, Input::new(&input)))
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
                                    let _ = submit_view.update(cx, |this, cx| {
                                        this.regenerating_titles.remove(&submit_id);
                                        this.set_server_title_generating(&submit_id, false);
                                        cx.notify();
                                    });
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
                    let _ = view.update(cx, |this, cx| {
                        this.regenerating_titles.remove(&id);
                        this.set_server_title_generating(&id, false);
                        cx.notify();
                    });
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
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let tx = tx.clone();
            let id = id.clone();
            let confirm_tx = tx.clone();
            let confirm_id = id.clone();
            alert
                .width(px(tokens::DIALOG_WIDTH))
                .px(px(tokens::DIALOG_PADDING_X))
                .py(px(tokens::DIALOG_PADDING_Y))
                .rounded(px(tokens::CARD_RADIUS))
                .bg(cx.theme().background)
                .gap(px(tokens::DIALOG_SECTION_GAP))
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
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let tx = tx.clone();
            let id = id.clone();
            let confirm_tx = tx.clone();
            let confirm_id = id.clone();
            alert
                .width(px(tokens::DIALOG_WIDTH))
                .px(px(tokens::DIALOG_PADDING_X))
                .py(px(tokens::DIALOG_PADDING_Y))
                .rounded(px(tokens::CARD_RADIUS))
                .bg(cx.theme().background)
                .gap(px(tokens::DIALOG_SECTION_GAP))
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
            if link_failed(&link) && !self.dismissed_link_alerts.contains(&key) {
                alerts.push(ServiceAlert {
                    service_id: service_id.clone(),
                    session: None,
                    dismiss: Some(ServiceAlertDismiss::Link(key.clone())),
                    label: label.clone().into(),
                    detail: t("server-alert-link-detail"),
                    text: t_args("server-alert-link", &[("service", label.as_str().into())]),
                    tone: ServiceAlertTone::Danger,
                });
            }
            let waiting: Vec<_> = sessions.iter().filter(|session| session.needs_attention()).collect();
            if let Some(session) = waiting.first() {
                alerts.push(ServiceAlert {
                    service_id: service_id.clone(),
                    session: Some(session.id.clone()),
                    dismiss: None,
                    label: label.clone().into(),
                    detail: t_args("server-alert-approval-detail", &[("count", (waiting.len() as u32).into())]),
                    text: t_args(
                        "server-alert-approval",
                        &[("service", label.as_str().into()), ("count", (waiting.len() as u32).into())],
                    ),
                    tone: ServiceAlertTone::Warning,
                });
            }
            let failed: Vec<_> = sessions
                .iter()
                .filter(|session| session.status == "error" && !self.ui_prefs.is_session_error_dismissed(&key, session))
                .cloned()
                .collect();
            if let Some(session) = failed.first() {
                let stamps = failed
                    .iter()
                    .map(|item| (item.id.as_str().to_owned(), super::ui_prefs::SessionErrorStamp::from_summary(item)))
                    .collect();
                alerts.push(ServiceAlert {
                    service_id,
                    session: Some(session.id.clone()),
                    dismiss: Some(ServiceAlertDismiss::SessionErrors { service_key: key.clone(), sessions: stamps }),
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
    pub(super) fn service_menu_rows(&self) -> Vec<ServiceMenuRow> {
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
        let (sessions, _projects, link) = self.cached_service_lists(key);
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
            running: sessions
                .iter()
                .filter(|session| session.status == "running" && !session.needs_attention())
                .count(),
            waiting: sessions.iter().filter(|session| session.needs_attention()).count(),
            connected: matches!(self.service_status.get(key), Some(super::connection::ServiceStatus::Connected)),
        }
    }

    #[cfg(feature = "gpui")]
    pub(super) fn current_service_row(&self) -> ServiceMenuRow {
        let id = self.server.id.clone().filter(|id| self.services.iter().any(|service| &service.id == id));
        let key = id.as_deref().unwrap_or(super::live::LOCAL_SERVICE);
        self.service_menu_row(id.clone(), key, self.service_label(key))
    }

    #[cfg(not(feature = "gpui"))]
    fn web_origin_row(&self, active: bool) -> ServiceMenuRow {
        let location = web_sys::window().map(|window| window.location());
        let hostname = location.as_ref().and_then(|location| location.hostname().ok()).unwrap_or_default();
        let endpoint = location.and_then(|location| location.origin().ok()).unwrap_or_default();
        let os_id = if active { &self.daemon_os_id } else { &self.web_local_os_id };
        let os = if active { &self.daemon_os } else { &self.web_local_os };
        let version =
            if active { self.daemon_version.clone().unwrap_or_default() } else { self.web_local_version.clone() };
        let label = match hostname.as_str() {
            "localhost" | "127.0.0.1" | "::1" | "[::1]" => super::app::local_service_name(os_id),
            "" => t("server-remote").to_string(),
            host if host.ends_with(".ts.net") => host.split('.').next().unwrap_or(host).to_owned(),
            _ => hostname,
        };
        let link = if active {
            self.link.clone()
        } else {
            match self.web_service_status.get("") {
                Some(super::connection::ServiceStatus::Failed(err)) => err.clone(),
                _ => String::new(),
            }
        };
        ServiceMenuRow {
            id: None,
            label,
            link: link.clone(),
            endpoint,
            version,
            os_id: os_id.clone(),
            os: os.clone(),
            running: if active {
                self.sessions.iter().filter(|session| session.status == "running").count()
            } else {
                0
            },
            waiting: if active {
                self.sessions.iter().filter(|session| session.status == "waiting_permission").count()
            } else {
                0
            },
            connected: if active {
                self.link.is_empty()
            } else {
                !matches!(self.web_service_status.get(""), Some(super::connection::ServiceStatus::Failed(_)))
            },
        }
    }

    #[cfg(not(feature = "gpui"))]
    pub(super) fn service_menu_rows(&self) -> Vec<ServiceMenuRow> {
        if !self.web_local_session {
            return vec![self.current_service_row()];
        }
        let mut rows = vec![self.web_origin_row(self.web_active_service.is_none())];
        for service in &self.web_services {
            let active = self.web_active_service.as_deref() == Some(service.id.as_str());
            let link = if active {
                self.link.clone()
            } else {
                match self.web_service_status.get(&service.id) {
                    Some(super::connection::ServiceStatus::Failed(err)) => err.clone(),
                    _ => String::new(),
                }
            };
            rows.push(ServiceMenuRow {
                id: Some(service.id.clone()),
                label: service.label(),
                link: link.clone(),
                endpoint: service.url.clone(),
                version: if active { self.daemon_version.clone().unwrap_or_default() } else { String::new() },
                os_id: if active { self.daemon_os_id.clone() } else { String::new() },
                os: if active { self.daemon_os.clone() } else { String::new() },
                running: if active {
                    self.sessions.iter().filter(|session| session.status == "running").count()
                } else {
                    0
                },
                waiting: if active {
                    self.sessions.iter().filter(|session| session.status == "waiting_permission").count()
                } else {
                    0
                },
                connected: if active {
                    self.link.is_empty()
                } else {
                    matches!(
                        self.web_service_status.get(&service.id),
                        Some(super::connection::ServiceStatus::Connected)
                    )
                },
            });
        }
        rows
    }

    #[cfg(not(feature = "gpui"))]
    pub(super) fn current_service_row(&self) -> ServiceMenuRow {
        if let Some(active_id) = &self.web_active_service
            && let Some(service) = self.web_services.iter().find(|s| &s.id == active_id)
        {
            return ServiceMenuRow {
                id: Some(service.id.clone()),
                label: service.label(),
                link: self.link.clone(),
                endpoint: service.url.clone(),
                version: self.daemon_version.clone().unwrap_or_default(),
                os_id: self.daemon_os_id.clone(),
                os: self.daemon_os.clone(),
                running: self.sessions.iter().filter(|session| session.status == "running").count(),
                waiting: self.sessions.iter().filter(|session| session.status == "waiting_permission").count(),
                connected: self.link.is_empty(),
            };
        }
        self.web_origin_row(true)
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
            let dismiss = alert.dismiss.clone();
            let main = h_flex()
                .id(("service-alert-open", index))
                .test_support()
                .flex_1()
                .min_w_0()
                .gap(px(tokens::SPACE_2))
                .items_center()
                .cursor_pointer()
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
                        .child(div().truncate().text_ui_small().text_color(theme.foreground).child(alert.label.clone()))
                        .child(div().truncate().text_caption().text_color(tone).child(alert.detail.clone())),
                )
                .when(dismiss.is_none(), |row| {
                    row.child(
                        Icon::new(IconName::ChevronRight)
                            .flex_none()
                            .size(px(tokens::ICON_SIZE_SMALL))
                            .text_color(theme.kit().text_muted),
                    )
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_service_alert(service_id.clone(), session.clone(), window, cx);
                }));
            card = card.child(
                h_flex()
                    .id(("service-alert", index))
                    .test_support()
                    .w_full()
                    .min_h(px(tokens::SIDEBAR_ROW_HEIGHT + tokens::SPACE_4))
                    .px(px(tokens::SPACE_2))
                    .py(px(tokens::SPACE_1))
                    .gap(px(tokens::SPACE_1))
                    .items_center()
                    .rounded(px(tokens::CONTROL_RADIUS))
                    .hover(|style| style.bg(theme.sidebar_accent.opacity(0.8)))
                    .child(main)
                    .when_some(dismiss, |row, dismiss| {
                        row.child(
                            Button::new(("service-alert-dismiss", index))
                                .xsmall()
                                .ghost()
                                .icon(IconName::Close)
                                .caption_tooltip(t("server-alert-dismiss"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.dismiss_service_alert(dismiss.clone(), window, cx);
                                })),
                        )
                    }),
            );
        }
        card.into_any_element()
    }

    #[cfg(feature = "gpui")]
    fn dismiss_service_alert(&mut self, dismiss: ServiceAlertDismiss, window: &mut Window, cx: &mut Context<Self>) {
        match dismiss {
            ServiceAlertDismiss::Link(key) => {
                self.dismissed_link_alerts.insert(key);
            }
            ServiceAlertDismiss::SessionErrors { service_key, sessions } => {
                let mut changed = false;
                for (session_id, stamp) in sessions {
                    changed |= self.ui_prefs.dismiss_session_error(&service_key, &session_id, stamp);
                }
                if changed {
                    self.save_ui_prefs(window, cx);
                }
            }
        }
        cx.notify();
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
    dismiss: Option<ServiceAlertDismiss>,
    label: SharedString,
    detail: SharedString,
    text: SharedString,
    tone: ServiceAlertTone,
}

#[cfg(feature = "gpui")]
#[derive(Clone)]
enum ServiceAlertDismiss {
    Link(String),
    SessionErrors { service_key: String, sessions: Vec<(String, super::ui_prefs::SessionErrorStamp)> },
}

#[cfg(feature = "gpui")]
#[derive(Clone, Copy)]
enum ServiceAlertTone {
    Warning,
    Danger,
}

#[derive(Clone)]
pub(super) struct ServiceMenuRow {
    pub(super) id: Option<String>,
    pub(super) label: String,
    pub(super) link: String,
    endpoint: String,
    version: String,
    pub(super) os_id: String,
    os: String,
    running: usize,
    waiting: usize,
    pub(super) connected: bool,
}

fn link_failed(link: &str) -> bool {
    !link.is_empty() && link != t("link-connecting").as_ref()
}

pub(super) fn service_card_dot(row: &ServiceMenuRow, kit: &tokens::KithTokens) -> Hsla {
    let connecting = row.link == t("link-connecting").as_ref();
    if link_failed(&row.link) {
        kit.status_unreachable
    } else if connecting || !row.connected {
        kit.status_unknown
    } else {
        kit.status_healthy
    }
}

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

fn service_endpoint_url(endpoint: &str) -> String {
    endpoint.trim_end_matches('/').to_owned()
}

pub(super) fn service_avatar(
    os_id: &str,
    dot: Hsla,
    theme: &Theme,
    border: Hsla,
    avatar_background: Hsla,
    (size, icon_size, dot_size): (f32, f32, f32),
) -> impl IntoElement {
    let kit = theme.kit();
    div()
        .relative()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .bg(avatar_background)
        .border_1()
        .border_color(kit.border_muted)
        .flex()
        .items_center()
        .justify_center()
        .child(super::os_icon::os_icon(os_id, icon_size, theme.foreground))
        .child(
            div()
                .absolute()
                .right(px(-1.))
                .bottom(px(-1.))
                .size(px(dot_size))
                .rounded_full()
                .border_1()
                .border_color(border)
                .bg(dot),
        )
}

fn service_card(
    id: impl Into<ElementId>,
    row: &ServiceMenuRow,
    theme: &Theme,
    border: Hsla,
    avatar_background: Hsla,
) -> impl IntoElement {
    use super::tooltip::{DetailLeading, DetailTooltip, DetailTooltipRow};

    let kit = theme.kit();
    let dot = service_card_dot(row, &kit);
    let mut rows = Vec::new();
    let endpoint = service_endpoint_url(&row.endpoint);
    if !endpoint.is_empty() {
        rows.push(DetailTooltipRow {
            leading: DetailLeading::Icon(gpui_kit::assets::IconName::Globe),
            text: endpoint.into(),
            tabular: false,
        });
    }
    if !row.os.is_empty() {
        rows.push(DetailTooltipRow {
            leading: DetailLeading::Icon(gpui_kit::assets::IconName::MonitorSmartphone),
            text: row.os.clone().into(),
            tabular: false,
        });
    }
    if !row.version.is_empty() {
        rows.push(DetailTooltipRow {
            leading: DetailLeading::Icon(gpui_kit::assets::IconName::Server),
            text: format!("kithd {}", row.version).into(),
            tabular: true,
        });
    }
    if !row.link.is_empty() {
        rows.push(DetailTooltipRow { leading: DetailLeading::Dot(dot), text: row.link.clone().into(), tabular: false });
    }
    let card_tip = DetailTooltip { title: None, rows };
    h_flex()
        .id(id)
        .w_full()
        .min_w_0()
        .items_center()
        .gap(px(tokens::SPACE_2))
        .when(!card_tip.rows.is_empty(), |card| {
            card.tooltip(move |window, cx| super::tooltip::detail_tooltip(card_tip.clone(), window, cx))
        })
        .child(service_avatar(
            &row.os_id,
            dot,
            theme,
            border,
            avatar_background,
            (tokens::SIDEBAR_SERVICE_AVATAR, tokens::SIDEBAR_SERVICE_ICON, tokens::SIDEBAR_SERVICE_STATUS),
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_ui_small()
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.foreground)
                .child(row.label.clone()),
        )
}

fn sidebar_view_menu(
    menu: PopupMenu,
    view: &WeakEntity<AppView>,
    group_by: SidebarGroupBy,
    sort_by: SidebarSortBy,
    order: SidebarSortOrder,
) -> PopupMenu {
    let set_group = |menu: PopupMenu, next: SidebarGroupBy, label: &'static str| {
        let view = view.clone();
        menu.item(PopupMenuItem::new(t(label)).checked(group_by == next).on_click(move |_, window, cx| {
            let _ = view.update(cx, |this, cx| {
                this.ui_prefs.sidebar_group_by = next;
                this.save_ui_prefs(window, cx);
                cx.notify();
            });
        }))
    };
    let set_sort = |menu: PopupMenu, next: SidebarSortBy, default_order: SidebarSortOrder, label: &'static str| {
        let view = view.clone();
        menu.item(PopupMenuItem::new(t(label)).checked(sort_by == next).on_click(move |_, window, cx| {
            let _ = view.update(cx, |this, cx| {
                if this.ui_prefs.sidebar_sort_by != next {
                    this.ui_prefs.sidebar_sort_by = next;
                    this.ui_prefs.sidebar_sort_order = default_order;
                    this.save_ui_prefs(window, cx);
                    cx.notify();
                }
            });
        }))
    };
    let set_order = |menu: PopupMenu, next: SidebarSortOrder, label: &'static str| {
        let view = view.clone();
        menu.item(PopupMenuItem::new(t(label)).checked(order == next).on_click(move |_, window, cx| {
            let _ = view.update(cx, |this, cx| {
                this.ui_prefs.sidebar_sort_order = next;
                this.save_ui_prefs(window, cx);
                cx.notify();
            });
        }))
    };

    let menu = menu.label(t("sidebar-group-by"));
    let menu = set_group(menu, SidebarGroupBy::Project, "sidebar-group-project");
    let menu = set_group(menu, SidebarGroupBy::Time, "sidebar-group-time");
    let menu = set_group(menu, SidebarGroupBy::None, "sidebar-group-none");
    let menu = menu.separator().label(t("sidebar-sort-by"));
    let menu = set_sort(menu, SidebarSortBy::Updated, SidebarSortOrder::Desc, "sidebar-sort-updated");
    let menu = set_sort(menu, SidebarSortBy::Created, SidebarSortOrder::Desc, "sidebar-sort-created");
    let menu = set_sort(menu, SidebarSortBy::Name, SidebarSortOrder::Asc, "sidebar-sort-name");
    let menu = menu.separator().label(t("sidebar-sort-order"));
    if sort_by == SidebarSortBy::Name {
        let menu = set_order(menu, SidebarSortOrder::Asc, "sidebar-order-az");
        set_order(menu, SidebarSortOrder::Desc, "sidebar-order-za")
    } else {
        let menu = set_order(menu, SidebarSortOrder::Desc, "sidebar-order-newest");
        set_order(menu, SidebarSortOrder::Asc, "sidebar-order-oldest")
    }
}

fn project_menu(menu: PopupMenu, view: &WeakEntity<AppView>, project: &Project, service: Option<String>) -> PopupMenu {
    let new_view = view.clone();
    let new_project = project.clone();
    let new_service = service.clone();
    let pin_view = view.clone();
    let pin_id = project.id.clone();
    let pin_service = service.clone();
    let pinned = project.pinned_at.is_some();
    let menu = menu
        .item(PopupMenuItem::new(t("sidebar-new-session")).on_click(move |_, window, cx| {
            let project = new_project.clone();
            let service = new_service.clone();
            let _ = new_view.update(cx, |this, cx| {
                this.focus_service(service, window, cx);
                this.new_session_for_project(Some(project), cx);
            });
        }))
        .item(PopupMenuItem::new(t(if pinned { "project-unpin" } else { "project-pin" })).on_click(
            move |_, window, cx| {
                let _ = pin_view.update(cx, |this, cx| {
                    this.focus_service(pin_service.clone(), window, cx);
                    if this.cmd_tx.unbounded_send(UiCmd::PinProject { id: pin_id.clone(), pinned: !pinned }).is_err() {
                        super::error_ui::push_error(t("settings-link-closed"), window, cx);
                        cx.notify();
                    }
                });
            },
        ));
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
            this.focus_service(service, window, cx);
            this.open_settings_at(SettingsTab::Projects, Some(project_id), window, cx);
        });
    }))
    .separator()
    .item(PopupMenuItem::new(t("project-delete")).danger().on_click(move |_, window, cx| {
        let project = project.clone();
        let service = service.clone();
        let _ = view.update(cx, |this, cx| {
            this.focus_service(service, window, cx);
            this.confirm_delete_project(project, window, cx);
        });
    }))
}

fn session_menu(
    menu: PopupMenu,
    view: &WeakEntity<AppView>,
    session: &SessionSummary,
    service: Option<String>,
    regenerating: bool,
) -> PopupMenu {
    let rename_view = view.clone();
    let rename_session = session.clone();
    let rename_service = service.clone();
    let delete_view = view.clone();
    let delete_session = session.clone();
    let delete_service = service.clone();
    let id = session.id.clone();
    let archived = session.archived_at.is_some();
    let pinned = session.pinned_at.is_some();
    let action = |label, command: UiCmd| {
        let view = view.clone();
        let service = service.clone();
        PopupMenuItem::new(t(label)).on_click(move |_, window, cx| {
            let _ = view.update(cx, |this, cx| {
                this.focus_service(service.clone(), window, cx);
                if this.cmd_tx.unbounded_send(command.clone()).is_err() {
                    super::error_ui::push_error(t("settings-link-closed"), window, cx);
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
                this.focus_service(service.clone(), window, cx);
                this.show_session_details(&session, request.clone(), window, cx);
            });
        })
    };
    menu.when(!archived, |menu| {
        menu.item(action(
            if pinned { "session-unpin" } else { "session-pin" },
            UiCmd::PinSession { id: id.clone(), pinned: !pinned },
        ))
    })
    .item(PopupMenuItem::new(t("session-rename")).on_click(move |_, window, cx| {
        let _ = rename_view.update(cx, |this, cx| {
            this.focus_service(rename_service.clone(), window, cx);
            this.rename_session_dialog(rename_session.clone(), window, cx);
        });
    }))
    .item({
        let regen_view = view.clone();
        let regen_service = service.clone();
        let regen_id = id.clone();
        PopupMenuItem::new(t("session-regenerate-title")).disabled(regenerating).on_click(move |_, window, cx| {
            let _ = regen_view.update(cx, |this, cx| {
                this.focus_service(regen_service.clone(), window, cx);
                if this.cmd_tx.unbounded_send(UiCmd::RegenerateSessionTitle(regen_id.clone())).is_err() {
                    super::error_ui::push_error(t("settings-link-closed"), window, cx);
                    cx.notify();
                } else {
                    this.begin_title_regeneration(&regen_id, cx);
                }
            });
        })
    })
    .item({
        let compact_view = view.clone();
        let compact_service = service.clone();
        let compact_id = id.clone();
        PopupMenuItem::new(t("session-compact")).on_click(move |_, window, cx| {
            let _ = compact_view.update(cx, |this, cx| {
                this.focus_service(compact_service.clone(), window, cx);
                if this.cmd_tx.unbounded_send(UiCmd::CompactSession(compact_id.clone())).is_err() {
                    super::error_ui::push_error(t("settings-link-closed"), window, cx);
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
            this.focus_service(delete_service.clone(), window, cx);
            this.confirm_delete_session(delete_session.clone(), window, cx);
        });
    }))
}

fn service_menu_card(row: &ServiceMenuRow, id: String) -> PopupMenuItem {
    let accessibility = service_card_label(row);
    let row = row.clone();
    PopupMenuItem::element(move |_, cx| {
        let theme = cx.theme().clone();
        h_flex()
            .w_full()
            .items_center()
            .gap(px(tokens::SPACE_2))
            .py(px(tokens::SPACE_1_5))
            .child(service_card(id.clone(), &row, &theme, theme.popover, theme.kit().layer_01))
            .when(row.running > 0, |item| item.child(badge_indicator(SessionBadge::Running, Some(row.running), &theme)))
            .when(row.waiting > 0, |item| {
                item.child(badge_indicator(SessionBadge::WaitingApproval, Some(row.waiting), &theme))
            })
    })
    .accessibility_label(accessibility)
}

#[cfg(not(feature = "gpui"))]
fn web_server_menu(
    menu: PopupMenu,
    view: &WeakEntity<AppView>,
    rows: &[ServiceMenuRow],
    current_id: Option<&str>,
    is_local_session: bool,
) -> PopupMenu {
    let mut menu = menu.min_w(px(320.));
    if is_local_session {
        for row in rows {
            let service_view = view.clone();
            let target = row.id.clone();
            let checked = match &row.id {
                Some(id) => current_id == Some(id.as_str()),
                None => current_id.is_none(),
            };
            let card_id =
                row.id.as_ref().map_or_else(|| "svc-menu-card-local".to_owned(), |id| format!("svc-menu-card-{id}"));
            menu = menu.item(service_menu_card(row, card_id).checked(checked).on_click(move |_, window, cx| {
                let target = target.clone();
                let _ = service_view.update(cx, |this, cx| this.switch_server(target, window, cx));
            }));
        }
        let manage_view = view.clone();
        menu = menu.separator().item(PopupMenuItem::new(t("server-manage")).on_click(move |_, window, cx| {
            let _ = manage_view.update(cx, |this, cx| {
                this.open_settings_at(super::settings_config::SettingsTab::Connection, None, window, cx)
            });
        }));
    } else if let Some(row) = rows.first() {
        menu = menu.item(service_menu_card(row, "svc-menu-card-current".into()).checked(true)).separator();
    }
    let logout_view = view.clone();
    menu.item(PopupMenuItem::new(t("settings-logout")).on_click(move |_, _, cx| {
        let _ = logout_view.update(cx, |this, cx| {
            if this.cmd_tx.unbounded_send(UiCmd::Logout).is_err() {
                this.link = t("settings-link-closed").to_string();
                cx.notify();
            }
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
        let card_id =
            row.id.as_ref().map_or_else(|| "svc-menu-card-local".to_owned(), |id| format!("svc-menu-card-{id}"));
        menu = menu.item(service_menu_card(row, card_id).checked(checked).on_click(move |_, window, cx| {
            let target = target.clone();
            let _ = service_view.update(cx, |this, cx| this.switch_server(target, window, cx));
        }));
    }
    let web_view = view.clone();
    menu = menu.separator().item(PopupMenuItem::new(t("remote-open-web")).on_click(move |_, _, cx| {
        let _ = web_view.update(cx, |this, _| {
            let _ = this.cmd_tx.unbounded_send(UiCmd::OpenWeb);
        });
    }));
    let manage_view = view.clone();
    menu.item(PopupMenuItem::new(t("server-manage")).on_click(move |_, window, cx| {
        let _ = manage_view.update(cx, |this, cx| this.open_settings_at(SettingsTab::Connection, None, window, cx));
    }))
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::{AppView, WeakEntity, service_card_dot};
    use crate::i18n::{t, t_args};
    use crate::live::UiCmd;
    use crate::theme::KithTheme as _;
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::component::ActiveTheme as _;
    use gpui_kit::{AppContext as _, SharedString, TestAppContext};
    use kith_client::SessionSummary;
    use kith_protocol::ids::{ProjectId, SessionId};
    use kith_protocol::model::Project;

    #[test]
    fn only_visible_sessions_add_a_project_gap() {
        use crate::theme::tokens::*;
        let mut section =
            super::SidebarSection { header: None, custom_header: None, sessions: None, sessions_collapsed: false };
        assert_eq!(section.gap_after(), SIDEBAR_SESSION_GAP);
        section.sessions = Some(super::SessionRows {
            rows: Vec::new(),
            service: None,
            service_key: String::new(),
            group_key: None,
            show_project_in_tip: false,
            view: WeakEntity::new_invalid(),
        });
        assert_eq!(section.gap_after(), SIDEBAR_PROJECT_GAP);
    }

    #[test]
    fn compacting_session_shows_running_badge() {
        let session = SessionSummary {
            id: SessionId::new("b"),
            project_id: None,
            title: None,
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
        let mut compacting = std::collections::HashSet::new();
        compacting.insert(session.id.clone());
        assert_eq!(super::session_badge(&session, &compacting), Some(super::SessionBadge::Running));
        assert_eq!(super::session_badge(&session, &std::collections::HashSet::new()), None);
        assert_eq!(super::session_hover_tip(&session, &compacting, false, None), t("run-compacting"));
        assert_eq!(
            super::session_hover_tip(&session, &std::collections::HashSet::new(), true, None),
            t("session-regenerating-title")
        );
        assert_eq!(
            super::session_hover_tip(&session, &std::collections::HashSet::new(), false, None),
            t("session-untitled")
        );
        let mut running = session.clone();
        running.status = "running".into();
        running.title = Some("Long session title".into());
        assert_eq!(
            super::session_hover_tip(&running, &std::collections::HashSet::new(), false, None),
            t("run-working")
        );
        assert_eq!(
            super::session_hover_tip(
                &running,
                &std::collections::HashSet::new(),
                false,
                Some(&crate::run_status::Phase::Tool("read".into()))
            ),
            t_args("run-tool", &[("tool", kith_i18n::FluentValue::from("read"))])
        );
    }

    #[test]
    fn sidebar_spacing_hierarchy_is_ordered() {
        use crate::theme::tokens::*;
        const {
            assert!(SIDEBAR_SESSION_GAP < SIDEBAR_SESSIONS_GAP);
            assert!(SIDEBAR_SESSIONS_GAP < SIDEBAR_PROJECT_GAP);
            assert!(SIDEBAR_GROUP_HEADER_HEIGHT < SIDEBAR_ROW_HEIGHT);
        }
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
            pinned_at: None,
            created_at: 0,
            last_used_at: 0,
        };
        cx.update(|window, cx| {
            app.update(cx, |view, cx| {
                view.projects.push(project.clone());
                view.sessions.push(SessionSummary {
                    id: SessionId::new("session-a"),
                    project_id: Some(project.id.clone()),
                    title: None,
                    title_generating: false,
                    archived_at: None,
                    pinned_at: None,
                    cwd: Some(project.root_path.clone()),
                    model: None,
                    permission_mode: Default::default(),
                    status: "idle".into(),
                    pending_attention: false,
                    last_event_seq: 0,
                    created_at: 0,
                    updated_at: 0,
                });
                view.current = Some(SessionId::new("session-a"));
                view.new_session(cx);
                assert!(view.current.is_none());
                assert_eq!(view.draft_project.as_ref(), Some(&project));
                view.send_text("with project".into(), window, cx);
            });
        });
        let drained: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
        assert!(drained.iter().any(|cmd| matches!(cmd, UiCmd::BrowseWorkspace(_))));
        assert!(drained.iter().any(|cmd| matches!(
            cmd,
            UiCmd::StartSession { project: Some(started), .. } if started == &project
        )));
        cx.update(|window, cx| {
            app.update(cx, |view, cx| {
                view.new_session(cx);
                assert!(view.draft_project.is_none());
                view.send_text("no project".into(), window, cx);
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
                while commands.try_recv().is_ok() {}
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
            pinned_at: None,
            created_at: 0,
            last_used_at: 0,
        };
        let make = |id: &str, pid: Option<&str>| SessionSummary {
            id: SessionId::new(id),
            project_id: pid.map(ProjectId::new),
            title: Some(id.into()),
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

    #[cfg(feature = "gpui")]
    #[gpui::test]
    fn empty_connected_service_shows_healthy_status_dot(cx: &mut TestAppContext) {
        use crate::live::UiUpdate;
        cx.update(gpui_kit::init);
        let (tx, _commands) = unbounded();
        let (_updates, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();

        cx.update(|window, cx| {
            let kit = cx.theme().kit();
            app.update(cx, |view, cx| {
                // Before the first Link update, the local service is still connecting (unknown/gray).
                let row = view.service_menu_rows().into_iter().next().unwrap();
                assert!(!row.connected);
                assert_eq!(service_card_dot(&row, &kit), kit.status_unknown);

                // Once connected, an empty service (no sessions, no projects) must show healthy (green).
                view.apply_update(
                    0,
                    UiUpdate::FromService(crate::live::LOCAL_SERVICE.into(), Box::new(UiUpdate::Link(String::new()))),
                    window,
                    cx,
                );
                let row = view.service_menu_rows().into_iter().next().unwrap();
                assert!(row.connected);
                assert_eq!(service_card_dot(&row, &kit), kit.status_healthy);

                // A failed title regeneration must not mark the connected service offline.
                view.apply_update(
                    0,
                    UiUpdate::TitleRegenerated {
                        session: SessionId::new("s-title"),
                        result: Err("could not generate a session title".into()),
                    },
                    window,
                    cx,
                );
                let row = view.service_menu_rows().into_iter().next().unwrap();
                assert!(row.connected);
                assert!(view.link.is_empty());
                assert_eq!(service_card_dot(&row, &kit), kit.status_healthy);

                // Connection errors switch the dot to unreachable (red).
                view.apply_update(
                    0,
                    UiUpdate::FromService(
                        crate::live::LOCAL_SERVICE.into(),
                        Box::new(UiUpdate::Link("connection refused".into())),
                    ),
                    window,
                    cx,
                );
                let row = view.service_menu_rows().into_iter().next().unwrap();
                assert!(!row.connected);
                assert_eq!(service_card_dot(&row, &kit), kit.status_unreachable);
            });
        });
    }

    #[cfg(feature = "gpui")]
    #[gpui::test]
    fn disconnected_service_alert_can_be_dismissed_for_current_run(cx: &mut TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;

        cx.update(gpui_kit::init);
        let (tx, _commands) = unbounded();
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
                view.services = vec![crate::connection::SavedService::for_test("s1", "Work PC", "https://work.test")];
                view.service_views.insert(
                    "s1".into(),
                    crate::connection::ServiceView { link: "connection refused".into(), ..Default::default() },
                );
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("service-alerts").is_some());
            assert!(window.try_find(("service-alert-dismiss", 0usize)).is_some());
            window.click(("service-alert-dismiss", 0usize), cx);
            window.render_frame(cx);
            assert!(window.try_find("service-alerts").is_none());
            assert!(app.read(cx).server.id.is_none());
        });
    }

    #[cfg(feature = "gpui")]
    #[gpui::test]
    fn session_error_alert_can_be_dismissed_viewed_and_reappears_on_newer_error(cx: &mut TestAppContext) {
        use crate::live::UiUpdate;
        use gpui_kit::test::TestWindowExt as _;

        let errored = |seq: u64, updated_at: i64| SessionSummary {
            id: SessionId::new("err-1"),
            project_id: None,
            title: Some("Broken run".into()),
            title_generating: false,
            archived_at: None,
            pinned_at: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "error".into(),
            pending_attention: false,
            last_event_seq: seq,
            created_at: 0,
            updated_at,
        };

        cx.update(gpui_kit::init);
        let (tx, _commands) = unbounded();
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
                view.services = vec![
                    crate::connection::SavedService::for_test("s1", "fedora", "https://fedora.test")
                        .with_token("test-token"),
                ];
                view.apply_update(
                    0,
                    UiUpdate::FromService("s1".into(), Box::new(UiUpdate::Sessions(vec![errored(5, 1000)]))),
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            assert!(window.try_find("service-alerts").is_some());
            assert!(window.try_find(("service-alert-dismiss", 0usize)).is_some());

            // Dismissing hides the alert without leaving the local service and persists across identical updates.
            window.click(("service-alert-dismiss", 0usize), cx);
            window.render_frame(cx);
            assert!(window.try_find("service-alerts").is_none());
            assert!(app.read(cx).server.id.is_none());

            app.update(cx, |view, cx| {
                view.apply_update(
                    0,
                    UiUpdate::FromService("s1".into(), Box::new(UiUpdate::Sessions(vec![errored(5, 1000)]))),
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            assert!(window.try_find("service-alerts").is_none());

            // A newer error event on the same session brings the alert back.
            app.update(cx, |view, cx| {
                view.apply_update(
                    0,
                    UiUpdate::FromService("s1".into(), Box::new(UiUpdate::Sessions(vec![errored(8, 2000)]))),
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            assert!(window.try_find("service-alerts").is_some());

            // Opening the errored session acknowledges it so switching back does not re-show the alert.
            window.click(("service-alert-open", 0usize), cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).server.id.as_deref(), Some("s1"));
            assert_eq!(app.read(cx).current.as_ref().map(SessionId::as_str), Some("err-1"));

            app.update(cx, |view, cx| view.switch_server(None, window, cx));
            window.render_frame(cx);
            assert!(window.try_find("service-alerts").is_none());

            // Once the session recovers, the stored acknowledgement is pruned.
            app.update(cx, |view, cx| {
                let mut idle = errored(9, 2500);
                idle.status = "idle".into();
                view.apply_update(
                    0,
                    UiUpdate::FromService("s1".into(), Box::new(UiUpdate::Sessions(vec![idle]))),
                    window,
                    cx,
                );
            });
            assert!(!app.read(cx).ui_prefs.dismissed_session_errors.contains_key("s1"));
        });
    }

    #[gpui::test]
    fn regenerating_title_shows_spinner_and_shimmer_until_finished(cx: &mut TestAppContext) {
        use crate::live::UiUpdate;
        use gpui_kit::component::WindowExt as _;
        use gpui_kit::test::TestWindowExt as _;

        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
        });
        let (tx, _commands) = unbounded();
        let (_updates, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let session = SessionSummary {
            id: SessionId::new("s-regen"),
            project_id: None,
            title: Some("Original title".into()),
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

        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.sessions = vec![session.clone()];
                view.current = Some(session.id.clone());
                view.begin_title_regeneration(&session.id, cx);
                assert_eq!(super::session_badge(&session, &view.compacting), None);
            });
            window.render_frame(cx);
            let service_key = crate::live::service_key(&app.read(cx).server);
            let row_spinner: SharedString = format!("title-regen-spinner-{service_key}-s-regen").into();
            let row_shimmer: SharedString = format!("title-regen-shimmer-{service_key}-s-regen").into();
            assert!(window.try_find(row_spinner.clone()).is_some());
            assert!(window.try_find(row_shimmer.clone()).is_some());
            assert!(window.try_find("header-title-spinner").is_some());

            app.update(cx, |view, cx| {
                view.apply_update(
                    0,
                    UiUpdate::TitleRegenerated { session: session.id.clone(), result: Ok(()) },
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            assert!(window.try_find(row_spinner.clone()).is_none());
            assert!(window.try_find(row_shimmer.clone()).is_none());
            assert!(window.try_find("header-title-spinner").is_none());

            app.update(cx, |view, cx| {
                view.begin_title_regeneration(&session.id, cx);
                view.apply_update(
                    0,
                    UiUpdate::TitleRegenerated { session: session.id.clone(), result: Err("title failed".into()) },
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            assert!(window.try_find(row_spinner).is_none());
            assert!(window.try_find(row_shimmer).is_none());
            assert!(window.try_find("header-title-spinner").is_none());
            assert_eq!(window.notifications(cx).len(), 1);
        });
    }

    #[gpui::test]
    fn first_message_title_generation_shows_shimmer_until_finished(cx: &mut TestAppContext) {
        use crate::live::UiUpdate;
        use gpui_kit::test::TestWindowExt as _;
        use kith_client::SessionSnapshot;
        use kith_protocol::event::{AgentEvent, EventEnvelope};

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
        });
        let (tx, _commands) = unbounded();
        let (_updates, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let id = SessionId::new("s-auto-title");
        let summary = SessionSummary {
            id: id.clone(),
            project_id: None,
            title: Some("Fix parser bug".into()),
            title_generating: false,
            archived_at: None,
            pinned_at: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "running".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        };
        let snapshot = SessionSnapshot {
            id: id.clone(),
            project_id: None,
            title: Some("Fix parser bug".into()),
            title_generating: true,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "running".into(),
            leaf_entry_id: None,
            last_event_seq: 1,
            generation: None,
            messages: Vec::new(),
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: Vec::new(),
            todo_items: None,
            entries: Vec::new(),
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: Vec::new(),
            pending_questions: Vec::new(),
            pending_memory_proposals: Vec::new(),
            resolved_prompts: Vec::new(),
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };

        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.sessions = vec![summary];
                view.current = Some(id.clone());
                view.apply_update(0, UiUpdate::Snapshot(Box::new(snapshot)), window, cx);
            });
            window.render_frame(cx);
            let service_key = crate::live::service_key(&app.read(cx).server);
            let row_spinner: SharedString = format!("title-regen-spinner-{service_key}-s-auto-title").into();
            let row_shimmer: SharedString = format!("title-regen-shimmer-{service_key}-s-auto-title").into();
            // Running badge keeps the leading sidebar slot while the title shimmers.
            assert!(window.try_find(row_spinner).is_none());
            assert!(window.try_find(row_shimmer.clone()).is_some());
            assert!(window.try_find("header-title-spinner").is_some());
            assert!(window.try_find("header-title-shimmer").is_some());

            app.update(cx, |view, cx| {
                view.apply_update(
                    0,
                    UiUpdate::Event(EventEnvelope {
                        session_id: id.clone(),
                        seq: 2,
                        ts: 2,
                        event: AgentEvent::SessionTitleUpdated { title: "Parser bug fix".into() },
                    }),
                    window,
                    cx,
                );
                view.apply_update(
                    0,
                    UiUpdate::Event(EventEnvelope {
                        session_id: id.clone(),
                        seq: 3,
                        ts: 3,
                        event: AgentEvent::SessionTitleGenerating { generating: false },
                    }),
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            assert!(window.try_find(row_shimmer).is_none());
            assert!(window.try_find("header-title-spinner").is_none());
            assert!(window.try_find("header-title-shimmer").is_none());
            assert_eq!(
                app.read(cx).sessions.iter().find(|s| s.id == id).and_then(|s| s.title.as_deref()),
                Some("Parser bug fix")
            );
        });
    }

    #[test]
    fn sort_and_group_sessions_and_projects_respect_order() {
        use super::{group_sessions_by_time, sort_projects, sort_sessions};
        use crate::time_fmt::TimeBucket;
        use crate::ui_prefs::{SidebarSortBy, SidebarSortOrder};
        use time::{Date, Month, OffsetDateTime, Time, UtcOffset};

        let offset = UtcOffset::from_hms(8, 0, 0).unwrap();
        let ts = |y, m, d, h, min| {
            let dt = OffsetDateTime::new_in_offset(
                Date::from_calendar_date(y, m, d).unwrap(),
                Time::from_hms(h, min, 0).unwrap(),
                offset,
            );
            (dt.unix_timestamp_nanos() / 1_000_000) as i64
        };
        let now = ts(2026, Month::December, 25, 19, 30);
        let mk = |id: &str, pid: Option<&str>, title: &str, created: i64, updated: i64| SessionSummary {
            id: SessionId::new(id),
            project_id: pid.map(ProjectId::new),
            title: Some(title.into()),
            title_generating: false,
            archived_at: None,
            pinned_at: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: created,
            updated_at: updated,
        };
        let s1 =
            mk("s1", Some("p1"), "Bravo", ts(2026, Month::December, 25, 10, 0), ts(2026, Month::December, 25, 18, 0));
        let s2 =
            mk("s2", Some("p2"), "alpha", ts(2026, Month::December, 24, 10, 0), ts(2026, Month::December, 24, 18, 0));
        let s3 =
            mk("s3", Some("p1"), "Charlie", ts(2026, Month::December, 20, 10, 0), ts(2026, Month::December, 20, 18, 0));
        let mut sessions = vec![s1.clone(), s2.clone(), s3.clone()];

        sort_sessions(&mut sessions, SidebarSortBy::Updated, SidebarSortOrder::Desc);
        assert_eq!(sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["s1", "s2", "s3"]);
        sort_sessions(&mut sessions, SidebarSortBy::Updated, SidebarSortOrder::Asc);
        assert_eq!(sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["s3", "s2", "s1"]);
        sort_sessions(&mut sessions, SidebarSortBy::Created, SidebarSortOrder::Desc);
        assert_eq!(sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["s1", "s2", "s3"]);
        sort_sessions(&mut sessions, SidebarSortBy::Name, SidebarSortOrder::Asc);
        assert_eq!(sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["s2", "s1", "s3"]);
        sort_sessions(&mut sessions, SidebarSortBy::Name, SidebarSortOrder::Desc);
        assert_eq!(sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["s3", "s1", "s2"]);

        let mut projects = vec![
            Project {
                id: ProjectId::new("p1"),
                root_path: "/p1".into(),
                name: "Beta".into(),
                sandbox: None,
                memory_enabled: true,
                use_global_memory: None,
                pinned_at: None,
                created_at: 100,
                last_used_at: 100,
            },
            Project {
                id: ProjectId::new("p2"),
                root_path: "/p2".into(),
                name: "alpha".into(),
                sandbox: None,
                memory_enabled: true,
                use_global_memory: None,
                pinned_at: None,
                created_at: 200,
                last_used_at: 500,
            },
        ];
        // p1 has a newer session (s1) than p2's last_used_at/session, so Updated Desc puts p1 first.
        sort_projects(&mut projects, &sessions, SidebarSortBy::Updated, SidebarSortOrder::Desc);
        assert_eq!(projects.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec!["p1", "p2"]);
        sort_projects(&mut projects, &sessions, SidebarSortBy::Created, SidebarSortOrder::Desc);
        assert_eq!(projects.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec!["p2", "p1"]);
        sort_projects(&mut projects, &sessions, SidebarSortBy::Name, SidebarSortOrder::Asc);
        assert_eq!(projects.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec!["p2", "p1"]);

        let grouped_desc = group_sessions_by_time(
            vec![s1.clone(), s2.clone(), s3.clone()],
            SidebarSortBy::Updated,
            SidebarSortOrder::Desc,
            now,
            offset,
        );
        assert_eq!(
            grouped_desc.iter().map(|(b, _)| *b).collect::<Vec<_>>(),
            vec![TimeBucket::Today, TimeBucket::Yesterday, TimeBucket::Last7Days]
        );
        let grouped_asc =
            group_sessions_by_time(vec![s1, s2, s3], SidebarSortBy::Updated, SidebarSortOrder::Asc, now, offset);
        assert_eq!(
            grouped_asc.iter().map(|(b, _)| *b).collect::<Vec<_>>(),
            vec![TimeBucket::Last7Days, TimeBucket::Yesterday, TimeBucket::Today]
        );
    }

    #[gpui::test]
    fn sidebar_caps_project_sessions_shows_relative_time_and_switches_grouping(cx: &mut TestAppContext) {
        use crate::ui_prefs::SidebarGroupBy;
        use gpui_kit::test::TestWindowExt as _;

        cx.update(gpui_kit::init);
        let (tx, _cmd_rx) = unbounded();
        let (_update_tx, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let pid = ProjectId::new("p-cap");
        let now = crate::time_fmt::now_ms();
        let sessions: Vec<SessionSummary> = (0..8)
            .map(|i| SessionSummary {
                id: SessionId::new(format!("s-{i}")),
                project_id: Some(pid.clone()),
                title: Some(format!("Session {i}")),
                title_generating: false,
                archived_at: None,
                pinned_at: None,
                cwd: None,
                model: None,
                permission_mode: Default::default(),
                status: "idle".into(),
                pending_attention: false,
                last_event_seq: 0,
                created_at: now - (i + 1) * 60_000,
                updated_at: now - (i + 1) * 60_000,
            })
            .collect();
        let project = Project {
            id: pid.clone(),
            root_path: "/repo".into(),
            name: "repo".into(),
            sandbox: None,
            memory_enabled: true,
            use_global_memory: None,
            pinned_at: None,
            created_at: 1,
            last_used_at: now,
        };

        cx.update(|window, cx| {
            window.activate_window();
            let service_key = crate::live::service_key(&app.read(cx).server);
            let show_more_id: SharedString = format!("sidebar-show-more-{service_key}-project:{pid}").into();
            app.update(cx, |view, cx| {
                view.projects = vec![project];
                view.sessions = sessions;
                cx.notify();
            });
            window.render_frame(cx);
            let options_id: SharedString = if service_key.is_empty() {
                "sidebar-view-options".into()
            } else {
                format!("sidebar-view-options-{service_key}").into()
            };
            assert!(window.try_find(options_id).is_some());
            assert!(window.try_find(SharedString::from(format!("session-time-{service_key}-s-0"))).is_some());
            assert!(window.try_find(SharedString::from(format!("session-time-{service_key}-s-5"))).is_some());
            assert!(window.try_find(SharedString::from(format!("session-time-{service_key}-s-6"))).is_none());
            assert!(window.try_find(show_more_id.clone()).is_some());

            // Expand shows all 8 sessions.
            window.click(show_more_id.clone(), cx);
            window.render_frame(cx);
            assert!(window.try_find(SharedString::from(format!("session-time-{service_key}-s-7"))).is_some());
            // Clicking again collapses back to 6.
            window.click(show_more_id.clone(), cx);
            window.render_frame(cx);
            assert!(window.try_find(SharedString::from(format!("session-time-{service_key}-s-6"))).is_none());

            // Group by Time renders time-bucket header; None renders flat list without show-more.
            app.update(cx, |view, cx| {
                view.ui_prefs.sidebar_group_by = SidebarGroupBy::Time;
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find(SharedString::from(format!("time-bucket-{service_key}-today"))).is_some());
            assert!(!app.read(cx).ui_prefs.sidebar_view_is_default());

            app.update(cx, |view, cx| {
                view.ui_prefs.sidebar_group_by = SidebarGroupBy::None;
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find(SharedString::from(format!("time-bucket-{service_key}-today"))).is_none());
            assert!(window.try_find(SharedString::from(format!("session-time-{service_key}-s-7"))).is_some());
        });
    }

    #[gpui::test]
    fn rename_dialog_heading_blurs_input_and_keeps_escape_close(cx: &mut TestAppContext) {
        use gpui_kit::component::WindowExt as _;
        use gpui_kit::test::TestWindowExt as _;

        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (_update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let session = SessionSummary {
            id: SessionId::new("s-rename"),
            project_id: None,
            title: Some("Original".into()),
            title_generating: false,
            archived_at: None,
            pinned_at: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 1,
            updated_at: 1,
        };
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| view.rename_session_dialog(session, window, cx));
            window.render_frame(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(window.has_active_dialog(cx));
            assert!(window.has_focused_input(cx));
            window.click("dialog-heading", cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(!window.has_focused_input(cx));
            let focused = window.focused(cx);
            assert!(focused.is_some() && focused == gpui_kit::base::active_focus_trap(window, cx));
            assert!(window.has_active_dialog(cx));
            window.press("escape", cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
        });
    }

    #[test]
    fn sort_pinned_sessions_and_projects_order_by_pinned_at_desc() {
        use super::{sort_pinned_sessions, sort_projects};
        use crate::ui_prefs::{SidebarSortBy, SidebarSortOrder};

        let mk_session = |id: &str, pinned_at: Option<i64>, updated_at: i64| SessionSummary {
            id: SessionId::new(id),
            project_id: None,
            title: Some(id.into()),
            title_generating: false,
            archived_at: None,
            pinned_at,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 1,
            updated_at,
        };
        let mut pinned =
            vec![mk_session("a", Some(100), 999), mk_session("b", Some(300), 100), mk_session("c", Some(200), 500)];
        sort_pinned_sessions(&mut pinned);
        assert_eq!(pinned.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["b", "c", "a"]);

        let mk_project = |id: &str, name: &str, pinned_at: Option<i64>, last_used_at: i64| Project {
            id: ProjectId::new(id),
            root_path: format!("/{id}"),
            name: name.into(),
            sandbox: None,
            memory_enabled: true,
            use_global_memory: None,
            pinned_at,
            created_at: 1,
            last_used_at,
        };
        let mut projects = vec![
            mk_project("u1", "Zulu", None, 1000),
            mk_project("p1", "Beta", Some(100), 10),
            mk_project("u2", "Alpha", None, 200),
            mk_project("p2", "Omega", Some(300), 5),
        ];
        // Pinned projects always stay first by pinned_at DESC; unpinned follow the selected sort.
        sort_projects(&mut projects, &[], SidebarSortBy::Name, SidebarSortOrder::Asc);
        assert_eq!(projects.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec!["p2", "p1", "u2", "u1"]);
    }

    #[gpui::test]
    fn sidebar_pinned_section_deduplicates_collapses_and_reveals(cx: &mut TestAppContext) {
        use crate::ui_prefs::SidebarGroupBy;
        use gpui_kit::test::TestWindowExt as _;

        cx.update(gpui_kit::init);
        let (tx, _cmd_rx) = unbounded();
        let (_update_tx, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let pid = ProjectId::new("p-pin");
        let now = crate::time_fmt::now_ms();
        let project = Project {
            id: pid.clone(),
            root_path: "/pin".into(),
            name: "pin-proj".into(),
            sandbox: None,
            memory_enabled: true,
            use_global_memory: None,
            pinned_at: Some(now),
            created_at: 1,
            last_used_at: now,
        };
        let mk = |id: &str, project_id: Option<ProjectId>, pinned_at: Option<i64>| SessionSummary {
            id: SessionId::new(id),
            project_id,
            title: Some(id.into()),
            title_generating: false,
            archived_at: None,
            pinned_at,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: now,
            updated_at: now,
        };

        cx.update(|window, cx| {
            window.activate_window();
            let service_key = crate::live::service_key(&app.read(cx).server);
            let pinned_header: SharedString = format!("pinned-{service_key}").into();
            let pinned_row: SharedString = format!("session-pin-icon-{service_key}-s-pin").into();
            let project_pin_icon: SharedString = format!("project-pin-icon-{service_key}-{pid}").into();

            // Hidden when no session is pinned.
            app.update(cx, |view, cx| {
                view.projects = vec![project];
                view.sessions = vec![mk("s-unpin", Some(pid.clone()), None)];
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find(pinned_header.clone()).is_none());
            assert!(window.try_find(project_pin_icon.clone()).is_some());

            // Appears when a session is pinned, and collapses on click.
            app.update(cx, |view, cx| {
                view.sessions = vec![mk("s-pin", Some(pid.clone()), Some(now)), mk("s-unpin", Some(pid.clone()), None)];
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find(pinned_header.clone()).is_some());
            assert!(window.try_find(pinned_row.clone()).is_some());

            window.click(pinned_header.clone(), cx);
            window.render_frame(cx);
            assert!(app.read(cx).collapsed_pinned);
            assert!(window.try_find(pinned_row.clone()).is_none());

            // reveal_session_in_sidebar expands the collapsed pinned section.
            app.update(cx, |view, cx| {
                view.reveal_session_in_sidebar(&SessionId::new("s-pin"));
                cx.notify();
            });
            window.render_frame(cx);
            assert!(!app.read(cx).collapsed_pinned);
            assert!(window.try_find(pinned_row.clone()).is_some());

            // Still rendered above Time and None groupings.
            app.update(cx, |view, cx| {
                view.ui_prefs.sidebar_group_by = SidebarGroupBy::Time;
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find(pinned_header.clone()).is_some());
            assert!(window.try_find(pinned_row.clone()).is_some());

            app.update(cx, |view, cx| {
                view.ui_prefs.sidebar_group_by = SidebarGroupBy::None;
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find(pinned_header).is_some());
            assert!(window.try_find(pinned_row).is_some());
        });
    }
}
