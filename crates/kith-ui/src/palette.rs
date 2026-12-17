use super::app::AppView;
use super::i18n::t;
use super::session_actions::session_label;
use crate::theme::tokens;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::*;
use std::rc::Rc;

actions!(kith, [OpenPalette, ToggleDrawer]);

pub(super) const SHORTCUT: &str = if cfg!(target_os = "macos") { "cmd-k" } else { "ctrl-k" };
pub(super) const DRAWER_SHORTCUT: &str = if cfg!(target_os = "macos") { "cmd-shift-b" } else { "ctrl-shift-b" };

struct RegisteredCommand {
    label: &'static str,
    run: fn(&mut AppView, &mut Window, &mut Context<AppView>),
}

const COMMANDS: &[RegisteredCommand] = &[
    RegisteredCommand { label: "sidebar-new-session", run: |view, _, cx| view.new_session(cx) },
    RegisteredCommand { label: "sidebar-settings", run: AppView::show_settings },
    RegisteredCommand { label: "palette-show-files", run: |view, _, cx| view.show_files(cx) },
    RegisteredCommand { label: "palette-toggle-theme", run: AppView::toggle_theme },
    RegisteredCommand { label: "palette-toggle-sidebar", run: |view, _, cx| view.toggle_sidebar(cx) },
    RegisteredCommand { label: "palette-toggle-drawer", run: |view, _, cx| view.toggle_drawer(cx) },
    RegisteredCommand {
        label: "palette-toggle-work-mode",
        run: |view, window, cx| {
            use kith_client::WorkMode;
            let next = if view.workspace == WorkMode::Coding { WorkMode::Office } else { WorkMode::Coding };
            view.switch_workspace(next, window, cx)
        },
    },
];

impl AppView {
    pub(super) fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }

        let (items, ids): (Vec<_>, Vec<_>) = self
            .sessions
            .iter()
            .map(|session| {
                let id = session.id.clone();
                let item = CommandItem::new()
                    .label(session_label(session))
                    .keywords([id.as_str().to_owned()])
                    .checked(self.current.as_ref() == Some(&id));
                (item, id)
            })
            .unzip();
        let ids = Rc::new(ids);
        let slash_commands = Rc::new(self.extensions.commands.clone());
        let slash_group = (!slash_commands.is_empty()).then(|| {
            CommandGroup::new().label(t("palette-slash-commands")).items(slash_commands.iter().map(|cmd| {
                let label = if cmd.description.is_empty() {
                    format!("/{}", cmd.name)
                } else {
                    format!("/{} · {}", cmd.name, cmd.description)
                };
                CommandItem::new().label(label)
            }))
        });
        let sessions = CommandGroup::new().label(t("sidebar-sessions")).items(items);
        let commands = CommandGroup::new()
            .label(t("palette-commands"))
            .items(COMMANDS.iter().map(|cmd| CommandItem::new().label(t(cmd.label))));
        let state = cx.new(|cx| CommandState::new(window, cx));
        let focus = state.focus_handle(cx);
        let view = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let ids = ids.clone();
            let slash_commands = slash_commands.clone();
            let view = view.clone();
            let mut command = Command::new(&state)
                .placeholder(t("palette-search"))
                .aria_label(t("toolbar-search"))
                .group(commands.clone())
                .group(sessions.clone());
            if let Some(group) = &slash_group {
                command = command.group(group.clone());
            }
            let command = command.empty(|_, _, _| div().p(px(tokens::SPACE_3)).child(t("palette-empty"))).on_confirm(
                move |path, window, cx| {
                    let _ = view.update(cx, |view, cx| {
                        if !view.transcript.pending.is_empty() {
                            return;
                        }
                        window.close_dialog(cx);
                        match path.section {
                            0 => {
                                if let Some(command) = COMMANDS.get(path.row) {
                                    (command.run)(view, window, cx);
                                }
                            }
                            1 => {
                                if let Some(id) = ids.get(path.row) {
                                    view.open_session(id.clone(), cx);
                                }
                            }
                            2 => {
                                if let Some(cmd) = slash_commands.get(path.row) {
                                    if cmd.accepts_arguments {
                                        view.prefill_composer(format!("/{} ", cmd.name), window, cx);
                                    } else {
                                        view.send_text(format!("/{}", cmd.name), cx);
                                    }
                                }
                            }
                            _ => {}
                        }
                    });
                },
            );
            dialog
                .w(px(tokens::PALETTE_WIDTH))
                .rounded(px(tokens::DIALOG_RADIUS))
                .title(t("toolbar-search"))
                .child(command)
        });
        focus.focus(window, cx);
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::{AppView, OpenPalette, SHORTCUT, t};
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::{AppContext as _, Focusable as _, KeyBinding, TestAppContext};
    use kith_client::SessionSummary;
    use kith_protocol::ids::{ProjectId, SessionId};

    #[gpui::test]
    fn keyboard_search_executes_commands_and_opens_the_selected_session(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.bind_keys([KeyBinding::new(SHORTCUT, OpenPalette, None)]);
        });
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
            app.update(cx, |view, cx| {
                for id in ["one", "two"] {
                    view.sessions.push(SessionSummary {
                        id: SessionId::new(id),
                        project_id: Some(ProjectId::new("project")),
                        title: Some("Review".into()),
                        archived_at: None,
                        cwd: None,
                        model: None,
                        permission_mode: Default::default(),
                        work_mode: Default::default(),
                        status: "idle".into(),
                        last_event_seq: 0,
                        created_at: 0,
                        updated_at: 0,
                    });
                }
                view.composer.focus_handle(cx).focus(window, cx);
                cx.notify();
            });
        });
        cx.run_until_parked();
        cx.simulate_keystrokes(SHORTCUT);
        cx.update(|w, cx| assert!(w.has_active_dialog(cx)));
        cx.simulate_input("no-such-command-or-session");
        cx.simulate_keystrokes("enter escape");
        cx.update(|window, cx| assert!(window.has_active_dialog(cx)));
        cx.simulate_input(t("palette-toggle-sidebar").as_ref());
        cx.simulate_keystrokes("enter");
        cx.update(|_, cx| assert!(!app.read(cx).sidebar_open));
        cx.simulate_keystrokes(SHORTCUT);
        cx.simulate_input("TWO");
        cx.simulate_keystrokes("enter");
        assert!(
            matches!(commands.try_recv(), Ok(super::super::live::UiCmd::Open { id, .. }) if id == SessionId::new("two"))
        );
    }
}
