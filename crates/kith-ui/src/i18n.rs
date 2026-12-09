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

#[cfg(test)]
const DESKTOP_KEYS: &[&str] = &[
    "app-name",
    "app-connected",
    "palette-search",
    "palette-commands",
    "palette-empty",
    "palette-show-files",
    "palette-toggle-theme",
    "palette-toggle-sidebar",
    "toolbar-search",
    "toolbar-theme-light",
    "toolbar-theme-dark",
    "toolbar-drawer-show",
    "toolbar-sidebar-hide",
    "toolbar-sidebar-show",
    "toolbar-drawer-hide",
    "profile-coding",
    "profile-daily",
    "sidebar-sessions",
    "sidebar-new-session",
    "sidebar-today",
    "sidebar-earlier",
    "sidebar-workspace-household",
    "sidebar-workspace-team",
    "settings-language",
    "settings-new",
    "settings-model",
    "settings-default-mode",
    "settings-profile-default",
    "settings-current-mode",
    "settings-save",
    "settings-close",
    "settings-invalid-model",
    "settings-link-closed",
    "sidebar-settings",
    "session-untitled",
    "link-connecting",
    "chat-placeholder",
    "chat-send",
    "chat-attach",
    "chat-mock-reply",
    "tool-status-running",
    "tool-status-done",
    "tool-status-error",
    "tool-status-waiting",
    "tool-status-denied",
    "permission-title",
    "permission-allow-always",
    "permission-deny",
    "approval-reason",
    "approval-subagent",
    "approval-disconnected",
    "approval-back",
    "approval-wildcard",
    "permission-allow-once",
    "approval-allow",
    "approval-scope-session",
    "approval-scope-profile",
    "approval-scope-user",
    "approval-scope-workspace",
    "approval-allowed",
    "approval-denied",
    "approval-risk-r0",
    "approval-risk-r1",
    "approval-risk-r2",
    "approval-risk-r3",
    "approval-by-human",
    "approval-by-rule",
    "approval-by-mode",
    "approval-by-classifier",
    "mode-manual",
    "mode-accept-edits",
    "mode-auto",
    "mode-plan",
    "mode-dont-ask",
    "drawer-title",
    "drawer-tab-tools",
    "drawer-tab-files",
    "drawer-tab-approvals",
    "drawer-tab-memory",
    "files-refresh",
    "files-no-cwd",
    "files-empty",
    "files-truncated",
    "files-hint",
    "drawer-tools-empty",
    "drawer-todos-title",
    "todo-status-pending",
    "todo-status-in-progress",
    "todo-status-completed",
    "tool-collapse",
    "tool-expand",
    "tool-input",
    "tool-output",
    "diff-preview",
    "diff-mode-unified",
    "diff-mode-split",
    "drawer-tools-running",
    "drawer-tools-finished",
    "drawer-approvals-pending",
    "drawer-approvals-history",
    "drawer-approvals-empty",
    "drawer-memory-hint",
    "memory-scope-profile",
    "memory-scope-user",
    "memory-scope-workspace",
    "memory-pending-tag",
    "memory-profile-desc",
    "memory-user-desc",
    "memory-workspace-desc",
];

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
pub fn t(key: &str) -> SharedString {
    I18n::global().t(&ui_locale(), key).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_keys_exist_in_english_and_chinese() {
        let i18n = I18n::global();
        for key in DESKTOP_KEYS {
            let en = i18n.t("en", key);
            let zh = i18n.t("zh-CN", key);
            assert_ne!(en, *key, "missing en {key}");
            assert_ne!(zh, *key, "missing zh-CN {key}");
        }
    }

    #[test]
    fn unknown_key_falls_back_to_itself() {
        assert_eq!(I18n::global().t("zh-CN", "no-such-key"), "no-such-key");
    }
}
