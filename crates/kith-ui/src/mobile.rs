//! Decoupled compact/mobile layout shell (K-078).
//!
//! Pure layout and navigation state lives in [`state`] with zero GPUI dependencies so a future
//! native mobile client (K-109) can reuse or extract it cleanly.

pub mod state;

#[cfg(any(feature = "gpui", feature = "web"))]
mod composer;
#[cfg(any(feature = "gpui", feature = "web"))]
mod settings;
#[cfg(any(feature = "gpui", feature = "web"))]
mod shell;

/// Safe-area insets (notch, Dynamic Island, status bar, home indicator) in canvas coordinates.
///
/// The web canvas covers the whole screen, including the area behind the status bar, so the
/// mobile shell paints its backgrounds edge to edge and pads its bars and composer by these
/// insets. Desktop platforms report zero insets.
#[cfg(any(feature = "gpui", feature = "web"))]
pub(crate) fn safe_area(window: &gpui_kit::Window) -> gpui_kit::Edges<gpui_kit::Pixels> {
    window.insets().safe_area
}

/// Whether the software keyboard currently covers the bottom of the canvas.
///
/// The mobile shell is laid out on the visible viewport, so while the keyboard is open the
/// composer already sits above the keyboard and must not add the bottom safe-area inset again.
#[cfg(any(feature = "gpui", feature = "web"))]
pub(crate) fn keyboard_covers_bottom(window: &gpui_kit::Window) -> bool {
    use gpui_kit::px;
    let viewport_height = window.viewport_size().height;
    let safe_bottom = window.insets().safe_area.bottom;
    let visual_bottom = window.visual_viewport_bounds().bottom();
    let fully_visible_bottom = window.fully_visible_bounds().bottom();
    visual_bottom + px(1.) < viewport_height || fully_visible_bottom + px(1.) < viewport_height - safe_bottom
}
