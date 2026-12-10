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
default = "provider/model"
compaction_model = "provider/summary"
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
    assert!(config.memory.enabled);
    assert!(config.memory.auto_adopt);
    assert_eq!(config.permissions.mode, PermissionMode::Plan);
    let rendered = toml::to_string_pretty(&config).unwrap();
    assert_eq!(toml::from_str::<OwnerConfig>(&rendered).unwrap(), config);
    assert!(!rendered.contains("use_user_memory"));
    assert!(!rendered.contains("use_workspace_memory"));
}
