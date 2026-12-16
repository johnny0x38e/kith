//! Monochrome SVG brand marks for built-in model providers, tinted by the active theme.

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{Styled as _, px};

/// OpenAI six-petal geometric knot.
const OPENAI_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M22.28 9.82a5.98 5.98 0 0 0-.52-4.91 6.05 6.05 0 0 0-6.51-2.9A6.07 6.07 0 0 0 4.98 4.18a5.98 5.98 0 0 0-4 2.9 6.05 6.05 0 0 0 .74 7.1 5.98 5.98 0 0 0 .51 4.91 6.05 6.05 0 0 0 6.51 2.9 5.98 5.98 0 0 0 4.5 2.01 6.06 6.06 0 0 0 5.77-4.2 5.98 5.98 0 0 0 4-2.9 6.06 6.06 0 0 0-.73-7.08Zm-9.02 12.61a4.48 4.48 0 0 1-2.88-1.04l.14-.08 4.78-2.76a.79.79 0 0 0 .39-.68v-6.74l2.02 1.17a.07.07 0 0 1 .04.05v5.58a4.5 4.5 0 0 1-4.49 4.5Zm-9.66-4.13a4.47 4.47 0 0 1-.54-3.01l.14.09 4.78 2.76a.77.77 0 0 0 .78 0l5.84-3.37v2.33a.08.08 0 0 1-.03.06L9.74 19.95a4.5 4.5 0 0 1-6.14-1.65ZM2.34 7.9a4.49 4.49 0 0 1 2.37-1.97V11.6a.77.77 0 0 0 .39.68l5.81 3.35-2.02 1.17a.08.08 0 0 1-.07 0l-4.83-2.79A4.5 4.5 0 0 1 2.34 7.9Zm16.6 3.86-5.84-3.37 2.02-1.16a.08.08 0 0 1 .07 0l4.83 2.79a4.49 4.49 0 0 1-.68 8.1v-5.68a.79.79 0 0 0-.4-.68Zm2.01-3.02-.14-.09-4.77-2.78a.78.78 0 0 0-.79 0L9.41 9.23V6.9a.07.07 0 0 1 .03-.06l4.83-2.79a4.5 4.5 0 0 1 6.68 4.66ZM8.31 12.86l-2.02-1.16a.08.08 0 0 1-.04-.06V6.07a4.5 4.5 0 0 1 7.38-3.45l-.14.08L8.7 5.46a.79.79 0 0 0-.39.68Zm1.1-2.36 2.6-1.5 2.6 1.5v3l-2.6 1.5-2.6-1.5Z"/></svg>"#;

/// Anthropic geometric A/slash mark.
const ANTHROPIC_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M13.83 3.5h3.12L23 20.5h-3.12L13.83 3.5Zm-6.78 0h3.12L16.22 20.5h-3.12l-1.35-3.82H5.47L4.12 20.5H1L7.05 3.5Zm-.62 10.42h4.36L8.61 7.72l-2.18 6.2Z"/></svg>"#;

/// DeepSeek stylized whale silhouette.
const DEEPSEEK_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M19.8 6.4c-.6.2-1.3.8-1.9 1.6-.3.4-.6.8-.9 1.1-.7-1.6-2.4-2.8-4.7-3.1-1.9-.2-3.7.2-5 1.1-.6-.8-1.4-1.3-2.3-1.5-.3-.1-.6.2-.5.5.2.8.5 1.6 1 2.2-.9 1.2-1.4 2.7-1.2 4.3.4 3.4 3.5 5.9 7.6 6.1 4.4.2 8.2-2.4 9.1-6.5.5-2 .2-3.9-.3-5.2-.1-.5-.5-.8-.9-.6ZM9.6 12.1a1.1 1.1 0 1 1 0-2.2 1.1 1.1 0 0 1 0 2.2Zm3.9 3.6c-1.8.1-3.3-.6-4.2-1.7-.2-.3 0-.7.4-.6 1 .2 2 .3 3.1.2 1.4-.1 2.5-.6 3.5-1.3.3-.2.7.1.5.5-.7 1.7-1.9 2.8-3.3 2.9Z"/></svg>"#;

/// OpenRouter branching route mark.
const OPENROUTER_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="5" cy="12" r="2.2"/><circle cx="19" cy="6" r="2.2"/><circle cx="19" cy="18" r="2.2"/><path d="M7.2 12H11c1.8 0 2.5-1.2 3.2-3 .5-1.4 1.2-3 2.6-3"/><path d="M11 12c1.8 0 2.5 1.2 3.2 3 .5 1.4 1.2 3 2.6 3"/></svg>"#;

/// OpenCode Zen minimalist geometric mark.
const OPENCODE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="4" width="16" height="16" rx="4"/><path d="M9.5 9.5 7 12l2.5 2.5"/><path d="M14.5 9.5 17 12l-2.5 2.5"/></svg>"#;

/// Command Code terminal prompt mark.
const COMMANDCODE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="3.5"/><path d="m8 10 3 2-3 2"/><path d="M13 14h3"/></svg>"#;

/// Return a themed icon for `provider_id` sized to `size` px.
pub(super) fn provider_icon(provider_id: &str, size: f32) -> Icon {
    let icon = match provider_id {
        "openai" => Icon::default().data(OPENAI_SVG),
        "anthropic" => Icon::default().data(ANTHROPIC_SVG),
        "deepseek" => Icon::default().data(DEEPSEEK_SVG),
        "openrouter" => Icon::default().data(OPENROUTER_SVG),
        "opencode" => Icon::default().data(OPENCODE_SVG),
        "commandcode" => Icon::default().data(COMMANDCODE_SVG),
        _ => Icon::new(IconName::Cpu),
    };
    icon.size(px(size))
}
