//! Kith desktop UI prototype (GPUI Kit 0.12.0). Fake data only: nothing connects to kithd yet.
//!
//! Layout: left sidebar (profile switch + sessions) | conversation | right activity drawer
//! (tool activity / approvals / memory). Everything is stock gpui-kit components and the stock
//! light/dark themes; the only app-level styling is spacing and a few semantic theme tokens.
//!
//! Screenshot/debug overrides (env): `KITH_PROTO_THEME=dark|light`, `KITH_PROTO_PROFILE=coding|daily`,
//! `KITH_PROTO_DRAWER=open|closed`, `KITH_PROTO_TAB=0|1|2`, `KITH_PROTO_OPEN_TOOLS=id,id`,
//! `KITH_PROTO_APPROVAL=pending|allowed|denied`.

mod app;
mod chat;
mod data;
mod drawer;
mod i18n;
mod sidebar;

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;

pub fn run() {
    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        let mode = match std::env::var("KITH_PROTO_THEME").as_deref() {
            Ok("dark") => ThemeMode::Dark,
            Ok("light") => ThemeMode::Light,
            _ => ThemeMode::Light,
        };
        Theme::change(mode, None, cx);

        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions { title: Some(i18n::t("app.name")), ..Default::default() }),
            ..Default::default()
        };
        if let Err(err) = gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| app::AppView::new(window, cx))) {
            eprintln!("Failed to open window: {err}");
            cx.quit();
            return;
        }
        cx.activate(true);
    });
}
