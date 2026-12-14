//! Model capabilities shared by discovery, the settings editor and request adapters.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Catalog,
    Patch,
    Api,
    User,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Capability<T> {
    #[default]
    Unknown,
    Unsupported {
        source: Source,
    },
    Supported {
        source: Source,
        value: T,
    },
}

impl<T> Capability<T> {
    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Supported { value, .. } => Some(value),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningEffort {
    None,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl ReasoningEffort {
    pub const ALL: [Self; 7] = [Self::None, Self::Minimal, Self::Low, Self::Medium, Self::High, Self::Xhigh, Self::Max];
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Efforts {
    List(Vec<ReasoningEffort>),
    Any(AnyEffort),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnyEffort {
    Any,
}

impl Efforts {
    pub fn choices(&self) -> &[ReasoningEffort] {
        match self {
            Self::List(list) => list,
            Self::Any(_) => &ReasoningEffort::ALL,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThinkingMode {
    #[default]
    ProviderDefault,
    Off,
    On,
    Effort(ReasoningEffort),
    Budget(u32),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Reasoning {
    Toggle { default: bool },
    Effort { levels: Efforts, default: Option<ReasoningEffort> },
    Budget { min: u32, max: u32, default: u32 },
}

impl Reasoning {
    pub fn accepts(&self, mode: ThinkingMode) -> bool {
        match (self, mode) {
            (_, ThinkingMode::ProviderDefault) | (Self::Toggle { .. }, ThinkingMode::On | ThinkingMode::Off) => true,
            (Self::Effort { levels, .. }, ThinkingMode::Effort(level)) => levels.choices().contains(&level),
            (Self::Budget { min, max, .. }, ThinkingMode::Budget(tokens)) => (*min..=*max).contains(&tokens),
            (Self::Budget { .. }, ThinkingMode::Off) => true,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Capabilities {
    pub tools: Capability<bool>,
    pub images: Capability<bool>,
    pub fast: Capability<bool>,
    pub reasoning: Capability<Reasoning>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ReasoningOverride {
    Enabled(bool),
    Description(Reasoning),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelOptions {
    pub enabled: Option<bool>,
    pub context_window: Option<u32>,
    pub max_output: Option<u32>,
    pub tools: Option<bool>,
    pub images: Option<bool>,
    pub fast: Option<bool>,
    pub reasoning: Option<ReasoningOverride>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effort_wire_values_and_bounds() {
        let levels = r#"["none","minimal","low","medium","high","xhigh","max"]"#;
        assert_eq!(serde_json::to_string(&ReasoningEffort::ALL).unwrap(), levels);
        let wire = r#"{"kind":"effort","levels":"any","default":"none"}"#;
        let any: Reasoning = serde_json::from_str(wire).unwrap();
        assert_eq!(serde_json::to_string(&any).unwrap(), wire);
        assert!(any.accepts(ThinkingMode::Effort(ReasoningEffort::Max)));
        let budget = Reasoning::Budget { min: 1024, max: 4096, default: 2048 };
        assert!(budget.accepts(ThinkingMode::Budget(1024)));
        assert!(!budget.accepts(ThinkingMode::Budget(4097)));
    }
}
