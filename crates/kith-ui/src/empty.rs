//! Shared empty-state placeholder built on gpui-kit's `Empty`.

use crate::theme::{KithTextStyle as _, tokens};
use gpui_kit::component::Icon;
use gpui_kit::component::empty::{Empty, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle};
use gpui_kit::*;

/// Centered panel or page empty state: icon plus a short title.
pub(super) fn empty_state(icon: impl Into<Icon>, title: SharedString) -> Empty {
    Empty::new().size_full().border_0().header(empty_header(icon, title))
}

/// Compact empty state for settings cards, dialogs, and small pickers.
pub(super) fn empty_state_compact(icon: impl Into<Icon>, title: SharedString) -> Empty {
    Empty::new()
        .w_full()
        .flex_none()
        .border_0()
        .rounded_none()
        .p(px(tokens::SPACE_4))
        .gap(px(tokens::SPACE_2))
        .header(empty_header(icon, title))
}

fn empty_header(icon: impl Into<Icon>, title: SharedString) -> EmptyHeader {
    EmptyHeader::new()
        .media(EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(Icon::new(icon)))
        .title(EmptyTitle::new().text_empty().child(title))
}
