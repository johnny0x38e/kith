//! Kith's gpui-kit theme, bundled fonts, coordinated accent palettes, and extra tokens.
//!
//! Call [`init`] right after `gpui_kit::init`, before the first frame. It registers Inter and
//! JetBrains Mono and installs the `Kith Light` / `Kith Dark` themes from
//! `assets/theme/kith.json`.

pub mod tokens;

use gpui_kit::component::highlighter::HighlightThemeStyle;
use gpui_kit::component::{Theme, ThemeConfig, ThemeMode, ThemeRegistry, ThemeSet, ThemeToken};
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

#[derive(Clone, Copy)]
struct ModalOverlay(Hsla);

impl gpui_kit::Global for ModalOverlay {}

/// Secondary text color from the active theme, before placeholder softening.
pub(super) fn text_muted(theme: &Theme) -> Hsla {
    TEXT_MUTED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).unwrap_or(theme.muted_foreground)
}

/// Modal backdrop tint redirected from `theme.overlay` so it paints inside the rounded window frame.
pub(super) fn modal_overlay_color(cx: &App) -> Hsla {
    cx.try_global::<ModalOverlay>().map_or_else(|| Theme::global(cx).overlay, |saved| saved.0)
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
    /// Text ink for body copy, sidebar rows, popovers, and tabs.
    foreground: &'static str,
    /// Light-mode list, table, and composer surface. Dark mode keeps the canvas color.
    list: &'static str,
    caret: &'static str,
    scrollbar_thumb: &'static str,
    scrollbar_thumb_hover: &'static str,
    /// Diff addition tint and gutter bar.
    success: &'static str,
    /// Added-line counts, A badges, and the healthy status dot.
    success_foreground: &'static str,
}

/// Ink: warm paper and charcoal. The base Kith surfaces, with a deeper diff-addition green in
/// light mode so added-line counts stay readable.
const INK_LIGHT: AccentPalette = AccentPalette {
    background: "#f8f7f5",
    sidebar: "#eeece8",
    muted: "#fcfbfa",
    muted_foreground: "#63615e",
    border: "#17161517",
    input_border: "#1716151c",
    sidebar_border: "#17161514",
    accent: "#1716150a",
    sidebar_accent: "#17161510",
    secondary: "#f1efec",
    secondary_hover: "#e8e5e0",
    secondary_active: "#dcd8d2",
    primary: "#1c1b1a",
    primary_foreground: "#faf9f7",
    primary_hover: "#32302e",
    primary_active: "#0e0e0d",
    ring: "#8a8680",
    link: "#2b2927",
    link_hover: "#141312",
    link_active: "#474440",
    selection: "#1c1b1a24",
    drop_target: "#1c1b1a26",
    switch: "#d6d3ce",
    switch_thumb: "#ffffff",
    foreground: "#171615",
    list: "#ffffff",
    caret: "#171615",
    scrollbar_thumb: "#17161529",
    scrollbar_thumb_hover: "#17161542",
    success: "#137538",
    success_foreground: "#12652f",
};

/// Ink: neutral charcoal surfaces in dark mode.
const INK_DARK: AccentPalette = AccentPalette {
    background: "#161617",
    sidebar: "#101011",
    muted: "#1f1f21",
    muted_foreground: "#9e9b96",
    border: "#ffffff17",
    input_border: "#ffffff1c",
    sidebar_border: "#ffffff14",
    accent: "#ffffff0f",
    sidebar_accent: "#ffffff17",
    secondary: "#29292c",
    secondary_hover: "#333337",
    secondary_active: "#45454a",
    primary: "#e8e6e1",
    primary_foreground: "#161617",
    primary_hover: "#f5f4f0",
    primary_active: "#d4d1ca",
    ring: "#9e9b96",
    link: "#d6d3cd",
    link_hover: "#f4f3ef",
    link_active: "#bab6ae",
    selection: "#e8e6e133",
    drop_target: "#e8e6e12e",
    switch: "#56565b",
    switch_thumb: "#161617",
    foreground: "#f4f3ef",
    list: "#161617",
    caret: "#f4f3ef",
    scrollbar_thumb: "#ffffff2e",
    scrollbar_thumb_hover: "#ffffff4a",
    success: "#6bd586",
    success_foreground: "#6bd586",
};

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
    foreground: "#231a16",
    list: "#fffdfc",
    caret: "#c45134",
    scrollbar_thumb: "#231a1629",
    scrollbar_thumb_hover: "#231a1642",
    success: "#2f6b34",
    success_foreground: "#2a6330",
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
    foreground: "#f6eee9",
    list: "#1f1715",
    caret: "#e06b4b",
    scrollbar_thumb: "#f6eee92e",
    scrollbar_thumb_hover: "#f6eee94a",
    success: "#8ccf7e",
    success_foreground: "#93d486",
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
    foreground: "#171c25",
    list: "#fcfdff",
    caret: "#3d5a80",
    scrollbar_thumb: "#171c2529",
    scrollbar_thumb_hover: "#171c2542",
    success: "#1d6b45",
    success_foreground: "#1a6641",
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
    foreground: "#e9eef7",
    list: "#131924",
    caret: "#6792cc",
    scrollbar_thumb: "#e9eef72e",
    scrollbar_thumb_hover: "#e9eef74a",
    success: "#6fd39a",
    success_foreground: "#74d6a0",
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
    foreground: "#16201b",
    list: "#fcfefc",
    caret: "#386654",
    scrollbar_thumb: "#16201b29",
    scrollbar_thumb_hover: "#16201b42",
    success: "#1f6a3c",
    success_foreground: "#1c6538",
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
    foreground: "#eaf2ee",
    list: "#121c18",
    caret: "#569c81",
    scrollbar_thumb: "#eaf2ee2e",
    scrollbar_thumb_hover: "#eaf2ee4a",
    success: "#7fd6a0",
    success_foreground: "#86dba7",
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
    foreground: "#171615",
    list: "#ffffff",
    caret: "#2f54eb",
    scrollbar_thumb: "#17161529",
    scrollbar_thumb_hover: "#17161542",
    success: "#137538",
    success_foreground: "#12652f",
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
    foreground: "#f4f3ef",
    list: "#111216",
    caret: "#5b82ff",
    scrollbar_thumb: "#ffffff2e",
    scrollbar_thumb_hover: "#ffffff4a",
    success: "#6bd586",
    success_foreground: "#6bd586",
};

/// Amber: warm parchment and aged paper in light mode, with an antique bronze accent.
const AMBER_LIGHT: AccentPalette = AccentPalette {
    background: "#f7f2e7",
    sidebar: "#ece3d1",
    muted: "#fdfbf6",
    muted_foreground: "#6b5d49",
    border: "#4a38181a",
    input_border: "#4a381824",
    sidebar_border: "#4a381814",
    accent: "#8a5a1210",
    sidebar_accent: "#8a5a121c",
    secondary: "#f0e7d6",
    secondary_hover: "#e7dcc6",
    secondary_active: "#dbcdb2",
    primary: "#8a5a12",
    primary_foreground: "#fffaf2",
    primary_hover: "#744b0e",
    primary_active: "#5e3c0a",
    ring: "#c49a55",
    link: "#7a4f10",
    link_hover: "#5e3c0a",
    link_active: "#4a2f07",
    selection: "#8a5a1230",
    drop_target: "#8a5a122b",
    switch: "#ddd0b6",
    switch_thumb: "#fffdf8",
    foreground: "#1f1a13",
    list: "#fffdf8",
    caret: "#8a5a12",
    scrollbar_thumb: "#1f1a1329",
    scrollbar_thumb_hover: "#1f1a1342",
    success: "#3d6b32",
    success_foreground: "#35612c",
};

/// Amber: roasted espresso surfaces in dark mode, with a muted honey-gold accent.
const AMBER_DARK: AccentPalette = AccentPalette {
    background: "#1b1713",
    sidebar: "#13100c",
    muted: "#26211b",
    muted_foreground: "#bba98f",
    border: "#f0d7ae24",
    input_border: "#f0d7ae2c",
    sidebar_border: "#f0d7ae1c",
    accent: "#d9a44f1c",
    sidebar_accent: "#d9a44f2b",
    secondary: "#332c23",
    secondary_hover: "#40372b",
    secondary_active: "#4f4435",
    primary: "#d9a44f",
    primary_foreground: "#1b1713",
    primary_hover: "#e4b566",
    primary_active: "#c4923d",
    ring: "#e0b56a",
    link: "#e3b96f",
    link_hover: "#f0d09a",
    link_active: "#d9a44f",
    selection: "#d9a44f40",
    drop_target: "#d9a44f36",
    switch: "#4a4033",
    switch_thumb: "#1b1713",
    foreground: "#f2ebdf",
    list: "#1b1713",
    caret: "#d9a44f",
    scrollbar_thumb: "#f2ebdf2e",
    scrollbar_thumb_hover: "#f2ebdf4a",
    success: "#9cbe72",
    success_foreground: "#a8c87e",
};

/// Iris: cool porcelain with a faint lilac cast in light mode, with a muted iris-violet accent.
const IRIS_LIGHT: AccentPalette = AccentPalette {
    background: "#f6f4f8",
    sidebar: "#eae6f1",
    muted: "#fcfbfe",
    muted_foreground: "#615a70",
    border: "#2a21401a",
    input_border: "#2a214024",
    sidebar_border: "#2a214014",
    accent: "#5e4b8b10",
    sidebar_accent: "#5e4b8b1c",
    secondary: "#ece8f3",
    secondary_hover: "#e1dcea",
    secondary_active: "#d3cce0",
    primary: "#5e4b8b",
    primary_foreground: "#ffffff",
    primary_hover: "#4e3d76",
    primary_active: "#403162",
    ring: "#9a8bc0",
    link: "#554380",
    link_hover: "#403162",
    link_active: "#31264c",
    selection: "#5e4b8b30",
    drop_target: "#5e4b8b2b",
    switch: "#d2ccde",
    switch_thumb: "#ffffff",
    foreground: "#1b1822",
    list: "#ffffff",
    caret: "#5e4b8b",
    scrollbar_thumb: "#1b182229",
    scrollbar_thumb_hover: "#1b182242",
    success: "#2c6b56",
    success_foreground: "#276250",
};

/// Iris: deep aubergine-charcoal surfaces in dark mode, with a soft wisteria accent.
const IRIS_DARK: AccentPalette = AccentPalette {
    background: "#17151d",
    sidebar: "#100e16",
    muted: "#211e2a",
    muted_foreground: "#a9a2bc",
    border: "#cfc4ee24",
    input_border: "#cfc4ee2c",
    sidebar_border: "#cfc4ee1c",
    accent: "#a995dc1c",
    sidebar_accent: "#a995dc2b",
    secondary: "#2b2738",
    secondary_hover: "#363147",
    secondary_active: "#433d57",
    primary: "#a995dc",
    primary_foreground: "#17151d",
    primary_hover: "#b9a7e6",
    primary_active: "#9480c9",
    ring: "#bbaaea",
    link: "#bfb0ea",
    link_hover: "#d4c9f2",
    link_active: "#a995dc",
    selection: "#a995dc42",
    drop_target: "#a995dc38",
    switch: "#433d57",
    switch_thumb: "#17151d",
    foreground: "#eeebf4",
    list: "#17151d",
    caret: "#a995dc",
    scrollbar_thumb: "#eeebf42e",
    scrollbar_thumb_hover: "#eeebf44a",
    success: "#7dcaa8",
    success_foreground: "#86d1b0",
};

/// Snow: pure neutral white canvas and light gray sidebar in light mode, with a charcoal primary.
const SNOW_LIGHT: AccentPalette = AccentPalette {
    background: "#ffffff",
    sidebar: "#f7f7f7",
    muted: "#fafafa",
    muted_foreground: "#5c5c5c",
    border: "#00000014",
    input_border: "#0000001f",
    sidebar_border: "#00000012",
    accent: "#0000000a",
    sidebar_accent: "#00000012",
    secondary: "#f5f5f5",
    secondary_hover: "#eeeeee",
    secondary_active: "#e5e5e5",
    primary: "#171717",
    primary_foreground: "#ffffff",
    primary_hover: "#2e2e2e",
    primary_active: "#0a0a0a",
    ring: "#a3a3a3",
    link: "#404040",
    link_hover: "#171717",
    link_active: "#000000",
    selection: "#0000001f",
    drop_target: "#0000001a",
    switch: "#d4d4d4",
    switch_thumb: "#ffffff",
    foreground: "#171717",
    list: "#ffffff",
    caret: "#171717",
    scrollbar_thumb: "#17171729",
    scrollbar_thumb_hover: "#17171742",
    success: "#137538",
    success_foreground: "#12652f",
};

/// Snow: pure neutral near-black canvas in dark mode, with a near-white primary.
const SNOW_DARK: AccentPalette = AccentPalette {
    background: "#111111",
    sidebar: "#0a0a0a",
    muted: "#1a1a1a",
    muted_foreground: "#a1a1a1",
    border: "#ffffff1a",
    input_border: "#ffffff24",
    sidebar_border: "#ffffff14",
    accent: "#ffffff12",
    sidebar_accent: "#ffffff1a",
    secondary: "#242424",
    secondary_hover: "#2e2e2e",
    secondary_active: "#3a3a3a",
    primary: "#f5f5f5",
    primary_foreground: "#111111",
    primary_hover: "#ffffff",
    primary_active: "#e5e5e5",
    ring: "#737373",
    link: "#d4d4d4",
    link_hover: "#f5f5f5",
    link_active: "#a1a1a1",
    selection: "#ffffff2e",
    drop_target: "#ffffff26",
    switch: "#56565b",
    switch_thumb: "#111111",
    foreground: "#f5f5f5",
    list: "#111111",
    caret: "#f5f5f5",
    scrollbar_thumb: "#ffffff2e",
    scrollbar_thumb_hover: "#ffffff4a",
    success: "#6bd586",
    success_foreground: "#6bd586",
};

/// Fjord: cool brushed-mineral surfaces with a deep petrol-teal accent.
const FJORD_LIGHT: AccentPalette = AccentPalette {
    background: "#f4f6f7",
    sidebar: "#e8ebee",
    muted: "#ffffff",
    muted_foreground: "#525e66",
    border: "#14191c1c",
    input_border: "#14191c29",
    sidebar_border: "#14191c14",
    accent: "#0e5f680f",
    sidebar_accent: "#0e5f681a",
    secondary: "#eaedf0",
    secondary_hover: "#dfe4e8",
    secondary_active: "#d2d8de",
    primary: "#0f646e",
    primary_foreground: "#ffffff",
    primary_hover: "#0b525b",
    primary_active: "#084047",
    ring: "#4a9da6",
    link: "#0d5c66",
    link_hover: "#084047",
    link_active: "#063036",
    selection: "#0f646e2b",
    drop_target: "#0f646e24",
    switch: "#c7cfd6",
    switch_thumb: "#ffffff",
    foreground: "#14191c",
    list: "#ffffff",
    caret: "#0f646e",
    scrollbar_thumb: "#14191c29",
    scrollbar_thumb_hover: "#14191c45",
    success: "#1b6e4b",
    success_foreground: "#176042",
};

/// Fjord: matte dark basalt surfaces with a calm fjord-teal accent.
const FJORD_DARK: AccentPalette = AccentPalette {
    background: "#121518",
    sidebar: "#0c0e10",
    muted: "#191d21",
    muted_foreground: "#8e9aa3",
    border: "#dce7f01c",
    input_border: "#dce7f029",
    sidebar_border: "#dce7f014",
    accent: "#4bc0c817",
    sidebar_accent: "#4bc0c824",
    secondary: "#22282d",
    secondary_hover: "#2b333a",
    secondary_active: "#353f47",
    primary: "#4bc0c8",
    primary_foreground: "#0c1416",
    primary_hover: "#62cdd4",
    primary_active: "#38aeb6",
    ring: "#6ed2d9",
    link: "#62cdd4",
    link_hover: "#8ae0e6",
    link_active: "#4bc0c8",
    selection: "#4bc0c83b",
    drop_target: "#4bc0c830",
    switch: "#343e46",
    switch_thumb: "#0c1416",
    foreground: "#eef1f3",
    list: "#121518",
    caret: "#4bc0c8",
    scrollbar_thumb: "#eef1f329",
    scrollbar_thumb_hover: "#eef1f345",
    success: "#5ec98f",
    success_foreground: "#68d198",
};

/// Garnet: warm gallery limestone surfaces with a deep Bordeaux garnet accent.
const GARNET_LIGHT: AccentPalette = AccentPalette {
    background: "#f6f4f1",
    sidebar: "#ece9e5",
    muted: "#ffffff",
    muted_foreground: "#62595b",
    border: "#1f16181a",
    input_border: "#1f161826",
    sidebar_border: "#1f161812",
    accent: "#8424380d",
    sidebar_accent: "#84243817",
    secondary: "#eeebe7",
    secondary_hover: "#e4dfd9",
    secondary_active: "#d8d1c9",
    primary: "#842438",
    primary_foreground: "#fffafb",
    primary_hover: "#6e1c2e",
    primary_active: "#591524",
    ring: "#b86476",
    link: "#7a2033",
    link_hover: "#591524",
    link_active: "#450f1b",
    selection: "#84243829",
    drop_target: "#84243822",
    switch: "#d4ccca",
    switch_thumb: "#ffffff",
    foreground: "#1a1617",
    list: "#ffffff",
    caret: "#842438",
    scrollbar_thumb: "#1a161729",
    scrollbar_thumb_hover: "#1a161745",
    success: "#2a6b48",
    success_foreground: "#245e3f",
};

/// Garnet: smoked obsidian-charcoal surfaces with a rose-garnet accent.
const GARNET_DARK: AccentPalette = AccentPalette {
    background: "#161415",
    sidebar: "#0f0d0e",
    muted: "#1f1c1e",
    muted_foreground: "#a3989b",
    border: "#f2dfe31a",
    input_border: "#f2dfe326",
    sidebar_border: "#f2dfe312",
    accent: "#d96c821a",
    sidebar_accent: "#d96c8226",
    secondary: "#292528",
    secondary_hover: "#332e32",
    secondary_active: "#3f393e",
    primary: "#d96c82",
    primary_foreground: "#161113",
    primary_hover: "#e38094",
    primary_active: "#c4586e",
    ring: "#e3889b",
    link: "#e38598",
    link_hover: "#f0a5b4",
    link_active: "#d96c82",
    selection: "#d96c823d",
    drop_target: "#d96c8230",
    switch: "#433a3e",
    switch_thumb: "#161113",
    foreground: "#f3efee",
    list: "#161415",
    caret: "#d96c82",
    scrollbar_thumb: "#f3efee29",
    scrollbar_thumb_hover: "#f3efee45",
    success: "#74c993",
    success_foreground: "#7fd19d",
};

/// Cloud: pure white canvas with a soft neutral sidebar and clear blue accent.
const CLOUD_LIGHT: AccentPalette = AccentPalette {
    background: "#ffffff",
    sidebar: "#f9f9f9",
    muted: "#f9f9f9",
    muted_foreground: "#5d5d5d",
    border: "#00000014",
    input_border: "#0000001c",
    sidebar_border: "#00000012",
    accent: "#0000000a",
    sidebar_accent: "#0000000e",
    secondary: "#f4f4f4",
    secondary_hover: "#ececec",
    secondary_active: "#e3e3e3",
    primary: "#1170d1",
    primary_foreground: "#ffffff",
    primary_hover: "#0e60b5",
    primary_active: "#0b5099",
    ring: "#5da0e8",
    link: "#0f62b8",
    link_hover: "#0b4e94",
    link_active: "#083c73",
    selection: "#1170d12b",
    drop_target: "#1170d126",
    switch: "#d4d4d4",
    switch_thumb: "#ffffff",
    foreground: "#0d0d0d",
    list: "#ffffff",
    caret: "#0d0d0d",
    scrollbar_thumb: "#0d0d0d29",
    scrollbar_thumb_hover: "#0d0d0d42",
    success: "#137538",
    success_foreground: "#12652f",
};

/// Cloud: neutral charcoal canvas with a lifted sidebar and clear blue accent.
const CLOUD_DARK: AccentPalette = AccentPalette {
    background: "#202020",
    sidebar: "#282828",
    muted: "#2a2a2a",
    muted_foreground: "#a3a3a3",
    border: "#ffffff14",
    input_border: "#ffffff1c",
    sidebar_border: "#ffffff12",
    accent: "#ffffff0d",
    sidebar_accent: "#ffffff16",
    secondary: "#303030",
    secondary_hover: "#3a3a3a",
    secondary_active: "#454545",
    primary: "#2589e8",
    primary_foreground: "#ffffff",
    primary_hover: "#3a98f0",
    primary_active: "#1876d2",
    ring: "#6ab0f5",
    link: "#6db4f7",
    link_hover: "#94c9fa",
    link_active: "#3a98f0",
    selection: "#2589e840",
    drop_target: "#2589e833",
    switch: "#525252",
    switch_thumb: "#ffffff",
    foreground: "#ececec",
    list: "#202020",
    caret: "#ececec",
    scrollbar_thumb: "#ffffff2e",
    scrollbar_thumb_hover: "#ffffff4a",
    success: "#6bd586",
    success_foreground: "#6bd586",
};

fn palette_for(accent: AccentColor, dark: bool) -> Option<&'static AccentPalette> {
    match (accent, dark) {
        (AccentColor::Ink, false) => Some(&INK_LIGHT),
        (AccentColor::Ink, true) => Some(&INK_DARK),
        (AccentColor::Vermilion, false) => Some(&VERMILION_LIGHT),
        (AccentColor::Vermilion, true) => Some(&VERMILION_DARK),
        (AccentColor::Slate, false) => Some(&SLATE_LIGHT),
        (AccentColor::Slate, true) => Some(&SLATE_DARK),
        (AccentColor::Sage, false) => Some(&SAGE_LIGHT),
        (AccentColor::Sage, true) => Some(&SAGE_DARK),
        (AccentColor::Quartz, false) => Some(&QUARTZ_LIGHT),
        (AccentColor::Quartz, true) => Some(&QUARTZ_DARK),
        (AccentColor::Amber, false) => Some(&AMBER_LIGHT),
        (AccentColor::Amber, true) => Some(&AMBER_DARK),
        (AccentColor::Iris, false) => Some(&IRIS_LIGHT),
        (AccentColor::Iris, true) => Some(&IRIS_DARK),
        (AccentColor::Snow, false) => Some(&SNOW_LIGHT),
        (AccentColor::Snow, true) => Some(&SNOW_DARK),
        (AccentColor::Fjord, false) => Some(&FJORD_LIGHT),
        (AccentColor::Fjord, true) => Some(&FJORD_DARK),
        (AccentColor::Garnet, false) => Some(&GARNET_LIGHT),
        (AccentColor::Garnet, true) => Some(&GARNET_DARK),
        (AccentColor::Cloud, false) => Some(&CLOUD_LIGHT),
        (AccentColor::Cloud, true) => Some(&CLOUD_DARK),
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
        (AccentColor::Amber, false) => 0x8a5a12ff,
        (AccentColor::Amber, true) => 0xd9a44fff,
        (AccentColor::Iris, false) => 0x5e4b8bff,
        (AccentColor::Iris, true) => 0xa995dcff,
        (AccentColor::Snow, false) => 0xe5e5e5ff,
        (AccentColor::Snow, true) => 0xffffffff,
        (AccentColor::Fjord, false) => 0x0f646eff,
        (AccentColor::Fjord, true) => 0x4bc0c8ff,
        (AccentColor::Garnet, false) => 0x842438ff,
        (AccentColor::Garnet, true) => 0xd96c82ff,
        (AccentColor::Cloud, false) => 0x1170d1ff,
        (AccentColor::Cloud, true) => 0x2589e8ff,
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
    c.foreground = s(p.foreground);
    c.sidebar_foreground = s(p.foreground);
    c.popover_foreground = s(p.foreground);
    c.secondary_foreground = s(p.foreground);
    c.accent_foreground = s(p.foreground);
    c.sidebar_accent_foreground = s(p.foreground);
    c.tab_active_foreground = s(p.foreground);
    c.group_box_foreground = s(p.foreground);
    if !dark {
        c.list = s(p.list);
        c.table = s(p.list);
    }
    c.caret = s(p.caret);
    c.scrollbar_thumb = s(p.scrollbar_thumb);
    c.scrollbar_thumb_hover = s(p.scrollbar_thumb_hover);
    c.success = s(p.success);
    c.success_foreground = s(p.success_foreground);
    c.chart_4 = s(p.success);
    c.chart_bullish = s(p.success);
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
    redirect_modal_overlay(cx);
    apply_scrollbar_inset(cx);
}

/// Toggle whether `Root` and `Sidebar` paint their rendered background transparently while
/// keeping `theme.colors.background` and `theme.colors.sidebar` as opaque representative colors.
pub fn set_surface_transparency(transparent_root: bool, transparent_sidebar: bool, cx: &mut App) {
    Theme::update(cx, |theme| {
        let bg = theme.colors.background;
        let sb = theme.colors.sidebar;
        theme.tokens.background =
            ThemeToken::new(bg, if transparent_root { gpui_kit::transparent_black().into() } else { bg.into() });
        theme.tokens.sidebar =
            ThemeToken::new(sb, if transparent_sidebar { gpui_kit::transparent_black().into() } else { sb.into() });
    });
}

pub(super) fn apply_sizes(prefs: kith_protocol::config::DisplayPrefs, cx: &mut App) {
    let scale = f32::from(prefs.ui_font_size) / tokens::UI_SIZE;
    Theme::update(cx, |theme| {
        theme.font_size = gpui_kit::px(tokens::BASE_REM * scale);
        theme.mono_font_size = gpui_kit::px(f32::from(prefs.code_font_size) / scale);
    });
    apply_scrollbar_inset(cx);
}

/// Register bundled fonts and install the Kith themes. Follows `gpui_kit::init`.
pub fn init(cx: &mut App) {
    register_fonts(cx);
    install_theme(cx);
    gpui_kit::base::Root::register_plugin::<ModalOverlayPlugin>(cx, |_, _| ModalOverlayPlugin);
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
        theme.notification.placement = gpui_kit::Anchor::TopCenter;
    });
    Theme::change(mode, None, cx);
    soften_placeholder_color(cx);
    redirect_modal_overlay(cx);
    apply_scrollbar_inset(cx);
    cx.observe_global::<Theme>(apply_scrollbar_inset).detach();
}

/// `gpui-component` paints dialog backdrops via `anchored()`/`deferred()` outside `WindowBorder`'s
/// rounded clip. Save `theme.overlay` and clear it on the theme so `ModalOverlayPlugin` paints the
/// scrim inside `#root` with `window_corner_radii`, while `Dialog` keeps click-to-close, Escape,
/// focus trap, and occlusion intact.
fn redirect_modal_overlay(cx: &mut App) {
    let overlay = Theme::global(cx).overlay;
    if overlay.a > 0. {
        cx.set_global(ModalOverlay(overlay));
        Theme::update(cx, |theme| {
            theme.overlay = gpui_kit::transparent_black();
        });
    }
}

struct ModalOverlayPlugin;

impl gpui_kit::Render for ModalOverlayPlugin {
    fn render(&mut self, _: &mut Window, _: &mut gpui_kit::Context<Self>) -> impl gpui_kit::IntoElement {
        gpui_kit::Empty
    }
}

impl gpui_kit::base::RootPlugin for ModalOverlayPlugin {
    fn has_open_layers(&self, _: &App) -> bool {
        false
    }

    fn style(&self, surface: &mut gpui_kit::Stateful<gpui_kit::Div>, _: &mut Window, _: &mut App) {
        use gpui_kit::{IntoElement as _, ParentElement as _, Styled as _};

        let scrim = gpui_kit::canvas(
            |bounds, window, cx| {
                use gpui_kit::component::WindowExt as _;
                if window.has_active_dialog(cx) || window.has_active_sheet(cx) {
                    let overlay = modal_overlay_color(cx);
                    if overlay.a > 0. {
                        return Some((bounds, overlay, gpui_kit::component::window_corner_radii(window, cx)));
                    }
                }
                None
            },
            |_, state, window, _| {
                if let Some((bounds, overlay, radii)) = state {
                    let mut quad = gpui_kit::fill(bounds, overlay);
                    quad.corner_radii = radii;
                    window.paint_quad(quad);
                }
            },
        )
        .absolute()
        .inset_0();
        surface.extend([scrim.into_any_element()]);
    }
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

/// Keep every scrollbar thumb 2px from its container edge across resting, hover, and active states.
fn apply_scrollbar_inset(cx: &mut App) {
    let inset = gpui_kit::px(tokens::SCROLLBAR_THUMB_INSET);
    let base = gpui_kit::base::Theme::global_mut(cx);
    let styles = base
        .scrollbar
        .styles()
        .clone()
        .thumb(|style| style.inset(inset))
        .thumb_hover(|style| style.inset(inset))
        .thumb_active(|style| style.inset(inset));
    base.scrollbar = base.scrollbar.clone().with_styles(styles);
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
    fn notifications_use_top_center_placement(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
            assert_eq!(Theme::global(cx).notification.placement, gpui_kit::Anchor::TopCenter);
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
                (AccentColor::Amber, ThemeMode::Light, "#f7f2e7", "#ece3d1", "#8a5a12"),
                (AccentColor::Amber, ThemeMode::Dark, "#1b1713", "#13100c", "#d9a44f"),
                (AccentColor::Iris, ThemeMode::Light, "#f6f4f8", "#eae6f1", "#5e4b8b"),
                (AccentColor::Iris, ThemeMode::Dark, "#17151d", "#100e16", "#a995dc"),
                (AccentColor::Snow, ThemeMode::Light, "#ffffff", "#f7f7f7", "#171717"),
                (AccentColor::Snow, ThemeMode::Dark, "#111111", "#0a0a0a", "#f5f5f5"),
                (AccentColor::Fjord, ThemeMode::Light, "#f4f6f7", "#e8ebee", "#0f646e"),
                (AccentColor::Fjord, ThemeMode::Dark, "#121518", "#0c0e10", "#4bc0c8"),
                (AccentColor::Garnet, ThemeMode::Light, "#f6f4f1", "#ece9e5", "#842438"),
                (AccentColor::Garnet, ThemeMode::Dark, "#161415", "#0f0d0e", "#d96c82"),
                (AccentColor::Cloud, ThemeMode::Light, "#ffffff", "#f9f9f9", "#1170d1"),
                (AccentColor::Cloud, ThemeMode::Dark, "#202020", "#282828", "#2589e8"),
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

    /// Composites a translucent color over an opaque background.
    fn composite(tint: Hsla, background: Hsla, opacity: f32) -> Hsla {
        let (tint, background) = (tint.to_rgb(), background.to_rgb());
        let mix = |a: f32, b: f32| a * opacity + b * (1. - opacity);
        gpui_kit::Rgba {
            r: mix(tint.r, background.r),
            g: mix(tint.g, background.g),
            b: mix(tint.b, background.b),
            a: 1.,
        }
        .into()
    }

    #[gpui::test]
    fn every_palette_keeps_text_and_diff_additions_readable_in_light_and_dark(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
            let expected = [
                (AccentColor::Ink, ThemeMode::Light, "#171615", "#12652f"),
                (AccentColor::Ink, ThemeMode::Dark, "#f4f3ef", "#6bd586"),
                (AccentColor::Vermilion, ThemeMode::Light, "#231a16", "#2a6330"),
                (AccentColor::Vermilion, ThemeMode::Dark, "#f6eee9", "#93d486"),
                (AccentColor::Slate, ThemeMode::Light, "#171c25", "#1a6641"),
                (AccentColor::Slate, ThemeMode::Dark, "#e9eef7", "#74d6a0"),
                (AccentColor::Sage, ThemeMode::Light, "#16201b", "#1c6538"),
                (AccentColor::Sage, ThemeMode::Dark, "#eaf2ee", "#86dba7"),
                (AccentColor::Quartz, ThemeMode::Light, "#171615", "#12652f"),
                (AccentColor::Quartz, ThemeMode::Dark, "#f4f3ef", "#6bd586"),
                (AccentColor::Amber, ThemeMode::Light, "#1f1a13", "#35612c"),
                (AccentColor::Amber, ThemeMode::Dark, "#f2ebdf", "#a8c87e"),
                (AccentColor::Iris, ThemeMode::Light, "#1b1822", "#276250"),
                (AccentColor::Iris, ThemeMode::Dark, "#eeebf4", "#86d1b0"),
                (AccentColor::Snow, ThemeMode::Light, "#171717", "#12652f"),
                (AccentColor::Snow, ThemeMode::Dark, "#f5f5f5", "#6bd586"),
                (AccentColor::Fjord, ThemeMode::Light, "#14191c", "#176042"),
                (AccentColor::Fjord, ThemeMode::Dark, "#eef1f3", "#68d198"),
                (AccentColor::Garnet, ThemeMode::Light, "#1a1617", "#245e3f"),
                (AccentColor::Garnet, ThemeMode::Dark, "#f3efee", "#7fd19d"),
                (AccentColor::Cloud, ThemeMode::Light, "#0d0d0d", "#12652f"),
                (AccentColor::Cloud, ThemeMode::Dark, "#ececec", "#6bd586"),
            ];
            assert_eq!(expected.len(), AccentColor::ALL.len() * 2);
            for (accent, mode, fg, add) in expected {
                apply_palette(accent, EditorTheme::Kith, mode, None, cx);
                let theme = Theme::global(cx);
                let label = format!("{accent:?} {mode:?}");
                assert_eq!(theme.foreground, try_parse_color(fg).unwrap(), "{label} foreground");
                assert_eq!(theme.success_foreground, try_parse_color(add).unwrap(), "{label} diff addition");
                assert_eq!(theme.kit().diff_add, theme.success_foreground, "{label} diff token");

                let body = contrast_ratio(theme.foreground, theme.background);
                assert!(body >= 13., "{label} body text contrast {body:.2}");
                let secondary = contrast_ratio(theme.muted_foreground, theme.sidebar);
                assert!(secondary >= 4.5, "{label} secondary text on sidebar {secondary:.2}");
                let switch_on = contrast_ratio(theme.switch_thumb, theme.primary);
                assert!(switch_on >= 3., "{label} switch thumb on primary {switch_on:.2}");

                // Diff lines paint the addition color at 12% opacity over the canvas.
                let add_background = composite(theme.success, theme.background, 0.12);
                for (surface, name) in [(theme.background, "canvas"), (add_background, "diff addition")] {
                    let ratio = contrast_ratio(theme.success_foreground, surface);
                    assert!(ratio >= 4.5, "{label} diff addition text on {name} {ratio:.2}");
                }
            }
        });
    }

    #[gpui::test]
    fn scrollbars_use_two_pixel_edge_inset_across_theme_updates(cx: &mut TestAppContext) {
        use gpui_kit::base::{Scrollbar, ScrollbarHandle, ScrollbarMode};
        use gpui_kit::{
            Background, Bounds, Context, IntoElement, ParentElement as _, Pixels, Point, Render, Size, Styled as _,
            div, point, px, size,
        };

        #[derive(Clone)]
        struct TestScrollHandle;

        impl ScrollbarHandle for TestScrollHandle {
            fn viewport_bounds(&self) -> Bounds<Pixels> {
                Bounds::new(point(px(0.), px(0.)), size(px(100.), px(100.)))
            }

            fn offset(&self) -> Point<Pixels> {
                Point::default()
            }

            fn set_offset(&self, _: Point<Pixels>) {}

            fn content_size(&self) -> Size<Pixels> {
                size(px(100.), px(500.))
            }
        }

        struct Harness;

        impl Render for Harness {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .relative()
                    .size(px(100.))
                    .child(Scrollbar::vertical(&TestScrollHandle).mode(ScrollbarMode::Always).viewport_from_layout())
            }
        }

        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
        });
        let (_, cx) = cx.add_window_view(|_, _| Harness);

        let assert_inset = |cx: &mut gpui_kit::VisualTestContext, label: &str| {
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                let expected_bg = Background::from(Theme::global(cx).scrollbar_thumb);
                let scale = window.scale_factor();
                let thumb = window
                    .painted_quads()
                    .into_iter()
                    .find(|quad| quad.background == expected_bg)
                    .unwrap_or_else(|| panic!("{label}: scrollbar thumb quad not found"));
                let right_gap = 100. - thumb.bounds.right().as_f32() / scale;
                let top_gap = thumb.bounds.top().as_f32() / scale;
                assert!(
                    (right_gap - tokens::SCROLLBAR_THUMB_INSET).abs() < 0.01,
                    "{label}: expected right inset {}, got {right_gap}",
                    tokens::SCROLLBAR_THUMB_INSET
                );
                assert!(
                    (top_gap - tokens::SCROLLBAR_THUMB_INSET).abs() < 0.01,
                    "{label}: expected top inset {}, got {top_gap}",
                    tokens::SCROLLBAR_THUMB_INSET
                );
            });
        };

        assert_inset(cx, "after init");

        cx.update(|window, cx| {
            apply_palette(AccentColor::Slate, EditorTheme::Kith, ThemeMode::Dark, Some(window), cx);
        });
        assert_inset(cx, "after apply_palette");

        cx.update(|_, cx| {
            apply_sizes(
                kith_protocol::config::DisplayPrefs { ui_font_size: 16, code_font_size: 14, ..Default::default() },
                cx,
            );
        });
        assert_inset(cx, "after apply_sizes");

        cx.update(|window, cx| {
            Theme::change(ThemeMode::Light, Some(window), cx);
        });
        cx.run_until_parked();
        assert_inset(cx, "after Theme::change");
    }

    #[gpui::test]
    fn surface_transparency_clears_painted_tokens_without_changing_colors(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
            apply_palette(AccentColor::Cloud, EditorTheme::Kith, ThemeMode::Dark, None, cx);
            let solid_bg = Theme::global(cx).background;
            let solid_sidebar = Theme::global(cx).sidebar;

            set_surface_transparency(true, true, cx);
            let theme = Theme::global(cx);
            assert_eq!(theme.background, solid_bg);
            assert_eq!(theme.sidebar, solid_sidebar);
            assert_eq!(theme.tokens.background.color, solid_bg);
            assert_eq!(theme.tokens.background.background, gpui_kit::transparent_black().into());
            assert_eq!(theme.tokens.sidebar.color, solid_sidebar);
            assert_eq!(theme.tokens.sidebar.background, gpui_kit::transparent_black().into());

            set_surface_transparency(false, false, cx);
            let theme = Theme::global(cx);
            assert_eq!(theme.tokens.background.background, solid_bg.into());
            assert_eq!(theme.tokens.sidebar.background, solid_sidebar.into());
        });
    }
}
