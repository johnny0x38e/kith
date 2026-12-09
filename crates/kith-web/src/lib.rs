//! Browser entry for the shared GPUI rendering spike.

#![cfg(target_arch = "wasm32")]

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::{Theme, ThemeMode, TitleBar};
use gpui_kit::web::{CanvasFontFallback, WebBackendPreference, WebPlatform};
use gpui_kit::*;
use wasm_bindgen::prelude::*;

#[path = "../../kith-ui/src/spike.rs"]
mod spike;

thread_local! {
    static APPLICATION: RefCell<Option<ApplicationHandle>> = const { RefCell::new(None) };
}

fn title_bar() -> TitleBar {
    TitleBar::new().h(px(36.)).pt(px(1.))
}

/// Start the spike in the browser.
#[wasm_bindgen]
pub fn run() {
    gpui_kit::platform::web_init();
    let platform = Rc::new(WebPlatform::new_with_backend_and_font_fallback(
        false,
        WebBackendPreference::Auto,
        CanvasFontFallback::EmojiAndCjk,
    ));
    let client = Arc::new(platform.fetch_http_client());
    let app =
        Application::with_platform(platform).with_http_client(client).with_assets(gpui_kit::assets::Assets::new(""));
    let launch = |cx: &mut App| {
        gpui_kit::init(cx);
        let fonts: Vec<Cow<'static, [u8]>> = vec![
            Cow::Borrowed(include_bytes!("../fonts/Inter-Regular.ttf")),
            Cow::Borrowed(include_bytes!("../fonts/NotoSansSC-Regular-subset.ttf")),
            Cow::Borrowed(include_bytes!("../fonts/JetBrainsMono-Regular.ttf")),
            Cow::Borrowed(include_bytes!("../fonts/IBMPlexSans-Regular.ttf")),
        ];
        if let Err(error) = cx.text_system().add_fonts(fonts) {
            log_error(error);
            return;
        }
        Theme::change(ThemeMode::Light, None, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| spike::SpikeView::new(window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    };
    APPLICATION.with(|handle| *handle.borrow_mut() = Some(app.run_embedded(launch)));
}

fn log_error(error: impl std::fmt::Display) {
    eprintln!("could not load spike fonts: {error}");
}
