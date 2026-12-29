//! Interface preferences kept on the current device (K-229, K-237).
//!
//! Theme, accent color, app icon, fonts and display settings, conversation layout, thinking
//! display, busy-turn sending behavior, desktop notifications, and the interface language belong
//! to the device or browser, not to a `kithd`. Desktop keeps them in
//! `<KITH_DATA_HOME>/state/desktop/ui.json`; Web keeps them in the browser's `localStorage`. A
//! missing or invalid store falls back to the defaults. The reply language stays in the service's
//! `config.locale`.

use kith_client::update::UpdateChannel;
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SidebarGroupBy {
    #[default]
    Project,
    Time,
    None,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SidebarSortBy {
    #[default]
    Updated,
    Created,
    Name,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SidebarSortOrder {
    #[default]
    Desc,
    Asc,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum MarkdownPreviewMode {
    #[default]
    Preview,
    Source,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum MermaidTheme {
    #[default]
    Kith,
    Studio,
    Tokyo,
    Aurora,
    Prism,
    Gruvbox,
    Paper,
    Sketch,
    Monograph,
}

impl MermaidTheme {
    pub(super) const ALL: [Self; 9] = [
        Self::Kith,
        Self::Studio,
        Self::Tokyo,
        Self::Aurora,
        Self::Prism,
        Self::Gruvbox,
        Self::Paper,
        Self::Sketch,
        Self::Monograph,
    ];
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum MermaidEdgeStyle {
    #[default]
    Curved,
    Rounded,
    Orthogonal,
}

impl MermaidEdgeStyle {
    pub(super) const ALL: [Self; 3] = [Self::Curved, Self::Rounded, Self::Orthogonal];
}

pub(super) const DEFAULT_MARKDOWN_PREVIEW_WIDTH: u16 = 700;
pub(super) const MARKDOWN_PREVIEW_WIDTH_PRESETS: [u16; 5] = [600, 700, 800, 900, 1000];
pub(super) const MARKDOWN_PREVIEW_WIDTH_RANGE: std::ops::RangeInclusive<u16> = 480..=1600;

pub(super) const DEFAULT_SIDEBAR_OPACITY: u8 = 100;
pub(super) const SIDEBAR_OPACITY_PRESETS: [u8; 5] = [100, 85, 75, 65, 55];
pub(super) const SIDEBAR_OPACITY_RANGE: std::ops::RangeInclusive<u8> = 40..=100;

pub(super) const DEFAULT_BACKGROUND_OVERLAY_OPACITY: u8 = 85;
pub(super) const BACKGROUND_OVERLAY_PRESETS: [u8; 4] = [85, 75, 65, 55];
pub(super) const BACKGROUND_OVERLAY_RANGE: std::ops::RangeInclusive<u8> = 40..=95;

fn default_sidebar_opacity() -> u8 {
    DEFAULT_SIDEBAR_OPACITY
}

fn default_background_overlay_opacity() -> u8 {
    DEFAULT_BACKGROUND_OVERLAY_OPACITY
}

fn default_auto_check_updates() -> bool {
    true
}

/// Last known event marker of an errored session whose sidebar alert was dismissed or viewed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct SessionErrorStamp {
    pub(super) seq: u64,
    pub(super) updated_at: i64,
}

#[cfg(feature = "gpui")]
impl SessionErrorStamp {
    pub(super) fn from_summary(session: &kith_client::SessionSummary) -> Self {
        Self { seq: session.last_event_seq, updated_at: session.updated_at }
    }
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
    /// Developer mode: show the daemon log viewer tab in Settings. Default off.
    pub(super) developer_mode: bool,
    pub(super) sidebar_group_by: SidebarGroupBy,
    pub(super) sidebar_sort_by: SidebarSortBy,
    pub(super) sidebar_sort_order: SidebarSortOrder,
    pub(super) markdown_default_mode: MarkdownPreviewMode,
    /// Maximum width in pixels for Markdown preview content; `None` uses the full pane width.
    pub(super) markdown_preview_width: Option<u16>,
    pub(super) mermaid_theme: MermaidTheme,
    pub(super) mermaid_edge_style: MermaidEdgeStyle,
    /// Sidebar surface opacity percentage (`40..=100`); `100` keeps the window opaque.
    #[serde(default = "default_sidebar_opacity")]
    pub(super) sidebar_opacity: u8,
    /// Filename (native) or storage marker (web) for the local app wallpaper image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) background_image: Option<String>,
    /// Readability scrim opacity percentage (`40..=95`) painted above the wallpaper image.
    #[serde(default = "default_background_overlay_opacity")]
    pub(super) background_overlay_opacity: u8,
    /// Acknowledged errored sessions keyed by service key then session ID, so their sidebar
    /// alerts stay hidden across restarts until a newer error arrives.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(super) dismissed_session_errors:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, SessionErrorStamp>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) update_channel: Option<UpdateChannel>,
    #[serde(default = "default_auto_check_updates")]
    pub(super) auto_check_updates: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) last_update_check_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) update_etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) skipped_update_version: Option<String>,
    pub(super) display: DisplayPrefs,
}

impl UiPrefs {
    #[cfg(feature = "gpui")]
    pub(super) fn effective_update_channel(&self) -> UpdateChannel {
        self.update_channel.unwrap_or_else(|| UpdateChannel::default_for_version(env!("CARGO_PKG_VERSION")))
    }

    pub(super) fn sidebar_view_is_default(&self) -> bool {
        self.sidebar_group_by == SidebarGroupBy::Project
            && self.sidebar_sort_by == SidebarSortBy::Updated
            && self.sidebar_sort_order == SidebarSortOrder::Desc
    }

    #[cfg(feature = "gpui")]
    pub(super) fn is_session_error_dismissed(&self, service_key: &str, session: &kith_client::SessionSummary) -> bool {
        self.dismissed_session_errors
            .get(service_key)
            .and_then(|sessions| sessions.get(session.id.as_str()))
            .is_some_and(|stamp| session.last_event_seq <= stamp.seq && session.updated_at <= stamp.updated_at)
    }

    #[cfg(feature = "gpui")]
    pub(super) fn dismiss_session_error(
        &mut self,
        service_key: &str,
        session_id: &str,
        stamp: SessionErrorStamp,
    ) -> bool {
        let entry = self.dismissed_session_errors.entry(service_key.to_owned()).or_default();
        if let Some(existing) = entry.get_mut(session_id) {
            let next = SessionErrorStamp {
                seq: existing.seq.max(stamp.seq),
                updated_at: existing.updated_at.max(stamp.updated_at),
            };
            if *existing == next {
                return false;
            }
            *existing = next;
            true
        } else {
            entry.insert(session_id.to_owned(), stamp);
            true
        }
    }

    #[cfg(feature = "gpui")]
    pub(super) fn prune_service_session_errors(
        &mut self,
        service_key: &str,
        sessions: &[kith_client::SessionSummary],
    ) -> bool {
        let Some(entries) = self.dismissed_session_errors.get_mut(service_key) else {
            return false;
        };
        let before = entries.len();
        entries.retain(|id, _| sessions.iter().any(|session| session.id.as_str() == id && session.status == "error"));
        let changed = entries.len() != before;
        if entries.is_empty() {
            self.dismissed_session_errors.remove(service_key);
        }
        changed
    }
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
            developer_mode: false,
            sidebar_group_by: SidebarGroupBy::default(),
            sidebar_sort_by: SidebarSortBy::default(),
            sidebar_sort_order: SidebarSortOrder::default(),
            markdown_default_mode: MarkdownPreviewMode::default(),
            markdown_preview_width: Some(DEFAULT_MARKDOWN_PREVIEW_WIDTH),
            mermaid_theme: MermaidTheme::default(),
            mermaid_edge_style: MermaidEdgeStyle::default(),
            sidebar_opacity: DEFAULT_SIDEBAR_OPACITY,
            background_image: None,
            background_overlay_opacity: DEFAULT_BACKGROUND_OVERLAY_OPACITY,
            dismissed_session_errors: std::collections::BTreeMap::new(),
            update_channel: None,
            auto_check_updates: true,
            last_update_check_at: None,
            update_etag: None,
            skipped_update_version: None,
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
        if let Some(width) = prefs.markdown_preview_width
            && !MARKDOWN_PREVIEW_WIDTH_RANGE.contains(&width)
        {
            prefs.markdown_preview_width = Some(DEFAULT_MARKDOWN_PREVIEW_WIDTH);
        }
        if !SIDEBAR_OPACITY_RANGE.contains(&prefs.sidebar_opacity) {
            prefs.sidebar_opacity = DEFAULT_SIDEBAR_OPACITY;
        }
        if !BACKGROUND_OVERLAY_RANGE.contains(&prefs.background_overlay_opacity) {
            prefs.background_overlay_opacity = DEFAULT_BACKGROUND_OVERLAY_OPACITY;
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

    #[test]
    fn sidebar_view_prefs_round_trip_and_default_check() {
        let defaults = UiPrefs::default();
        assert!(defaults.sidebar_view_is_default());

        let custom = UiPrefs {
            sidebar_group_by: SidebarGroupBy::Time,
            sidebar_sort_by: SidebarSortBy::Name,
            sidebar_sort_order: SidebarSortOrder::Asc,
            ..UiPrefs::default()
        };
        assert!(!custom.sidebar_view_is_default());
        let json = serde_json::to_string(&custom).unwrap();
        assert_eq!(UiPrefs::parse(&json), custom);
    }

    #[test]
    fn markdown_preview_prefs_default_round_trip_and_clamp() {
        let defaults = UiPrefs::parse("{}");
        assert_eq!(defaults.markdown_default_mode, MarkdownPreviewMode::Preview);
        assert_eq!(defaults.markdown_preview_width, Some(DEFAULT_MARKDOWN_PREVIEW_WIDTH));

        let full = UiPrefs {
            markdown_default_mode: MarkdownPreviewMode::Source,
            markdown_preview_width: None,
            ..UiPrefs::default()
        };
        let encoded = serde_json::to_string(&full).unwrap();
        let decoded = UiPrefs::parse(&encoded);
        assert_eq!(decoded.markdown_default_mode, MarkdownPreviewMode::Source);
        assert_eq!(decoded.markdown_preview_width, None);

        let custom = UiPrefs::parse(r#"{"markdown_preview_width":900}"#);
        assert_eq!(custom.markdown_preview_width, Some(900));

        let clamped_low = UiPrefs::parse(r#"{"markdown_preview_width":100}"#);
        assert_eq!(clamped_low.markdown_preview_width, Some(DEFAULT_MARKDOWN_PREVIEW_WIDTH));

        let clamped_high = UiPrefs::parse(r#"{"markdown_preview_width":9999}"#);
        assert_eq!(clamped_high.markdown_preview_width, Some(DEFAULT_MARKDOWN_PREVIEW_WIDTH));
    }

    #[test]
    fn mermaid_prefs_default_round_trip_and_fallback() {
        let defaults = UiPrefs::parse("{}");
        assert_eq!(defaults.mermaid_theme, MermaidTheme::Kith);
        assert_eq!(defaults.mermaid_edge_style, MermaidEdgeStyle::Curved);

        let custom = UiPrefs {
            mermaid_theme: MermaidTheme::Sketch,
            mermaid_edge_style: MermaidEdgeStyle::Rounded,
            ..UiPrefs::default()
        };
        let encoded = serde_json::to_string(&custom).unwrap();
        let decoded = UiPrefs::parse(&encoded);
        assert_eq!(decoded.mermaid_theme, MermaidTheme::Sketch);
        assert_eq!(decoded.mermaid_edge_style, MermaidEdgeStyle::Rounded);

        let orthogonal = UiPrefs::parse(r#"{"mermaid_theme":"tokyo","mermaid_edge_style":"orthogonal"}"#);
        assert_eq!(orthogonal.mermaid_theme, MermaidTheme::Tokyo);
        assert_eq!(orthogonal.mermaid_edge_style, MermaidEdgeStyle::Orthogonal);

        let invalid = UiPrefs::parse(r#"{"mermaid_theme":"neon","mermaid_edge_style":"zigzag"}"#);
        assert_eq!(invalid.mermaid_theme, MermaidTheme::Kith);
        assert_eq!(invalid.mermaid_edge_style, MermaidEdgeStyle::Curved);
    }

    #[test]
    fn background_prefs_default_round_trip_and_clamp() {
        let defaults = UiPrefs::parse("{}");
        assert_eq!(defaults.sidebar_opacity, DEFAULT_SIDEBAR_OPACITY);
        assert_eq!(defaults.background_image, None);
        assert_eq!(defaults.background_overlay_opacity, DEFAULT_BACKGROUND_OVERLAY_OPACITY);

        let custom = UiPrefs {
            sidebar_opacity: 75,
            background_image: Some("wallpaper.png".into()),
            background_overlay_opacity: 65,
            ..UiPrefs::default()
        };
        let encoded = serde_json::to_string(&custom).unwrap();
        assert_eq!(UiPrefs::parse(&encoded), custom);

        let clamped_low = UiPrefs::parse(r#"{"sidebar_opacity":10,"background_overlay_opacity":5}"#);
        assert_eq!(clamped_low.sidebar_opacity, DEFAULT_SIDEBAR_OPACITY);
        assert_eq!(clamped_low.background_overlay_opacity, DEFAULT_BACKGROUND_OVERLAY_OPACITY);

        let clamped_high = UiPrefs::parse(r#"{"sidebar_opacity":200,"background_overlay_opacity":100}"#);
        assert_eq!(clamped_high.sidebar_opacity, DEFAULT_SIDEBAR_OPACITY);
        assert_eq!(clamped_high.background_overlay_opacity, DEFAULT_BACKGROUND_OVERLAY_OPACITY);
    }

    #[cfg(feature = "gpui")]
    #[test]
    fn dismissed_session_errors_round_trip_suppress_same_error_and_reopen_on_newer_failure() {
        let make = |id: &str, status: &str, seq: u64, updated_at: i64| kith_client::SessionSummary {
            id: kith_protocol::ids::SessionId::new(id),
            project_id: None,
            title: None,
            title_generating: false,
            archived_at: None,
            pinned_at: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: status.into(),
            pending_attention: false,
            last_event_seq: seq,
            created_at: 0,
            updated_at,
        };

        let mut prefs = UiPrefs::default();
        let initial = make("s-err", "error", 5, 1000);
        assert!(prefs.dismiss_session_error("remote-1", "s-err", SessionErrorStamp::from_summary(&initial)));
        // Dismissing the same stamp again is a no-op.
        assert!(!prefs.dismiss_session_error("remote-1", "s-err", SessionErrorStamp::from_summary(&initial)));

        let encoded = serde_json::to_string(&prefs).unwrap();
        let mut decoded = UiPrefs::parse(&encoded);
        assert!(decoded.is_session_error_dismissed("remote-1", &initial));
        assert!(!decoded.is_session_error_dismissed("remote-1", &make("s-err", "error", 6, 1000)));
        assert!(!decoded.is_session_error_dismissed("remote-1", &make("s-err", "error", 5, 1001)));

        // Still errored: pruning keeps it.
        assert!(!decoded.prune_service_session_errors("remote-1", &[initial]));
        assert!(decoded.dismissed_session_errors.contains_key("remote-1"));

        // Recovered or deleted: pruning removes the entry and drops the empty service map.
        assert!(decoded.prune_service_session_errors("remote-1", &[make("s-err", "idle", 7, 1500)]));
        assert!(!decoded.dismissed_session_errors.contains_key("remote-1"));
    }
}
