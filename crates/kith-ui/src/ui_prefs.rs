//! Interface preferences kept on the current device (K-229, K-237).
//!
//! Theme, accent color, app icon, fonts and display settings, conversation layout, thinking
//! display, busy-turn sending behavior, desktop notifications, and the interface language belong
//! to the device or browser, not to a `kithd`. Desktop keeps them in
//! `<KITH_DATA_HOME>/state/desktop/ui.json`; Web keeps them in the browser's `localStorage`. A
//! missing or invalid store falls back to the defaults. The reply language stays in the service's
//! `config.locale`.

use kith_protocol::command::BusyMode;
use kith_protocol::config::{AccentColor, AppIcon, ColorMode, ConversationWidth, DisplayPrefs, ThinkingDisplay};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ConversationDetail {
    Concise,
    #[default]
    Detailed,
}

/// When to post a system notification for a finished turn (ChatGPT-style).
/// The window being active counts as focused, regardless of which session is shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum TurnFinishNotify {
    Never,
    #[default]
    UnfocusedOnly,
    Always,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct UiPrefs {
    /// Interface language (`en` or `zh-CN`). `None` follows the system or browser.
    pub(super) locale: Option<String>,
    pub(super) color_mode: ColorMode,
    pub(super) accent_color: AccentColor,
    pub(super) app_icon: AppIcon,
    pub(super) thinking_display: ThinkingDisplay,
    pub(super) conversation_detail: ConversationDetail,
    pub(super) conversation_width: ConversationWidth,
    /// How a message sent while a turn is running is delivered (`steer` / `follow_up` / `send_now`).
    pub(super) busy_mode: BusyMode,
    /// Completion (turn-finished) notification timing. Default: unfocused only.
    /// Legacy `notifications: false` maps to `Never` on load (see `parse`).
    pub(super) turn_finish_notify: TurnFinishNotify,
    /// Notify when a session needs approval. Default on.
    pub(super) notify_approval: bool,
    /// Notify when a session asks a question or needs input. Default on.
    pub(super) notify_question: bool,
    pub(super) display: DisplayPrefs,
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            locale: None,
            color_mode: ColorMode::default(),
            accent_color: AccentColor::default(),
            app_icon: AppIcon::default(),
            thinking_display: ThinkingDisplay::default(),
            conversation_detail: ConversationDetail::default(),
            conversation_width: ConversationWidth::default(),
            busy_mode: BusyMode::default(),
            turn_finish_notify: TurnFinishNotify::default(),
            notify_approval: true,
            notify_question: true,
            display: DisplayPrefs::default(),
        }
    }
}

impl UiPrefs {
    fn parse(text: &str) -> Self {
        // Legacy stores carried a single `notifications: bool`, where `false`
        // meant "never notify". Map it onto the completion timing and re-enable
        // the approval/question switches; `true` keeps the defaults.
        let legacy_off = serde_json::from_str::<serde_json::Value>(text)
            .ok()
            .as_ref()
            .and_then(|value| value.get("notifications"))
            .and_then(serde_json::Value::as_bool)
            == Some(false);
        let mut prefs: Self = serde_json::from_str(text).unwrap_or_default();
        if legacy_off {
            prefs.turn_finish_notify = TurnFinishNotify::Never;
        }
        prefs.locale = prefs.locale.as_deref().and_then(kith_protocol::locale::normalize_locale).map(str::to_owned);
        let defaults = DisplayPrefs::default();
        if !DisplayPrefs::UI_RANGE.contains(&prefs.display.ui_font_size) {
            prefs.display.ui_font_size = defaults.ui_font_size;
        }
        if !DisplayPrefs::CODE_RANGE.contains(&prefs.display.code_font_size) {
            prefs.display.code_font_size = defaults.code_font_size;
        }
        prefs
    }
}

#[cfg(not(target_family = "wasm"))]
mod store {
    use super::UiPrefs;
    use std::path::Path;

    #[cfg(not(test))]
    fn path() -> std::path::PathBuf {
        kith_paths::data(&super::super::live::kith_home()).join(kith_paths::UI_PREFS)
    }

    #[cfg(not(test))]
    pub(super) fn load() -> UiPrefs {
        load_from(&path())
    }

    pub(super) fn load_from(path: &Path) -> UiPrefs {
        std::fs::read_to_string(path).map(|text| UiPrefs::parse(&text)).unwrap_or_default()
    }

    #[cfg(not(test))]
    pub(super) fn save(prefs: &UiPrefs) -> std::io::Result<()> {
        save_to(&path(), prefs)
    }

    pub(super) fn save_to(path: &Path, prefs: &UiPrefs) -> std::io::Result<()> {
        let parent = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
        std::fs::create_dir_all(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(&mut file, prefs)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }
}

#[cfg(target_family = "wasm")]
mod store {
    use super::UiPrefs;

    const KEY: &str = "kith.ui-prefs";

    fn storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok().flatten()
    }

    pub(super) fn load() -> UiPrefs {
        storage()
            .and_then(|storage| storage.get_item(KEY).ok().flatten())
            .map(|text| UiPrefs::parse(&text))
            .unwrap_or_default()
    }

    pub(super) fn save(prefs: &UiPrefs) -> Result<(), String> {
        let text = serde_json::to_string(prefs).map_err(|err| err.to_string())?;
        let storage = storage().ok_or_else(|| "localStorage is unavailable".to_string())?;
        storage.set_item(KEY, &text).map_err(|err| format!("{err:?}"))
    }
}

pub(super) fn load() -> UiPrefs {
    // Tests must not read or write the developer's own preferences.
    #[cfg(test)]
    {
        UiPrefs::default()
    }
    #[cfg(not(test))]
    {
        store::load()
    }
}

pub(super) fn save(prefs: &UiPrefs) -> Result<(), String> {
    #[cfg(test)]
    {
        let _ = prefs;
        Ok(())
    }
    #[cfg(not(test))]
    {
        store::save(prefs).map_err(|err| err.to_string())
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;

    #[test]
    fn missing_or_invalid_store_falls_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state/desktop/ui.json");
        assert_eq!(store::load_from(&path), UiPrefs::default());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{not json").unwrap();
        assert_eq!(store::load_from(&path), UiPrefs::default());
        std::fs::write(&path, r#"{"color_mode":"neon"}"#).unwrap();
        assert_eq!(store::load_from(&path), UiPrefs::default());
    }

    #[test]
    fn legacy_notifications_flag_migrates_to_turn_finish_timing() {
        let off = UiPrefs::parse(r#"{"notifications":false}"#);
        assert_eq!(off.turn_finish_notify, TurnFinishNotify::Never);
        assert!(off.notify_approval);
        assert!(off.notify_question);

        let on = UiPrefs::parse(r#"{"notifications":true}"#);
        assert_eq!(on.turn_finish_notify, TurnFinishNotify::UnfocusedOnly);

        let absent = UiPrefs::parse(r#"{}"#);
        assert_eq!(absent.turn_finish_notify, TurnFinishNotify::UnfocusedOnly);
    }

    #[test]
    fn prefs_round_trip_and_invalid_values_are_normalized() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ui.json");
        let prefs = UiPrefs {
            locale: Some("zh-CN".into()),
            color_mode: ColorMode::Dark,
            accent_color: AccentColor::Sage,
            busy_mode: BusyMode::FollowUp,
            turn_finish_notify: TurnFinishNotify::Never,
            notify_approval: false,
            notify_question: false,
            display: DisplayPrefs { ui_font_size: 18, ..DisplayPrefs::default() },
            ..UiPrefs::default()
        };
        store::save_to(&path, &prefs).unwrap();
        assert_eq!(store::load_from(&path), prefs);
        std::fs::write(&path, r#"{"locale":"fr","display":{"ui_font_size":99,"code_font_size":2}}"#).unwrap();
        let loaded = store::load_from(&path);
        assert_eq!(loaded.locale, None);
        assert_eq!(loaded.display, DisplayPrefs::default());
    }
}
