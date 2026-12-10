//! Profile configuration (`config.toml`) and profile templates.

use crate::permission::{Effect, PermissionMode};
use crate::plugins;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const PROFILE_CONFIG_SCHEMA: u32 = 1;

fn schema_v1() -> u32 {
    PROFILE_CONFIG_SCHEMA
}
fn yes() -> bool {
    true
}
fn recall_default() -> u32 {
    8
}

/// Everything a user can tune about one profile. Serialised as TOML (`config.toml`) and stored in
/// `profiles.config_toml`. Permission *rules* are not in here (they live in `permission_rules`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileConfig {
    #[serde(default = "schema_v1")]
    pub schema: u32,
    /// Language override for this profile (`None` = user preference, then workspace default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
    #[serde(default)]
    pub persona: Persona,
    #[serde(default)]
    pub model: ModelPrefs,
    /// Step / token / cost caps for the agent loop. All fields optional; unset means the core default.
    #[serde(default)]
    pub limits: RunLimits,
    #[serde(default)]
    pub permissions: ProfilePermissions,
    /// Plugin id -> setting. **Allow-list**: a plugin absent here is off for this profile.
    #[serde(default)]
    pub plugins: BTreeMap<String, PluginSetting>,
    #[serde(default)]
    pub memory: ProfileMemoryPrefs,
}

impl Default for ProfileConfig {
    fn default() -> Self {
        Self {
            schema: PROFILE_CONFIG_SCHEMA,
            locale: None,
            persona: Persona::default(),
            model: ModelPrefs::default(),
            limits: RunLimits::default(),
            permissions: ProfilePermissions::default(),
            plugins: BTreeMap::new(),
            memory: ProfileMemoryPrefs::default(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Persona {
    /// Name the assistant goes by.
    #[serde(default)]
    pub name: Option<String>,
    /// Appended to the core system prompt.
    #[serde(default)]
    pub system_prompt: String,
}

/// Thinking/reasoning preference, mapped onto the provider's own knob by the adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThinkingSetting {
    #[default]
    Default,
    Off,
    Low,
    High,
    Max,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelPrefs {
    /// `provider/model`, e.g. `deepseek/deepseek-flash`. `None` leaves the model unspecified.
    #[serde(default)]
    pub default: Option<String>,
    /// Optional `provider/model` (or bare model id) used for compaction summaries and
    /// `PreCompact` memory extraction. `None` = reuse the session's active model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compaction_model: Option<String>,
    #[serde(default)]
    pub thinking: ThinkingSetting,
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfilePermissions {
    /// Baseline mode for new sessions (workspace rules can still only tighten, never loosen).
    #[serde(default)]
    pub mode: PermissionMode,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginSetting {
    pub enabled: bool,
    /// Plugin-specific settings (opaque to core).
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub config: Value,
}

impl PluginSetting {
    pub fn on() -> Self {
        Self { enabled: true, config: Value::Null }
    }
    pub fn off() -> Self {
        Self { enabled: false, config: Value::Null }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileMemoryPrefs {
    /// Skip the confirmation step for the Profile and User layers (the Workspace layer always asks).
    #[serde(default)]
    pub auto_adopt: bool,
    /// Max items retrieved per query when memory is recalled on demand.
    #[serde(default = "recall_default")]
    pub recall_limit: u32,
    /// Read the user's cross-profile memory.
    #[serde(default = "yes")]
    pub use_user_memory: bool,
    /// Read the workspace shared memory.
    #[serde(default = "yes")]
    pub use_workspace_memory: bool,
}

impl Default for ProfileMemoryPrefs {
    fn default() -> Self {
        Self { auto_adopt: false, recall_limit: recall_default(), use_user_memory: true, use_workspace_memory: true }
    }
}

impl ProfileConfig {
    pub fn plugin_enabled(&self, plugin_id: &str) -> bool {
        self.plugins.get(plugin_id).is_some_and(|p| p.enabled)
    }

    /// May this profile expose `tool` to the model? Builtin tools follow their builtin plugin;
    /// namespaced plugin tools (`<plugin_id>.<tool>`) follow the longest enabled/known plugin-id prefix.
    /// Unknown tools are not allowed (allow-list).
    pub fn allows_tool(&self, tool: &str) -> bool {
        if let Some(pid) = plugins::plugin_for_builtin_tool(tool) {
            return self.plugin_enabled(pid);
        }
        self.plugins
            .iter()
            .filter(|(id, _)| tool.strip_prefix(id.as_str()).is_some_and(|rest| rest.starts_with('.')))
            .max_by_key(|(id, _)| id.len())
            .is_some_and(|(_, s)| s.enabled)
    }
}

/// A permission rule written into `permission_rules` when a profile is created from a template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleSpec {
    pub effect: Effect,
    pub action: String,
    pub resource: String,
}

/// A starting point for new profiles. Copied at creation; editing a template later never touches
/// existing profiles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileTemplate {
    pub id: String,
    pub name: String,
    pub description: String,
    pub config: ProfileConfig,
    /// Materialised into `permission_rules` (scope `profile`, origin `template`).
    #[serde(default)]
    pub rules: Vec<RuleSpec>,
    /// Profile starts locked (only an admin can edit it).
    #[serde(default)]
    pub locked: bool,
}

pub const TEMPLATE_DAILY: &str = "daily_assistant";
pub const TEMPLATE_CODING: &str = "coding_assistant";
pub const TEMPLATE_OFFICE: &str = "office_assistant";
pub const TEMPLATE_KIDS: &str = "kids_homework";

fn plugin_map(items: &[(&str, bool)]) -> BTreeMap<String, PluginSetting> {
    items
        .iter()
        .map(|(id, on)| ((*id).to_string(), if *on { PluginSetting::on() } else { PluginSetting::off() }))
        .collect()
}

/// The built-in templates. `daily_assistant` is the default for family members: **coding tools and
/// the shell are off**.
pub fn builtin_templates() -> Vec<ProfileTemplate> {
    vec![
        ProfileTemplate {
            id: TEMPLATE_DAILY.into(),
            name: "日常助手".into(),
            description: "Everyday help: questions, writing, planning, family notebook. No coding tools, no shell.".into(),
            config: ProfileConfig {
                persona: Persona { name: None, system_prompt: "You are a friendly everyday assistant. Keep answers practical and short; ask before doing anything with side effects.".into() },
                plugins: plugin_map(&[(plugins::CODING, false), (plugins::SHELL, false), (plugins::MEMORY, true), (plugins::SCHEDULER, false)]),
                ..ProfileConfig::default()
            },
            rules: vec![],
            locked: false,
        },
        ProfileTemplate {
            id: TEMPLATE_CODING.into(),
            name: "编码助手".into(),
            description: "Software work: file tools and shell enabled, every change asks first.".into(),
            config: ProfileConfig {
                persona: Persona { name: None, system_prompt: "You are a careful software engineer. Read before you edit; run tests before you claim success.".into() },
                plugins: plugin_map(&[(plugins::CODING, true), (plugins::SHELL, true), (plugins::MEMORY, true), (plugins::SCHEDULER, false)]),
                ..ProfileConfig::default()
            },
            rules: vec![],
            locked: false,
        },
        ProfileTemplate {
            id: TEMPLATE_OFFICE.into(),
            name: "办公助手".into(),
            description: "Documents, email-style drafting and reminders. No coding tools, no shell.".into(),
            config: ProfileConfig {
                persona: Persona { name: None, system_prompt: "You are an office assistant: concise, structured, and careful with other people's information.".into() },
                plugins: plugin_map(&[(plugins::CODING, false), (plugins::SHELL, false), (plugins::MEMORY, true), (plugins::SCHEDULER, true)]),
                ..ProfileConfig::default()
            },
            rules: vec![],
            locked: false,
        },
        ProfileTemplate {
            id: TEMPLATE_KIDS.into(),
            name: "儿童作业辅导".into(),
            description: "Homework help for children: read-only, no tools, locked so only an admin can change it.".into(),
            config: ProfileConfig {
                persona: Persona { name: None, system_prompt: "You are a patient tutor for a child. Explain step by step, encourage the child to think, never just give final answers to homework.".into() },
                permissions: ProfilePermissions { mode: PermissionMode::Plan },
                plugins: plugin_map(&[(plugins::CODING, false), (plugins::SHELL, false), (plugins::MEMORY, false), (plugins::SCHEDULER, false)]),
                memory: ProfileMemoryPrefs { use_user_memory: false, use_workspace_memory: false, ..ProfileMemoryPrefs::default() },
                ..ProfileConfig::default()
            },
            rules: vec![RuleSpec { effect: Effect::Deny, action: "net.*".into(), resource: "**".into() }],
            locked: true,
        },
    ]
}

pub fn template_by_id(id: &str) -> Option<ProfileTemplate> {
    builtin_templates().into_iter().find(|t| t.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_template_has_no_coding_or_shell() {
        let t = template_by_id(TEMPLATE_DAILY).unwrap();
        for tool in ["read", "write", "edit", "glob", "grep", "bash"] {
            assert!(!t.config.allows_tool(tool), "{tool} must be off");
        }
        assert!(t.config.allows_tool("memory.recall"));
        assert!(!t.locked);
        let c = template_by_id(TEMPLATE_CODING).unwrap();
        assert!(c.config.allows_tool("bash") && c.config.allows_tool("edit"));
    }

    #[test]
    fn unknown_tools_are_denied_and_plugin_prefixes_resolve_longest_first() {
        let mut cfg = ProfileConfig::default();
        assert!(!cfg.allows_tool("anything.else"));
        cfg.plugins.insert("acme".into(), PluginSetting::on());
        cfg.plugins.insert("acme.beta".into(), PluginSetting::off());
        assert!(cfg.allows_tool("acme.search"));
        assert!(!cfg.allows_tool("acme.beta.run"), "longer prefix wins");
        assert!(!cfg.allows_tool("acmex.search"), "prefix must end at a dot");
    }

    #[test]
    fn kids_template_is_locked_and_tool_free() {
        let t = template_by_id(TEMPLATE_KIDS).unwrap();
        assert!(t.locked);
        assert!(t.config.plugins.values().all(|p| !p.enabled));
    }

    #[test]
    fn missing_fields_take_defaults() {
        let c: ProfileConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(c, ProfileConfig::default());
        assert_eq!(c.memory.recall_limit, 8);
        assert_eq!(c.model.compaction_model, None);
    }

    #[test]
    fn compaction_model_round_trips_in_json() {
        let mut c = ProfileConfig::default();
        c.model.default = Some("anthropic/claude-sonnet-4".into());
        c.model.compaction_model = Some("deepseek/deepseek-flash".into());
        let json = serde_json::to_string(&c).unwrap();
        assert!(json.contains("compaction_model"));
        let decoded: ProfileConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, c);
    }
}
