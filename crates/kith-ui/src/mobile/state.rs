//! Headless mobile layout and navigation state.
//!
//! Kept free of GPUI types so it can be unit-tested without GUI features and extracted into a
//! shared headless state crate if a native mobile client (K-109) is built later.

/// Viewport width (in logical pixels) below which the compact mobile shell takes over.
pub const MOBILE_BREAKPOINT: f32 = 768.0;

/// Minimum comfortable touch target size (in logical pixels) for mobile controls.
pub const MOBILE_TOUCH_TARGET: f32 = 40.0;

/// Height of the compact single-row mobile top bar.
pub const MOBILE_HEADER_HEIGHT: f32 = 48.0;

/// Slide-over sheet currently covering the mobile workspace.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MobileOverlay {
    #[default]
    None,
    Sidebar,
    Drawer,
}

/// Active pane inside the mobile Settings view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MobileSettingsPane {
    #[default]
    List,
    Detail,
}

/// Compact/mobile navigation state owned by `AppView`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MobileState {
    pub overlay: MobileOverlay,
    pub settings_pane: MobileSettingsPane,
    pub composer_controls_open: bool,
}

/// Return `true` when `viewport_width` should use the decoupled mobile shell.
pub fn is_compact_viewport(viewport_width: f32) -> bool {
    viewport_width.is_finite() && viewport_width > 0.0 && viewport_width < MOBILE_BREAKPOINT
}

/// Width of a mobile slide-over sheet for a given viewport width.
pub fn overlay_width(viewport_width: f32) -> f32 {
    if !viewport_width.is_finite() || viewport_width <= 0.0 {
        return 300.0;
    }
    (viewport_width * 0.86).clamp(260.0, 360.0).min(viewport_width)
}

impl MobileState {
    pub fn open_sidebar(&mut self) {
        self.overlay = MobileOverlay::Sidebar;
    }

    pub fn toggle_sidebar(&mut self) {
        self.overlay = match self.overlay {
            MobileOverlay::Sidebar => MobileOverlay::None,
            MobileOverlay::None | MobileOverlay::Drawer => MobileOverlay::Sidebar,
        };
    }

    pub fn open_drawer(&mut self) {
        self.overlay = MobileOverlay::Drawer;
    }

    pub fn toggle_drawer(&mut self) {
        self.overlay = match self.overlay {
            MobileOverlay::Drawer => MobileOverlay::None,
            MobileOverlay::None | MobileOverlay::Sidebar => MobileOverlay::Drawer,
        };
    }

    pub fn dismiss_overlay(&mut self) {
        self.overlay = MobileOverlay::None;
    }

    pub fn open_settings_list(&mut self) {
        self.settings_pane = MobileSettingsPane::List;
    }

    pub fn open_settings_detail(&mut self) {
        self.settings_pane = MobileSettingsPane::Detail;
    }

    /// Step back from Settings detail to the section list.
    /// Returns `true` if it moved back to the list, or `false` if already on the list.
    pub fn back_from_settings_detail(&mut self) -> bool {
        match self.settings_pane {
            MobileSettingsPane::Detail => {
                self.settings_pane = MobileSettingsPane::List;
                true
            }
            MobileSettingsPane::List => false,
        }
    }

    pub fn toggle_composer_controls(&mut self) {
        self.composer_controls_open = !self.composer_controls_open;
    }

    pub fn close_composer_controls(&mut self) {
        self.composer_controls_open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_viewport_matches_mobile_breakpoint() {
        assert!(is_compact_viewport(320.0));
        assert!(is_compact_viewport(390.0));
        assert!(is_compact_viewport(430.0));
        assert!(is_compact_viewport(767.9));
        assert!(!is_compact_viewport(768.0));
        assert!(!is_compact_viewport(1280.0));
        assert!(!is_compact_viewport(0.0));
        assert!(!is_compact_viewport(-100.0));
        assert!(!is_compact_viewport(f32::NAN));
        assert!(!is_compact_viewport(f32::INFINITY));
    }

    #[test]
    fn overlay_transitions_are_mutually_exclusive() {
        let mut state = MobileState::default();
        assert_eq!(state.overlay, MobileOverlay::None);

        state.toggle_sidebar();
        assert_eq!(state.overlay, MobileOverlay::Sidebar);

        state.toggle_drawer();
        assert_eq!(state.overlay, MobileOverlay::Drawer);

        state.toggle_drawer();
        assert_eq!(state.overlay, MobileOverlay::None);

        state.open_sidebar();
        assert_eq!(state.overlay, MobileOverlay::Sidebar);
        state.dismiss_overlay();
        assert_eq!(state.overlay, MobileOverlay::None);
    }

    #[test]
    fn overlay_width_clamps_to_phone_and_tablet_widths() {
        assert_eq!(overlay_width(390.0), 390.0 * 0.86);
        assert_eq!(overlay_width(744.0), 360.0);
        assert_eq!(overlay_width(240.0), 240.0);
        assert_eq!(overlay_width(0.0), 300.0);
    }

    #[test]
    fn settings_navigation_steps_between_list_and_detail() {
        let mut state = MobileState::default();
        assert_eq!(state.settings_pane, MobileSettingsPane::List);
        assert!(!state.back_from_settings_detail());

        state.open_settings_detail();
        assert_eq!(state.settings_pane, MobileSettingsPane::Detail);
        assert!(state.back_from_settings_detail());
        assert_eq!(state.settings_pane, MobileSettingsPane::List);
        assert!(!state.back_from_settings_detail());
    }

    #[test]
    fn composer_controls_toggle_and_close() {
        let mut state = MobileState::default();
        assert!(!state.composer_controls_open);
        state.toggle_composer_controls();
        assert!(state.composer_controls_open);
        state.close_composer_controls();
        assert!(!state.composer_controls_open);
    }
}
