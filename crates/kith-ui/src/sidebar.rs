use super::app::AppView;
use super::i18n::t;
use super::live::{UiCmd, session_label};
use super::settings_config::SettingsTab;
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogButtonProps;
use gpui_kit::component::input::{Input, InputState};
#[cfg(feature = "gpui")]
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::sidebar::{Sidebar, SidebarFooter, SidebarGroup, SidebarHeader, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::tag::Tag;
#[cfg(feature = "web")]
use gpui_kit::component::v_flex;
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, WindowExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_client::SessionSummary;
use kith_protocol::ids::{ProjectId, SessionId};
use kith_protocol::model::Project;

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
    sessions.iter().filter(|session| &session.project_id == project).fold((0, 0), |(run, wait), session| {
        match session_badge(session) {
            Some(SessionBadge::Running) => (run + 1, wait),
            Some(SessionBadge::WaitingApproval) => (run, wait + 1),
            None => (run, wait),
        }
    })
}

fn badge_tag(badge: SessionBadge, count: Option<usize>) -> Tag {
    let label = match badge {
        SessionBadge::Running => t("sidebar-status-running"),
        SessionBadge::WaitingApproval => t("sidebar-status-waiting"),
    };
    let text = match count {
        Some(n) => format!("{label} {n}"),
        None => label.to_string(),
    };
    let tag = match badge {
        SessionBadge::Running => Tag::info(),
        SessionBadge::WaitingApproval => Tag::warning(),
    };
    tag.xsmall().child(text)
}

impl AppView {
    pub(super) fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let view = cx.entity().downgrade();
        let mut menu = SidebarMenu::new();
        for (project_ix, project) in self.projects.iter().enumerate() {
            let collapsed = self.collapsed_projects.contains(&project.id);
            let (running, waiting) = project_badges(&self.sessions, &project.id);
            let toggle_id = project.id.clone();
            let suffix_project = project.clone();
            let menu_project = project.clone();
            let suffix_view = view.clone();
            let menu_view = view.clone();
            menu = menu.child(
                SidebarMenuItem::new(project.name.clone())
                    .id(SharedString::from(format!("project-{}", project.id)))
                    .icon(if collapsed { IconName::ChevronRight } else { IconName::ChevronDown })
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_project(&toggle_id, cx)))
                    .suffix(move |_, _| {
                        let new_project = suffix_project.clone();
                        let settings_project = suffix_project.id.clone();
                        let new_view = suffix_view.clone();
                        let settings_view = suffix_view.clone();
                        h_flex()
                            .gap_1()
                            .items_center()
                            .when(collapsed && running > 0, |row| {
                                row.child(badge_tag(SessionBadge::Running, Some(running)))
                            })
                            .when(collapsed && waiting > 0, |row| {
                                row.child(badge_tag(SessionBadge::WaitingApproval, Some(waiting)))
                            })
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
                                Button::new(("project-settings", project_ix))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Settings)
                                    .tooltip(t("sidebar-project-settings"))
                                    .on_click(move |_, window, cx| {
                                        cx.stop_propagation();
                                        let project = settings_project.clone();
                                        let _ = settings_view.update(cx, |this, cx| {
                                            this.open_settings_at(SettingsTab::Projects, Some(project), window, cx)
                                        });
                                    }),
                            )
                    })
                    .context_menu(move |menu, _, _| project_menu(menu, &menu_view, &menu_project)),
            );
            if collapsed {
                continue;
            }
            for session in self.sessions.iter().filter(|session| session.project_id == project.id) {
                menu = menu.child(self.session_item(session, &view, cx));
            }
        }
        let orphans: Vec<SessionSummary> = self
            .sessions
            .iter()
            .filter(|session| !self.projects.iter().any(|p| p.id == session.project_id))
            .cloned()
            .collect();
        let mut groups = vec![SidebarGroup::new(t("sidebar-projects")).child(menu)];
        if !orphans.is_empty() {
            let mut unlisted = SidebarMenu::new();
            for session in &orphans {
                unlisted = unlisted.child(self.session_item(session, &view, cx));
            }
            groups.push(SidebarGroup::new(t("sidebar-sessions")).child(unlisted));
        }

        let kit = theme.kit();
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
                .h(px(tokens::SIDEBAR_ROW_HEIGHT))
                .justify_start()
                .px(px(tokens::SPACE_1))
                .rounded(px(tokens::RADIUS_MD))
                .tooltip(if self.link.is_empty() { t("app-connected") } else { self.link.clone().into() })
                .child(
                    h_flex()
                        .min_w_0()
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
            .h(px(tokens::SIDEBAR_ROW_HEIGHT))
            .px(px(tokens::SPACE_1))
            .gap(px(tokens::SPACE_2))
            .items_center()
            .child(div().flex_none().size(px(tokens::SIDEBAR_STATUS_DOT)).rounded_full().bg(dot))
            .child(div().min_w_0().truncate().text_ui().child(server_name))
            .into_any_element();

        Sidebar::new("sidebar")
            .border_r_0()
            .w_full()
            .header(
                SidebarHeader::new().child(
                    h_flex()
                        .w_full()
                        .gap(px(tokens::SPACE_2))
                        .items_center()
                        .child(div().flex_1().text_ui_medium().child(t("app-name")))
                        .child(
                            Button::new("add-project")
                                .ghost()
                                .h(px(tokens::SIDEBAR_ROW_HEIGHT))
                                .w(px(tokens::SIDEBAR_ROW_HEIGHT))
                                .icon(IconName::FolderOpen)
                                .tooltip(t("sidebar-add-project"))
                                .on_click(cx.listener(|this, _, window, cx| this.add_project(window, cx))),
                        )
                        .child(
                            Button::new("new-session")
                                .ghost()
                                .h(px(tokens::SIDEBAR_ROW_HEIGHT))
                                .w(px(tokens::SIDEBAR_ROW_HEIGHT))
                                .icon(IconName::Plus)
                                .tooltip(t("sidebar-new-session"))
                                .on_click(cx.listener(|this, _, _, cx| this.new_session(cx))),
                        ),
                ),
            )
            .children(groups)
            .footer(
                SidebarFooter::new().child(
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
        let menu_session = session.clone();
        let menu_view = view.clone();
        SidebarMenuItem::new(session_label(session))
            .id(SharedString::from(format!("session-{}", session.id)))
            .pl(px(tokens::SIDEBAR_SESSION_INDENT))
            .active(active)
            .on_click(cx.listener(move |this, _, _, cx| this.open_session(id.clone(), cx)))
            .suffix(move |_, _| {
                h_flex()
                    .gap(px(tokens::SPACE_1))
                    .items_center()
                    .when_some(badge, |row, badge| row.child(badge_tag(badge, None)))
            })
            .context_menu(move |menu, _, _| session_menu(menu, &menu_view, &menu_session))
    }

    fn toggle_project(&mut self, project: &ProjectId, cx: &mut Context<Self>) {
        if !self.collapsed_projects.remove(project) {
            self.collapsed_projects.insert(project.clone());
        }
        cx.notify();
    }

    /// Desktop picks a folder with the system dialog; the browser types a path on the kithd machine.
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
            let view = cx.entity().downgrade();
            window.open_dialog(cx, move |dialog, _, _| {
                let input = input.clone();
                let view = view.clone();
                dialog
                    .title(t("sidebar-add-project"))
                    .child(
                        v_flex()
                            .gap_2()
                            .child(div().text_ui().child(t("sidebar-add-project-hint")))
                            .child(Input::new(&input)),
                    )
                    .button_props(DialogButtonProps::default().ok_text(t("sidebar-add-project")).show_cancel(true))
                    .on_ok(move |_, _, cx| {
                        let path = input.read(cx).value().trim().to_string();
                        if path.is_empty() {
                            return false;
                        }
                        let _ = view.update(cx, |this, cx| this.send_add_project(path, cx));
                        true
                    })
            });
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
        let tx = self.cmd_tx.clone();
        let id = session.id;
        window.open_dialog(cx, move |dialog, _, _| {
            let input = input.clone();
            let tx = tx.clone();
            let id = id.clone();
            dialog
                .title(t("session-rename"))
                .child(Input::new(&input))
                .button_props(DialogButtonProps::default().ok_text(t("session-rename")).show_cancel(true))
                .on_ok(move |_, _, cx| {
                    let title = input.read(cx).value().trim().to_string();
                    if title.is_empty() {
                        return false;
                    }
                    let _ = tx.unbounded_send(UiCmd::RenameSession { id: id.clone(), title });
                    true
                })
        });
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
                .title(t("session-delete-title"))
                .description(format!("{label}\n{}", t("session-delete-hint")))
                .confirm()
                .ok_text(t("session-delete"))
                .cancel_text(t("session-checkpoint-cancel"))
                .on_ok(move |_, _, _| {
                    let _ = tx.unbounded_send(UiCmd::DeleteSession(id.clone()));
                    true
                })
        });
    }

    pub(super) fn link_is_error(&self) -> bool {
        !self.link.is_empty() && self.link != t("link-connecting").as_ref()
    }
}

fn project_menu(menu: PopupMenu, view: &WeakEntity<AppView>, project: &Project) -> PopupMenu {
    let new_view = view.clone();
    let new_project = project.clone();
    let settings_view = view.clone();
    let settings_project = project.id.clone();
    menu.item(PopupMenuItem::new(t("sidebar-new-session")).on_click(move |_, _, cx| {
        let project = new_project.clone();
        let _ = new_view.update(cx, |this, cx| this.new_session_for_project(Some(project), cx));
    }))
    .item(PopupMenuItem::new(t("sidebar-project-settings")).on_click(move |_, window, cx| {
        let project = settings_project.clone();
        let _ = settings_view
            .update(cx, |this, cx| this.open_settings_at(SettingsTab::Projects, Some(project), window, cx));
    }))
}

fn session_menu(menu: PopupMenu, view: &WeakEntity<AppView>, session: &SessionSummary) -> PopupMenu {
    let rename_view = view.clone();
    let rename_session = session.clone();
    let archive_view = view.clone();
    let archive_id: SessionId = session.id.clone();
    let archived = session.archived_at.is_some();
    let delete_view = view.clone();
    let delete_session = session.clone();
    let actions_view = view.clone();
    let actions_session = session.id.clone();
    menu.item(PopupMenuItem::new(t("session-rename")).on_click(move |_, window, cx| {
        let session = rename_session.clone();
        let _ = rename_view.update(cx, |this, cx| this.rename_session_dialog(session, window, cx));
    }))
    .item(PopupMenuItem::new(t(if archived { "session-unarchive" } else { "session-archive" })).on_click(
        move |_, _, cx| {
            let id = archive_id.clone();
            let _ = archive_view.update(cx, |this, _| {
                let _ = this.cmd_tx.unbounded_send(UiCmd::ArchiveSession { id, archived: !archived });
            });
        },
    ))
    .item(PopupMenuItem::new(t("session-actions")).on_click(move |_, window, cx| {
        let id = actions_session.clone();
        let _ = actions_view.update(cx, |this, cx| {
            this.open_session(id, cx);
            this.show_session_actions(window, cx);
        });
    }))
    .separator()
    .item(PopupMenuItem::new(t("session-delete")).danger().on_click(move |_, window, cx| {
        let session = delete_session.clone();
        let _ = delete_view.update(cx, |this, cx| this.confirm_delete_session(session, window, cx));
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
    use gpui_kit::{AppContext as _, TestAppContext};
    use kith_client::SessionSummary;
    use kith_protocol::ids::{ProjectId, SessionId};
    use kith_protocol::model::Project;

    #[gpui::test]
    fn new_session_uses_selected_project_and_current_session_project(cx: &mut TestAppContext) {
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
            default_work_mode: Default::default(),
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
                    project_id: project.id.clone(),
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
            });
        });
        assert!(matches!(commands.try_recv(), Ok(UiCmd::NewSession { project: Some(p), .. }) if p == project));
        cx.update(|_, cx| app.update(cx, |view, cx| view.new_session_for_project(Some(project.clone()), cx)));
        assert!(matches!(commands.try_recv(), Ok(UiCmd::NewSession { project: Some(p), .. }) if p == project));
    }
}
