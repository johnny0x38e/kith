//! Values the gpui-kit theme does not carry: extra surfaces, overlay tints, layout metrics,
//! spacing, and text styles.
//!
//! Views take colors from the gpui-kit theme (`cx.theme()`) and everything else from here. No
//! view writes a hex color, a pixel size, or a font size of its own.

use gpui_kit::component::{ActiveTheme as _, Theme};
use gpui_kit::{App, FontWeight, Hsla, Styled, hsla, rems};

// MARK: Layout metrics

pub const WINDOW_BAR_HEIGHT: f32 = 36.;
pub const WINDOW_SEARCH_HEIGHT: f32 = 26.;
pub const WINDOW_SEARCH_WIDTH: f32 = 280.;
pub const WINDOW_RADIUS: f32 = CARD_RADIUS;
pub const WORKSPACE_RADIUS: f32 = CARD_RADIUS;
pub const TAB_HEIGHT: f32 = 30.;
pub const TITLE_BAR_TOP_PADDING: f32 = 8.;
pub const TITLE_BAR_HEIGHT: f32 = TAB_HEIGHT + TITLE_BAR_TOP_PADDING * 2.;
pub const TRAFFIC_LIGHT_SIZE: f32 = 14.;
pub const TRAFFIC_LIGHT_X: f32 = 14.;
pub const TRAFFIC_LIGHT_Y: f32 = (TITLE_BAR_HEIGHT - TRAFFIC_LIGHT_SIZE) / 2.;

/// The session header's height.
pub const SESSION_HEADER_HEIGHT: f32 = 48.;
/// Fixed subheader height shared by file, Markdown, artifact, diff, and task content tabs.
pub const CONTENT_HEADER_HEIGHT: f32 = 44.;
pub const TAB_MAX_WIDTH: f32 = 184.;
pub const TRAFFIC_LIGHT_INSET: f32 = 81.;

/// First-launch window size; centered on the primary display.
pub const WINDOW_DEFAULT_WIDTH: f32 = 1360.;
pub const WINDOW_DEFAULT_HEIGHT: f32 = 840.;
/// Smallest window that fits both sidebars and a split conversation preview.
pub const WINDOW_MIN_WIDTH: f32 =
    SIDEBAR_MIN_WIDTH + CONVERSATION_SPLIT_MIN_WIDTH + PREVIEW_MIN_WIDTH + DRAWER_MIN_WIDTH;
pub const WINDOW_MIN_HEIGHT: f32 = 600.;
pub const SIDEBAR_WIDTH: f32 = 280.;
pub const SIDEBAR_MIN_WIDTH: f32 = 220.;
pub const SIDEBAR_MAX_WIDTH: f32 = 360.;
pub const SIDEBAR_ROW_HEIGHT: f32 = 30.;
/// Compact section header height keeps New session closer to the Projects heading.
pub const SIDEBAR_GROUP_HEADER_HEIGHT: f32 = 24.;
/// Kith Space and Projects section rows in the sidebar.
pub const SIDEBAR_SECTION_ROW_HEIGHT: f32 = 36.;
/// Collapsed and empty projects use the same spacing as session rows.
/// Only a visible session list adds the full gap before the next project.
pub const SIDEBAR_SESSION_GAP: f32 = 2.;
pub const SIDEBAR_SESSIONS_GAP: f32 = 4.;
pub const SIDEBAR_PROJECT_GAP: f32 = 16.;
pub const SIDEBAR_SESSION_INDENT: f32 = 32.;
pub const SIDEBAR_STATUS_DOT: f32 = 6.;
/// Current-service card in the sidebar footer and service menu.
pub const SIDEBAR_SERVICE_CARD_HEIGHT: f32 = 48.;
pub const SIDEBAR_SERVICE_AVATAR: f32 = 32.;
pub const SIDEBAR_SERVICE_ICON: f32 = 20.;
pub const SIDEBAR_SERVICE_STATUS: f32 = 8.;

/// Maximum width of the reply and composer before adding side padding.
pub const CONVERSATION_CONTENT_WIDTH: f32 = 760.;
pub const CONVERSATION_PAD_X: f32 = 36.;
pub const HISTORY_MIN_WIDTH: f32 = 640.;
/// Minimum width of the conversation pane, including in split preview.
pub const CONVERSATION_SPLIT_MIN_WIDTH: f32 = 440.;
pub const PREVIEW_MIN_WIDTH: f32 = 180.;
pub const CONVERSATION_TOP_PAD: f32 = 8.;
/// Breathing room between the last line of the conversation and the composer.
pub const CONVERSATION_BOTTOM_PAD: f32 = 60.;
/// Default spacing inside a reply and around non-message rows.
pub const CONVERSATION_ROW_GAP: f32 = SPACE_4;
pub const CONVERSATION_SPEAKER_GAP: f32 = 40.;
/// Subtle top fade shown when conversation content has scrolled above the viewport.
pub const CONVERSATION_TOP_FADE_HEIGHT: f32 = 18.;
/// Two-band eased bottom scrim above the composer so scrolling text dissolves cleanly instead of clipping.
pub const CONVERSATION_BOTTOM_FADE_UPPER: f32 = 26.;
pub const CONVERSATION_BOTTOM_FADE_LOWER: f32 = 18.;
pub const USER_BUBBLE_MAX_WIDTH: f32 = 570.5;
pub const USER_BUBBLE_PAD_X: f32 = 14.;
pub const USER_BUBBLE_PAD_Y: f32 = 10.;
pub const USER_IMAGE_MAX_WIDTH: f32 = 360.;
pub const ATTACHMENT_THUMB_SIZE: f32 = 64.;
pub const RHYTHM_S: f32 = 16.;
pub const RHYTHM_M: f32 = 20.;
pub const RHYTHM_L: f32 = 32.;

pub const TOOL_ROW_HEIGHT: f32 = 30.;
pub const TOOL_ROW_GAP: f32 = SPACE_1;
pub const TOOL_DETAIL_INDENT: f32 = 12.;
pub const TOOL_DETAIL_MAX_HEIGHT: f32 = 320.;
/// Maximum height of an expanded concise-mode work group; taller lists scroll inside with faded edges.
pub const CONCISE_WORK_MAX_HEIGHT: f32 = TOOL_DETAIL_MAX_HEIGHT;
/// Compact height cap for expanded work blocks on mobile/PWA viewports.
pub const MOBILE_CONCISE_WORK_MAX_HEIGHT: f32 = 240.;
/// Breathing room kept above an expanded work block's header so it stays easy to click.
pub const WORK_BLOCK_TOP_CLEARANCE: f32 = 38.;
pub const MOBILE_WORK_BLOCK_TOP_CLEARANCE: f32 = 20.;
/// Minimum height floor for an expanded work block on very short viewports.
pub const WORK_BLOCK_MIN_HEIGHT: f32 = 160.;
pub const MOBILE_WORK_BLOCK_MIN_HEIGHT: f32 = 140.;
pub const CONCISE_WORK_FADE_HEIGHT: f32 = 24.;
pub const THINKING_TICKER_FADE_HEIGHT: f32 = 16.;
pub const THINKING_TICKER_HEIGHT: f32 = BODY_LINE_HEIGHT * 5. + THINKING_TICKER_FADE_HEIGHT;
pub const INLINE_DIFF_LINE_HEIGHT: f32 = 22.;
pub const INLINE_DIFF_MIN_HEIGHT: f32 = 66.;
pub const INLINE_DIFF_MAX_HEIGHT: f32 = 420.;
pub const APPROVAL_DETAILS_MAX_HEIGHT: f32 = 180.;
pub const APPROVAL_DIFF_HEIGHT: f32 = 280.;
pub const APPROVAL_RULE_MAX_HEIGHT: f32 = 100.;
pub const QUESTION_PROMPT_MAX_HEIGHT: f32 = 200.;
pub const QUESTION_OPTION_HEIGHT: f32 = 36.;
pub const KEYCAP_SIZE: f32 = 20.;

pub const DRAWER_WIDTH: f32 = 340.;
pub const DRAWER_MIN_WIDTH: f32 = 280.;
pub const DRAWER_MAX_WIDTH: f32 = 560.;
pub const DRAWER_SUBHEADER_HEIGHT: f32 = 34.;
pub const DRAWER_FOOTER_HEIGHT: f32 = 54.;
pub const DRAWER_FOOTER_CONTROL_HEIGHT: f32 = SETTINGS_CHOICE_HEIGHT;
pub const DRAWER_ROOT_LABEL_MAX_WIDTH: f32 = 120.;
pub const DRAWER_FILE_ROW_HEIGHT: f32 = 26.;
/// File-name budget in a flat search row: long names truncate here so the
/// parent-directory caption after them always stays visible.
pub const DRAWER_SEARCH_NAME_MAX_WIDTH: f32 = 160.;
pub const GIT_STATUS_WIDTH: f32 = 16.;

pub const COMPOSER_RADIUS: f32 = 20.;
pub const COMPOSER_SHELL_INSET: f32 = 4.;
pub const COMPOSER_SHELL_RADIUS: f32 = COMPOSER_RADIUS + COMPOSER_SHELL_INSET;
pub const COMPOSER_TRAY_TAB_HEIGHT: f32 = 24.;
pub const COMPOSER_TRAY_ROW_HEIGHT: f32 = 30.;
/// Five visible rows plus dividers; taller lists scroll inside the tray.
pub const COMPOSER_TRAY_MAX_HEIGHT: f32 = 160.;
pub const COMPOSER_FOOTER_HEIGHT: f32 = 26.;
pub const COMPOSER_MAX_HEIGHT: f32 = 180.;
pub const COMPOSER_DOCK_SIDE: f32 = 12.;
pub const COMPOSER_TRIGGER_HEIGHT: f32 = 30.;
pub const COMPOSER_SEND_SIZE: f32 = 32.;
/// Occupancy ring between the thinking control and the send button.
pub const CONTEXT_RING_SIZE: f32 = 16.;
pub const CONTEXT_RING_STROKE: f32 = 2.;
pub const COMPOSER_TRIGGER_PAD_START: f32 = 12.;
pub const COMPOSER_TRIGGER_PAD_END: f32 = 12.;
pub const COMPOSER_TRIGGER_PAD_END_CHEVRON: f32 = 8.;
pub const COMPOSER_TRIGGER_GAP: f32 = 5.;

pub const SETTINGS_RAIL_WIDTH: f32 = 240.;
pub const SETTINGS_NARROW_BREAKPOINT: f32 = 800.;
/// Viewport width below which the decoupled mobile shell takes over (K-078).
pub const MOBILE_BREAKPOINT: f32 = crate::mobile::state::MOBILE_BREAKPOINT;
/// Minimum comfortable touch target size for mobile controls (K-078).
pub const MOBILE_TOUCH_TARGET: f32 = crate::mobile::state::MOBILE_TOUCH_TARGET;
/// Height of the compact single-row mobile top bar (K-078).
pub const MOBILE_HEADER_HEIGHT: f32 = crate::mobile::state::MOBILE_HEADER_HEIGHT;
/// Maximum height of the mobile composer textarea so it never crowds out the transcript.
pub const MOBILE_COMPOSER_MAX_HEIGHT: f32 = 120.;

/// Icon glyph size inside compact (mobile) icon buttons.
pub const MOBILE_ICON_SIZE: f32 = 20.;

/// Send / stop button size on compact (mobile) viewports.
pub const MOBILE_COMPOSER_SEND_SIZE: f32 = 40.;

/// Send / stop icon glyph size on compact (mobile) viewports.
pub const MOBILE_SEND_ICON_SIZE: f32 = 20.;

/// Capsule corner radius for the single-row mobile composer pill.
pub const MOBILE_COMPOSER_PILL_RADIUS: f32 = 24.;

/// Permission / model / effort trigger height on compact (mobile) viewports.
pub const MOBILE_COMPOSER_TRIGGER_HEIGHT: f32 = 38.;

/// Comfortable size for small tray, queue and diff buttons on compact (mobile) viewports.
pub const MOBILE_SMALL_BUTTON: f32 = 36.;
pub const SETTINGS_PAGE_MAX_WIDTH: f32 = 728.;
pub const SETTINGS_CARD_WIDTH: f32 = 720.;
pub const DIALOG_WIDTH: f32 = 600.;
pub const DIALOG_PADDING_X: f32 = 24.;
pub const DIALOG_PADDING_Y: f32 = 16.;
pub const DIALOG_FORM_MAX_HEIGHT: f32 = 560.;
/// Space between the dialog content and its title or actions.
pub const DIALOG_SECTION_GAP: f32 = 20.;
pub const SETTINGS_CARD_PAD_X: f32 = 20.;
/// Vertical padding shared by standard and two-line settings rows.
pub const SETTINGS_ROW_PAD_Y: f32 = 12.;
/// Card header height, sized so headers with or without a 30 px action button match.
pub const SETTINGS_CARD_HEADER_HEIGHT: f32 = 46.;
/// Compact row height for dense lists (model rows, empty states, status banners).
pub const SETTINGS_ROW_COMPACT_HEIGHT: f32 = 46.;
/// Standard single-line setting row height (switches, dropdowns, inputs, action footers).
pub const SETTINGS_ROW_HEIGHT: f32 = 54.;
/// Two-line row height (visible detail text, provider rows, project rows).
pub const SETTINGS_ROW_TALL_HEIGHT: f32 = 64.;
pub const SETTINGS_CONTROL_HEIGHT: f32 = 30.;
/// Dialog action buttons match settings-page controls.
pub const DIALOG_ACTION_HEIGHT: f32 = SETTINGS_CONTROL_HEIGHT;
pub const SETTINGS_CHOICE_HEIGHT: f32 = 28.;
pub const SETTINGS_CHOICE_PADDING: f32 = 10.;
pub const SETTINGS_SEGMENT_INSET: f32 = 2.;
pub const SCROLLBAR_THUMB_INSET: f32 = SPACE_0_5;
pub const SETTINGS_CONTROL_WIDTH: f32 = 260.;
pub const SETTINGS_CONTENT_INSET: f32 = 24.;
pub const MODEL_PICKER_WIDTH: f32 = 380.;
pub const MODEL_PICKER_MAX_HEIGHT: f32 = 320.;
pub const PERMISSION_MENU_WIDTH: f32 = 180.;
pub const ERROR_TOAST_MAX_HEIGHT: f32 = 160.;

pub const ICON_SIZE_SMALL: f32 = 14.;
pub const FILE_TREE_INDENT: f32 = 6.;
pub const FILE_TREE_INDENT_STEP: f32 = 14.;

// MARK: Shapes
//
// Views pick a radius by role. Do not add a new named constant unless the role
// needs a different pixel value. Nested controls use the outer radius minus inset.

const RADIUS_BADGE: f32 = 4.;
const RADIUS_CONTROL: f32 = 8.;
const RADIUS_CARD: f32 = 12.;
pub const RADIUS_PILL: f32 = 999.;

/// Status labels and keyboard shortcuts.
pub const BADGE_RADIUS: f32 = RADIUS_BADGE;
/// Buttons, inputs, tabs, navigation rows, list rows, and tool rows.
pub const CONTROL_RADIUS: f32 = RADIUS_CONTROL;
/// Cards, code blocks, popovers, dialogs, textareas, bubbles, and window corners.
pub const CARD_RADIUS: f32 = RADIUS_CARD;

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

pub const UI_SIZE: f32 = 14.;
pub const UI_LINE_HEIGHT: f32 = 20.;
pub const UI_WEIGHT: f32 = 440.;
pub const UI_MEDIUM_WEIGHT: f32 = 570.;
pub const UI_SMALL_SIZE: f32 = 13.;
pub const UI_CAPTION_SIZE: f32 = 12.;
pub const UI_CAPTION_LINE_HEIGHT: f32 = 17.;
pub const BODY_SIZE: f32 = 14.;
pub const BODY_LINE_HEIGHT: f32 = 22.4;
pub const BUBBLE_SIZE: f32 = 14.;
pub const BUBBLE_LINE_HEIGHT: f32 = 21.;
pub const HEADING_1_SIZE: f32 = 17.;
pub const HEADING_2_SIZE: f32 = 15.;
pub const HEADING_3_SIZE: f32 = 14.;
pub const HEADING_LINE_HEIGHT: f32 = 24.;
pub const HEADING_3_LINE_HEIGHT: f32 = 20.;
pub const BASE_REM: f32 = 16.;

const W400: FontWeight = FontWeight(UI_WEIGHT);
const W530: FontWeight = FontWeight(UI_MEDIUM_WEIGHT);
const W600: FontWeight = FontWeight(600.);

/// Kith typography, applied through [`KithTextStyle`].
pub trait KithTextStyle: Styled + Sized {
    fn text_ui(self) -> Self {
        self.text_size(rems(UI_SIZE / BASE_REM)).line_height(rems(UI_LINE_HEIGHT / BASE_REM)).font_weight(W400)
    }

    fn text_ui_medium(self) -> Self {
        self.text_size(rems(UI_SIZE / BASE_REM)).line_height(rems(UI_LINE_HEIGHT / BASE_REM)).font_weight(W530)
    }

    /// Settings page titles and the session title.
    fn text_title(self) -> Self {
        self.text_ui_medium()
    }

    /// Dialog titles.
    fn text_dialog_title(self) -> Self {
        self.text_heading_2()
    }

    /// Field labels above inputs in dialogs and stacked forms.
    fn text_field_label(self) -> Self {
        self.text_size(rems(UI_SMALL_SIZE / BASE_REM)).line_height(rems(UI_LINE_HEIGHT / BASE_REM)).font_weight(W530)
    }

    /// Empty-state and placeholder copy.
    fn text_empty(self) -> Self {
        self.text_ui_small()
    }

    fn text_ui_small(self) -> Self {
        self.text_size(rems(UI_SMALL_SIZE / BASE_REM)).line_height(rems(UI_LINE_HEIGHT / BASE_REM)).font_weight(W400)
    }

    fn text_caption(self) -> Self {
        self.text_size(rems(UI_CAPTION_SIZE / BASE_REM))
            .line_height(rems(UI_CAPTION_LINE_HEIGHT / BASE_REM))
            .font_weight(W400)
    }

    fn text_body(self) -> Self {
        self.text_size(rems(BODY_SIZE / BASE_REM)).line_height(rems(BODY_LINE_HEIGHT / BASE_REM)).font_weight(W400)
    }

    fn text_bubble(self) -> Self {
        self.text_size(rems(BUBBLE_SIZE / BASE_REM)).line_height(rems(BUBBLE_LINE_HEIGHT / BASE_REM)).font_weight(W400)
    }

    fn text_heading_1(self) -> Self {
        self.text_size(rems(HEADING_1_SIZE / BASE_REM))
            .line_height(rems(HEADING_LINE_HEIGHT / BASE_REM))
            .font_weight(W600)
    }

    fn text_heading_2(self) -> Self {
        self.text_size(rems(HEADING_2_SIZE / BASE_REM))
            .line_height(rems(HEADING_LINE_HEIGHT / BASE_REM))
            .font_weight(W600)
    }

    fn text_heading_3(self) -> Self {
        self.text_size(rems(HEADING_3_SIZE / BASE_REM))
            .line_height(rems(HEADING_3_LINE_HEIGHT / BASE_REM))
            .font_weight(W600)
    }

    fn text_code(self, theme: &Theme) -> Self {
        let size = code_size(theme);
        self.font_family(theme.mono_font_family.clone()).text_size(size).line_height(size * 1.55).font_weight(W400)
    }
}

impl<T: Styled> KithTextStyle for T {}

// Diff scales the mono setting by the root rem. Editors and tool output take absolute pixels.
pub fn code_size(theme: &Theme) -> gpui_kit::Pixels {
    theme.mono_font_size * (f32::from(theme.font_size) / BASE_REM)
}

/// Colors and measures that the gpui-kit theme does not expose.
///
/// Build one per frame with [`KithTheme::kit`]; every field is `Copy`.
#[derive(Clone, Copy, Debug)]
pub struct KithTokens {
    pub code_size: gpui_kit::Pixels,
    pub ui_scale: f32,
    pub layer_01: Hsla,
    pub layer_02: Hsla,
    pub layer_03: Hsla,
    pub layer_04: Hsla,
    /// Secondary text. Kit `muted.foreground` is remapped to the fainter placeholder color.
    pub text_muted: Hsla,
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

/// Distinct hues for the context-usage stacked bar. Index wraps when there are more buckets.
pub fn context_segment_color(index: usize, dark: bool) -> Hsla {
    const HUES: [f32; 10] = [0.58, 0.08, 0.33, 0.75, 0.12, 0.50, 0.95, 0.42, 0.18, 0.66];
    hsla(HUES[index % HUES.len()], 0.52, if dark { 0.62 } else { 0.46 }, 1.0)
}

impl KithTokens {
    pub fn new(theme: &Theme) -> Self {
        let dark = theme.is_dark();
        let text_muted = crate::theme::text_muted(theme);
        let text_faint = theme.muted_foreground;
        let border_muted = theme.border.opacity(0.68);
        let border_strong = theme.foreground.opacity(if dark { 0.22 } else { 0.2 });
        let overlay_pressed = theme.sidebar_accent;
        let row_active = theme.sidebar_accent;
        let layer_01 = theme.muted;
        Self {
            code_size: code_size(theme),
            ui_scale: f32::from(theme.font_size) / BASE_REM,
            layer_01,
            layer_02: theme.secondary,
            layer_03: theme.secondary_hover,
            layer_04: theme.secondary_active,
            text_muted,
            text_faint,
            border_muted,
            border_strong,
            overlay_hover: theme.accent,
            overlay_pressed,
            row_active,
            composer_fill: if dark { layer_01 } else { theme.colors.list },
            inline_code_background: theme.foreground.opacity(0.08),
            selection: theme.selection,
            diff_add: theme.success_foreground,
            diff_del: theme.danger,
            status_healthy: theme.success_foreground,
            status_unreachable: theme.danger,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radius_roles_stay_on_the_shared_scale() {
        assert_eq!(BADGE_RADIUS, 4.);
        assert_eq!(CONTROL_RADIUS, 8.);
        assert_eq!(CARD_RADIUS, 12.);
        assert_eq!(COMPOSER_RADIUS, 20.);
        assert_eq!(COMPOSER_SHELL_RADIUS, COMPOSER_RADIUS + COMPOSER_SHELL_INSET);
        assert_eq!(WINDOW_RADIUS, CARD_RADIUS);
        assert_eq!(WORKSPACE_RADIUS, CARD_RADIUS);
        assert_eq!(RADIUS_PILL, 999.);
    }
}
