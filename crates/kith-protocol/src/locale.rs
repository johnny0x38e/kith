//! Locale tags and the resolution order (docs/architecture.md §18, docs/data-model.md §3).
//!
//! Stored as plain strings (`"zh-CN"`, `"en"`) so the wire format and TOML stay human-readable. Only
//! tags in [`SUPPORTED_LOCALES`] are ever stored or resolved to; unknown/regional input is normalised
//! (`zh`, `zh_CN`, `zh-Hans` -> `zh-CN`; `en-US`, `en_GB` -> `en`).

/// Locales with shipped translations, first = fallback of last resort.
pub const SUPPORTED_LOCALES: [&str; 2] = ["en", "zh-CN"];
pub const DEFAULT_LOCALE: &str = "en";

/// Map a user/OS/HTTP supplied tag to a supported locale, or `None` if we do not ship it.
pub fn normalize_locale(tag: &str) -> Option<&'static str> {
    let t = tag.trim().replace('_', "-").to_ascii_lowercase();
    // Drop POSIX suffixes like `zh_CN.UTF-8` / `en_US@euro`.
    let t = t.split(['.', '@']).next().unwrap_or("");
    let mut parts = t.split('-');
    match parts.next()? {
        "en" => Some("en"),
        "zh" => match parts.next() {
            // Traditional Chinese is a different locale we do not ship; do not silently mislabel it.
            Some("tw" | "hk" | "mo" | "hant") => None,
            _ => Some("zh-CN"),
        },
        _ => None,
    }
}

/// Everything that can say which language to use, narrowest first.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocaleSources<'a> {
    /// Explicit per-request choice: `--lang`, `Accept-Language`, a UI language switcher.
    pub requested: Option<&'a str>,
    /// `profile config.toml: locale` (a profile can override, e.g. a "English tutor" profile).
    pub profile: Option<&'a str>,
    /// `users.locale`: the person's preference.
    pub user: Option<&'a str>,
    /// `workspace settings: default_locale`.
    pub workspace: Option<&'a str>,
}

fn first_supported<'a>(cands: impl IntoIterator<Item = Option<&'a str>>) -> &'static str {
    cands.into_iter().flatten().find_map(normalize_locale).unwrap_or(DEFAULT_LOCALE)
}

/// Locale for **content** the profile produces or owns: the agent's reply-language hint, localized
/// templates, scheduled-task text. Order: requested > profile > user > workspace > `en`.
pub fn resolve_content_locale(s: &LocaleSources<'_>) -> &'static str {
    first_supported([s.requested, s.profile, s.user, s.workspace])
}

/// Locale for **interface chrome** (CLI/desktop/web labels, kithd error messages). A profile's
/// persona language does not change the app UI. Order: requested > user > workspace > `en`.
pub fn resolve_ui_locale(s: &LocaleSources<'_>) -> &'static str {
    first_supported([s.requested, s.user, s.workspace])
}

/// Pick the best supported locale from an `Accept-Language` header value (q-values honoured).
pub fn from_accept_language(header: &str) -> Option<&'static str> {
    let mut items: Vec<(f32, usize, &str)> = header
        .split(',')
        .enumerate()
        .filter_map(|(i, part)| {
            let mut it = part.split(';');
            let tag = it.next()?.trim();
            let q = it.find_map(|p| p.trim().strip_prefix("q=").and_then(|v| v.parse::<f32>().ok())).unwrap_or(1.0);
            (!tag.is_empty() && tag != "*" && q > 0.0).then_some((q, i, tag))
        })
        .collect();
    items.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    items.into_iter().find_map(|(_, _, t)| normalize_locale(t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalisation() {
        assert_eq!(normalize_locale("zh"), Some("zh-CN"));
        assert_eq!(normalize_locale("zh_CN.UTF-8"), Some("zh-CN"));
        assert_eq!(normalize_locale("zh-Hans-CN"), Some("zh-CN"));
        assert_eq!(normalize_locale("EN-us"), Some("en"));
        assert_eq!(normalize_locale("en_GB@euro"), Some("en"));
        assert_eq!(normalize_locale("zh-TW"), None);
        assert_eq!(normalize_locale("fr"), None);
        assert_eq!(normalize_locale(""), None);
    }

    #[test]
    fn priority_profile_over_user_over_workspace() {
        let s = LocaleSources { requested: None, profile: Some("en"), user: Some("zh-CN"), workspace: Some("zh-CN") };
        assert_eq!(resolve_content_locale(&s), "en");
        let s = LocaleSources { profile: None, user: Some("zh-CN"), workspace: Some("en"), ..Default::default() };
        assert_eq!(resolve_content_locale(&s), "zh-CN");
        let s = LocaleSources { workspace: Some("zh-CN"), ..Default::default() };
        assert_eq!(resolve_content_locale(&s), "zh-CN");
        assert_eq!(resolve_content_locale(&LocaleSources::default()), "en");
    }

    #[test]
    fn requested_wins_and_unsupported_values_are_skipped() {
        let s = LocaleSources { requested: Some("zh"), profile: Some("en"), ..Default::default() };
        assert_eq!(resolve_content_locale(&s), "zh-CN");
        // an unsupported profile value does not block the next candidate
        let s = LocaleSources { profile: Some("fr"), user: Some("zh-CN"), ..Default::default() };
        assert_eq!(resolve_content_locale(&s), "zh-CN");
    }

    #[test]
    fn ui_locale_ignores_the_profile() {
        let s = LocaleSources { profile: Some("en"), user: Some("zh-CN"), ..Default::default() };
        assert_eq!(resolve_ui_locale(&s), "zh-CN");
        assert_eq!(resolve_content_locale(&s), "en");
    }

    #[test]
    fn accept_language() {
        assert_eq!(from_accept_language("fr-FR,fr;q=0.9,zh-CN;q=0.8,en;q=0.5"), Some("zh-CN"));
        assert_eq!(from_accept_language("en-US,en;q=0.9"), Some("en"));
        assert_eq!(from_accept_language("de, *;q=0.1"), None);
        assert_eq!(from_accept_language("zh;q=0.2, en;q=0.9"), Some("en"));
    }
}
