//! Owner configuration shared by the service and its clients.

use crate::permission::PermissionMode;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Persona {
    /// Name the assistant goes by.
    #[serde(default)]
    pub name: Option<String>,
    /// Appended to the core system prompt.
    #[serde(default)]
    pub system_prompt: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelPrefs {
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub overrides:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, crate::reasoning::ModelOptions>>,
    /// `provider/model`, e.g. `deepseek/deepseek-flash`. `None` leaves the model unspecified.
    #[serde(default)]
    #[serde(with = "crate::provider::identity")]
    pub default: Option<String>,
    /// Optional `provider/model` (or bare model id) used for compaction summaries and
    /// `PreCompact` memory extraction. `None` = reuse the session's active model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(with = "crate::provider::identity")]
    pub compaction_model: Option<String>,
    /// Optional cheap `provider/model` used to title new sessions. Titles fall back to the first
    /// user sentence when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(with = "crate::provider::identity")]
    pub title_model: Option<String>,
    /// Optional classifier `provider/model`. When absent, use the session's model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(with = "crate::provider::identity")]
    pub classifier_model: Option<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub thinking:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, crate::reasoning::ThinkingMode>>,
}

/// Optional caps applied when a session is created.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RunLimits {
    /// Main-session step cap. `None` = core default (200).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_steps: Option<u32>,
    /// Upper bound for subagent specs (`min(spec, this)`). `None` = each spec keeps its own limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent_max_steps: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_turn_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_session_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_turn_cost_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_session_cost_usd: Option<f64>,
    /// USD per million prompt tokens (cache hits billed at `cache_read_cost_per_million_usd` if set).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_cost_per_million_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_cost_per_million_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read_cost_per_million_usd: Option<f64>,
    /// Optional absolute token cap at which compaction triggers regardless of a larger model window
    /// (L8). `None` = follow the model window reserve rule only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compact_cap_tokens: Option<u64>,
}

/// Interface color. `System` is omitted from the file so a missing key follows the OS or browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorMode {
    #[default]
    System,
    Light,
    Dark,
}

fn color_mode_is_system(mode: &ColorMode) -> bool {
    *mode == ColorMode::System
}

/// Coordinated surface and accent palette. `Ink` is the default and omitted when serialized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccentColor {
    /// Warm paper and charcoal ink.
    #[default]
    Ink,
    /// Warm linen surfaces with terracotta accent.
    Vermilion,
    /// Cool mist surfaces with Nordic slate accent.
    Slate,
    /// Soft celadon surfaces with pine sage accent.
    Sage,
}

impl AccentColor {
    pub const ALL: [Self; 4] = [Self::Ink, Self::Vermilion, Self::Slate, Self::Sage];
}

fn accent_color_is_default(accent: &AccentColor) -> bool {
    *accent == AccentColor::default()
}

/// Syntax palette for file previews, diffs, and code blocks. `Kith` is the default and omitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditorTheme {
    #[default]
    Kith,
    Ayu,
    Flexoki,
    Catppuccin,
    Gruvbox,
}

impl EditorTheme {
    pub const ALL: [Self; 5] = [Self::Kith, Self::Ayu, Self::Flexoki, Self::Catppuccin, Self::Gruvbox];
}

fn editor_theme_is_kith(theme: &EditorTheme) -> bool {
    *theme == EditorTheme::Kith
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppIcon {
    #[default]
    Flying,
    Perched,
}

fn app_icon_is_flying(icon: &AppIcon) -> bool {
    *icon == AppIcon::Flying
}

/// How the conversation shows the model's thinking (K-174). The default is omitted from the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThinkingDisplay {
    /// Always show the full text; never folds.
    Expanded,
    /// Show the text while thinking, then fold it to one line.
    Collapse,
    /// A fixed-height window that scrolls with new text, then folds to one line.
    #[default]
    Ticker,
}

fn thinking_display_is_default(display: &ThinkingDisplay) -> bool {
    *display == ThinkingDisplay::default()
}

/// How changed lines are marked in code diffs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffChangeStyle {
    /// Tinted row background plus `+`/`−` signs.
    #[default]
    Both,
    /// Tinted background with a colored bar.
    Color,
    /// Only `+`/`−` signs, with no background tint.
    Signs,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewLayout {
    #[default]
    Full,
    Split,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffLayout {
    #[default]
    Unified,
    Split,
}

fn diff_layout_is_unified(layout: &DiffLayout) -> bool {
    *layout == DiffLayout::Unified
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplayPrefs {
    #[serde(deserialize_with = "ui_size")]
    pub ui_font_size: u8,
    #[serde(deserialize_with = "code_size")]
    pub code_font_size: u8,
    pub preview_layout: PreviewLayout,
    #[serde(skip_serializing_if = "diff_layout_is_unified")]
    pub diff_layout: DiffLayout,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub diff_soft_wrap: bool,
    #[serde(default, skip_serializing_if = "diff_changes_is_both")]
    pub diff_changes: DiffChangeStyle,
    #[serde(default, skip_serializing_if = "editor_theme_is_kith")]
    pub editor_theme: EditorTheme,
}

fn diff_changes_is_both(style: &DiffChangeStyle) -> bool {
    *style == DiffChangeStyle::Both
}

impl Default for DisplayPrefs {
    fn default() -> Self {
        Self {
            ui_font_size: 14,
            code_font_size: 13,
            preview_layout: PreviewLayout::Full,
            diff_layout: DiffLayout::Unified,
            diff_soft_wrap: false,
            diff_changes: DiffChangeStyle::Both,
            editor_theme: EditorTheme::Kith,
        }
    }
}

impl DisplayPrefs {
    pub const UI_RANGE: std::ops::RangeInclusive<u8> = 12..=20;
    pub const CODE_RANGE: std::ops::RangeInclusive<u8> = 10..=24;

    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

fn ui_size<'de, D: serde::Deserializer<'de>>(de: D) -> Result<u8, D::Error> {
    let size = u8::deserialize(de)?;
    DisplayPrefs::UI_RANGE
        .contains(&size)
        .then_some(size)
        .ok_or_else(|| serde::de::Error::custom("ui_font_size must be 12..=20"))
}

fn code_size<'de, D: serde::Deserializer<'de>>(de: D) -> Result<u8, D::Error> {
    let size = u8::deserialize(de)?;
    DisplayPrefs::CODE_RANGE
        .contains(&size)
        .then_some(size)
        .ok_or_else(|| serde::de::Error::custom("code_font_size must be 10..=24"))
}

/// Settings read when creating a session. The file is the source of truth.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OwnerConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
    #[serde(default, skip_serializing_if = "color_mode_is_system")]
    pub color_mode: ColorMode,
    #[serde(default, skip_serializing_if = "accent_color_is_default")]
    pub accent_color: AccentColor,
    #[serde(default, skip_serializing_if = "app_icon_is_flying")]
    pub app_icon: AppIcon,
    #[serde(default, skip_serializing_if = "thinking_display_is_default")]
    pub thinking_display: ThinkingDisplay,
    #[serde(default, skip_serializing_if = "conversation_width_is_standard")]
    pub conversation_width: ConversationWidth,
    #[serde(default)]
    pub busy_mode: crate::command::BusyMode,
    /// Desktop system notifications when a turn finishes or needs approval. Default on.
    #[serde(default = "notifications_default", skip_serializing_if = "notifications_is_default")]
    pub notifications: bool,
    #[serde(default, skip_serializing_if = "DisplayPrefs::is_default")]
    pub display: DisplayPrefs,
    #[serde(default)]
    pub persona: Persona,
    #[serde(default)]
    pub model: ModelPrefs,
    #[serde(default)]
    pub limits: RunLimits,
    #[serde(default)]
    pub memory: MemoryPrefs,
    #[serde(default)]
    pub permissions: OwnerPermissions,
    #[serde(default, skip_serializing_if = "WebFetchPrefs::is_empty")]
    pub web_fetch: WebFetchPrefs,
    /// OS sandbox for shell commands. Missing files and missing keys enable it.
    #[serde(default)]
    pub sandbox: SandboxPrefs,
}

fn notifications_default() -> bool {
    true
}

fn notifications_is_default(enabled: &bool) -> bool {
    *enabled
}

impl Default for OwnerConfig {
    fn default() -> Self {
        Self {
            locale: None,
            color_mode: ColorMode::default(),
            accent_color: AccentColor::default(),
            app_icon: AppIcon::default(),
            thinking_display: ThinkingDisplay::default(),
            conversation_width: ConversationWidth::default(),
            busy_mode: crate::command::BusyMode::default(),
            notifications: notifications_default(),
            display: DisplayPrefs::default(),
            persona: Persona::default(),
            model: ModelPrefs::default(),
            limits: RunLimits::default(),
            memory: MemoryPrefs::default(),
            permissions: OwnerPermissions::default(),
            web_fetch: WebFetchPrefs::default(),
            sandbox: SandboxPrefs::default(),
        }
    }
}

/// How wide the conversation column draws. `Standard` is the 744 pt centered column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversationWidth {
    #[default]
    Standard,
    Full,
}

fn conversation_width_is_standard(width: &ConversationWidth) -> bool {
    *width == ConversationWidth::Standard
}

/// Network allowlist settings for the built-in `web_fetch` tool.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebFetchPrefs {
    /// Enforce `allowed_domains` for `web_fetch` (and `web_search` result URLs).
    /// When false, any public host is allowed while loopback, private, link-local,
    /// and cloud metadata addresses remain blocked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allowlist_enabled: bool,
    /// Domain allowlist entries (exact hosts like `docs.rs` or wildcard subdomains like
    /// `*.rust-lang.org`). Used when `allowlist_enabled` is true.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_domains: Vec<String>,
}

impl WebFetchPrefs {
    pub fn is_empty(&self) -> bool {
        !self.allowlist_enabled && self.allowed_domains.is_empty()
    }
}

/// Status of the `web_search` API key (never carries the raw secret).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebSearchSettings {
    #[serde(default)]
    pub has_stored_key: bool,
    #[serde(default)]
    pub key_from_env: bool,
}

impl WebSearchSettings {
    pub fn configured(&self) -> bool {
        self.has_stored_key || self.key_from_env
    }
}

/// Save or clear the `web_search` API key in `api-keys.toml`.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveWebSearchRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default)]
    pub clear_api_key: bool,
}

impl std::fmt::Debug for SaveWebSearchRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SaveWebSearchRequest")
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("clear_api_key", &self.clear_api_key)
            .finish()
    }
}

/// The default permission mode for new sessions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerPermissions {
    #[serde(default)]
    pub mode: PermissionMode,
}

/// Whether a sandboxed command may open IP sockets.
///
/// `Restricted` matches Codex workspace-write: local unix sockets stay available
/// on Linux and macOS, and other network calls are denied. Windows cannot enforce
/// this with an unelevated token; the status line says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxNetwork {
    Restricted,
    #[default]
    Enabled,
}

impl SandboxNetwork {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Restricted => "restricted",
            Self::Enabled => "enabled",
        }
    }
}

/// Global OS-sandbox switch. A fresh install enables it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxPrefs {
    #[serde(default = "sandbox_enabled_default")]
    pub enabled: bool,
    #[serde(default)]
    pub network: SandboxNetwork,
}

fn sandbox_enabled_default() -> bool {
    true
}

impl Default for SandboxPrefs {
    fn default() -> Self {
        Self { enabled: sandbox_enabled_default(), network: SandboxNetwork::default() }
    }
}

impl SandboxPrefs {
    /// A project override replaces the global switch. `None` inherits it.
    pub fn effective(self, project_override: Option<bool>) -> bool {
        project_override.unwrap_or(self.enabled)
    }
}

/// Per-project sandbox choice sent to `PATCH /v1/projects/{id}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectSandboxSetting {
    Inherit,
    On,
    Off,
}

impl ProjectSandboxSetting {
    pub fn override_value(self) -> Option<bool> {
        match self {
            Self::Inherit => None,
            Self::On => Some(true),
            Self::Off => Some(false),
        }
    }
}

/// Memory settings shared by the global and project layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryPrefs {
    /// Global memory layer. Default on. A project may override this with `use_global_memory`.
    #[serde(default = "global_by_default")]
    pub global: bool,
    #[serde(default = "default_recall_limit")]
    pub recall_limit: u32,
}

fn global_by_default() -> bool {
    true
}

fn default_recall_limit() -> u32 {
    8
}

impl Default for MemoryPrefs {
    fn default() -> Self {
        Self { global: global_by_default(), recall_limit: default_recall_limit() }
    }
}

impl MemoryPrefs {
    /// Project layer follows `memory_enabled`. Global layer follows `use_global`, or this switch when unset.
    pub fn layers(self, memory_enabled: bool, use_global: Option<bool>) -> crate::memory::MemoryLayers {
        crate::memory::MemoryLayers { project: memory_enabled, global: use_global.unwrap_or(self.global) }
    }
}

impl ModelPrefs {
    pub fn enabled(&self, provider: &str, model: &str, default: bool) -> bool {
        self.overrides.get(provider).and_then(|items| items.get(model)).and_then(|m| m.enabled).unwrap_or(default)
    }

    pub fn options_mut(&mut self, provider: &str, model: &str) -> &mut crate::reasoning::ModelOptions {
        self.overrides.entry(provider.into()).or_default().entry(model.into()).or_default()
    }

    pub fn choice(
        &self,
        provider: &str,
        model: &str,
        reasoning: Option<&crate::reasoning::Reasoning>,
    ) -> crate::reasoning::ThinkingMode {
        let saved = self
            .thinking
            .get(provider)
            .and_then(|items| items.get(model))
            .copied()
            .filter(|mode| reasoning.is_some_and(|desc| desc.accepts(*mode)));
        match (saved, reasoning) {
            (Some(mode), _) if mode != crate::reasoning::ThinkingMode::ProviderDefault => mode,
            (_, Some(desc)) => desc.default_mode(),
            (Some(mode), None) => mode,
            (None, None) => crate::reasoning::ThinkingMode::ProviderDefault,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thinking_display_defaults_to_ticker_and_is_omitted() {
        let config: OwnerConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(config.thinking_display, ThinkingDisplay::Ticker);
        assert!(!serde_json::to_string(&config).unwrap().contains("thinking_display"));
        let collapse: OwnerConfig = serde_json::from_str(r#"{"thinking_display":"collapse"}"#).unwrap();
        assert_eq!(collapse.thinking_display, ThinkingDisplay::Collapse);
    }

    #[test]
    fn display_defaults_and_custom_sizes_round_trip() {
        let defaults: OwnerConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(defaults.display.ui_font_size, 14);
        assert_eq!(defaults.display.code_font_size, 13);
        assert_eq!(defaults.display.preview_layout, PreviewLayout::Full);
        assert_eq!(defaults.display.diff_layout, DiffLayout::Unified);
        assert!(!defaults.display.diff_soft_wrap);
        assert_eq!(defaults.display.diff_changes, DiffChangeStyle::Both);
        assert_eq!(defaults.display.editor_theme, EditorTheme::Kith);
        assert!(!serde_json::to_string(&defaults).unwrap().contains("editor_theme"));
        let config: OwnerConfig = serde_json::from_str(
            r#"{"display":{"ui_font_size":18,"preview_layout":"split","diff_changes":"signs",
                "diff_layout":"split","diff_soft_wrap":true,"editor_theme":"ayu"}}"#,
        )
        .unwrap();
        assert_eq!(config.display.code_font_size, 13);
        assert_eq!(config.display.preview_layout, PreviewLayout::Split);
        assert_eq!(config.display.diff_layout, DiffLayout::Split);
        assert!(config.display.diff_soft_wrap);
        assert_eq!(config.display.diff_changes, DiffChangeStyle::Signs);
        assert_eq!(config.display.editor_theme, EditorTheme::Ayu);
        assert_eq!(config.display.ui_font_size, 18);
        assert_eq!(serde_json::from_str::<OwnerConfig>(&serde_json::to_string(&config).unwrap()).unwrap(), config);
        let mut default_editor = config.clone();
        default_editor.display.editor_theme = EditorTheme::Kith;
        assert!(!serde_json::to_string(&default_editor).unwrap().contains("editor_theme"));
        for (theme, name) in [
            (EditorTheme::Kith, "kith"),
            (EditorTheme::Ayu, "ayu"),
            (EditorTheme::Flexoki, "flexoki"),
            (EditorTheme::Catppuccin, "catppuccin"),
            (EditorTheme::Gruvbox, "gruvbox"),
        ] {
            let parsed: OwnerConfig =
                serde_json::from_str(&format!(r#"{{"display":{{"editor_theme":"{name}"}}}}"#)).unwrap();
            assert_eq!(parsed.display.editor_theme, theme);
        }
        assert!(serde_json::from_str::<OwnerConfig>(r#"{"display":{"ui_font_size":0}}"#).is_err());
        assert!(serde_json::from_str::<OwnerConfig>(r#"{"display":{"code_font_size":100}}"#).is_err());
        assert!(serde_json::from_str::<OwnerConfig>(r#"{"display":{"editor_theme":"one_dark"}}"#).is_err());
    }

    #[test]
    fn app_icon_is_independent_of_color_mode() {
        let mut config: OwnerConfig = serde_json::from_str(r#"{"color_mode":"dark"}"#).unwrap();
        assert_eq!(config.app_icon, AppIcon::Flying);
        assert!(serde_json::to_value(&config).unwrap().get("app_icon").is_none());
        config.app_icon = AppIcon::Perched;
        let saved = serde_json::to_value(&config).unwrap();
        assert_eq!(saved["app_icon"], "perched");
        assert_eq!(serde_json::from_value::<OwnerConfig>(saved).unwrap(), config);
        assert!(serde_json::from_str::<OwnerConfig>(r#"{"app_icon":"dark"}"#).is_err());
    }

    #[test]
    fn accent_color_defaults_to_ink_and_round_trips() {
        let mut config: OwnerConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(config.accent_color, AccentColor::Ink);
        assert!(serde_json::to_value(&config).unwrap().get("accent_color").is_none());
        for (accent, name) in
            [(AccentColor::Vermilion, "vermilion"), (AccentColor::Slate, "slate"), (AccentColor::Sage, "sage")]
        {
            config.accent_color = accent;
            let saved = serde_json::to_value(&config).unwrap();
            assert_eq!(saved["accent_color"], name);
            assert_eq!(serde_json::from_value::<OwnerConfig>(saved).unwrap().accent_color, accent);
        }
        assert!(serde_json::from_str::<OwnerConfig>(r#"{"accent_color":"neon"}"#).is_err());
    }

    #[test]
    fn conversation_width_defaults_to_standard_and_is_omitted() {
        let config: OwnerConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(config.conversation_width, ConversationWidth::Standard);
        assert!(!serde_json::to_string(&config).unwrap().contains("conversation_width"));
        let full: OwnerConfig = serde_json::from_str(r#"{"conversation_width":"full"}"#).unwrap();
        assert_eq!(full.conversation_width, ConversationWidth::Full);
        assert!(serde_json::to_string(&full).unwrap().contains(r#""conversation_width":"full""#));
    }

    #[test]
    fn busy_mode_defaults_to_steer_and_round_trips() {
        use crate::command::BusyMode;
        let config: OwnerConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(config.busy_mode, BusyMode::Steer);
        for (name, mode) in
            [("steer", BusyMode::Steer), ("follow_up", BusyMode::FollowUp), ("send_now", BusyMode::SendNow)]
        {
            let config: OwnerConfig = serde_json::from_value(serde_json::json!({"busy_mode": name})).unwrap();
            assert_eq!(config.busy_mode, mode);
            assert_eq!(serde_json::to_value(config).unwrap()["busy_mode"], name);
        }
    }

    #[test]
    fn notifications_default_to_on_and_round_trip() {
        let config: OwnerConfig = serde_json::from_str("{}").unwrap();
        assert!(config.notifications);
        assert!(serde_json::to_value(&config).unwrap().get("notifications").is_none());
        let off: OwnerConfig = serde_json::from_str(r#"{"notifications":false}"#).unwrap();
        assert!(!off.notifications);
        assert_eq!(serde_json::to_value(&off).unwrap()["notifications"], false);
        assert_eq!(serde_json::from_value::<OwnerConfig>(serde_json::to_value(&off).unwrap()).unwrap(), off);
    }

    #[test]
    fn missing_settings_default_to_review_and_auto_mode() {
        let config: OwnerConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(config, OwnerConfig::default());
        assert!(config.notifications);
        assert!(config.memory.global);
        assert_eq!(config.color_mode, ColorMode::System);
        let layers = config.memory.layers(true, None);
        assert!(layers.project && layers.global);
        assert!(!config.memory.layers(false, Some(false)).any());
        assert!(config.memory.layers(false, Some(true)).global);
        assert!(!config.memory.layers(true, Some(false)).global);
        assert_eq!(config.memory.recall_limit, 8);
        assert_eq!(config.permissions.mode, PermissionMode::Auto);
        assert!(config.sandbox.enabled);
        assert_eq!(config.sandbox.network, SandboxNetwork::Enabled);
        assert!(config.sandbox.effective(None));
        assert!(!config.sandbox.effective(Some(false)));
        assert!(SandboxPrefs { enabled: false, ..SandboxPrefs::default() }.effective(Some(true)));
    }

    #[test]
    fn owner_settings_round_trip_without_profile_fields() {
        let config = OwnerConfig {
            locale: Some("zh-CN".into()),
            model: ModelPrefs { compaction_model: Some("provider/summary".into()), ..ModelPrefs::default() },
            memory: MemoryPrefs { global: false, ..MemoryPrefs::default() },
            permissions: OwnerPermissions { mode: PermissionMode::Auto },
            web_fetch: WebFetchPrefs {
                allowlist_enabled: true,
                allowed_domains: vec!["docs.rs".into(), "*.rust-lang.org".into()],
            },
            ..OwnerConfig::default()
        };
        let value = serde_json::to_value(&config).unwrap();
        assert_eq!(serde_json::from_value::<OwnerConfig>(value.clone()).unwrap(), config);
        assert!(value.get("plugins").is_none());
        assert!(value.get("color_mode").is_none());
        assert!(value["memory"].get("enabled").is_none());
        assert!(value["memory"].get("use_user_memory").is_none());
        assert!(value["memory"].get("use_workspace_memory").is_none());
        let explicit = OwnerConfig { color_mode: ColorMode::Dark, ..config };
        let saved = serde_json::to_value(&explicit).unwrap();
        assert_eq!(saved["color_mode"], "dark");
        assert_eq!(serde_json::from_value::<OwnerConfig>(saved).unwrap().color_mode, ColorMode::Dark);
        let ignored: OwnerConfig = serde_json::from_str(r#"{"memory":{"enabled":false}}"#).unwrap();
        assert!(ignored.memory.global);
    }

    #[test]
    fn model_choice_resolves_concrete_default_when_unset() {
        use crate::reasoning::{Efforts, Reasoning, ReasoningEffort, ThinkingMode};

        let prefs = ModelPrefs::default();
        let desc = Reasoning::Effort {
            levels: Efforts::List(vec![ReasoningEffort::Low, ReasoningEffort::Medium, ReasoningEffort::High]),
            default: Some(ReasoningEffort::High),
        };
        assert_eq!(prefs.choice("openai", "m", Some(&desc)), ThinkingMode::Effort(ReasoningEffort::High));
        assert_eq!(prefs.choice("openai", "m", None), ThinkingMode::ProviderDefault);
    }
}
