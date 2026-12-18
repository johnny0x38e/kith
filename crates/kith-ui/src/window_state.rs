//! Desktop-only window geometry and panel layout persistence.
//!
//! The last window bounds, window mode, and sidebar/drawer state are kept in
//! `<KITH_DATA_HOME>/state/desktop/window.json`. Saved bounds are clamped to the current
//! display's visible area and the minimum window size before opening, and panel widths are
//! clamped to their allowed ranges.

use super::app::AppView;
use super::live::kith_home;
use crate::theme::tokens;
use gpui_kit::{App, Bounds, Context, Pixels, Subscription, Window, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

const FILE: &str = kith_paths::WINDOW;
const SAVE_DELAY: Duration = Duration::from_millis(250);

fn default_sidebar_open() -> bool {
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct PanelState {
    #[serde(default = "default_sidebar_open")]
    pub(super) sidebar_open: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) sidebar_width: Option<f32>,
    #[serde(default)]
    pub(super) drawer_open: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) drawer_width: Option<f32>,
}

impl Default for PanelState {
    fn default() -> Self {
        Self { sidebar_open: true, sidebar_width: None, drawer_open: false, drawer_width: None }
    }
}

impl PanelState {
    fn clamped(self) -> Self {
        Self {
            sidebar_open: self.sidebar_open,
            sidebar_width: self
                .sidebar_width
                .filter(|w| w.is_finite())
                .map(|w| w.clamp(tokens::SIDEBAR_MIN_WIDTH, tokens::SIDEBAR_MAX_WIDTH)),
            drawer_open: self.drawer_open,
            drawer_width: self
                .drawer_width
                .filter(|w| w.is_finite())
                .map(|w| w.clamp(tokens::DRAWER_MIN_WIDTH, tokens::DRAWER_MAX_WIDTH)),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SavedMode {
    #[default]
    Windowed,
    Maximized,
    Fullscreen,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct SavedWindowBounds {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    #[serde(default)]
    mode: SavedMode,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct SavedWindowState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bounds: Option<SavedWindowBounds>,
    #[serde(default)]
    panels: PanelState,
}

impl SavedWindowBounds {
    fn from_window_bounds(bounds: WindowBounds) -> Self {
        let (mode, bounds) = match bounds {
            WindowBounds::Windowed(bounds) => (SavedMode::Windowed, bounds),
            WindowBounds::Maximized(bounds) => (SavedMode::Maximized, bounds),
            WindowBounds::Fullscreen(bounds) => (SavedMode::Fullscreen, bounds),
        };
        Self {
            x: bounds.origin.x.as_f32(),
            y: bounds.origin.y.as_f32(),
            width: bounds.size.width.as_f32(),
            height: bounds.size.height.as_f32(),
            mode,
        }
    }

    fn is_valid(&self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width > 0.
            && self.height > 0.
    }

    fn bounds(&self) -> Bounds<Pixels> {
        Bounds::new(point(px(self.x), px(self.y)), size(px(self.width), px(self.height)))
    }
}

fn overlap_area(a: Bounds<Pixels>, b: Bounds<Pixels>) -> f32 {
    let a_left = a.origin.x.as_f32();
    let a_top = a.origin.y.as_f32();
    let a_right = a_left + a.size.width.as_f32();
    let a_bottom = a_top + a.size.height.as_f32();
    let b_left = b.origin.x.as_f32();
    let b_top = b.origin.y.as_f32();
    let b_right = b_left + b.size.width.as_f32();
    let b_bottom = b_top + b.size.height.as_f32();
    (a_right.min(b_right) - a_left.max(b_left)).max(0.) * (a_bottom.min(b_bottom) - a_top.max(b_top)).max(0.)
}

fn restored_bounds(
    saved: &SavedWindowBounds,
    displays: &[Bounds<Pixels>],
    primary: Option<Bounds<Pixels>>,
) -> Option<WindowBounds> {
    if !saved.is_valid() {
        return None;
    }
    let saved_bounds = saved.bounds();
    let display = displays
        .iter()
        .copied()
        .max_by(|a, b| overlap_area(saved_bounds, *a).total_cmp(&overlap_area(saved_bounds, *b)))
        .filter(|display| overlap_area(saved_bounds, *display) > 0.)
        .or(primary)
        .or_else(|| displays.first().copied())?;
    if display.size.width <= px(0.) || display.size.height <= px(0.) {
        return None;
    }
    let visible_w = display.size.width.as_f32();
    let visible_h = display.size.height.as_f32();
    let width = saved.width.clamp(tokens::WINDOW_MIN_WIDTH.min(visible_w), visible_w);
    let height = saved.height.clamp(tokens::WINDOW_MIN_HEIGHT.min(visible_h), visible_h);
    let min_x = display.origin.x.as_f32();
    let min_y = display.origin.y.as_f32();
    let max_x = (min_x + visible_w - width).max(min_x);
    let max_y = (min_y + visible_h - height).max(min_y);
    let x = saved.x.clamp(min_x, max_x);
    let y = saved.y.clamp(min_y, max_y);
    let bounds = Bounds::new(point(px(x), px(y)), size(px(width), px(height)));
    Some(match saved.mode {
        SavedMode::Windowed => WindowBounds::Windowed(bounds),
        SavedMode::Maximized => WindowBounds::Maximized(bounds),
        SavedMode::Fullscreen => WindowBounds::Fullscreen(bounds),
    })
}

fn load_state_from(path: &Path) -> Option<SavedWindowState> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn load_from(path: &Path) -> Option<SavedWindowBounds> {
    load_state_from(path)?.bounds.filter(SavedWindowBounds::is_valid)
}

fn load_panels_from(path: &Path) -> PanelState {
    load_state_from(path).map(|state| state.panels.clamped()).unwrap_or_default()
}

fn write_state_to(path: &Path, state: &SavedWindowState) -> std::io::Result<()> {
    let parent = path.parent().filter(|path| !path.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(&mut file, state)?;
    file.persist(path)?;
    Ok(())
}

fn save_to(path: &Path, bounds: &SavedWindowBounds) -> std::io::Result<()> {
    let mut state = load_state_from(path).unwrap_or_default();
    state.bounds = Some(bounds.clone());
    write_state_to(path, &state)
}

fn save_panels_to(path: &Path, panels: PanelState) -> std::io::Result<()> {
    let mut state = load_state_from(path).unwrap_or_default();
    state.panels = panels.clamped();
    write_state_to(path, &state)
}

pub(super) fn initial_bounds(cx: &App) -> WindowBounds {
    let displays: Vec<Bounds<Pixels>> = cx.displays().into_iter().map(|display| display.visible_bounds()).collect();
    let primary = cx.primary_display().map(|display| display.visible_bounds());
    load_from(&kith_paths::data(&kith_home()).join(FILE))
        .and_then(|saved| restored_bounds(&saved, &displays, primary))
        .unwrap_or_else(|| {
            WindowBounds::centered(None, size(px(tokens::WINDOW_DEFAULT_WIDTH), px(tokens::WINDOW_DEFAULT_HEIGHT)), cx)
        })
}

pub(super) fn initial_panels() -> PanelState {
    #[cfg(test)]
    {
        PanelState::default()
    }
    #[cfg(not(test))]
    {
        load_panels_from(&kith_paths::data(&kith_home()).join(FILE))
    }
}

pub(super) fn save_panels(panels: PanelState) {
    #[cfg(test)]
    {
        let _ = panels;
    }
    #[cfg(not(test))]
    {
        let _ = save_panels_to(&kith_paths::data(&kith_home()).join(FILE), panels);
    }
}

#[derive(Default)]
struct SaveTracker {
    last: Option<SavedWindowBounds>,
    pending: Option<SavedWindowBounds>,
    scheduled: bool,
}

pub(super) fn observe(window: &mut Window, cx: &mut Context<AppView>) -> Subscription {
    observe_path(kith_paths::data(&kith_home()).join(FILE), window, cx)
}

fn observe_path(path: PathBuf, window: &mut Window, cx: &mut Context<AppView>) -> Subscription {
    let tracker = Rc::new(RefCell::new(SaveTracker::default()));
    let tracker_for_event = tracker.clone();
    cx.observe_window_bounds(window, move |_, window, cx| {
        let next = SavedWindowBounds::from_window_bounds(window.window_bounds());
        let mut state = tracker_for_event.borrow_mut();
        if state.last.as_ref() == Some(&next) || state.pending.as_ref() == Some(&next) {
            return;
        }
        state.pending = Some(next);
        if state.scheduled {
            return;
        }
        state.scheduled = true;
        drop(state);
        let tracker = tracker_for_event.clone();
        let path = path.clone();
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            let pending = {
                let mut state = tracker.borrow_mut();
                state.scheduled = false;
                state.pending.take()
            };
            if let Some(bounds) = pending
                && save_to(&path, &bounds).is_ok()
            {
                tracker.borrow_mut().last = Some(bounds);
            }
        })
        .detach();
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_bounds_round_trip_through_json_and_clamp_to_display() {
        let displays = [Bounds::new(point(px(0.), px(0.)), size(px(1440.), px(900.)))];
        let saved = SavedWindowBounds { x: 5000., y: 5000., width: 600., height: 300., mode: SavedMode::Windowed };
        let restored = restored_bounds(&saved, &displays, None).expect("restored bounds");
        let WindowBounds::Windowed(bounds) = restored else { panic!("expected windowed bounds") };
        assert_eq!(bounds.size.width.as_f32(), tokens::WINDOW_MIN_WIDTH);
        assert_eq!(bounds.size.height.as_f32(), tokens::WINDOW_MIN_HEIGHT);
        assert_eq!(bounds.origin.x.as_f32(), 1440. - tokens::WINDOW_MIN_WIDTH);
        assert_eq!(bounds.origin.y.as_f32(), 900. - tokens::WINDOW_MIN_HEIGHT);
        let encoded = serde_json::to_string(&SavedWindowBounds::from_window_bounds(restored)).unwrap();
        assert_eq!(serde_json::from_str::<SavedWindowBounds>(&encoded).unwrap().mode, SavedMode::Windowed);
    }

    #[test]
    fn picks_the_display_with_the_largest_overlap_and_preserves_mode() {
        let displays = [
            Bounds::new(point(px(0.), px(0.)), size(px(1440.), px(900.))),
            Bounds::new(point(px(1440.), px(0.)), size(px(1920.), px(1080.))),
        ];
        let saved = SavedWindowBounds { x: 1600., y: 100., width: 1000., height: 700., mode: SavedMode::Fullscreen };
        let restored = restored_bounds(&saved, &displays, Some(displays[0])).expect("restored bounds");
        let WindowBounds::Fullscreen(bounds) = restored else { panic!("expected fullscreen bounds") };
        assert_eq!(bounds.origin.x.as_f32(), 1600.);
        assert_eq!(bounds.origin.y.as_f32(), 100.);
        assert_eq!(bounds.size.width.as_f32(), tokens::WINDOW_MIN_WIDTH);
        assert_eq!(bounds.size.height.as_f32(), 700.);
    }

    #[test]
    fn falls_back_to_primary_display_when_saved_display_is_gone() {
        let displays = [Bounds::new(point(px(0.), px(0.)), size(px(1440.), px(900.)))];
        let saved = SavedWindowBounds { x: 2500., y: 200., width: 1000., height: 700., mode: SavedMode::Windowed };
        let restored = restored_bounds(&saved, &displays, Some(displays[0])).expect("restored bounds");
        let WindowBounds::Windowed(bounds) = restored else { panic!("expected windowed bounds") };
        assert_eq!(bounds.origin.x.as_f32(), 1440. - tokens::WINDOW_MIN_WIDTH);
        assert_eq!(bounds.origin.y.as_f32(), 200.);
    }

    #[test]
    fn file_round_trip_preserves_bounds_and_panels_and_clamps_widths() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        assert!(load_from(&path).is_none());
        assert_eq!(load_panels_from(&path), PanelState::default());

        let saved = SavedWindowBounds { x: 120., y: 80., width: 1280., height: 800., mode: SavedMode::Windowed };
        save_to(&path, &saved).unwrap();
        assert_eq!(load_from(&path), Some(saved.clone()));

        let panels =
            PanelState { sidebar_open: false, sidebar_width: Some(999.), drawer_open: true, drawer_width: Some(10.) };
        save_panels_to(&path, panels).unwrap();
        assert_eq!(load_from(&path), Some(saved.clone()));
        assert_eq!(
            load_panels_from(&path),
            PanelState {
                sidebar_open: false,
                sidebar_width: Some(tokens::SIDEBAR_MAX_WIDTH),
                drawer_open: true,
                drawer_width: Some(tokens::DRAWER_MIN_WIDTH),
            }
        );

        let moved = SavedWindowBounds { x: 200., ..saved.clone() };
        save_to(&path, &moved).unwrap();
        assert_eq!(load_from(&path), Some(moved));
        assert!(!load_panels_from(&path).sidebar_open);
        assert!(load_panels_from(&path).drawer_open);

        std::fs::write(&path, "{not json").unwrap();
        assert!(load_from(&path).is_none());
        assert_eq!(load_panels_from(&path), PanelState::default());
        let invalid =
            SavedWindowState { bounds: Some(SavedWindowBounds { width: 0., ..saved }), panels: PanelState::default() };
        std::fs::write(&path, serde_json::to_vec(&invalid).unwrap()).unwrap();
        assert!(load_from(&path).is_none());
    }
}
