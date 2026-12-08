//! Kith desktop UI prototype (GPUI Kit 0.13.0). Fake data only: nothing connects to kithd yet.
//!
//! Layout: left sidebar (profile switch + sessions) | conversation | right activity drawer
//! (tool activity / approvals / memory). Everything is stock gpui-kit components and the stock
//! light/dark themes; the only app-level styling is spacing and a few semantic theme tokens.
//!
//! Screenshot/debug overrides (env): `KITH_PROTO_THEME=dark|light`, `KITH_PROTO_PROFILE=coding|daily`,
//! `KITH_PROTO_DRAWER=open|closed`, `KITH_PROTO_TAB=0|1|2`, `KITH_PROTO_OPEN_TOOLS=id,id`,
//! `KITH_PROTO_APPROVAL=pending|allowed|denied`.
//! `KITH_SPIKE=1` opens the K-051 rendering spike instead of this prototype.

mod app;
mod chat;
mod data;
mod drawer;
mod i18n;
mod sidebar;
mod spike;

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
        // Opening is async as of gpui-kit 0.13. Dropping the task cancels it.
        let spike = std::env::var("KITH_SPIKE").ok().is_some_and(|v| v != "0" && v != "false");
        if spike {
            gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| spike::SpikeView::new(window, cx)))
                .detach_and_log_err(cx);
        } else {
            gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| app::AppView::new(window, cx)))
                .detach_and_log_err(cx);
        }
        cx.activate(true);
    });
}
