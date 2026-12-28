use super::app::AppView;
use super::empty::empty_state_compact;
use super::i18n::t;
use super::session_actions::session_label;
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, WindowExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_client::SessionSummary;
use kith_protocol::extensions::SlashCommandSummary;
use kith_protocol::ids::SessionId;
use std::collections::HashMap;
use std::rc::Rc;

actions!(kith, [OpenPalette, ToggleDrawer, SwitchPaletteTab]);

pub(super) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", SwitchPaletteTab, Some("KithPalette > Input")),
        KeyBinding::new("shift-tab", SwitchPaletteTab, Some("KithPalette > Input")),
    ]);
}

pub(super) const SHORTCUT: &str = if cfg!(target_os = "macos") { "cmd-k" } else { "ctrl-k" };
pub(super) const DRAWER_SHORTCUT: &str = if cfg!(target_os = "macos") { "cmd-shift-b" } else { "ctrl-shift-b" };
const DRAWER_SHORTCUT_LABEL: &str = if cfg!(target_os = "macos") { "⌘⇧B" } else { "Ctrl+Shift+B" };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaletteTab {
    Sessions,
    Commands,
}

impl PaletteTab {
    fn toggled(self) -> Self {
        match self {
            Self::Sessions => Self::Commands,
            Self::Commands => Self::Sessions,
        }
    }
}

struct RegisteredCommand {
    label: &'static str,
    icon: gpui_kit::assets::IconName,
    shortcut: Option<&'static str>,
    run: fn(&mut AppView, &mut Window, &mut Context<AppView>),
}

const COMMANDS: &[RegisteredCommand] = &[
    RegisteredCommand {
        label: "sidebar-new-session",
        icon: gpui_kit::assets::IconName::Plus,
        shortcut: None,
        run: |view, _, cx| view.new_session(cx),
    },
    RegisteredCommand {
        label: "artifacts-title",
        icon: gpui_kit::assets::IconName::Inbox,
        shortcut: None,
        run: AppView::open_artifacts,
    },
    RegisteredCommand {
        label: "sidebar-settings",
        icon: gpui_kit::assets::IconName::Settings,
        shortcut: None,
        run: AppView::show_settings,
    },
    RegisteredCommand {
        label: "palette-show-files",
        icon: gpui_kit::assets::IconName::FolderTree,
        shortcut: None,
        run: |view, _, cx| view.show_files(cx),
    },
    RegisteredCommand {
        label: "palette-toggle-theme",
        icon: gpui_kit::assets::IconName::SunMoon,
        shortcut: None,
        run: AppView::toggle_theme,
    },
    RegisteredCommand {
        label: "palette-toggle-sidebar",
        icon: gpui_kit::assets::IconName::PanelLeft,
        shortcut: None,
        run: |view, _, cx| view.toggle_sidebar(cx),
    },
    RegisteredCommand {
        label: "palette-toggle-drawer",
        icon: gpui_kit::assets::IconName::PanelRight,
        shortcut: Some(DRAWER_SHORTCUT_LABEL),
        run: |view, _, cx| view.toggle_drawer(cx),
    },
];

fn tab_label(label: SharedString, count: usize) -> SharedString {
    if count > 0 { format!("{label} · {count}").into() } else { label }
}

fn keycap(text: &'static str, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let kit = theme.kit();
    div()
        .px(px(tokens::SPACE_1_5))
        .py(px(1.))
        .rounded(px(tokens::BADGE_RADIUS))
        .bg(kit.layer_02)
        .border_1()
        .border_color(kit.border_muted)
        .text_caption()
        .text_color(theme.kit().text_muted)
        .child(text)
}

struct PaletteView {
    app: WeakEntity<AppView>,
    state: Entity<CommandState>,
    tab: PaletteTab,
    session_items: Vec<CommandItem>,
    session_ids: Rc<Vec<(Option<String>, SessionId)>>,
    command_items: Vec<CommandItem>,
    slash_commands: Rc<Vec<SlashCommandSummary>>,
    slash_group: Option<CommandGroup>,
}

impl PaletteView {
    fn set_tab(&mut self, next: PaletteTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab == next {
            return;
        }
        self.tab = next;
        self.state.update(cx, |s, cx| s.set_selected_index(None, window, cx));
        self.state.focus_handle(cx).focus(window, cx);
        cx.notify();
    }
}

impl Render for PaletteView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active_tab = self.tab;
        let session_count = self.session_items.len();
        let command_count = COMMANDS.len() + self.slash_commands.len();
        let placeholder = match active_tab {
            PaletteTab::Sessions => t("palette-search-sessions"),
            PaletteTab::Commands => t("palette-search-commands"),
        };
        let this_header = cx.weak_entity();
        let this_query = cx.weak_entity();
        let app = self.app.clone();
        let ids = self.session_ids.clone();
        let slash_commands = self.slash_commands.clone();

        let mut command = Command::new(&self.state)
            .bordered(false)
            .bg(transparent_black())
            .large()
            .placeholder(placeholder)
            .aria_label(t("toolbar-search"))
            .header(move |_, _, cx| {
                let theme = cx.theme();
                let kit = theme.kit();
                let sessions_selected = active_tab == PaletteTab::Sessions;
                let commands_selected = active_tab == PaletteTab::Commands;
                let weak_s = this_header.clone();
                let weak_c = this_header.clone();
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .px(px(tokens::SPACE_3))
                    .pt(px(tokens::SPACE_2))
                    .pb(px(tokens::SPACE_4))
                    .border_b_1()
                    .border_color(kit.border_muted)
                    .child(
                        h_flex()
                            .p(px(tokens::SETTINGS_SEGMENT_INSET))
                            .gap(px(tokens::SPACE_0_5))
                            .rounded(px(tokens::CONTROL_RADIUS))
                            .bg(kit.layer_02)
                            .child(
                                h_flex()
                                    .id("palette-tab-sessions")
                                    .test_support()
                                    .h(px(tokens::COMPOSER_TRAY_TAB_HEIGHT))
                                    .px(px(tokens::SPACE_2 + tokens::SPACE_0_5))
                                    .items_center()
                                    .rounded(px(tokens::CONTROL_RADIUS - tokens::SETTINGS_SEGMENT_INSET))
                                    .cursor_pointer()
                                    .text_ui_small()
                                    .when(sessions_selected, |el| {
                                        el.bg(kit.composer_fill)
                                            .shadow_xs()
                                            .text_color(theme.foreground)
                                            .font_weight(FontWeight::MEDIUM)
                                    })
                                    .when(!sessions_selected, |el| {
                                        el.text_color(theme.kit().text_muted).hover(|s| s.text_color(theme.foreground))
                                    })
                                    .on_click(move |_, window, cx| {
                                        let _ = weak_s
                                            .update(cx, |this, cx| this.set_tab(PaletteTab::Sessions, window, cx));
                                    })
                                    .child(tab_label(t("sidebar-sessions"), session_count)),
                            )
                            .child(
                                h_flex()
                                    .id("palette-tab-commands")
                                    .test_support()
                                    .h(px(tokens::COMPOSER_TRAY_TAB_HEIGHT))
                                    .px(px(tokens::SPACE_2 + tokens::SPACE_0_5))
                                    .items_center()
                                    .rounded(px(tokens::CONTROL_RADIUS - tokens::SETTINGS_SEGMENT_INSET))
                                    .cursor_pointer()
                                    .text_ui_small()
                                    .when(commands_selected, |el| {
                                        el.bg(kit.composer_fill)
                                            .shadow_xs()
                                            .text_color(theme.foreground)
                                            .font_weight(FontWeight::MEDIUM)
                                    })
                                    .when(!commands_selected, |el| {
                                        el.text_color(theme.kit().text_muted).hover(|s| s.text_color(theme.foreground))
                                    })
                                    .on_click(move |_, window, cx| {
                                        let _ = weak_c
                                            .update(cx, |this, cx| this.set_tab(PaletteTab::Commands, window, cx));
                                    })
                                    .child(tab_label(t("palette-commands"), command_count)),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(tokens::SPACE_1_5))
                            .child(keycap("Tab", cx))
                            .child(div().text_caption().text_color(kit.text_faint).child(t("palette-switch-tab"))),
                    )
            })
            .footer(|_, _, cx| {
                let kit = cx.theme().kit();
                let hint = |keys: &'static str, label_key: &'static str, cx: &App| {
                    h_flex()
                        .items_center()
                        .gap(px(tokens::SPACE_1))
                        .child(keycap(keys, cx))
                        .child(div().text_caption().text_color(kit.text_faint).child(t(label_key)))
                };
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(tokens::SPACE_4))
                    .px(px(tokens::SPACE_3))
                    .pt(px(tokens::SPACE_4))
                    .pb(px(tokens::SPACE_2))
                    .border_t_1()
                    .border_color(kit.border_muted)
                    .child(hint("↑↓", "palette-hint-navigate", cx))
                    .child(hint("↵", "palette-hint-confirm", cx))
                    .child(hint("Tab", "palette-switch-tab", cx))
                    .child(hint("Esc", "palette-hint-close", cx))
            })
            .on_query(move |query, window, cx| {
                if query.starts_with('/') {
                    let _ = this_query.update(cx, |this, cx| this.set_tab(PaletteTab::Commands, window, cx));
                }
            });

        match active_tab {
            PaletteTab::Sessions => {
                command = command.items(self.session_items.clone());
            }
            PaletteTab::Commands => {
                if let Some(group) = &self.slash_group {
                    command = command
                        .group(CommandGroup::new().label(t("palette-commands")).items(self.command_items.clone()))
                        .group(group.clone());
                } else {
                    command = command.items(self.command_items.clone());
                }
            }
        }

        let command = command
            .empty(move |_, _, _| empty_state_compact(gpui_kit::component::IconName::Search, t("palette-empty")))
            .on_confirm(move |path, window, cx| {
                let _ = app.update(cx, |view, cx| {
                    if !view.transcript.pending.is_empty() {
                        return;
                    }
                    window.close_dialog(cx);
                    match active_tab {
                        PaletteTab::Sessions => {
                            if path.section == 0
                                && let Some((service, id)) = ids.get(path.row)
                            {
                                view.open_session_on_service(service.clone(), id.clone(), window, cx);
                            }
                        }
                        PaletteTab::Commands => match path.section {
                            0 => {
                                if let Some(command) = COMMANDS.get(path.row) {
                                    (command.run)(view, window, cx);
                                }
                            }
                            1 => {
                                if let Some(cmd) = slash_commands.get(path.row) {
                                    if cmd.accepts_arguments {
                                        view.prefill_composer(format!("/{} ", cmd.name), window, cx);
                                    } else {
                                        view.send_text(format!("/{}", cmd.name), window, cx);
                                    }
                                }
                            }
                            _ => {}
                        },
                    }
                });
            });

        div()
            .w_full()
            .key_context("KithPalette")
            .on_action(cx.listener(|this, _: &SwitchPaletteTab, window, cx| {
                this.set_tab(this.tab.toggled(), window, cx);
            }))
            .child(command)
    }
}

impl AppView {
    pub(super) fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() || window.has_active_dialog(cx) {
            return;
        }

        let no_project_label = t("draft-no-project");
        let mut palette_sessions: Vec<(Option<String>, SessionSummary, SharedString)> = Vec::new();
        let shown_projects: HashMap<_, _> =
            self.projects.iter().map(|project| (project.id.clone(), project.name.clone())).collect();
        for session in &self.sessions {
            let project_label: SharedString = session
                .project_id
                .as_ref()
                .and_then(|pid| shown_projects.get(pid))
                .cloned()
                .map(Into::into)
                .unwrap_or_else(|| no_project_label.clone());
            palette_sessions.push((None, session.clone(), project_label));
        }
        #[cfg(feature = "gpui")]
        if !self.services.is_empty() {
            let shown = super::live::service_key(&self.server);
            palette_sessions.clear();
            let mut keys = vec![(None, super::live::LOCAL_SERVICE.to_owned())];
            keys.extend(self.services.iter().map(|service| (Some(service.id.clone()), service.id.clone())));
            for (service_id, key) in keys {
                let (sessions, projects) = if key == shown {
                    (self.sessions.clone(), self.projects.clone())
                } else {
                    let view = self.service_views.get(&key).cloned().unwrap_or_default();
                    (view.sessions, view.projects)
                };
                let project_names: HashMap<_, _> =
                    projects.iter().map(|project| (project.id.clone(), project.name.clone())).collect();
                let service_label = self.service_label(&key);
                for session in sessions {
                    let project_label = session
                        .project_id
                        .as_ref()
                        .and_then(|pid| project_names.get(pid))
                        .cloned()
                        .unwrap_or_else(|| no_project_label.to_string());
                    palette_sessions.push((
                        service_id.clone(),
                        session,
                        format!("{service_label} · {project_label}").into(),
                    ));
                }
            }
        }
        // Show pinned sessions first (most recently pinned first), keeping relative order otherwise.
        palette_sessions.sort_by(|(_, a, _), (_, b, _)| match (a.pinned_at, b.pinned_at) {
            (Some(ap), Some(bp)) => bp.cmp(&ap),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        });
        let (session_items, session_ids): (Vec<_>, Vec<_>) = palette_sessions
            .into_iter()
            .map(|(service, session, project_label)| {
                let id = session.id.clone();
                let title = session_label(&session);
                let is_pinned = session.pinned_at.is_some();
                #[cfg(feature = "gpui")]
                let shown = super::live::service_key(&self.server);
                #[cfg(not(feature = "gpui"))]
                let shown = String::new();
                let is_current =
                    self.current.as_ref() == Some(&id) && service.as_deref().unwrap_or("") == shown.as_str();
                let row_title = title.clone();
                let row_project = project_label.clone();
                let row_time =
                    (session.updated_at > 0).then(|| super::time_fmt::format_relative_short(session.updated_at));
                let item = CommandItem::new()
                    .label(title)
                    .keywords([id.as_str().to_owned(), project_label.to_string()])
                    .child(move |_, cx| {
                        let theme = cx.theme();
                        let kit = theme.kit();
                        let icon = if is_current {
                            Icon::new(gpui_kit::component::IconName::Check)
                                .size(px(tokens::ICON_SIZE_SMALL))
                                .text_color(theme.primary)
                        } else if is_pinned {
                            Icon::new(gpui_kit::assets::IconName::Pin)
                                .size(px(tokens::ICON_SIZE_SMALL))
                                .text_color(theme.kit().text_muted)
                        } else {
                            Icon::new(gpui_kit::assets::IconName::MessageSquare)
                                .size(px(tokens::ICON_SIZE_SMALL))
                                .text_color(theme.kit().text_muted)
                        };
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .justify_between()
                            .gap(px(tokens::SPACE_3))
                            .child(
                                h_flex().flex_1().min_w_0().items_center().gap(px(tokens::SPACE_2)).child(icon).child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_ui()
                                        .text_color(theme.foreground)
                                        .child(row_title.clone()),
                                ),
                            )
                            .child(
                                h_flex()
                                    .flex_none()
                                    .items_center()
                                    .gap(px(tokens::SPACE_2))
                                    .child(
                                        div()
                                            .flex_none()
                                            .max_w(px(160.))
                                            .truncate()
                                            .text_caption()
                                            .text_color(kit.text_faint)
                                            .child(row_project.clone()),
                                    )
                                    .when_some(row_time.clone(), |row, rel| {
                                        row.child(
                                            div()
                                                .flex_none()
                                                .text_caption()
                                                .text_color(kit.text_faint)
                                                .font_features(super::time_fmt::tabular_numerals())
                                                .child(rel),
                                        )
                                    }),
                            )
                    });
                (item, (service, id))
            })
            .unzip();

        let command_items: Vec<CommandItem> = COMMANDS
            .iter()
            .map(|cmd| {
                let label = t(cmd.label);
                let row_label = label.clone();
                let icon = cmd.icon;
                let shortcut = cmd.shortcut;
                CommandItem::new().label(label).child(move |_, cx| {
                    let theme = cx.theme();
                    let kit = theme.kit();
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .justify_between()
                        .gap(px(tokens::SPACE_3))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap(px(tokens::SPACE_2))
                                .child(
                                    Icon::new(icon)
                                        .size(px(tokens::ICON_SIZE_SMALL))
                                        .text_color(theme.kit().text_muted),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_ui()
                                        .text_color(theme.foreground)
                                        .child(row_label.clone()),
                                ),
                        )
                        .when_some(shortcut, |row, keys| {
                            row.child(div().flex_none().text_caption().text_color(kit.text_faint).child(keys))
                        })
                })
            })
            .collect();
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

        let state = cx.new(|cx| CommandState::new(window, cx));
        let focus = state.focus_handle(cx);
        let app = cx.weak_entity();
        let palette = cx.new(|_| PaletteView {
            app,
            state,
            tab: PaletteTab::Sessions,
            session_items,
            session_ids: Rc::new(session_ids),
            command_items,
            slash_commands,
            slash_group,
        });
        window.open_dialog(cx, move |dialog, _, cx| {
            dialog
                .w(px(tokens::DIALOG_WIDTH))
                .rounded(px(tokens::CARD_RADIUS))
                .bg(cx.theme().background)
                .p_0()
                .overflow_hidden()
                .close_button(false)
                .child(palette.clone())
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
    fn keyboard_search_opens_sessions_by_default_and_switches_to_commands_with_tab(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            super::init(cx);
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
                    });
                }
                view.composer.focus_handle(cx).focus(window, cx);
                cx.notify();
            });
        });
        cx.run_until_parked();

        // Default tab is Sessions: search and open session "two" directly.
        cx.simulate_keystrokes(SHORTCUT);
        cx.update(|w, cx| assert!(w.has_active_dialog(cx)));
        cx.simulate_input("no-such-session");
        cx.simulate_keystrokes("enter escape");
        cx.update(|window, cx| assert!(window.has_active_dialog(cx)));
        cx.simulate_input("TWO");
        cx.simulate_keystrokes("enter");
        assert!(
            matches!(commands.try_recv(), Ok(super::super::live::UiCmd::Open { id, .. }) if id == SessionId::new("two"))
        );

        // Press Tab to switch to Commands tab and execute Toggle Sidebar.
        cx.simulate_keystrokes(SHORTCUT);
        cx.update(|w, cx| assert!(w.has_active_dialog(cx)));
        cx.simulate_keystrokes("tab shift-tab tab");
        cx.simulate_input(t("palette-toggle-sidebar").as_ref());
        cx.simulate_keystrokes("enter");
        cx.update(|_, cx| assert!(!app.read(cx).sidebar_open));
    }

    #[gpui::test]
    fn palette_stays_opaque_with_translucent_sidebar_and_paints_rounded_modal_backdrop(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            super::init(cx);
            cx.bind_keys([KeyBinding::new(SHORTCUT, OpenPalette, None)]);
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

        let (solid_bg, overlay_color, radii) = cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| view.set_sidebar_opacity(65, window, cx));
            let theme = gpui_kit::component::Theme::global(cx);
            assert_eq!(theme.tokens.background.background, gpui_kit::transparent_black().into());
            assert_eq!(theme.overlay.a, 0.);
            let overlay = crate::theme::modal_overlay_color(cx);
            assert!(overlay.a > 0.);
            let radii = gpui_kit::component::window_corner_radii(window, cx);
            (theme.background, overlay, radii)
        });

        cx.simulate_keystrokes(SHORTCUT);
        cx.update(|window, cx| {
            assert!(window.has_active_dialog(cx));
            window.draw(cx).clear(cx);
            let quads = window.painted_quads();
            assert!(
                quads.iter().any(|quad| quad.background == gpui_kit::Background::from(solid_bg)),
                "palette dialog surface must remain opaque when root background is transparent"
            );
            let scrim = quads
                .iter()
                .find(|quad| quad.background == gpui_kit::Background::from(overlay_color))
                .expect("rounded modal scrim must paint while palette is open");
            assert_eq!(scrim.corner_radii, radii.scale(window.scale_factor()));
        });

        cx.simulate_keystrokes("escape");
        cx.update(|window, cx| {
            assert!(!window.has_active_dialog(cx));
            window.draw(cx).clear(cx);
            assert!(
                !window.painted_quads().iter().any(|quad| quad.background == gpui_kit::Background::from(overlay_color)),
                "modal scrim must clear after closing the palette"
            );
        });
    }
}
