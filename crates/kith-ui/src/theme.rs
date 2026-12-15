//! Kith's gpui-kit theme, bundled fonts, and the tokens the theme file cannot express.
//!
//! Call [`init`] right after `gpui_kit::init`, before the first frame. It registers Inter and
//! JetBrains Mono and installs the `Kith Light` / `Kith Dark` themes from
//! `assets/theme/kith.json`.

pub mod tokens;

use gpui_kit::App;
use gpui_kit::component::{Theme, ThemeMode, ThemeRegistry};
use std::borrow::Cow;

pub use tokens::{KithTextStyle, KithTheme, KithTokens};

const THEME_JSON: &str = include_str!("../assets/theme/kith.json");
pub const LIGHT_THEME_NAME: &str = "Kith Light";
pub const DARK_THEME_NAME: &str = "Kith Dark";

pub(super) fn apply_sizes(prefs: kith_protocol::owner::DisplayPrefs, cx: &mut App) {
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

/// Register the fonts both clients ship. Web keeps its CJK subset registration separate.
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
    let mode = ThemeMode::Light;
    Theme::update(cx, |theme| {
        theme.light_theme = light;
        theme.dark_theme = dark;
    });
    Theme::change(mode, None, cx);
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
        assert_eq!(light.colors.background.as_deref(), Some("#f8f8f8"));
        assert_eq!(dark.colors.background.as_deref(), Some("#161616"));
        assert_eq!(light.colors.foreground.as_deref(), Some("#161616"));
        assert_eq!(dark.colors.foreground.as_deref(), Some("#fafafa"));
        assert_eq!(light.colors.border.as_deref(), Some("#0000001a"));
        assert_eq!(dark.colors.border.as_deref(), Some("#ffffff1a"));
        assert_eq!(light.colors.primary.as_deref(), Some("#3b5cf6"));
        assert_eq!(dark.colors.primary.as_deref(), Some("#3b5cf6"));
        assert_eq!(light.font_size, Some(16.));
        assert_eq!(light.radius, Some(6));
        assert_eq!(light.radius_lg, Some(8));
    }

    #[gpui::test]
    fn display_scales_controls_and_code_independently(cx: &mut TestAppContext) {
        use kith_protocol::owner::DisplayPrefs;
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
            assert_eq!(Theme::global(cx).background, try_parse_color("#f8f8f8").unwrap());
            assert_eq!(Theme::global(cx).foreground, try_parse_color("#161616").unwrap());
            Theme::change(ThemeMode::Dark, None, cx);
            assert_eq!(Theme::global(cx).theme_name().as_ref(), DARK_THEME_NAME);
        });
    }
}
