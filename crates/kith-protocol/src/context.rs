//! What the next turn of a session would send to the model (K-158, `GET /v1/sessions/{id}/context`).
//!
//! Token counts are rough (characters / 4) and meant for comparing sources, not for billing.

use crate::ids::{PluginId, SessionId};
use crate::work_mode::WorkMode;
use serde::{Deserialize, Serialize};

/// Rough token estimate used by the context view: one token per four characters, rounded up.
pub fn approx_tokens(text: &str) -> u64 {
    u64::try_from(text.chars().count().div_ceil(4)).unwrap_or(u64::MAX)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionContext {
    pub session_id: SessionId,
    pub work_mode: WorkMode,
    /// System prompt sections in request order.
    pub prompt_segments: Vec<ContextSegment>,
    /// Tool schemas the next request would carry.
    pub tools: Vec<ContextTool>,
    /// Skills listed in the system prompt (bodies load on demand).
    pub skills: Vec<String>,
    /// Plugins effective for this session; `running = false` ones start at the next turn.
    pub plugins: Vec<ContextPlugin>,
    pub message_count: usize,
    pub approx_tokens: ContextTokens,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextSegment {
    /// `base`, `work_mode`, `instructions`, `skills`, `memory`, or a plugin section.
    pub name: String,
    pub text: String,
    pub approx_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextTool {
    pub name: String,
    /// `builtin` or the contributing plugin id.
    pub source: String,
    pub approx_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextPlugin {
    pub id: PluginId,
    pub running: bool,
    /// Listed in the catalog and loaded with `plugin_load` instead of sent in full.
    #[serde(default)]
    pub on_demand: bool,
    /// Its tool schemas are in the next request.
    #[serde(default)]
    pub loaded: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextTokens {
    pub system: u64,
    pub tools: u64,
    pub messages: u64,
    pub total: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approx_tokens_rounds_up_by_chars() {
        assert_eq!(approx_tokens(""), 0);
        assert_eq!(approx_tokens("abcd"), 1);
        assert_eq!(approx_tokens("abcde"), 2);
        assert_eq!(approx_tokens("中文"), 1);
    }
}
