#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith_protocol::owner::OwnerConfig;
use kith_protocol::permission::PermissionMode;

#[test]
fn owner_configuration_round_trips_through_toml() {
    let text = r#"
locale = "zh-CN"
[persona]
system_prompt = "Keep answers concise."
[model]
default = { provider = "provider", model = "model" }
compaction_model = { provider = "provider", model = "summary" }
[limits]
max_steps = 42
[memory]
auto_adopt = true
[permissions]
mode = "plan"
"#;
    let config: OwnerConfig = toml::from_str(text).unwrap();
    assert_eq!(config.locale.as_deref(), Some("zh-CN"));
    assert_eq!(config.model.compaction_model.as_deref(), Some("provider/summary"));
    assert_eq!(config.limits.max_steps, Some(42));
    assert!(config.memory.global);
    assert_eq!(config.color_mode, kith_protocol::owner::ColorMode::System);
    assert!(config.memory.auto_adopt);
    assert_eq!(config.permissions.mode, PermissionMode::Plan);
    let rendered = toml::to_string_pretty(&config).unwrap();
    assert_eq!(toml::from_str::<OwnerConfig>(&rendered).unwrap(), config);
    assert!(!rendered.contains("color_mode"));
    assert!(!rendered.contains("use_user_memory"));
    let pinned: OwnerConfig = toml::from_str("color_mode = \"light\"\n[memory]\nglobal = false\n").unwrap();
    assert_eq!(pinned.color_mode, kith_protocol::owner::ColorMode::Light);
    assert!(!pinned.memory.global);
    let saved = toml::to_string(&pinned).unwrap();
    assert!(saved.contains("color_mode = \"light\""));
    assert!(saved.contains("global = false"));
    let memory = saved.split("[memory]").nth(1).unwrap_or("").split('[').next().unwrap_or("");
    assert!(!memory.contains("enabled"));
    assert!(!rendered.contains("use_workspace_memory"));
}
