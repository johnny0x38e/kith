//! Desktop copy, looked up through `kith-i18n` (Fluent).
//!
//! gpui-kit's component strings follow the same locale as application copy.

use super::copy_cache::{self, CopyCache};
use gpui_kit::SharedString;
use kith_i18n::{FluentValue, I18n};
use kith_protocol::locale::{DEFAULT_LOCALE, interface_locale, normalize_locale};
use std::cell::RefCell;
use std::sync::Mutex;

const UI_DEFAULT: &str = DEFAULT_LOCALE;

static UI_LOCALE: Mutex<String> = Mutex::new(String::new());

thread_local! {
    static COPY: RefCell<CopyCache<SharedString>> = RefCell::new(CopyCache::new());
}

/// Read `KITH_LOCALE` and point both Fluent and gpui-kit's rust-i18n at it.
pub fn apply_process_locale() {
    apply_owner_locale(None);
}

/// Apply the owner's language unless `KITH_LOCALE` or the platform asks for another one.
pub(super) fn apply_owner_locale(owner: Option<&str>) {
    #[cfg(target_family = "wasm")]
    let platform = web_sys::window().and_then(|window| window.navigator().language());
    #[cfg(not(target_family = "wasm"))]
    let platform =
        std::env::var("LC_ALL").ok().filter(|value| !value.is_empty()).or_else(|| std::env::var("LANG").ok());
    let requested = std::env::var("KITH_LOCALE").ok();
    let locale = interface_locale(requested.as_deref(), owner, platform.as_deref());
    set_ui_locale(locale);
}

pub fn set_ui_locale(locale: &str) {
    let locale = normalize_locale(locale).unwrap_or(DEFAULT_LOCALE);
    *UI_LOCALE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = locale.to_string();
    copy_cache::invalidate();
    gpui_kit::component::set_locale(locale);
}

pub(super) fn ui_locale() -> String {
    let guard = UI_LOCALE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.is_empty() { UI_DEFAULT.to_string() } else { guard.clone() }
}

/// Looks up UI copy. A missing key renders as the key itself.
///
/// Results are cached per thread until the UI language changes, so calling this on every frame
/// neither locks nor formats.
///
/// Pass a string literal, or a helper that returns one (like `mode_key`): `tests/i18n_keys.rs`
/// scans the source for keys and checks that `en` and `zh-CN` both translate them.
pub fn t(key: &str) -> SharedString {
    let generation = copy_cache::generation();
    COPY.with_borrow_mut(|cache| {
        cache.get_or_insert_with(generation, key, || I18n::global().t(&ui_locale(), key).into())
    })
}

/// Like [`t`] for messages with variables; these are rare enough not to cache.
pub fn t_args(key: &str, args: &[(&str, FluentValue<'_>)]) -> SharedString {
    I18n::global().t_args(&ui_locale(), key, args).into()
}

/// Render a [`kith_client::ClientError`] in the active UI language when it carries a stable code.
pub(super) fn localize_client_error(error: &kith_client::ClientError) -> String {
    match error.error_payload() {
        Some(payload) => I18n::global().localize_error(&ui_locale(), &payload),
        None => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_key_falls_back_to_itself() {
        assert_eq!(I18n::global().t("zh-CN", "no-such-key"), "no-such-key");
    }
}
