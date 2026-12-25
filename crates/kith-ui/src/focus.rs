//! Shared outside-press blur helpers for text inputs, textareas, and code editors.
//!
//! Blur runs during the capture phase via `on_mouse_down_out`, so presses inside scroll
//! containers, modal dialogs, and `stop_propagation` wrappers still release text focus
//! and dismiss virtual keyboards. Enclosing keyboard scopes (`settings-page`, `Dialog`,
//! `ApprovalForm`, `QuestionForm`) keep their bubble-phase `track_focus` handlers, so
//! pressing empty space inside them returns focus to the scope instead of clearing
//! navigation or shortcuts.
//!
//! Inside a modal focus trap (such as a `Dialog` or `Sheet`), move focus directly to the
//! trap container rather than calling `window.blur(cx)`: clearing focus triggers
//! `WindowState::restore_modal_focus`, which walks up from the text state to `BaseInput`'s
//! outer frame handle and leaves the input's focus ring painted.

use gpui_kit::{
    App, Div, Entity, Focusable, InteractiveElement, IntoElement, MouseButton, ParentElement as _, Styled as _, Window,
    div,
};

/// Wrap a text control in a full-width container that blurs `field` on left-button presses outside it.
pub(super) fn blur_on_outside_press<T: Focusable + 'static>(field: &Entity<T>, control: impl IntoElement) -> Div {
    attach_outside_blur(div().w_full().min_w_0(), field).child(control)
}

/// Attach capture-phase outside-press blur for `field` to an interactive container element.
pub(super) fn attach_outside_blur<E: InteractiveElement, T: Focusable + 'static>(el: E, field: &Entity<T>) -> E {
    attach_outside_blur_with(el, field, |_, _| {})
}

/// Attach capture-phase outside-press blur for `field`, then run `after_blur` when it loses focus.
pub(super) fn attach_outside_blur_with<E: InteractiveElement, T: Focusable + 'static>(
    el: E,
    field: &Entity<T>,
    after_blur: impl Fn(&mut Window, &mut App) + 'static,
) -> E {
    let field = field.clone();
    el.on_mouse_down_out(move |event, window, cx| {
        if event.button == MouseButton::Left && field.focus_handle(cx).is_focused(window) {
            // Query the active trap before moving focus away from `field`.
            if let Some(trap) = gpui_kit::base::active_focus_trap(window, cx) {
                window.focus(&trap, cx);
            } else {
                window.blur(cx);
            }
            window.dismiss_virtual_keyboard();
            after_blur(window, cx);
        }
    })
}
