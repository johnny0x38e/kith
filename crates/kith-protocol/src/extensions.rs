//! Wire types for discovered skills, custom subagents, and slash commands (K-141).

use crate::permission::PermissionMode;
use serde::{Deserialize, Serialize};

/// Whether an extension came from `$KITH_HOME` (global) or the active project directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionScope {
    Global,
    Project,
}

/// Metadata for one discoverable skill (full body is loaded on demand by the `skill` tool).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillSummary {
    pub name: String,
    pub description: String,
    pub scope: ExtensionScope,
    pub source: String,
}

/// Skill metadata and its global/project toggle layers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillToggleState {
    #[serde(flatten)]
    pub skill: SkillSummary,
    #[serde(default)]
    pub global: Option<bool>,
    #[serde(default)]
    pub project: Option<bool>,
    pub effective: bool,
}

/// Metadata for one custom subagent declared under `agents/*.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomAgentSummary {
    pub name: String,
    pub description: String,
    pub scope: ExtensionScope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<PermissionMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub source: String,
}

/// Metadata for one custom slash command declared under `commands/*.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlashCommandSummary {
    pub name: String,
    pub description: String,
    pub scope: ExtensionScope,
    #[serde(default)]
    pub accepts_arguments: bool,
    pub source: String,
}

/// Active extensions visible to a session (`GET /v1/sessions/{id}/extensions`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionExtensions {
    #[serde(default)]
    pub skills: Vec<SkillSummary>,
    #[serde(default)]
    pub agents: Vec<CustomAgentSummary>,
    #[serde(default)]
    pub commands: Vec<SlashCommandSummary>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_extensions_round_trip() {
        let ext = SessionExtensions {
            skills: vec![SkillSummary {
                name: "release".into(),
                description: "Release checklist".into(),
                scope: ExtensionScope::Project,
                source: ".kith/skills".into(),
            }],
            agents: vec![CustomAgentSummary {
                name: "reviewer".into(),
                description: "Code reviewer".into(),
                scope: ExtensionScope::Global,
                mode: Some(PermissionMode::Auto),
                tools: Some(vec!["read".into(), "grep".into()]),
                model: None,
                source: "global".into(),
            }],
            commands: vec![SlashCommandSummary {
                name: "review".into(),
                description: "Review staged diff".into(),
                scope: ExtensionScope::Project,
                accepts_arguments: true,
                source: ".kith/commands".into(),
            }],
        };
        let json = serde_json::to_string(&ext).unwrap();
        let parsed: SessionExtensions = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, ext);
    }
}
