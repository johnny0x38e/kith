//! Desktop copy, looked up through `kith-i18n` (Fluent).
//!
//! The desktop uses `KITH_LOCALE`, the saved preference, then zh-CN. gpui-kit's own component
//! strings follow the same tag via its rust-i18n `set_locale`.

use gpui_kit::SharedString;
use kith_i18n::I18n;
use kith_protocol::locale::{DEFAULT_LOCALE, normalize_locale};
use std::sync::Mutex;

const UI_DEFAULT: &str = "zh-CN";

static UI_LOCALE: Mutex<String> = Mutex::new(String::new());

/// Read `KITH_LOCALE` and point both Fluent and gpui-kit's rust-i18n at it.
pub fn apply_process_locale() {
    let saved = super::preferences::Preferences::load(&super::live::kith_home()).ok().and_then(|p| p.locale);
    let raw = std::env::var("KITH_LOCALE").ok().or(saved).unwrap_or_else(|| UI_DEFAULT.to_owned());
    let locale = normalize_locale(&raw).unwrap_or(UI_DEFAULT);
    set_ui_locale(locale);
}

pub fn set_ui_locale(locale: &str) {
    let locale = normalize_locale(locale).unwrap_or(DEFAULT_LOCALE);
    *UI_LOCALE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = locale.to_string();
    gpui_kit::component::set_locale(locale);
}

pub(super) fn ui_locale() -> String {
    let guard = UI_LOCALE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.is_empty() { UI_DEFAULT.to_string() } else { guard.clone() }
}

/// Looks up UI copy. A missing key renders as the key itself.
///
/// Pass a string literal, or a helper that returns one (like `mode_key`): `tests/i18n_keys.rs`
/// scans the source for keys and checks that `en` and `zh-CN` both translate them.
pub fn t(key: &str) -> SharedString {
    I18n::global().t(&ui_locale(), key).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_key_falls_back_to_itself() {
        assert_eq!(I18n::global().t("zh-CN", "no-such-key"), "no-such-key");
    }
}
