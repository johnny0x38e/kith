//! kith-i18n: localization for every Kith surface (CLI, desktop, web, kithd messages, agent prompts).
//!
//! * Engine: [Project Fluent](https://projectfluent.org) via `fluent-bundle` 0.16 (pure Rust; no OS
//!   locale APIs or file IO, so it compiles to `wasm32-unknown-unknown`). Resources are `.ftl` files
//!   under `locales/<locale>/` embedded with `include_str!`.
//! * **No global locale**: every lookup takes the locale explicitly, allowing clients to use
//!   different languages. Resolve the locale with `kith_protocol::locale` before lookup.
//! * Fallback chain for a key: requested locale -> `en` -> the key itself (never panics, never empty).
//!
//! See docs/architecture.md §18.

use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource};
use kith_protocol::error::ErrorPayload;
use kith_protocol::locale::{DEFAULT_LOCALE, SUPPORTED_LOCALES, normalize_locale};
use std::sync::LazyLock;
use unic_langid::LanguageIdentifier;

pub use fluent_bundle::FluentValue;

type Bundle = FluentBundle<FluentResource>;

/// `(locale, file name, contents)` of every embedded resource.
const RESOURCES: &[(&str, &str, &str)] = &[
    ("en", "main.ftl", include_str!("../locales/en/main.ftl")),
    ("en", "prompts.ftl", include_str!("../locales/en/prompts.ftl")),
    ("zh-CN", "main.ftl", include_str!("../locales/zh-CN/main.ftl")),
];

/// Locale of every agent prompt piece.
const PROMPT_LOCALE: &str = "en";

/// A resolved translation and the locale it actually came from (differs from the requested one after fallback).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Translation {
    pub text: String,
    pub locale: &'static str,
}

pub struct I18n {
    bundles: Vec<(&'static str, Bundle)>,
}

impl I18n {
    /// Build from the embedded resources. Panics only on a malformed embedded `.ftl`, which the unit
    /// tests catch at build time.
    pub fn embedded() -> Self {
        let mut bundles = Vec::new();
        for &locale in &SUPPORTED_LOCALES {
            let langid: LanguageIdentifier = locale
                .parse()
                .unwrap_or_else(|err| panic!("supported locale {locale:?} is not a valid language id: {err}"));
            let mut bundle = FluentBundle::new_concurrent(vec![langid]);
            // No bidi isolation marks: they show up as stray characters in terminals and tests, and
            // en/zh-CN are LTR. Revisit when an RTL locale is added.
            bundle.set_use_isolating(false);
            for (_, name, src) in RESOURCES.iter().filter(|(l, _, _)| *l == locale) {
                let res = FluentResource::try_new((*src).to_string())
                    .unwrap_or_else(|(_, errs)| panic!("{locale}/{name}: {errs:?}"));
                bundle.add_resource(res).unwrap_or_else(|errs| panic!("{locale}/{name}: duplicate ids {errs:?}"));
            }
            bundles.push((locale, bundle));
        }
        Self { bundles }
    }

    /// Process-wide instance (resources are immutable and the bundles are `Sync`).
    pub fn global() -> &'static I18n {
        static GLOBAL: LazyLock<I18n> = LazyLock::new(I18n::embedded);
        &GLOBAL
    }

    fn bundle(&self, locale: &str) -> Option<&(&'static str, Bundle)> {
        self.bundles.iter().find(|(l, _)| *l == locale)
    }

    /// Look `key` up for `locale` with the fallback chain; `None` only if even `en` lacks it.
    pub fn lookup(&self, locale: &str, key: &str, args: Option<&FluentArgs<'_>>) -> Option<Translation> {
        let wanted = normalize_locale(locale).unwrap_or(DEFAULT_LOCALE);
        let chain = if wanted == DEFAULT_LOCALE { vec![DEFAULT_LOCALE] } else { vec![wanted, DEFAULT_LOCALE] };
        for loc in chain {
            let Some((loc, bundle)) = self.bundle(loc) else { continue };
            let Some(msg) = bundle.get_message(key) else { continue };
            let Some(pattern) = msg.value() else { continue };
            let mut errors = vec![];
            let text = bundle.format_pattern(pattern, args, &mut errors).into_owned();
            // A formatting error (missing variable, ...) still yields best-effort text; keep it.
            return Some(Translation { text, locale: loc });
        }
        None
    }

    /// Translate `key`; a missing key returns the key itself so the UI never shows an empty string.
    pub fn t(&self, locale: &str, key: &str) -> String {
        self.lookup(locale, key, None).map_or_else(|| key.to_string(), |t| t.text)
    }

    /// Translate with variables: `i18n.t_args("zh-CN", "items-count", &[("n", 3.into())])`.
    pub fn t_args(&self, locale: &str, key: &str, args: &[(&str, FluentValue<'_>)]) -> String {
        let mut fa = FluentArgs::new();
        for (k, v) in args {
            fa.set(k.to_string(), v.clone());
        }
        self.lookup(locale, key, Some(&fa)).map_or_else(|| key.to_string(), |t| t.text)
    }

    /// Ids of all messages defined for `locale` (used by the parity test and tooling).
    pub fn message_ids(&self, locale: &str) -> Vec<String> {
        self.ids(locale, false)
    }

    /// Interface message ids of `locale`, excluding agent prompt pieces, which ship in English only.
    pub fn interface_message_ids(&self, locale: &str) -> Vec<String> {
        self.ids(locale, true)
    }

    fn ids(&self, locale: &str, interface_only: bool) -> Vec<String> {
        let mut ids: Vec<String> = RESOURCES
            .iter()
            .filter(|(_, file, _)| !(interface_only && *file == "prompts.ftl"))
            .filter(|(l, _, _)| *l == locale)
            .filter_map(|(_, _, src)| FluentResource::try_new((*src).to_string()).ok())
            .flat_map(|res| {
                res.entries()
                    .filter_map(|e| match e {
                        fluent_syntax::ast::Entry::Message(m) => Some(m.id.name.to_string()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        ids.sort();
        ids
    }

    /// Keys present in `en` but missing from `locale` (should be empty in CI).
    pub fn missing_keys(&self, locale: &str) -> Vec<String> {
        let have = self.interface_message_ids(locale);
        self.interface_message_ids(DEFAULT_LOCALE).into_iter().filter(|k| !have.contains(k)).collect()
    }

    /// Render a structured server [`ErrorPayload`] in `locale` using its stable [`ErrorCode`].
    /// Falls back to `payload.message` for unknown error codes, and appends server detail for
    /// parameterless validation/resource errors so actionable context is preserved.
    pub fn localize_error(&self, locale: &str, payload: &ErrorPayload) -> String {
        use kith_protocol::error::ErrorCode;

        let Some(key) = payload.code.i18n_key() else {
            return payload.message.clone();
        };
        let localized = if payload.params.is_empty() {
            let text = self.t(locale, key);
            if text == key {
                return payload.message.clone();
            }
            text
        } else {
            let mut fa = FluentArgs::new();
            for (k, v) in &payload.params {
                fa.set(k.clone(), FluentValue::from(v.as_str()));
            }
            match self.lookup(locale, key, Some(&fa)) {
                Some(t) => t.text,
                None => return payload.message.clone(),
            }
        };

        let include_detail = matches!(
            payload.code,
            ErrorCode::InvalidRequest
                | ErrorCode::NotFound
                | ErrorCode::Forbidden
                | ErrorCode::InvalidManifest
                | ErrorCode::CapabilityDenied
                | ErrorCode::PluginUnavailable
                | ErrorCode::PluginError
        );
        let detail = payload.message.trim();
        if include_detail && !detail.is_empty() && detail != localized {
            format!("{localized} ({detail})")
        } else {
            localized
        }
    }

    /// Reply-language directive that tells the model to answer in the user's language. Appended to
    /// custom system prompts (both the coded default and a persona), which carry no such hint.
    pub fn prompt_language_directive(&self) -> String {
        self.t(PROMPT_LOCALE, "prompt-language")
    }

    /// Agent system prompt: English core prompt + the reply-language directive + the owner persona.
    /// Prompts are always English; the directive tells the model to reply in the user's language.
    pub fn system_prompt(&self, persona: &str) -> String {
        let mut parts = vec![self.t(PROMPT_LOCALE, "prompt-core-system"), self.prompt_language_directive()];
        if !persona.trim().is_empty() {
            parts.push(persona.trim().to_string());
        }
        parts.join("\n\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn i18n() -> &'static I18n {
        I18n::global()
    }

    #[test]
    fn translates_in_both_locales() {
        assert_eq!(i18n().t("en", "chat-send"), "Send");
        assert_eq!(i18n().t("zh-CN", "chat-send"), "发送");
        // regional/POSIX forms are normalised
        assert_eq!(i18n().t("zh_CN.UTF-8", "chat-send"), "发送");
        assert_eq!(i18n().t("en-US", "chat-send"), "Send");
    }

    #[test]
    fn variables_and_plurals() {
        let t = |loc, n: i64| i18n().t_args(loc, "items-count", &[("n", n.into())]);
        assert_eq!((t("en", 1).as_str(), t("en", 3).as_str()), ("1 item", "3 items"));
        assert_eq!(t("zh-CN", 3), "3 项");
        assert_eq!(
            i18n().t_args(
                "zh-CN",
                "permission-summary",
                &[("tool", "shell".into()), ("action", "shell.exec".into()), ("resource", "ls".into())]
            ),
            "shell 想要对 ls 执行 shell.exec"
        );
        assert_eq!(
            i18n().t_args("en", "error-rate-limited", &[("seconds", 7.into())]),
            "Too many requests. Try again in 7 seconds."
        );
    }

    #[test]
    fn unsupported_locale_falls_back_to_english() {
        assert_eq!(i18n().t("fr", "chat-send"), "Send");
        assert_eq!(i18n().lookup("fr", "chat-send", None).unwrap().locale, "en");
    }

    #[test]
    fn missing_key_in_requested_locale_falls_back_to_english_then_to_the_key() {
        // A key that only `en` defines, requested for zh-CN.
        let mut i18n = I18n::embedded();
        let (_, en) = i18n.bundles.iter_mut().find(|(l, _)| *l == "en").unwrap();
        en.add_resource(FluentResource::try_new("only-in-en-test = never translated\n".to_string()).unwrap()).unwrap();
        let hit = i18n.lookup("zh-CN", "only-in-en-test", None).unwrap();
        assert_eq!((hit.text.as_str(), hit.locale), ("never translated", "en"));
        // unknown everywhere: the key itself, never empty
        assert_eq!(i18n.t("zh-CN", "no-such-key"), "no-such-key");
        assert!(i18n.lookup("zh-CN", "no-such-key", None).is_none());
    }

    #[test]
    fn missing_variable_still_renders_best_effort() {
        let s = i18n().t("en", "permission-summary");
        assert!(!s.is_empty());
    }

    #[test]
    fn localizes_structured_errors_with_params_and_fallback() {
        use kith_protocol::error::{ErrorCode, ErrorPayload};

        let invalid =
            ErrorPayload::new(ErrorCode::InvalidLocale, "unsupported language: fr").with_param("locale", "fr");
        assert_eq!(i18n().localize_error("en", &invalid), "Unsupported language: fr.");
        assert_eq!(i18n().localize_error("zh-CN", &invalid), "不支持的语言：fr。");

        let conflict = ErrorPayload::new(ErrorCode::Conflict, "row changed");
        assert_eq!(i18n().localize_error("zh-CN", &conflict), "内容已更改，请刷新后重试。");

        let unknown = ErrorPayload::new(ErrorCode::Unknown, "raw server detail");
        assert_eq!(i18n().localize_error("zh-CN", &unknown), "raw server detail");
    }

    #[test]
    fn locales_have_identical_key_sets() {
        for loc in SUPPORTED_LOCALES {
            assert!(i18n().missing_keys(loc).is_empty(), "{loc} is missing {:?}", i18n().missing_keys(loc));
            // and nothing extra that en does not know about
            let en = i18n().interface_message_ids("en");
            let extra: Vec<_> = i18n().interface_message_ids(loc).into_iter().filter(|k| !en.contains(k)).collect();
            assert!(extra.is_empty(), "{loc} has keys unknown to en: {extra:?}");
        }
        assert!(i18n().message_ids("en").len() > 20);
    }

    #[test]
    fn system_prompt_is_core_plus_language_plus_persona() {
        let p = i18n().system_prompt("多说两句。");
        assert!(p.starts_with("You are Kith"));
        assert!(p.contains("Reply in the same language the user writes in."));
        assert!(p.ends_with("多说两句。"));
        let e = i18n().system_prompt("");
        assert!(!e.ends_with("\n"));
    }
}
