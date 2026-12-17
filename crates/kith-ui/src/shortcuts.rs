//! Keyboard hints and shortcut parsing shared by the inline approval and question cards.

use crate::theme::{KithTextStyle as _, tokens};
use gpui_kit::{
    FontWeight, Hsla, IntoElement, KeyDownEvent, ParentElement as _, SharedString, Styled as _, div, px, relative,
};

/// Return the printable key or named navigation key when the event carries no command modifiers.
pub(super) fn shortcut_key(event: &KeyDownEvent) -> Option<String> {
    let keystroke = &event.keystroke;
    if keystroke.modifiers.control
        || keystroke.modifiers.alt
        || keystroke.modifiers.platform
        || keystroke.modifiers.function
    {
        return None;
    }
    if !keystroke.modifiers.shift {
        match keystroke.key.as_str() {
            "escape" => return Some("escape".into()),
            "enter" => return Some("enter".into()),
            _ => {}
        }
    }
    let raw = keystroke.key_char.as_deref().filter(|ch| ch.chars().count() == 1).unwrap_or(keystroke.key.as_str());
    let mut chars = raw.chars();
    let ch = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    if keystroke.modifiers.shift && ch.is_ascii_digit() {
        return None;
    }
    ch.is_ascii_alphanumeric().then(|| ch.to_ascii_lowercase().to_string())
}

pub(super) fn action_label(label: SharedString, keys: &'static str) -> impl IntoElement {
    gpui_kit::component::h_flex()
        .items_center()
        .gap(px(tokens::SPACE_1_5))
        .child(div().text_caption().opacity(0.72).child(keys))
        .child(label)
}

/// Draw one key hint chip using the caller's surface colors.
pub(super) fn keycap(
    label: impl Into<SharedString>,
    foreground: Hsla,
    background: Hsla,
    border: Hsla,
) -> impl IntoElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(tokens::KEYCAP_SIZE))
        .min_w(px(tokens::KEYCAP_SIZE))
        .px(px(tokens::SPACE_1))
        .rounded(px(tokens::BADGE_RADIUS))
        .border_1()
        .border_color(border)
        .bg(background)
        .text_color(foreground)
        .text_caption()
        .font_weight(FontWeight(tokens::UI_MEDIUM_WEIGHT))
        .line_height(relative(1.))
        .child(label.into())
}

#[cfg(test)]
mod tests {
    use super::shortcut_key;
    use gpui_kit::{KeyDownEvent, Keystroke};

    fn event(source: &'static str) -> KeyDownEvent {
        KeyDownEvent { keystroke: Keystroke::parse(source).unwrap(), is_held: false, prefer_character_input: false }
    }

    #[test]
    fn accepts_plain_digits_letters_and_named_keys() {
        assert_eq!(shortcut_key(&event("1")).as_deref(), Some("1"));
        assert_eq!(shortcut_key(&event("y")).as_deref(), Some("y"));
        assert_eq!(shortcut_key(&event("Y")).as_deref(), Some("y"));
        assert_eq!(shortcut_key(&event("escape")).as_deref(), Some("escape"));
        assert_eq!(shortcut_key(&event("enter")).as_deref(), Some("enter"));
    }

    #[test]
    fn ignores_command_modified_shifted_digits_and_multi_character_keys() {
        assert_eq!(shortcut_key(&event("cmd-y")), None);
        assert_eq!(shortcut_key(&event("ctrl-1")), None);
        assert_eq!(shortcut_key(&event("shift-1")), None);
        assert_eq!(shortcut_key(&event("f1")), None);
    }
}
