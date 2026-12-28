//! Shared caption tooltip used by settings hints and other hover labels.

use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::*;

/// Widest a caption tooltip grows before its text wraps onto the next line.
/// Keeps long permission/hint copy inside the window on narrow panes.
const CAPTION_TOOLTIP_MAX_WIDTH: f32 = 420.;

/// Caption-sized muted tooltip matching the default permission-mode help.
/// Long hints wrap at [`CAPTION_TOOLTIP_MAX_WIDTH`] instead of stretching past the window.
pub(crate) fn caption_tooltip(text: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> AnyView {
    caption_tooltip_element(
        {
            let text = text.into();
            move |_, cx| {
                div()
                    .max_w(px(CAPTION_TOOLTIP_MAX_WIDTH))
                    .whitespace_normal()
                    .text_caption()
                    .text_color(cx.theme().kit().text_muted)
                    .child(text.clone())
                    .into_any_element()
            }
        },
        window,
        cx,
    )
}

/// Same chrome as [`caption_tooltip`], with custom inner content.
pub(crate) fn caption_tooltip_element(
    content: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    Tooltip::element(content).px(px(tokens::SPACE_3)).py(px(tokens::SPACE_2)).build(window, cx)
}

/// Attach the Kith caption tooltip. Kit controls that only accept plain text use this instead of
/// [`Button::tooltip`], which paints the default component chrome.
pub(crate) trait CaptionTooltipExt: InteractiveElement + Sized {
    fn caption_tooltip(mut self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        self.interactivity().tooltip({
            let text = text.clone();
            move |window, cx| caption_tooltip(text.clone(), window, cx)
        });
        self
    }
}

impl CaptionTooltipExt for Button {
    fn caption_tooltip(mut self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        // Icon-only buttons have no visible name; keep the hover text as the accessible name.
        self = self.accessibility_label(text.clone());
        self.interactivity().tooltip({
            let text = text.clone();
            move |window, cx| caption_tooltip(text.clone(), window, cx)
        });
        self
    }
}

/// Clipboard only accepts the kit tooltip string, so wrap it with the caption style.
pub(crate) fn clipboard_caption_tooltip(
    clipboard: gpui_kit::component::clipboard::Clipboard,
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
) -> impl IntoElement {
    let text = text.into();
    div()
        .id(id)
        .tooltip({
            let text = text.clone();
            move |window, cx| caption_tooltip(text.clone(), window, cx)
        })
        .child(clipboard.accessibility_label(text))
}
