//! DeepSeek provider: the OpenAI-compatible adapter configured with DeepSeek's endpoint, models and
//! quirks. Facts below were verified against the official docs on 2026-12-06:
//! <https://api-docs.deepseek.com/> (first call), `/guides/thinking_mode`, `/guides/tool_calls`,
//! `/guides/kv_cache`, `/quick_start/pricing`, `/quick_start/rate_limit`, `/api/create-chat-completion`.
//!
//! * Base URL `https://api.deepseek.com` (OpenAI format; Anthropic format lives at `/anthropic`).
//! * Models: `deepseek-flash` (DeepSeek-V4.1-Flash, vision) and `deepseek-v4-pro`; both 1M context,
//!   384K max output, tools + thinking. Legacy `deepseek-v4-flash*` names are accepted server-side.
//! * Thinking is on by default. `thinking: {"type": "enabled"|"disabled"}` toggles it and
//!   `reasoning_effort: low|high|max` sets effort. `temperature`/penalties are ignored while thinking.
//! * The chain of thought comes back as `reasoning_content` next to `content` (deltas in streaming).
//!   **If a request carries `tools`, `reasoning_content` of all earlier assistant turns must be sent
//!   back (even turns without tool calls) or the API answers 400.** Without `tools` it is ignored.
//! * Streaming is standard SSE ending in `data: [DONE]`; `: keep-alive` comments may appear. Usage
//!   rides on the last content chunk (the one with `finish_reason`), including
//!   `prompt_cache_hit_tokens` / `prompt_cache_miss_tokens` and `completion_tokens_details.reasoning_tokens`.
//! * `finish_reason` may also be `content_filter`, `insufficient_system_resource` or `aborted`.
//! * `required`/named `tool_choice` is a 400 in thinking mode; this adapter never sends `tool_choice`.
//! * Tool names must match `[A-Za-z0-9_-]{1,128}` (see `request::encode_tool_name`).
//! * `user_id` body field isolates KV cache / scheduling / safety per end user; we forward the opaque
//!   Kith user id (`ChatRequest::end_user`).

use super::openai_compat::{CompatConfig, OpenAiCompatProvider, Quirks};
use super::{ModelInfo, ProviderError};

pub const PROVIDER_ID: &str = "deepseek";
pub const BASE_URL: &str = "https://api.deepseek.com";
pub const API_KEY_ENV: &str = "DEEPSEEK_API_KEY";
/// Optional override (the official samples use the same variable name).
pub const BASE_URL_ENV: &str = "DEEPSEEK_BASE_URL";
pub const MODEL_FLASH: &str = "deepseek-flash";
pub const MODEL_PRO: &str = "deepseek-v4-pro";

pub fn models() -> Vec<ModelInfo> {
    vec![
        ModelInfo {
            id: MODEL_FLASH.into(),
            context_window: 1_000_000,
            max_output: 393_216,
            supports_tools: true,
            supports_images: true,
            supports_thinking: true,
        },
        ModelInfo {
            id: MODEL_PRO.into(),
            context_window: 1_000_000,
            max_output: 393_216,
            supports_tools: true,
            supports_images: false,
            supports_thinking: true,
        },
    ]
}

pub fn config(api_key: Option<String>, base_url: Option<String>) -> CompatConfig {
    CompatConfig {
        id: PROVIDER_ID.into(),
        base_url: base_url.unwrap_or_else(|| BASE_URL.into()),
        api_key,
        models: models(),
        quirks: Quirks::deepseek(),
    }
}

/// Build the provider from `DEEPSEEK_API_KEY` (required) and `DEEPSEEK_BASE_URL` (optional).
pub fn from_env() -> Result<OpenAiCompatProvider, ProviderError> {
    from_values(std::env::var(API_KEY_ENV).ok(), std::env::var(BASE_URL_ENV).ok())
}

/// Same as [`from_env`] with explicit values (testable without touching the process environment).
pub fn from_values(api_key: Option<String>, base_url: Option<String>) -> Result<OpenAiCompatProvider, ProviderError> {
    let key = api_key
        .filter(|k| !k.trim().is_empty())
        .ok_or_else(|| ProviderError::Auth(format!("{API_KEY_ENV} is not set")))?;
    let base = base_url.filter(|b| !b.trim().is_empty());
    Ok(OpenAiCompatProvider::new(config(Some(key.trim().to_string()), base)))
}
