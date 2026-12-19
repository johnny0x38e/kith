//! Shared caption tooltip used by settings hints and other hover labels.

use crate::theme::{KithTextStyle as _, tokens};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::*;

/// Caption-sized muted tooltip matching the default permission-mode help.
pub(crate) fn caption_tooltip(text: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> AnyView {
    caption_tooltip_element(
        {
            let text = text.into();
            move |_, cx| {
                div().text_caption().text_color(cx.theme().muted_foreground).child(text.clone()).into_any_element()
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
