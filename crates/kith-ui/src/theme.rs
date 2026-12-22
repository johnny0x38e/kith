//! Kith's gpui-kit theme, bundled fonts, coordinated accent palettes, and extra tokens.
//!
//! Call [`init`] right after `gpui_kit::init`, before the first frame. It registers Inter and
//! JetBrains Mono and installs the `Kith Light` / `Kith Dark` themes from
//! `assets/theme/kith.json`.

pub mod tokens;

use gpui_kit::component::highlighter::HighlightThemeStyle;
use gpui_kit::component::{Theme, ThemeConfig, ThemeMode, ThemeRegistry, ThemeSet};
use gpui_kit::{App, Hsla, SharedString, Window, rgba};
use kith_protocol::config::{AccentColor, EditorTheme};
use serde::Deserialize;
use std::borrow::Cow;
use std::rc::Rc;
use std::sync::Mutex;

pub use tokens::{KithTextStyle, KithTheme, KithTokens};

/// Opacity applied to muted text to get the placeholder and faint color.
pub(super) const FAINT_OPACITY: f32 = 0.76;

static TEXT_MUTED: Mutex<Option<Hsla>> = Mutex::new(None);

/// Secondary text color from the active theme, before placeholder softening.
pub(super) fn text_muted(theme: &Theme) -> Hsla {
    TEXT_MUTED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).unwrap_or(theme.muted_foreground)
}

const THEME_JSON: &str = include_str!("../assets/theme/kith.json");
pub const LIGHT_THEME_NAME: &str = "Kith Light";
pub const DARK_THEME_NAME: &str = "Kith Dark";

/// Full surface + accent specification applied over the base Kith light/dark theme config.
struct AccentPalette {
    background: &'static str,
    sidebar: &'static str,
    muted: &'static str,
    muted_foreground: &'static str,
    border: &'static str,
    input_border: &'static str,
    sidebar_border: &'static str,
    accent: &'static str,
    sidebar_accent: &'static str,
    secondary: &'static str,
    secondary_hover: &'static str,
    secondary_active: &'static str,
    primary: &'static str,
    primary_foreground: &'static str,
    primary_hover: &'static str,
    primary_active: &'static str,
    ring: &'static str,
    link: &'static str,
    link_hover: &'static str,
    link_active: &'static str,
    selection: &'static str,
    drop_target: &'static str,
    switch: &'static str,
    switch_thumb: &'static str,
}

const VERMILION_LIGHT: AccentPalette = AccentPalette {
    background: "#fbf7f3",
    sidebar: "#f2e9e1",
    muted: "#fffdfc",
    muted_foreground: "#6f6058",
    border: "#4a25181a",
    input_border: "#4a251822",
    sidebar_border: "#4a251816",
    accent: "#c451340f",
    sidebar_accent: "#c451341a",
    secondary: "#f3e9e0",
    secondary_hover: "#eadbd0",
    secondary_active: "#dec9ba",
    primary: "#c45134",
    primary_foreground: "#ffffff",
    primary_hover: "#ae4328",
    primary_active: "#963720",
    ring: "#de8c76",
    link: "#b8472b",
    link_hover: "#963720",
    link_active: "#7d2c18",
    selection: "#c4513433",
    drop_target: "#c451342e",
    switch: "#dacbc0",
    switch_thumb: "#ffffff",
};

const VERMILION_DARK: AccentPalette = AccentPalette {
    background: "#1f1715",
    sidebar: "#16100e",
    muted: "#2a1f1c",
    muted_foreground: "#baa69e",
    border: "#f2b8a224",
    input_border: "#f2b8a22c",
    sidebar_border: "#f2b8a21c",
    accent: "#e06b4b1a",
    sidebar_accent: "#e06b4b29",
    secondary: "#382924",
    secondary_hover: "#47352e",
    secondary_active: "#59433a",
    primary: "#e06b4b",
    primary_foreground: "#ffffff",
    primary_hover: "#eb7e60",
    primary_active: "#c95839",
    ring: "#eb8f75",
    link: "#f09980",
    link_hover: "#f8b7a4",
    link_active: "#e06b4b",
    selection: "#e06b4b42",
    drop_target: "#e06b4b36",
    switch: "#57433c",
    switch_thumb: "#ffffff",
};

const SLATE_LIGHT: AccentPalette = AccentPalette {
    background: "#f5f7fb",
    sidebar: "#e7ecf4",
    muted: "#fcfdff",
    muted_foreground: "#566375",
    border: "#1c2d451a",
    input_border: "#1c2d4522",
    sidebar_border: "#1c2d4516",
    accent: "#3d5a800f",
    sidebar_accent: "#3d5a801a",
    secondary: "#e9eef6",
    secondary_hover: "#dde5f0",
    secondary_active: "#ced9e8",
    primary: "#3d5a80",
    primary_foreground: "#ffffff",
    primary_hover: "#324b6b",
    primary_active: "#273c57",
    ring: "#7f9cbf",
    link: "#355073",
    link_hover: "#273c57",
    link_active: "#1e2f45",
    selection: "#3d5a8033",
    drop_target: "#3d5a802e",
    switch: "#c8d2e0",
    switch_thumb: "#ffffff",
};

const SLATE_DARK: AccentPalette = AccentPalette {
    background: "#131924",
    sidebar: "#0d121b",
    muted: "#1b2333",
    muted_foreground: "#99abc7",
    border: "#9ec0f024",
    input_border: "#9ec0f02c",
    sidebar_border: "#9ec0f01c",
    accent: "#6792cc1c",
    sidebar_accent: "#6792cc2b",
    secondary: "#242f44",
    secondary_hover: "#2e3c56",
    secondary_active: "#3b4c6b",
    primary: "#6792cc",
    primary_foreground: "#ffffff",
    primary_hover: "#7ca5db",
    primary_active: "#527cb5",
    ring: "#8fb4e3",
    link: "#9bc0ed",
    link_hover: "#bad6f7",
    link_active: "#6792cc",
    selection: "#6792cc45",
    drop_target: "#6792cc38",
    switch: "#3d4d66",
    switch_thumb: "#ffffff",
};

const SAGE_LIGHT: AccentPalette = AccentPalette {
    background: "#f5f9f6",
    sidebar: "#e6efe9",
    muted: "#fcfefc",
    muted_foreground: "#54695e",
    border: "#1a36291a",
    input_border: "#1a362922",
    sidebar_border: "#1a362916",
    accent: "#3866540f",
    sidebar_accent: "#3866541a",
    secondary: "#e8f1eb",
    secondary_hover: "#dce8e0",
    secondary_active: "#ccddd2",
    primary: "#386654",
    primary_foreground: "#ffffff",
    primary_hover: "#2d5445",
    primary_active: "#244437",
    ring: "#7ca695",
    link: "#2f5a49",
    link_hover: "#244437",
    link_active: "#1b352a",
    selection: "#38665433",
    drop_target: "#3866542e",
    switch: "#c5d6cc",
    switch_thumb: "#ffffff",
};

const SAGE_DARK: AccentPalette = AccentPalette {
    background: "#121c18",
    sidebar: "#0c1411",
    muted: "#1a2722",
    muted_foreground: "#97b3a7",
    border: "#9be0c524",
    input_border: "#9be0c52c",
    sidebar_border: "#9be0c51c",
    accent: "#569c811c",
    sidebar_accent: "#569c812b",
    secondary: "#23342d",
    secondary_hover: "#2d423a",
    secondary_active: "#395449",
    primary: "#569c81",
    primary_foreground: "#ffffff",
    primary_hover: "#6ab095",
    primary_active: "#44856c",
    ring: "#83c4ab",
    link: "#90d1b8",
    link_hover: "#b0e3cf",
    link_active: "#569c81",
    selection: "#569c8145",
    drop_target: "#569c8138",
    switch: "#3b5449",
    switch_thumb: "#ffffff",
};

/// Quartz: ultra-pure clean white in light mode, with a saturated blue primary.
const QUARTZ_LIGHT: AccentPalette = AccentPalette {
    background: "#ffffff",
    sidebar: "#f7f7f9",
    muted: "#f2f3f6",
    muted_foreground: "#636875",
    border: "#11182714",
    input_border: "#11182722",
    sidebar_border: "#11182710",
    accent: "#2f54eb0d",
    sidebar_accent: "#2f54eb14",
    secondary: "#eef0f5",
    secondary_hover: "#e4e7ef",
    secondary_active: "#d8dce8",
    primary: "#2f54eb",
    primary_foreground: "#ffffff",
    primary_hover: "#2342c8",
    primary_active: "#1a33a6",
    ring: "#7594ff",
    link: "#2546d0",
    link_hover: "#1a33a6",
    link_active: "#132682",
    selection: "#2f54eb28",
    drop_target: "#2f54eb24",
    switch: "#d1d5df",
    switch_thumb: "#ffffff",
};

/// Quartz: deep layered carbon in dark mode, with a bright blue primary.
const QUARTZ_DARK: AccentPalette = AccentPalette {
    background: "#111216",
    sidebar: "#0c0d10",
    muted: "#191b22",
    muted_foreground: "#949aa8",
    border: "#ffffff16",
    input_border: "#ffffff22",
    sidebar_border: "#ffffff10",
    accent: "#5b82ff18",
    sidebar_accent: "#5b82ff24",
    secondary: "#1f222b",
    secondary_hover: "#272b36",
    secondary_active: "#313644",
    primary: "#5b82ff",
    primary_foreground: "#ffffff",
    primary_hover: "#7093ff",
    primary_active: "#466ee8",
    ring: "#7aa0ff",
    link: "#80a4ff",
    link_hover: "#a6c0ff",
    link_active: "#5b82ff",
    selection: "#5b82ff38",
    drop_target: "#5b82ff2e",
    switch: "#2c313f",
    switch_thumb: "#ffffff",
};

fn palette_for(accent: AccentColor, dark: bool) -> Option<&'static AccentPalette> {
    match (accent, dark) {
        (AccentColor::Ink, _) => None,
        (AccentColor::Vermilion, false) => Some(&VERMILION_LIGHT),
        (AccentColor::Vermilion, true) => Some(&VERMILION_DARK),
        (AccentColor::Slate, false) => Some(&SLATE_LIGHT),
        (AccentColor::Slate, true) => Some(&SLATE_DARK),
        (AccentColor::Sage, false) => Some(&SAGE_LIGHT),
        (AccentColor::Sage, true) => Some(&SAGE_DARK),
        (AccentColor::Quartz, false) => Some(&QUARTZ_LIGHT),
        (AccentColor::Quartz, true) => Some(&QUARTZ_DARK),
    }
}

/// Preview color shown inside each accent swatch button in Settings → General.
pub fn accent_swatch(accent: AccentColor, dark: bool) -> Hsla {
    let packed = match (accent, dark) {
        (AccentColor::Ink, false) => 0x1c1b1aff,
        (AccentColor::Ink, true) => 0xe8e6e1ff,
        (AccentColor::Vermilion, false) => 0xc45134ff,
        (AccentColor::Vermilion, true) => 0xe06b4bff,
        (AccentColor::Slate, false) => 0x3d5a80ff,
        (AccentColor::Slate, true) => 0x6792ccff,
        (AccentColor::Sage, false) => 0x386654ff,
        (AccentColor::Sage, true) => 0x569c81ff,
        (AccentColor::Quartz, false) => 0x2f54ebff,
        (AccentColor::Quartz, true) => 0x5b82ffff,
    };
    Hsla::from(rgba(packed))
}

fn with_palette(base: &Rc<ThemeConfig>, palette: Option<&AccentPalette>, dark: bool) -> Rc<ThemeConfig> {
    let Some(p) = palette else {
        return Rc::clone(base);
    };
    let mut config = (**base).clone();
    let s = |hex: &'static str| Some(SharedString::from(hex));
    let c = &mut config.colors;
    c.background = s(p.background);
    c.sidebar = s(p.sidebar);
    c.muted = s(p.muted);
    c.muted_foreground = s(p.muted_foreground);
    c.border = s(p.border);
    c.input = s(p.input_border);
    c.window_border = s(p.border);
    c.sidebar_border = s(p.sidebar_border);
    c.title_bar_border = s(p.sidebar_border);
    c.status_bar_border = s(p.sidebar_border);
    c.accent = s(p.accent);
    c.sidebar_accent = s(p.sidebar_accent);
    c.list_hover = s(p.accent);
    c.list_active = s(p.sidebar_accent);
    c.list_active_border = s(p.border);
    c.table_hover = s(p.accent);
    c.table_active = s(p.sidebar_accent);
    c.table_active_border = s(p.border);
    c.table_row_border = s(p.sidebar_border);
    c.chart_grid = s(p.border);
    c.popover = s(p.muted);
    c.group_box = s(p.muted);
    c.group_box_title_foreground = s(p.muted_foreground);
    c.accordion = s(p.muted);
    c.secondary = s(p.secondary);
    c.secondary_hover = s(p.secondary_hover);
    c.secondary_active = s(p.secondary_active);
    c.skeleton = s(p.secondary);
    c.primary = s(p.primary);
    c.primary_foreground = s(p.primary_foreground);
    c.primary_hover = s(p.primary_hover);
    c.primary_active = s(p.primary_active);
    c.sidebar_primary = s(p.primary);
    c.sidebar_primary_foreground = s(p.primary_foreground);
    c.ring = s(p.ring);
    c.drag_border = s(p.ring);
    c.link = s(p.link);
    c.link_hover = s(p.link_hover);
    c.link_active = s(p.link_active);
    c.list_highlight_foreground = s(p.link);
    c.selection = s(p.selection);
    c.drop_target = s(p.drop_target);
    c.switch = s(p.switch);
    c.switch_thumb = s(p.switch_thumb);
    c.slider_bar = s(p.primary);
    c.slider_thumb = s(p.switch_thumb);
    c.progress_bar = s(p.primary);
    c.chart_1 = s(p.primary);
    c.chart_2 = s(p.ring);
    c.chart_3 = s(p.muted_foreground);
    if dark {
        c.list = s(p.background);
        c.table = s(p.background);
        c.list_even = s(p.sidebar);
        c.list_head = s(p.sidebar);
        c.table_even = s(p.sidebar);
        c.table_head = s(p.sidebar);
        c.title_bar = s(p.sidebar);
        c.status_bar = s(p.sidebar);
        c.tab_bar = s(p.sidebar);
        c.tab_bar_segmented = s(p.sidebar);
        c.tab_active = s(p.muted);
        c.description_list_label = s(p.sidebar);
    } else {
        c.list_even = s(p.muted);
        c.list_head = s(p.muted);
        c.table_even = s(p.muted);
        c.table_head = s(p.muted);
        c.title_bar = s(p.background);
        c.status_bar = s(p.background);
        c.tab_bar = s(p.muted);
        c.tab_bar_segmented = s(p.secondary);
        c.description_list_label = s(p.muted);
    }
    c.table_head_foreground = s(p.muted_foreground);
    c.tab_foreground = s(p.muted_foreground);
    c.description_list_label_foreground = s(p.muted_foreground);
    Rc::new(config)
}

#[derive(Deserialize, Default)]
struct RawHighlight {
    #[serde(rename = "editor.background", alias = "editor_background")]
    editor_background: Option<Hsla>,
    #[serde(rename = "editor.foreground", alias = "editor_foreground")]
    editor_foreground: Option<Hsla>,
    #[serde(rename = "editor.active_line.background", alias = "editor_active_line")]
    editor_active_line: Option<Hsla>,
    #[serde(rename = "editor.line_number", alias = "editor_line_number")]
    editor_line_number: Option<Hsla>,
    #[serde(rename = "editor.active_line_number", alias = "editor_active_line_number")]
    editor_active_line_number: Option<Hsla>,
    #[serde(rename = "editor.invisible", alias = "editor_invisible")]
    editor_invisible: Option<Hsla>,
}

#[derive(Deserialize)]
struct RawTheme {
    mode: Option<ThemeMode>,
    #[serde(default)]
    highlight: Option<RawHighlight>,
}

#[derive(Deserialize)]
struct RawThemeSet {
    themes: Vec<RawTheme>,
}

/// Read a highlight style from theme JSON. gpui-kit's syntect build uses its
/// fallback schema, which expects snake_case editor keys, while theme files use
/// the dotted Zed keys; read those fields directly and keep `ThemeSet` for syntax.
fn highlight_style(source: &str, mode: ThemeMode) -> Option<HighlightThemeStyle> {
    let set: ThemeSet = serde_json::from_str(source).ok()?;
    let mut style = set.themes.into_iter().find(|theme| theme.mode == mode)?.highlight?;
    let raw: RawThemeSet = serde_json::from_str(source).ok()?;
    let raw = raw.themes.into_iter().find(|theme| theme.mode == Some(mode))?.highlight.unwrap_or_default();
    style.editor_background = raw.editor_background;
    style.editor_foreground = raw.editor_foreground;
    style.editor_active_line = raw.editor_active_line;
    style.editor_line_number = raw.editor_line_number;
    style.editor_active_line_number = raw.editor_active_line_number;
    style.editor_invisible = raw.editor_invisible;
    // The gutter follows the editor surface instead of using a separate band color.
    style.editor_gutter_background = None;
    Some(style)
}

fn editor_source(theme: EditorTheme) -> &'static str {
    match theme {
        EditorTheme::Kith => THEME_JSON,
        EditorTheme::Ayu => include_str!("../assets/theme/editor/ayu.json"),
        EditorTheme::Flexoki => include_str!("../assets/theme/editor/flexoki.json"),
        EditorTheme::Catppuccin => include_str!("../assets/theme/editor/catppuccin.json"),
        EditorTheme::Gruvbox => include_str!("../assets/theme/editor/gruvbox.json"),
    }
}

fn with_highlight(base: Rc<ThemeConfig>, theme: EditorTheme, mode: ThemeMode) -> Rc<ThemeConfig> {
    let Some(highlight) = highlight_style(editor_source(theme), mode) else {
        return base;
    };
    let mut config = (*base).clone();
    config.highlight = Some(highlight);
    Rc::new(config)
}

/// Apply the coordinated light/dark palette for `accent`, the selected editor syntax theme,
/// and switch to `mode`.
pub(super) fn apply_palette(
    accent: AccentColor,
    editor_theme: EditorTheme,
    mode: ThemeMode,
    window: Option<&mut Window>,
    cx: &mut App,
) {
    let (light_base, dark_base) = {
        let registry = ThemeRegistry::global(cx);
        (registry.themes().get(LIGHT_THEME_NAME).cloned(), registry.themes().get(DARK_THEME_NAME).cloned())
    };
    if let (Some(light_base), Some(dark_base)) = (light_base, dark_base) {
        let light = with_palette(&light_base, palette_for(accent, false), false);
        let dark = with_palette(&dark_base, palette_for(accent, true), true);
        let light = with_highlight(light, editor_theme, ThemeMode::Light);
        let dark = with_highlight(dark, editor_theme, ThemeMode::Dark);
        Theme::update(cx, |theme| {
            theme.light_theme = light;
            theme.dark_theme = dark;
        });
    }
    Theme::change(mode, window, cx);
    soften_placeholder_color(cx);
}

pub(super) fn apply_sizes(prefs: kith_protocol::config::DisplayPrefs, cx: &mut App) {
    let scale = f32::from(prefs.ui_font_size) / tokens::UI_SIZE;
    Theme::update(cx, |theme| {
        theme.font_size = gpui_kit::px(tokens::BASE_REM * scale);
        theme.mono_font_size = gpui_kit::px(f32::from(prefs.code_font_size) / scale);
    });
}

/// Register bundled fonts and install the Kith themes. Follows `gpui_kit::init`.
pub fn init(cx: &mut App) {
    register_fonts(cx);
    install_theme(cx);
}

/// Register the fonts both clients ship. Web renders CJK glyphs uniformly via Canvas fallback.
pub fn register_fonts(cx: &mut App) {
    let fonts: Vec<Cow<'static, [u8]>> = vec![
        Cow::Borrowed(include_bytes!("../assets/fonts/InterVariable.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf")),
    ];
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        eprintln!("kith-ui: could not register bundled fonts: {error}");
    }
}

/// Load the two Kith themes into the registry and make them the active light and dark themes.
fn install_theme(cx: &mut App) {
    let registry = ThemeRegistry::global_mut(cx);
    if let Err(error) = registry.load_themes_from_str(THEME_JSON) {
        eprintln!("kith-ui: could not load assets/theme/kith.json: {error}");
        return;
    }
    let light = registry.themes().get(LIGHT_THEME_NAME).cloned();
    let dark = registry.themes().get(DARK_THEME_NAME).cloned();
    let (Some(light), Some(dark)) = (light, dark) else {
        eprintln!("kith-ui: theme file is missing {LIGHT_THEME_NAME} or {DARK_THEME_NAME}");
        return;
    };
    let light = with_highlight(light, EditorTheme::Kith, ThemeMode::Light);
    let dark = with_highlight(dark, EditorTheme::Kith, ThemeMode::Dark);
    let mode = ThemeMode::Light;
    Theme::update(cx, |theme| {
        theme.light_theme = light;
        theme.dark_theme = dark;
    });
    Theme::change(mode, None, cx);
    soften_placeholder_color(cx);
}

/// gpui-kit paints input placeholders with `muted.foreground`. Keep that token for secondary
/// copy in Kith views, and point the live theme at the fainter placeholder color.
fn soften_placeholder_color(cx: &mut App) {
    let muted = Theme::global(cx).muted_foreground;
    *TEXT_MUTED.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(muted);
    Theme::update(cx, |theme| {
        theme.muted_foreground = muted.opacity(FAINT_OPACITY);
    });
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;
    use gpui_kit as gpui;
    use gpui_kit::TestAppContext;
    use gpui_kit::component::{Theme, ThemeMode, ThemeSet, try_parse_color};

    #[test]
    fn both_themes_parse_and_match_the_design_tokens() {
        let set: ThemeSet = serde_json::from_str(THEME_JSON).expect("kith.json is valid theme JSON");
        assert_eq!(set.themes.len(), 2);
        let light = set.themes.iter().find(|theme| theme.mode == ThemeMode::Light).expect("light theme");
        let dark = set.themes.iter().find(|theme| theme.mode == ThemeMode::Dark).expect("dark theme");

        assert_eq!(light.name.as_ref(), LIGHT_THEME_NAME);
        assert_eq!(dark.name.as_ref(), DARK_THEME_NAME);
        assert_eq!(light.colors.background.as_deref(), Some("#f8f7f5"));
        assert_eq!(dark.colors.background.as_deref(), Some("#161617"));
        assert_eq!(light.colors.foreground.as_deref(), Some("#171615"));
        assert_eq!(dark.colors.foreground.as_deref(), Some("#f4f3ef"));
        assert_eq!(light.colors.border.as_deref(), Some("#17161517"));
        assert_eq!(dark.colors.border.as_deref(), Some("#ffffff17"));
        assert_eq!(light.colors.primary.as_deref(), Some("#1c1b1a"));
        assert_eq!(dark.colors.primary.as_deref(), Some("#e8e6e1"));
        assert_eq!(light.colors.button_danger.as_deref(), Some("#b82d35"));
        assert_eq!(light.colors.button_danger_foreground.as_deref(), Some("#ffffff"));
        assert_eq!(dark.colors.button_danger.as_deref(), Some("#f17471"));
        assert_eq!(dark.colors.button_danger_foreground.as_deref(), Some("#161617"));
        // The title bar paints the window controls' close button with `danger` as the hover
        // background and `danger_foreground` as the icon, so the two must stay readable.
        assert_eq!(light.colors.danger.as_deref(), Some("#b82d35"));
        assert_eq!(light.colors.danger_foreground.as_deref(), Some("#ffffff"));
        assert_eq!(light.colors.danger_active.as_deref(), Some("#8f2026"));
        assert_eq!(dark.colors.danger.as_deref(), Some("#f17471"));
        assert_eq!(dark.colors.danger_foreground.as_deref(), Some("#161617"));
        assert_eq!(dark.colors.danger_active.as_deref(), Some("#d95e5c"));
        assert_eq!(light.font_size, Some(16.));
        for theme in [&light, &dark] {
            assert_eq!(theme.radius, Some(tokens::CONTROL_RADIUS as usize));
            assert_eq!(theme.radius_lg, Some(tokens::CARD_RADIUS as usize));
            assert_eq!(theme.window_radius, Some(tokens::WINDOW_RADIUS as usize));
        }
        for theme in [&light, &dark] {
            let highlight = theme.highlight.as_ref().expect("highlight style");
            assert!(
                highlight.editor_gutter_background.is_none()
                    || highlight.editor_gutter_background == highlight.editor_background,
                "{} gutter background must match the editor background",
                theme.name
            );
        }
    }

    #[gpui::test]
    fn display_scales_controls_and_code_independently(cx: &mut TestAppContext) {
        use kith_protocol::config::DisplayPrefs;
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
            for (ui, code) in [(14, 13), (20, 10), (12, 24), (16, 15)] {
                apply_sizes(DisplayPrefs { ui_font_size: ui, code_font_size: code, ..Default::default() }, cx);
                let theme = Theme::global(cx);
                let kit = theme.kit();
                assert!((kit.ui_scale * tokens::UI_SIZE - f32::from(ui)).abs() < 0.01);
                assert!((f32::from(kit.code_size) - f32::from(code)).abs() < 0.01);
            }
        });
    }

    #[gpui::test]
    fn install_switches_the_active_theme_to_kith(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
            assert_eq!(Theme::global(cx).theme_name().as_ref(), LIGHT_THEME_NAME);
            assert_eq!(Theme::global(cx).background, try_parse_color("#f8f7f5").unwrap());
            assert_eq!(Theme::global(cx).foreground, try_parse_color("#171615").unwrap());
            assert_eq!(Theme::global(cx).success, try_parse_color("#137538").unwrap());
            assert_eq!(Theme::global(cx).danger, try_parse_color("#b82d35").unwrap());
            Theme::change(ThemeMode::Dark, None, cx);
            assert_eq!(Theme::global(cx).theme_name().as_ref(), DARK_THEME_NAME);
            assert_eq!(Theme::global(cx).success, try_parse_color("#6bd586").unwrap());
            assert_eq!(Theme::global(cx).danger, try_parse_color("#f17471").unwrap());
        });
    }

    /// WCAG contrast ratio between two opaque colors.
    fn contrast_ratio(a: Hsla, b: Hsla) -> f32 {
        fn luminance(color: Hsla) -> f32 {
            let rgb = color.to_rgb();
            let channel = |value: f32| {
                if value <= 0.03928 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * channel(rgb.r) + 0.7152 * channel(rgb.g) + 0.0722 * channel(rgb.b)
        }
        let (first, second) = (luminance(a), luminance(b));
        (first.max(second) + 0.05) / (first.min(second) + 0.05)
    }

    /// gpui-kit draws the Windows and Linux window close button's X with `danger_foreground` over
    /// `danger` while hovered and over `danger_active` while pressed.
    #[gpui::test]
    fn window_close_button_icon_stays_readable_over_its_hover_and_pressed_fill(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
            for mode in [ThemeMode::Light, ThemeMode::Dark] {
                Theme::change(mode, None, cx);
                let theme = Theme::global(cx);
                let icon = theme.danger_foreground;
                let hover = theme.danger;
                let pressed = theme.danger_active;
                assert!(contrast_ratio(icon, hover) >= 4.5, "{mode:?} close hover: {icon:?} on {hover:?}");
                assert!(contrast_ratio(icon, pressed) >= 4.5, "{mode:?} close pressed: {icon:?} on {pressed:?}");
            }
        });
    }

    #[test]
    fn bundled_editor_themes_expose_light_and_dark_highlights() {
        let cases = [
            (
                EditorTheme::Ayu,
                include_str!("../assets/theme/editor/ayu.json"),
                "Zed Industries",
                "Ayu Light",
                "Ayu Dark",
            ),
            (
                EditorTheme::Flexoki,
                include_str!("../assets/theme/editor/flexoki.json"),
                "kepano",
                "Flexoki Light",
                "Flexoki Dark",
            ),
            (
                EditorTheme::Catppuccin,
                include_str!("../assets/theme/editor/catppuccin.json"),
                "Catppuccino",
                "Catppuccin Latte",
                "Catppuccin Mocha",
            ),
            (
                EditorTheme::Gruvbox,
                include_str!("../assets/theme/editor/gruvbox.json"),
                "Pavel Pertsev",
                "Gruvbox Light",
                "Gruvbox Dark",
            ),
        ];
        for (theme, source, author, light_name, dark_name) in cases {
            let set: ThemeSet = serde_json::from_str(source).expect("bundled editor theme parses");
            assert_eq!(set.author.as_deref(), Some(author), "{theme:?}");
            assert_eq!(set.themes.len(), 2, "{theme:?}");
            assert_eq!(set.themes[0].name.as_ref(), light_name, "{theme:?}");
            assert_eq!(set.themes[0].mode, ThemeMode::Light, "{theme:?}");
            assert_eq!(set.themes[1].name.as_ref(), dark_name, "{theme:?}");
            assert_eq!(set.themes[1].mode, ThemeMode::Dark, "{theme:?}");
            for (mode, name) in [(ThemeMode::Light, light_name), (ThemeMode::Dark, dark_name)] {
                let highlight = highlight_style(source, mode).expect("highlight style");
                let variant = set.themes.iter().find(|variant| variant.name.as_ref() == name).unwrap();
                assert_eq!(variant.mode, mode, "{theme:?}");
                assert_eq!(variant.highlight.as_ref().map(|style| &style.syntax), Some(&highlight.syntax), "{theme:?}");
                assert!(highlight.editor_background.is_some(), "{theme:?}");
                assert!(highlight.editor_foreground.is_some(), "{theme:?}");
                assert!(highlight.editor_gutter_background.is_none(), "{theme:?}");
                assert!(highlight.syntax.keyword.is_some(), "{theme:?}");
                assert!(highlight.syntax.string.is_some(), "{theme:?}");
            }
        }
    }

    #[gpui::test]
    fn editor_theme_switches_syntax_colors_without_changing_surfaces(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
            let cases = [
                (EditorTheme::Kith, ThemeMode::Light, "#ffffff", "#f8f7f5"),
                (EditorTheme::Kith, ThemeMode::Dark, "#161616", "#161617"),
                (EditorTheme::Ayu, ThemeMode::Light, "#FCFCFC", "#f8f7f5"),
                (EditorTheme::Ayu, ThemeMode::Dark, "#0d1016", "#161617"),
                (EditorTheme::Flexoki, ThemeMode::Light, "#FFFCF0", "#f8f7f5"),
                (EditorTheme::Flexoki, ThemeMode::Dark, "#100F0F", "#161617"),
                (EditorTheme::Catppuccin, ThemeMode::Light, "#EFF1F5", "#f8f7f5"),
                (EditorTheme::Catppuccin, ThemeMode::Dark, "#181825", "#161617"),
                (EditorTheme::Gruvbox, ThemeMode::Light, "#fbf1c7", "#f8f7f5"),
                (EditorTheme::Gruvbox, ThemeMode::Dark, "#1d2021", "#161617"),
            ];
            for (editor_theme, mode, editor_bg, surface_bg) in cases {
                apply_palette(AccentColor::Ink, editor_theme, mode, None, cx);
                let theme = Theme::global(cx);
                assert_eq!(
                    theme.highlight_theme.style.editor_background,
                    Some(try_parse_color(editor_bg).unwrap()),
                    "{editor_theme:?} {mode:?} editor background"
                );
                assert_eq!(theme.background, try_parse_color(surface_bg).unwrap(), "{editor_theme:?} {mode:?} surface");
            }
        });
    }

    #[gpui::test]
    fn accent_palettes_coordinate_surfaces_and_primary_in_light_and_dark(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
            let cases = [
                (AccentColor::Ink, ThemeMode::Light, "#f8f7f5", "#eeece8", "#1c1b1a"),
                (AccentColor::Ink, ThemeMode::Dark, "#161617", "#101011", "#e8e6e1"),
                (AccentColor::Vermilion, ThemeMode::Light, "#fbf7f3", "#f2e9e1", "#c45134"),
                (AccentColor::Vermilion, ThemeMode::Dark, "#1f1715", "#16100e", "#e06b4b"),
                (AccentColor::Slate, ThemeMode::Light, "#f5f7fb", "#e7ecf4", "#3d5a80"),
                (AccentColor::Slate, ThemeMode::Dark, "#131924", "#0d121b", "#6792cc"),
                (AccentColor::Sage, ThemeMode::Light, "#f5f9f6", "#e6efe9", "#386654"),
                (AccentColor::Sage, ThemeMode::Dark, "#121c18", "#0c1411", "#569c81"),
                (AccentColor::Quartz, ThemeMode::Light, "#ffffff", "#f7f7f9", "#2f54eb"),
                (AccentColor::Quartz, ThemeMode::Dark, "#111216", "#0c0d10", "#5b82ff"),
            ];
            for (accent, mode, bg, sidebar, primary) in cases {
                apply_palette(accent, EditorTheme::Kith, mode, None, cx);
                let theme = Theme::global(cx);
                assert_eq!(theme.background, try_parse_color(bg).unwrap(), "{accent:?} {mode:?} bg");
                assert_eq!(theme.sidebar, try_parse_color(sidebar).unwrap(), "{accent:?} {mode:?} sidebar");
                assert_eq!(theme.primary, try_parse_color(primary).unwrap(), "{accent:?} {mode:?} primary");
            }
        });
    }
}
