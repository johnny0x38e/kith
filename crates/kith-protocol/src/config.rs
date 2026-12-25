//! Configuration shared by the service and its clients.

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
    /// Optional `provider/model` used for session titles. `None` = use the active session model.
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
    /// Pure white surfaces in light mode and layered carbon surfaces in dark mode, with a
    /// saturated blue accent.
    Quartz,
    /// Warm parchment and espresso surfaces with an antique bronze or honey-gold accent.
    Amber,
    /// Cool porcelain and aubergine-charcoal surfaces with an iris or wisteria accent.
    Iris,
    /// Pure neutral white and light gray surfaces in light mode, with a charcoal primary, and
    /// matching neutral near-black surfaces in dark mode.
    Snow,
    /// Cool mineral neutral surfaces with a deep fjord-teal accent.
    Fjord,
    /// Warm limestone and smoked-charcoal surfaces with a deep garnet accent.
    Garnet,
    /// Pure white and neutral charcoal surfaces inspired by ChatGPT, with a clear blue accent.
    Cloud,
}

impl AccentColor {
    pub const ALL: [Self; 11] = [
        Self::Ink,
        Self::Vermilion,
        Self::Slate,
        Self::Sage,
        Self::Quartz,
        Self::Amber,
        Self::Iris,
        Self::Snow,
        Self::Fjord,
        Self::Garnet,
        Self::Cloud,
    ];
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
///
/// Interface preferences such as the interface language, theme, and fonts are kept by each
/// client on its own device (K-229).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Config {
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
    /// Outbound proxy URL for this service. Missing or empty follows default proxy discovery.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_url: Option<String>,
}

/// Body of `PUT /v1/config`: the settings to store plus the full snapshot the client last read or
/// wrote. `kithd` rejects the save with a conflict when the stored settings no longer match
/// `previous`, so a stale client snapshot cannot overwrite a newer change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SaveConfigRequest {
    pub previous: Config,
    pub config: Config,
}

/// How wide the conversation column draws. `Standard` is the 744 pt centered column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversationWidth {
    #[default]
    Standard,
    Full,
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
    /// Ask before writing, write immediately, or turn agent memory writes off. Default ask.
    #[serde(default)]
    pub write_mode: crate::memory::MemoryWriteMode,
}

fn global_by_default() -> bool {
    true
}

fn default_recall_limit() -> u32 {
    8
}

impl Default for MemoryPrefs {
    fn default() -> Self {
        Self {
            global: global_by_default(),
            recall_limit: default_recall_limit(),
            write_mode: crate::memory::MemoryWriteMode::Ask,
        }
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
    fn display_defaults_and_custom_sizes_round_trip() {
        let defaults = DisplayPrefs::default();
        assert_eq!(defaults.ui_font_size, 14);
        assert_eq!(defaults.code_font_size, 13);
        assert_eq!(defaults.preview_layout, PreviewLayout::Full);
        assert_eq!(defaults.diff_layout, DiffLayout::Unified);
        assert!(!defaults.diff_soft_wrap);
        assert_eq!(defaults.diff_changes, DiffChangeStyle::Both);
        assert_eq!(defaults.editor_theme, EditorTheme::Kith);
        assert!(!serde_json::to_string(&defaults).unwrap().contains("editor_theme"));
        let display: DisplayPrefs = serde_json::from_str(
            r#"{"ui_font_size":18,"preview_layout":"split","diff_changes":"signs",
                "diff_layout":"split","diff_soft_wrap":true,"editor_theme":"ayu"}"#,
        )
        .unwrap();
        assert_eq!(display.code_font_size, 13);
        assert_eq!(display.preview_layout, PreviewLayout::Split);
        assert_eq!(display.diff_layout, DiffLayout::Split);
        assert!(display.diff_soft_wrap);
        assert_eq!(display.diff_changes, DiffChangeStyle::Signs);
        assert_eq!(display.editor_theme, EditorTheme::Ayu);
        assert_eq!(display.ui_font_size, 18);
        assert_eq!(serde_json::from_str::<DisplayPrefs>(&serde_json::to_string(&display).unwrap()).unwrap(), display);
        let default_editor = DisplayPrefs { editor_theme: EditorTheme::Kith, ..display };
        assert!(!serde_json::to_string(&default_editor).unwrap().contains("editor_theme"));
        for (theme, name) in [
            (EditorTheme::Kith, "kith"),
            (EditorTheme::Ayu, "ayu"),
            (EditorTheme::Flexoki, "flexoki"),
            (EditorTheme::Catppuccin, "catppuccin"),
            (EditorTheme::Gruvbox, "gruvbox"),
        ] {
            let parsed: DisplayPrefs = serde_json::from_str(&format!(r#"{{"editor_theme":"{name}"}}"#)).unwrap();
            assert_eq!(parsed.editor_theme, theme);
        }
        assert!(serde_json::from_str::<DisplayPrefs>(r#"{"ui_font_size":0}"#).is_err());
        assert!(serde_json::from_str::<DisplayPrefs>(r#"{"code_font_size":100}"#).is_err());
        assert!(serde_json::from_str::<DisplayPrefs>(r#"{"editor_theme":"one_dark"}"#).is_err());
    }

    #[test]
    fn interface_preferences_are_not_in_config() {
        let config: Config = serde_json::from_str(
            r#"{"locale":"zh-CN","color_mode":"dark","accent_color":"sage","app_icon":"perched",
                "thinking_display":"collapse","conversation_width":"full","notifications":false,
                "busy_mode":"follow_up","display":{"ui_font_size":18}}"#,
        )
        .unwrap();
        assert_eq!(config, Config::default());
        let saved = serde_json::to_value(&config).unwrap();
        for key in [
            "locale",
            "color_mode",
            "accent_color",
            "app_icon",
            "thinking_display",
            "conversation_width",
            "notifications",
            "busy_mode",
            "display",
        ] {
            assert!(saved.get(key).is_none(), "{key}");
        }
    }

    #[test]
    fn accent_color_names_round_trip_and_default_to_ink() {
        assert_eq!(AccentColor::default(), AccentColor::Ink);
        assert_eq!(AccentColor::ALL.len(), 11);
        for (accent, name) in [
            (AccentColor::Ink, "ink"),
            (AccentColor::Vermilion, "vermilion"),
            (AccentColor::Slate, "slate"),
            (AccentColor::Sage, "sage"),
            (AccentColor::Quartz, "quartz"),
            (AccentColor::Amber, "amber"),
            (AccentColor::Iris, "iris"),
            (AccentColor::Snow, "snow"),
            (AccentColor::Fjord, "fjord"),
            (AccentColor::Garnet, "garnet"),
            (AccentColor::Cloud, "cloud"),
        ] {
            assert!(AccentColor::ALL.contains(&accent));
            assert_eq!(serde_json::to_value(accent).unwrap(), serde_json::json!(name));
            assert_eq!(serde_json::from_value::<AccentColor>(serde_json::json!(name)).unwrap(), accent);
        }
    }

    #[test]
    fn missing_settings_default_to_review_and_auto_mode() {
        let config: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(config, Config::default());
        assert!(config.memory.global);
        let layers = config.memory.layers(true, None);
        assert!(layers.project && layers.global);
        assert!(!config.memory.layers(false, Some(false)).any());
        assert!(config.memory.layers(false, Some(true)).global);
        assert!(!config.memory.layers(true, Some(false)).global);
        assert_eq!(config.memory.recall_limit, 8);
        assert_eq!(config.memory.write_mode, crate::memory::MemoryWriteMode::Ask);
        assert_eq!(config.permissions.mode, PermissionMode::Auto);
        assert!(config.sandbox.enabled);
        assert_eq!(config.sandbox.network, SandboxNetwork::Enabled);
        assert!(config.sandbox.effective(None));
        assert!(!config.sandbox.effective(Some(false)));
        assert!(SandboxPrefs { enabled: false, ..SandboxPrefs::default() }.effective(Some(true)));
    }

    #[test]
    fn proxy_url_defaults_to_discovery_and_round_trips() {
        let default: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(default.proxy_url, None);
        assert!(serde_json::to_value(&default).unwrap().get("proxy_url").is_none());
        for url in [
            "http://localhost:8080",
            "https://proxy.example:8443",
            "socks5://localhost:1080",
            "socks5h://localhost:1080",
            "",
        ] {
            let config = Config { proxy_url: Some(url.into()), ..Config::default() };
            let value = serde_json::to_value(&config).unwrap();
            assert_eq!(value["proxy_url"], url);
            assert_eq!(serde_json::from_value::<Config>(value).unwrap(), config);
        }
    }

    #[test]
    fn config_round_trips_without_profile_fields() {
        let config = Config {
            model: ModelPrefs { compaction_model: Some("provider/summary".into()), ..ModelPrefs::default() },
            memory: MemoryPrefs { global: false, ..MemoryPrefs::default() },
            permissions: OwnerPermissions { mode: PermissionMode::Auto },
            web_fetch: WebFetchPrefs {
                allowlist_enabled: true,
                allowed_domains: vec!["docs.rs".into(), "*.rust-lang.org".into()],
            },
            ..Config::default()
        };
        let value = serde_json::to_value(&config).unwrap();
        assert_eq!(serde_json::from_value::<Config>(value.clone()).unwrap(), config);
        assert!(value.get("plugins").is_none());
        assert!(value["memory"].get("enabled").is_none());
        assert!(value["memory"].get("use_user_memory").is_none());
        assert!(value["memory"].get("use_workspace_memory").is_none());
        let ignored: Config = serde_json::from_str(r#"{"memory":{"enabled":false}}"#).unwrap();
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
