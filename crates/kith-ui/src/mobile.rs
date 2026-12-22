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

/// Effective bottom safe-area inset after accounting for standalone PWA viewport shortfall.
///
/// On iOS Home Screen PWAs with `black-translucent` status bars (WebKit bug 313800), the web
/// viewport can stop short of the physical screen bottom by roughly the status bar height while
/// `env(safe-area-inset-bottom)` still reports the full Home Indicator inset. Subtracting the
/// missing screen height avoids double-padding the bottom of the canvas and automatically restores
/// the full inset once the browser gives the canvas the whole screen.
#[cfg(any(test, all(feature = "web", target_family = "wasm")))]
pub(crate) fn effective_bottom_inset(
    raw_bottom: f32,
    viewport_width: f32,
    viewport_height: f32,
    screen_width: f32,
    screen_height: f32,
    standalone: bool,
) -> f32 {
    if !standalone
        || raw_bottom <= 0.
        || !viewport_width.is_finite()
        || !viewport_height.is_finite()
        || !screen_width.is_finite()
        || !screen_height.is_finite()
        || viewport_height <= 0.
        || screen_width <= 0.
        || screen_height <= 0.
    {
        return raw_bottom.max(0.);
    }
    // iOS reports `window.screen.{width,height}` in portrait coordinates even when rotated, so
    // align the expected screen height with the viewport's current orientation.
    let expected_screen_height = if viewport_width <= viewport_height {
        screen_width.max(screen_height)
    } else {
        screen_width.min(screen_height)
    };
    let shortfall = (expected_screen_height - viewport_height).max(0.);
    (raw_bottom - shortfall).max(0.)
}

#[cfg(all(feature = "web", target_family = "wasm"))]
fn web_standalone_screen() -> Option<(f32, f32)> {
    let web_window = web_sys::window()?;
    let standalone_media =
        web_window.match_media("(display-mode: standalone)").ok().flatten().is_some_and(|query| query.matches());
    let standalone_ios = js_sys::Reflect::get(&web_window.navigator(), &wasm_bindgen::JsValue::from_str("standalone"))
        .ok()
        .and_then(|value| value.as_bool())
        .unwrap_or(false);
    if !(standalone_media || standalone_ios) {
        return None;
    }
    let screen = web_window.screen().ok()?;
    let width = screen.width().ok()? as f32;
    let height = screen.height().ok()? as f32;
    Some((width, height))
}

/// Safe-area insets (notch, Dynamic Island, status bar, home indicator) in canvas coordinates.
///
/// The web canvas covers the whole screen, including the area behind the status bar, so the
/// mobile shell paints its backgrounds edge to edge and pads its bars and composer by these
/// insets. Desktop platforms report zero insets.
#[cfg(any(feature = "gpui", feature = "web"))]
pub(crate) fn safe_area(window: &gpui_kit::Window) -> gpui_kit::Edges<gpui_kit::Pixels> {
    #[allow(unused_mut)]
    let mut insets = window.insets().safe_area;
    #[cfg(all(feature = "web", target_family = "wasm"))]
    if let Some((screen_w, screen_h)) = web_standalone_screen() {
        let viewport = window.viewport_size();
        insets.bottom = gpui_kit::px(effective_bottom_inset(
            f32::from(insets.bottom),
            f32::from(viewport.width),
            f32::from(viewport.height),
            screen_w,
            screen_h,
            true,
        ));
    }
    insets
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

#[cfg(test)]
mod tests {
    use super::effective_bottom_inset;

    #[test]
    fn standalone_shortfall_cancels_duplicate_bottom_inset() {
        // iPhone 17 Home Screen PWA under WebKit bug 313800: 402x812 viewport on 402x874 screen.
        assert_eq!(effective_bottom_inset(34., 402., 812., 402., 874., true), 0.);
    }

    #[test]
    fn standalone_full_height_keeps_bottom_inset() {
        assert_eq!(effective_bottom_inset(34., 402., 874., 402., 874., true), 34.);
    }

    #[test]
    fn standalone_partial_shortfall_subtracts_exact_delta() {
        assert_eq!(effective_bottom_inset(34., 402., 854., 402., 874., true), 14.);
    }

    #[test]
    fn standalone_landscape_handles_portrait_reported_screen_size() {
        assert_eq!(effective_bottom_inset(21., 874., 380., 402., 874., true), 0.);
        assert_eq!(effective_bottom_inset(21., 874., 402., 402., 874., true), 21.);
    }

    #[test]
    fn non_standalone_safari_keeps_raw_bottom_inset() {
        assert_eq!(effective_bottom_inset(34., 402., 760., 402., 874., false), 34.);
    }
}
