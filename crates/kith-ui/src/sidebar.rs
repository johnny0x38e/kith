use super::app::AppView;
use super::i18n::t;
use super::live::session_label;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::sidebar::{Sidebar, SidebarFooter, SidebarGroup, SidebarHeader, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::*;

impl AppView {
    pub(super) fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let mut groups = Vec::new();
        for project in &self.projects {
            let selected = project.clone();
            let mut menu =
                SidebarMenu::new().child(SidebarMenuItem::new(t("sidebar-new-session")).on_click(
                    cx.listener(move |this, _, _, cx| this.new_session_for_project(Some(selected.clone()), cx)),
                ));
            for session in self.sessions.iter().filter(|session| session.project_id == project.id) {
                let id = session.id.clone();
                let active = self.current.as_ref() == Some(&session.id);
                menu = menu.child(
                    SidebarMenuItem::new(session_label(session))
                        .active(active)
                        .on_click(cx.listener(move |this, _, _, cx| this.open_session(id.clone(), cx))),
                );
            }
            groups.push(SidebarGroup::new(project.name.clone()).child(menu));
        }
        let mut unlisted = SidebarMenu::new();
        let mut has_unlisted = false;
        for session in self.sessions.iter().filter(|session| !self.projects.iter().any(|p| p.id == session.project_id))
        {
            has_unlisted = true;
            let id = session.id.clone();
            let active = self.current.as_ref() == Some(&session.id);
            unlisted = unlisted.child(
                SidebarMenuItem::new(session_label(session))
                    .active(active)
                    .on_click(cx.listener(move |this, _, _, cx| this.open_session(id.clone(), cx))),
            );
        }
        if has_unlisted {
            groups.push(SidebarGroup::new(t("sidebar-sessions")).child(unlisted));
        }

        let status = if self.link.is_empty() { t("app-connected") } else { self.link.clone().into() };
        let status_color = if self.link_is_error() { theme.danger } else { theme.muted_foreground };

        Sidebar::new("sidebar")
            .border_r_0()
            .w_full()
            .header(
                SidebarHeader::new().child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .items_center()
                        .child(div().flex_1().text_base().font_semibold().child(t("app-name")))
                        .child(
                            Button::new("new-session")
                                .ghost()
                                .small()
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
                        .gap_2()
                        .items_center()
                        .child(Avatar::new().name("Johnny").small())
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(div().text_sm().child("Johnny"))
                                .child(div().text_xs().text_color(status_color).child(status)),
                        )
                        .child(
                            Button::new("project-settings")
                                .ghost()
                                .small()
                                .icon(IconName::FolderClosed)
                                .tooltip(t("sidebar-project-settings"))
                                .on_click(cx.listener(|this, _, window, cx| this.show_project_settings(window, cx))),
                        )
                        .child(
                            Button::new("settings")
                                .ghost()
                                .small()
                                .icon(IconName::Settings)
                                .tooltip(t("sidebar-settings"))
                                .on_click(cx.listener(|this, _, window, cx| this.show_settings(window, cx))),
                        ),
                ),
            )
    }

    pub(super) fn link_is_error(&self) -> bool {
        !self.link.is_empty() && self.link != t("link-connecting").as_ref()
    }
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
        cx.update(|cx| gpui_kit::init(cx));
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
