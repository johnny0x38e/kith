//! Values the gpui-kit theme does not carry: extra surfaces, overlay tints, layout metrics,
//! spacing, and text styles.
//!
//! Views take colors from the gpui-kit theme (`cx.theme()`) and everything else from here. No
//! view writes a hex color, a pixel size, or a font size of its own.

use gpui_kit::component::{ActiveTheme as _, Theme};
use gpui_kit::{App, FontWeight, Hsla, Styled, px, rgba};

// MARK: Layout metrics

/// Title bar height on macOS (`OC:apps/desktop/src/shell/view/chrome.rs`).
#[cfg(target_os = "macos")]
pub const TITLE_BAR_HEIGHT: f32 = 48.;
/// Title bar height on Windows, Linux, and the Web client.
#[cfg(not(target_os = "macos"))]
pub const TITLE_BAR_HEIGHT: f32 = 44.;

/// The session header's height.
pub const SESSION_HEADER_HEIGHT: f32 = 48.;
/// Height of the row holding main-area tabs.
pub const TAB_BAR_HEIGHT: f32 = 36.;

pub const SIDEBAR_WIDTH: f32 = 240.;
pub const SIDEBAR_MIN_WIDTH: f32 = 220.;
pub const SIDEBAR_MAX_WIDTH: f32 = 360.;
pub const SIDEBAR_ROW_HEIGHT: f32 = 28.;
pub const SIDEBAR_ROW_GAP: f32 = 3.;
pub const SIDEBAR_SESSION_INDENT: f32 = 32.;
pub const SIDEBAR_STATUS_DOT: f32 = 6.;

/// Standard conversation column, including its 24 pt side padding.
pub const CONVERSATION_STANDARD_WIDTH: f32 = 744.;
/// Reply measure inside the standard column.
pub const CONVERSATION_CONTENT_WIDTH: f32 = 696.;
pub const CONVERSATION_PAD_X: f32 = 24.;
pub const CONVERSATION_PAD_X_NARROW: f32 = 16.;
pub const CONVERSATION_NARROW_BREAKPOINT: f32 = 768.;
pub const CONVERSATION_TOP_PAD: f32 = 8.;
pub const USER_BUBBLE_MAX_WIDTH: f32 = 570.5;
pub const USER_BUBBLE_PAD_X: f32 = 12.;
pub const USER_BUBBLE_PAD_Y: f32 = 8.;
pub const RHYTHM_S: f32 = 16.;
pub const RHYTHM_M: f32 = 20.;
pub const RHYTHM_L: f32 = 32.;

pub const TOOL_ROW_HEIGHT: f32 = 28.;
pub const TOOL_ROW_RADIUS: f32 = 4.;
pub const TOOL_DETAIL_INDENT: f32 = 12.;
pub const TOOL_DETAIL_MAX_HEIGHT: f32 = 320.;
pub const THINKING_TICKER_HEIGHT: f32 = 72.;
pub const INLINE_DIFF_LINE_HEIGHT: f32 = 22.;
pub const INLINE_DIFF_CHROME: f32 = 48.;
pub const INLINE_DIFF_MIN_HEIGHT: f32 = 120.;
pub const INLINE_DIFF_MAX_HEIGHT: f32 = 420.;
pub const APPROVAL_DETAILS_MAX_HEIGHT: f32 = 180.;
pub const APPROVAL_DIFF_HEIGHT: f32 = 280.;
pub const APPROVAL_RULE_MAX_HEIGHT: f32 = 100.;
pub const QUESTION_PROMPT_MAX_HEIGHT: f32 = 200.;

pub const DRAWER_WIDTH: f32 = 340.;
pub const DRAWER_MIN_WIDTH: f32 = 280.;
pub const DRAWER_MAX_WIDTH: f32 = 560.;
pub const DRAWER_HEADER_HEIGHT: f32 = 48.;

pub const COMPOSER_RADIUS: f32 = 10.;
pub const COMPOSER_STANDARD_WIDTH: f32 = CONVERSATION_CONTENT_WIDTH + 2. * COMPOSER_DOCK_SIDE;
pub const COMPOSER_MAX_HEIGHT: f32 = 180.;
pub const COMPOSER_DOCK_SIDE: f32 = 12.;
pub const COMPOSER_TRIGGER_HEIGHT: f32 = 28.;
pub const COMPOSER_TRIGGER_RADIUS: f32 = 6.;
pub const COMPOSER_TRIGGER_PAD_START: f32 = 11.;
pub const COMPOSER_TRIGGER_PAD_END: f32 = 11.;
pub const COMPOSER_TRIGGER_PAD_END_CHEVRON: f32 = 7.;
pub const COMPOSER_TRIGGER_GAP: f32 = 4.;

pub const SETTINGS_RAIL_WIDTH: f32 = 256.;
pub const SETTINGS_RAIL_NARROW_WIDTH: f32 = 240.;
pub const SETTINGS_NARROW_BREAKPOINT: f32 = 800.;
pub const SETTINGS_PAGE_MAX_WIDTH: f32 = 728.;
pub const SETTINGS_CARD_WIDTH: f32 = 720.;
pub const SETTINGS_CARD_RADIUS: f32 = 8.;
pub const SETTINGS_CARD_PAD_X: f32 = 20.;
pub const SETTINGS_ROW_PAD_Y: f32 = 20.;
pub const SETTINGS_ROW_DESC_LINE_HEIGHT: f32 = 18.;
pub const SETTINGS_CONTROL_WIDTH: f32 = 260.;
pub const SETTINGS_CONTENT_INSET: f32 = 24.;

pub const ICON_SIZE_SMALL: f32 = 14.;
pub const FILE_TREE_ROW_HEIGHT: f32 = 26.;
pub const FILE_TREE_INDENT: f32 = 6.;
pub const FILE_TREE_INDENT_STEP: f32 = 14.;

// MARK: Shapes

pub const RADIUS_XS: f32 = 2.;
pub const RADIUS_SM: f32 = 4.;
pub const RADIUS_MD: f32 = 6.;
pub const RADIUS_LG: f32 = 8.;
pub const RADIUS_XL: f32 = 10.;

// MARK: Spacing scale

pub const SPACE_0_5: f32 = 2.;
pub const SPACE_1: f32 = 4.;
pub const SPACE_1_5: f32 = 6.;
pub const SPACE_2: f32 = 8.;
pub const SPACE_3: f32 = 12.;
pub const SPACE_4: f32 = 16.;
pub const SPACE_5: f32 = 20.;
pub const SPACE_6: f32 = 24.;
pub const SPACE_8: f32 = 32.;

// MARK: Type

pub const UI_SIZE: f32 = 13.;
pub const UI_LINE_HEIGHT: f32 = 16.;
pub const UI_WEIGHT: f32 = 440.;
pub const UI_MEDIUM_WEIGHT: f32 = 530.;
pub const UI_SMALL_SIZE: f32 = 12.;
pub const BODY_SIZE: f32 = 14.;
pub const BODY_LINE_HEIGHT: f32 = 22.4;
pub const BUBBLE_SIZE: f32 = 14.;
pub const BUBBLE_LINE_HEIGHT: f32 = 21.;
pub const HEADING_1_SIZE: f32 = 17.;
pub const HEADING_2_SIZE: f32 = 15.;
pub const HEADING_3_SIZE: f32 = 13.;
pub const HEADING_LINE_HEIGHT: f32 = 24.;
pub const HEADING_3_LINE_HEIGHT: f32 = 20.;
pub const CODE_SIZE: f32 = 13.;
pub const CODE_LINE_HEIGHT: f32 = 20.;

const W400: FontWeight = FontWeight(UI_WEIGHT);
const W530: FontWeight = FontWeight(UI_MEDIUM_WEIGHT);
const W600: FontWeight = FontWeight(600.);

/// Kith typography, applied through [`KithTextStyle`].
pub trait KithTextStyle: Styled + Sized {
    /// Default interface text: 13 / 16 at 440.
    fn text_ui(self) -> Self {
        self.text_size(px(UI_SIZE)).line_height(px(UI_LINE_HEIGHT)).font_weight(W400)
    }

    /// Group and row titles: 13 / 16 at 530.
    fn text_ui_medium(self) -> Self {
        self.text_size(px(UI_SIZE)).line_height(px(UI_LINE_HEIGHT)).font_weight(W530)
    }

    /// Auxiliary information: 12 / 16 at 440.
    fn text_ui_small(self) -> Self {
        self.text_size(px(UI_SMALL_SIZE)).line_height(px(UI_LINE_HEIGHT)).font_weight(W400)
    }

    /// Reply body: 14 / 22.4 at 440.
    fn text_body(self) -> Self {
        self.text_size(px(BODY_SIZE)).line_height(px(BODY_LINE_HEIGHT)).font_weight(W400)
    }

    /// User message bubble: 14 / 21 at 440.
    fn text_bubble(self) -> Self {
        self.text_size(px(BUBBLE_SIZE)).line_height(px(BUBBLE_LINE_HEIGHT)).font_weight(W400)
    }

    /// Reply heading level 1: 17 / 24 at 600.
    fn text_heading_1(self) -> Self {
        self.text_size(px(HEADING_1_SIZE)).line_height(px(HEADING_LINE_HEIGHT)).font_weight(W600)
    }

    /// Reply heading level 2: 15 / 24 at 600.
    fn text_heading_2(self) -> Self {
        self.text_size(px(HEADING_2_SIZE)).line_height(px(HEADING_LINE_HEIGHT)).font_weight(W600)
    }

    /// Reply heading level 3: 13 / 20 at 600.
    fn text_heading_3(self) -> Self {
        self.text_size(px(HEADING_3_SIZE)).line_height(px(HEADING_3_LINE_HEIGHT)).font_weight(W600)
    }

    /// Code and tool output: 13 / 20 at 440.
    fn text_code(self) -> Self {
        self.text_size(px(CODE_SIZE)).line_height(px(CODE_LINE_HEIGHT)).font_weight(W400)
    }
}

impl<T: Styled> KithTextStyle for T {}

/// Colors and measures that the gpui-kit theme does not expose.
///
/// Build one per frame with [`KithTheme::kit`]; every field is `Copy`.
#[derive(Clone, Copy, Debug)]
pub struct KithTokens {
    pub layer_01: Hsla,
    pub layer_02: Hsla,
    pub layer_03: Hsla,
    pub layer_04: Hsla,
    pub text_faint: Hsla,
    pub border_muted: Hsla,
    pub border_strong: Hsla,
    pub overlay_hover: Hsla,
    pub overlay_pressed: Hsla,
    pub row_active: Hsla,
    pub composer_fill: Hsla,
    pub inline_code_background: Hsla,
    pub selection: Hsla,
    pub diff_add: Hsla,
    pub diff_del: Hsla,
    /// Green for a healthy connection dot.
    pub status_healthy: Hsla,
    /// Red for an unreachable connection dot.
    pub status_unreachable: Hsla,
    /// Faint dot while the state is unknown.
    pub status_unknown: Hsla,
}

impl KithTokens {
    pub fn new(theme: &Theme) -> Self {
        let dark = theme.is_dark();
        let text_faint = color(0x808080ff);
        let border_muted = if dark { color(0xffffff14) } else { color(0x00000014) };
        let border_strong = if dark { color(0xffffff33) } else { color(0x00000033) };
        let overlay_pressed = if dark { color(0xffffff1a) } else { color(0x00000014) };
        let row_active = if dark { color(0xffffff1a) } else { color(0x0000000a) };
        let layer_01 = theme.muted;
        Self {
            layer_01,
            layer_02: if dark { color(0x2e2e2eff) } else { color(0xf2f2f2ff) },
            layer_03: if dark { color(0x3a3a3aff) } else { color(0xeeeeeeff) },
            layer_04: if dark { color(0x5c5c5cff) } else { color(0xdbdbdbff) },
            text_faint,
            border_muted,
            border_strong,
            overlay_hover: theme.accent,
            overlay_pressed,
            row_active,
            composer_fill: if dark { layer_01 } else { theme.background },
            inline_code_background: theme.foreground.opacity(0.08),
            selection: theme.link.opacity(0.3),
            diff_add: theme.success_foreground,
            diff_del: theme.danger_foreground,
            status_healthy: theme.success_foreground,
            status_unreachable: theme.danger_foreground,
            status_unknown: text_faint,
        }
    }
}

/// Adds [`KithTokens`] to the active gpui-kit theme.
pub trait KithTheme {
    fn kit(&self) -> KithTokens;
}

impl KithTheme for Theme {
    fn kit(&self) -> KithTokens {
        KithTokens::new(self)
    }
}

impl KithTheme for App {
    fn kit(&self) -> KithTokens {
        self.theme().kit()
    }
}

/// An sRGB color from a packed `0xRRGGBBAA` literal.
fn color(packed: u32) -> Hsla {
    Hsla::from(rgba(packed))
}
