//! Shared GPUI views for the desktop app and, later, the browser.
//!
//! Views depend on `kith-client`, `kith-protocol`, and `kith-i18n`. The transcript reducer always
//! builds, so its tests run without GPUI. Views themselves compile only with the `gpui` feature,
//! so a normal workspace check does not build GPUI. `kith-desktop` is the native window entry and
//! enables that feature.

#[cfg(any(feature = "gpui", feature = "web"))]
mod app;
#[cfg(any(feature = "gpui", feature = "web"))]
mod app_icon;
#[cfg(any(feature = "gpui", feature = "web"))]
mod approval;
#[cfg(any(feature = "gpui", feature = "web"))]
mod artifacts;
#[cfg(any(feature = "gpui", feature = "web"))]
mod attachments;
#[cfg(any(feature = "gpui", feature = "web"))]
mod chat;
#[cfg(any(feature = "gpui", feature = "web"))]
mod chrome;
#[cfg(any(feature = "gpui", feature = "web"))]
mod composer_completion;
#[cfg(feature = "gpui")]
mod connection;
#[cfg(all(feature = "web", not(feature = "gpui")))]
#[path = "connection_web.rs"]
mod connection;
#[cfg(any(feature = "gpui", feature = "web"))]
mod context_usage;
#[cfg(any(feature = "gpui", feature = "web"))]
mod conversation;
mod copy_cache;
#[cfg(feature = "gpui")]
pub use connection::configure_desktop;
mod diff;
#[cfg(any(feature = "gpui", feature = "web"))]
mod document_images;
#[cfg(any(feature = "gpui", feature = "web"))]
mod drawer;
#[cfg(any(feature = "gpui", feature = "web"))]
mod empty;
#[cfg(any(feature = "gpui", feature = "web"))]
mod error_ui;
mod file_tree;
#[cfg(any(feature = "gpui", feature = "web"))]
mod focus;
#[cfg(any(feature = "gpui", feature = "web"))]
mod history;
#[cfg(any(feature = "gpui", feature = "web"))]
mod i18n;
#[cfg(feature = "gpui")]
mod live;
#[cfg(all(feature = "web", not(feature = "gpui")))]
#[path = "live_web.rs"]
mod live;
#[cfg(all(feature = "gpui", any(target_os = "macos", test)))]
mod macos_cli;
#[cfg(any(feature = "gpui", feature = "web"))]
mod main_tabs;
#[cfg(any(feature = "gpui", feature = "web"))]
mod markdown_preview;
#[cfg(any(feature = "gpui", feature = "web"))]
mod model_picker;
#[cfg(any(feature = "gpui", feature = "web"))]
mod model_settings;
#[cfg(feature = "gpui")]
mod notifications;
#[cfg(any(feature = "gpui", feature = "web"))]
mod os_icon;
#[cfg(any(feature = "gpui", feature = "web"))]
mod palette;
#[cfg(any(feature = "gpui", feature = "web"))]
mod prompt_cards;
#[cfg(any(feature = "gpui", feature = "web"))]
mod provider_icon;
#[cfg(any(feature = "gpui", feature = "web"))]
mod question;
#[cfg(any(feature = "gpui", feature = "web"))]
mod remote_access;
#[cfg(any(feature = "gpui", feature = "web"))]
mod remote_files;
mod run_status;
#[cfg(any(feature = "gpui", feature = "web"))]
mod service_dialog;
#[cfg(any(feature = "gpui", feature = "web"))]
mod session_actions;
#[cfg(any(feature = "gpui", feature = "web"))]
mod settings;
mod settings_config;
#[cfg(any(feature = "gpui", feature = "web"))]
mod shortcuts;
#[cfg(any(feature = "gpui", feature = "web"))]
mod sidebar;
#[cfg(feature = "gpui")]
mod spike;
mod tabs;
#[cfg(any(feature = "gpui", feature = "web"))]
mod task_ui;
mod tasks;
mod time_fmt;
#[cfg(feature = "gpui")]
pub use time_fmt::capture_local_offset;
#[cfg(any(feature = "gpui", feature = "web"))]
mod tooltip;
mod transcript;
#[cfg(any(feature = "gpui", feature = "web"))]
mod ui_prefs;
#[cfg(feature = "gpui")]
mod updater_ui;
#[cfg(any(feature = "gpui", feature = "web"))]
mod wallpaper;
#[cfg(feature = "gpui")]
mod window_state;

pub mod mobile;
#[cfg(any(feature = "gpui", feature = "web"))]
pub mod theme;

#[cfg(feature = "gpui")]
fn title_bar() -> gpui_kit::component::TitleBar {
    use gpui_kit::{Styled as _, px};
    gpui_kit::component::TitleBar::new().h(px(theme::tokens::TITLE_BAR_HEIGHT)).border_b_0()
}

#[cfg(any(feature = "gpui", feature = "web"))]
fn apply_theme(
    accent: kith_protocol::config::AccentColor,
    editor_theme: kith_protocol::config::EditorTheme,
    mode: gpui_kit::component::ThemeMode,
    window: Option<&mut gpui_kit::Window>,
    cx: &mut gpui_kit::App,
    lock_appearance: bool,
) {
    if lock_appearance {
        #[cfg(target_os = "macos")]
        cx.set_window_appearance(Some(if mode.is_dark() {
            gpui_kit::WindowAppearance::Dark
        } else {
            gpui_kit::WindowAppearance::Light
        }));
    }
    theme::apply_palette(accent, editor_theme, mode, window, cx);
}

/// `KITH_PROTO_THEME=light|dark` pins the first frame. A saved color mode replaces it.
#[cfg(any(feature = "gpui", feature = "web"))]
fn theme_env_override() -> Option<gpui_kit::component::ThemeMode> {
    #[cfg(target_family = "wasm")]
    {
        None
    }
    #[cfg(not(target_family = "wasm"))]
    match std::env::var("KITH_PROTO_THEME").as_deref() {
        Ok("dark") => Some(gpui_kit::component::ThemeMode::Dark),
        Ok("light") => Some(gpui_kit::component::ThemeMode::Light),
        _ => None,
    }
}

#[cfg(feature = "gpui")]
gpui_kit::assets::icon_assets!(
    KithExtraIcons,
    [
        Archive,
        ArchiveRestore,
        ArrowLeftRight,
        ArrowUpRight,
        Ban,
        Brain,
        Clock,
        Columns2,
        Diff,
        Download,
        FileCode,
        FileDiff,
        FilePen,
        FilePlus,
        Film,
        Folder,
        FolderTree,
        GitBranch,
        GitFork,
        Globe,
        House,
        Image,
        Layers,
        Maximize2,
        MessageSquare,
        Minimize2,
        MonitorSmartphone,
        PanelsTopLeft,
        Pencil,
        Pin,
        Plug,
        PlugZap,
        Puzzle,
        QrCode,
        RotateCcw,
        Rows2,
        ScrollText,
        Server,
        ShieldCheck,
        ShieldQuestionMark,
        SlidersHorizontal,
        Sparkles,
        SquareSplitHorizontal,
        SunMoon,
        TextQuote,
        TextWrap,
        Trash,
        Wrench,
        Zap
    ]
);

#[cfg(feature = "gpui")]
pub(crate) struct KithAssets;

#[cfg(feature = "gpui")]
impl gpui_kit::AssetSource for KithAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if let Some(bytes) = KithExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<gpui_kit::SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(KithExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

#[cfg(feature = "gpui")]
mod gpui_app {

    use std::{cell::Cell, rc::Rc};

    use gpui_kit::component::{ThemeMode, TitleBar};
    use gpui_kit::*;

    /// Open the desktop window. `KITH_SPIKE=1` shows the rendering spike instead of the prototype.
    pub fn run() {
        let spike = std::env::var("KITH_SPIKE").ok().is_some_and(|v| v != "0" && v != "false");
        let app = gpui_kit::application().with_assets(super::KithAssets);
        let opening = Rc::new(Cell::new(false));
        #[cfg(target_os = "macos")]
        {
            let opening = opening.clone();
            app.on_reopen(move |cx| show_main_window(cx, &opening, spike));
        }
        app.run(move |cx| {
            gpui_kit::init(cx);
            super::palette::init(cx);
            super::notifications::init(cx);
            super::theme::init(cx);
            cx.bind_keys([
                KeyBinding::new(super::palette::SHORTCUT, super::palette::OpenPalette, None),
                KeyBinding::new(super::palette::DRAWER_SHORTCUT, super::palette::ToggleDrawer, None),
            ]);
            super::i18n::apply_process_locale();
            let pinned = super::theme_env_override();
            super::apply_theme(
                kith_protocol::config::AccentColor::default(),
                kith_protocol::config::EditorTheme::default(),
                pinned.unwrap_or(ThemeMode::Light),
                None,
                cx,
                pinned.is_some(),
            );

            show_main_window(cx, &opening, spike);
        });
    }

    fn show_main_window(cx: &mut App, opening: &Rc<Cell<bool>>, spike: bool) {
        cx.activate(true);
        if let Some(handle) = cx.windows().first() {
            let _ = handle.update(cx, |_, window, _| window.activate_window());
            return;
        }
        // Dock clicks can arrive before the asynchronous open registers a window.
        if opening.replace(true) {
            return;
        }
        let bounds = super::window_state::initial_bounds(cx);
        let options = WindowOptions {
            window_bounds: Some(bounds),
            window_min_size: Some(size(
                px(super::theme::tokens::WINDOW_MIN_WIDTH),
                px(super::theme::tokens::WINDOW_MIN_HEIGHT),
            )),
            titlebar: Some(TitlebarOptions {
                title: Some(super::i18n::t("app-name")),
                #[cfg(target_os = "macos")]
                traffic_light_position: Some(point(
                    px(super::theme::tokens::TRAFFIC_LIGHT_X),
                    px(super::theme::tokens::TRAFFIC_LIGHT_Y),
                )),
                ..TitleBar::title_bar_options()
            }),
            #[cfg(target_os = "linux")]
            app_id: Some("kith".into()),
            #[cfg(target_os = "linux")]
            window_decorations: Some(WindowDecorations::Client),
            ..TitleBar::window_options()
        };
        if spike {
            let task =
                gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| super::spike::SpikeView::new(window, cx)));
            finish_open(task, opening.clone(), cx);
        } else {
            let task = gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| super::app::AppView::new_desktop(window, cx))
            });
            finish_open(task, opening.clone(), cx);
        }
    }

    fn finish_open<T: 'static>(task: Task<gpui_kit::Result<T>>, opening: Rc<Cell<bool>>, cx: &mut App) {
        cx.spawn(async move |_| {
            let result = task.await;
            opening.set(false);
            result
        })
        .detach_and_log_err(cx);
    }

    #[cfg(all(test, feature = "ui-tests"))]
    mod tests {
        use super::{Cell, Rc, show_main_window};
        use gpui_kit as gpui;
        use gpui_kit::TestAppContext;

        #[gpui::test]
        fn reopen_keeps_one_window_and_replaces_a_closed_window(cx: &mut TestAppContext) {
            let opening = Rc::new(Cell::new(false));
            cx.update(|cx| {
                gpui_kit::init(cx);
                show_main_window(cx, &opening, true);
                show_main_window(cx, &opening, true);
            });
            cx.run_until_parked();
            let first = cx.update(|cx| {
                assert!(!opening.get());
                assert_eq!(cx.windows().len(), 1);
                let first = cx.windows()[0];
                show_main_window(cx, &opening, true);
                assert!(!opening.get());
                first
            });
            cx.run_until_parked();
            cx.update(|cx| {
                assert_eq!(cx.windows(), vec![first]);
                first.update(cx, |_, window, _| window.remove_window()).unwrap();
            });
            cx.run_until_parked();
            cx.update(|cx| {
                assert!(cx.windows().is_empty());
                show_main_window(cx, &opening, true);
            });
            cx.run_until_parked();
            cx.update(|cx| {
                assert_eq!(cx.windows().len(), 1);
                assert_ne!(cx.windows()[0], first);
            });
        }
    }
}

/// Start the GPUI application. Only available with the `gpui` feature.
#[cfg(feature = "gpui")]
pub use gpui_app::run;

/// Open the shared interface in a browser with its authenticated session.
#[cfg(all(feature = "web", not(feature = "gpui")))]
pub fn open_web(cx: &mut gpui_kit::App) -> gpui_kit::Task<Result<(), String>> {
    use gpui_kit::*;
    i18n::apply_process_locale();
    theme::init(cx);
    palette::init(cx);
    cx.bind_keys([
        KeyBinding::new(palette::SHORTCUT, palette::OpenPalette, None),
        KeyBinding::new(palette::DRAWER_SHORTCUT, palette::ToggleDrawer, None),
    ]);
    let window = gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
        cx.new(|cx| app::AppView::new(live::spawn_daemon(), window, cx))
    });
    cx.activate(true);
    cx.spawn(async move |_| window.await.map(|_| ()).map_err(|err| err.to_string()))
}

#[cfg(all(test, feature = "gpui", not(target_family = "wasm")))]
mod asset_tests {
    use gpui_kit::AssetSource as _;

    #[test]
    fn settings_navigation_icons_are_bundled() {
        for (tab, _) in super::settings_config::SETTINGS_TABS {
            let path = tab.icon().path();
            assert!(super::KithAssets.load(&path).unwrap().is_some(), "missing {path}");
        }
    }

    #[test]
    fn title_bar_and_default_icons_are_bundled() {
        let assets = super::KithAssets;
        assert!(assets.load("icons/brain.svg").unwrap().is_some());
        for path in ["icons/maximize-2.svg", "icons/square-split-horizontal.svg", "icons/text-quote.svg"] {
            assert!(assets.load(path).unwrap().is_some(), "missing {path}");
        }
        for path in ["icons/text-wrap.svg", "icons/rows-2.svg", "icons/columns-2.svg"] {
            assert!(assets.load(path).unwrap().is_some(), "missing {path}");
        }
        for path in
            ["icons/folder.svg", "icons/git-branch.svg", "icons/house.svg", "icons/diff.svg", "icons/file-diff.svg"]
        {
            assert!(assets.load(path).unwrap().is_some(), "missing {path}");
        }
        for path in ["icons/maximize.svg", "icons/copy.svg", "icons/check.svg", "icons/pencil.svg"] {
            assert!(assets.load(path).unwrap().is_some(), "missing {path}");
        }
        for path in [
            "icons/arrow-left-right.svg",
            "icons/arrow-up-right.svg",
            "icons/folder-tree.svg",
            "icons/message-square.svg",
            "icons/sun-moon.svg",
        ] {
            assert!(assets.load(path).unwrap().is_some(), "missing {path}");
        }
        assert!(assets.load("icons/layers.svg").unwrap().is_some());
        assert!(assets.load("icons/settings.svg").unwrap().is_some());
        for path in
            ["icons/archive-restore.svg", "icons/ban.svg", "icons/plug-zap.svg", "icons/qr-code.svg", "icons/trash.svg"]
        {
            assert!(assets.load(path).unwrap().is_some(), "missing {path}");
        }
        assert!(assets.list("icons/").unwrap().iter().any(|path| path == "icons/git-branch.svg"));
        for path in [
            "icons/clock.svg",
            "icons/download.svg",
            "icons/file-code.svg",
            "icons/file-pen.svg",
            "icons/file-plus.svg",
            "icons/film.svg",
            "icons/git-fork.svg",
            "icons/globe.svg",
            "icons/image.svg",
            "icons/minimize-2.svg",
            "icons/rotate-ccw.svg",
        ] {
            assert!(assets.load(path).unwrap().is_some(), "missing {path}");
        }
    }
}
