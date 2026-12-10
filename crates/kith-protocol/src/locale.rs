//! Locale tags and normalization (docs/architecture.md §18, docs/data-model.md §3).
//!
//! Stored as plain strings (`"zh-CN"`, `"en"`) so the wire format and TOML stay human-readable. Only
//! tags in [`SUPPORTED_LOCALES`] are ever stored or resolved to; unknown/regional input is normalised
//! (`zh`, `zh_CN`, `zh-Hans` -> `zh-CN`; `en-US`, `en_GB` -> `en`).

/// Locales with shipped translations, first = fallback of last resort.
pub const SUPPORTED_LOCALES: [&str; 2] = ["en", "zh-CN"];
pub const DEFAULT_LOCALE: &str = "en";

/// Resolve content language from the request and owner settings.
pub fn content_locale(request: Option<&str>, owner: Option<&str>) -> &'static str {
    request.and_then(normalize_locale).or_else(|| owner.and_then(normalize_locale)).unwrap_or(DEFAULT_LOCALE)
}

/// Resolve interface language from the request, owner settings and platform preference.
pub fn interface_locale(request: Option<&str>, owner: Option<&str>, platform: Option<&str>) -> &'static str {
    request
        .and_then(normalize_locale)
        .or_else(|| owner.and_then(normalize_locale))
        .or_else(|| platform.and_then(normalize_locale))
        .unwrap_or(DEFAULT_LOCALE)
}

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
    fn accept_language() {
        assert_eq!(from_accept_language("fr-FR,fr;q=0.9,zh-CN;q=0.8,en;q=0.5"), Some("zh-CN"));
        assert_eq!(from_accept_language("en-US,en;q=0.9"), Some("en"));
        assert_eq!(from_accept_language("de, *;q=0.1"), None);
        assert_eq!(from_accept_language("zh;q=0.2, en;q=0.9"), Some("en"));
    }

    #[test]
    fn owner_locale_precedes_platform_and_explicit_request_precedes_owner() {
        assert_eq!(content_locale(Some("en-US"), Some("zh-CN")), "en");
        assert_eq!(content_locale(None, Some("zh-CN")), "zh-CN");
        assert_eq!(content_locale(Some("fr"), None), "en");
        assert_eq!(interface_locale(Some("en"), Some("zh"), Some("zh")), "en");
        assert_eq!(interface_locale(None, Some("zh"), Some("en")), "zh-CN");
        assert_eq!(interface_locale(None, None, Some("zh_CN.UTF-8")), "zh-CN");
        assert_eq!(interface_locale(None, None, None), "en");
    }
}
