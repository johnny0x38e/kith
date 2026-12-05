//! Minimal GPUI Kit window (adapted from gpui-kit's `hello_world` example, 0.12.0).
//! Real UI plan: chat view (virtual list + markdown), permission dialogs, session sidebar, settings.

use gpui_kit::component::button::*;
use gpui_kit::component::label::Label;
use gpui_kit::component::*;
use gpui_kit::*;

pub struct Shell;

impl Render for Shell {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .v_flex()
            .gap_2()
            .size_full()
            .items_center()
            .justify_center()
            .child(Label::new("Hestor"))
            .child(Button::new("connect").primary().label("Connect to hestd"))
    }
}

pub fn run() {
    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Shell)).expect("Failed to open window");
    });
}
