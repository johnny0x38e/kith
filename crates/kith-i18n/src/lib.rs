//! kith-i18n: localization for every Kith surface (CLI, desktop, web, kithd messages, agent prompts).
//!
//! * Engine: [Project Fluent](https://projectfluent.org) via `fluent-bundle` 0.16 (pure Rust; no OS
//!   locale APIs or file IO, so it compiles to `wasm32-unknown-unknown`). Resources are `.ftl` files
//!   under `locales/<locale>/` embedded with `include_str!`.
//! * **No global locale**: every lookup takes the locale explicitly, because kithd serves several
//!   people with different languages at the same time. Resolve the locale first with
//!   `kith_protocol::locale` (request > profile > user > workspace > `en`).
//! * Fallback chain for a key: requested locale -> `en` -> the key itself (never panics, never empty).
//!
//! See docs/architecture.md §18.

use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource};
use kith_protocol::locale::{DEFAULT_LOCALE, SUPPORTED_LOCALES, normalize_locale};
use kith_protocol::profile::ProfileTemplate;
use std::sync::LazyLock;
use unic_langid::LanguageIdentifier;

pub use fluent_bundle::FluentValue;

type Bundle = FluentBundle<FluentResource>;

/// `(locale, file name, contents)` of every embedded resource.
const RESOURCES: &[(&str, &str, &str)] = &[
    ("en", "main.ftl", include_str!("../locales/en/main.ftl")),
    ("en", "templates.ftl", include_str!("../locales/en/templates.ftl")),
    ("en", "prompts.ftl", include_str!("../locales/en/prompts.ftl")),
    ("zh-CN", "main.ftl", include_str!("../locales/zh-CN/main.ftl")),
    ("zh-CN", "templates.ftl", include_str!("../locales/zh-CN/templates.ftl")),
    ("zh-CN", "prompts.ftl", include_str!("../locales/zh-CN/prompts.ftl")),
];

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

    /// Translate with variables: `i18n.t_args("zh-CN", "memory-pending", &[("n", 3.into())])`.
    pub fn t_args(&self, locale: &str, key: &str, args: &[(&str, FluentValue<'_>)]) -> String {
        let mut fa = FluentArgs::new();
        for (k, v) in args {
            fa.set(k.to_string(), v.clone());
        }
        self.lookup(locale, key, Some(&fa)).map_or_else(|| key.to_string(), |t| t.text)
    }

    /// Ids of all messages defined for `locale` (used by the parity test and tooling).
    pub fn message_ids(&self, locale: &str) -> Vec<String> {
        let mut ids: Vec<String> = RESOURCES
            .iter()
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
        let have = self.message_ids(locale);
        self.message_ids(DEFAULT_LOCALE).into_iter().filter(|k| !have.contains(k)).collect()
    }

    /// Translate a built-in profile template's name/description/persona prompt. Fields without a
    /// translation keep the template's own text.
    pub fn localize_template(&self, tpl: &ProfileTemplate, locale: &str) -> ProfileTemplate {
        let mut out = tpl.clone();
        let get = |suffix: &str| self.lookup(locale, &format!("template-{}-{suffix}", tpl.id), None).map(|t| t.text);
        if let Some(v) = get("name") {
            out.name = v;
        }
        if let Some(v) = get("description") {
            out.description = v;
        }
        if let Some(v) = get("prompt") {
            out.config.persona.system_prompt = v;
        }
        out
    }

    /// Agent system prompt: core prompt + "reply in <language>" directive + the profile persona.
    /// `content_locale` selects the reply language and is normalized to a supported locale.
    pub fn system_prompt(&self, content_locale: &str, persona: &str) -> String {
        let loc = normalize_locale(content_locale).unwrap_or(DEFAULT_LOCALE);
        let language = self.t(loc, &format!("language-name-{loc}"));
        let mut parts = vec![
            self.t(loc, "prompt-core-system"),
            self.t_args(loc, "prompt-language", &[("language", FluentValue::from(language))]),
        ];
        if !persona.trim().is_empty() {
            parts.push(persona.trim().to_string());
        }
        parts.join("\n\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::profile::{TEMPLATE_DAILY, builtin_templates, template_by_id};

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
                &[("tool", "bash".into()), ("action", "bash.exec".into()), ("resource", "ls".into())]
            ),
            "bash 想要对 ls 执行 bash.exec"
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
    fn locales_have_identical_key_sets() {
        for loc in SUPPORTED_LOCALES {
            assert!(i18n().missing_keys(loc).is_empty(), "{loc} is missing {:?}", i18n().missing_keys(loc));
            // and nothing extra that en does not know about
            let en = i18n().message_ids("en");
            let extra: Vec<_> = i18n().message_ids(loc).into_iter().filter(|k| !en.contains(k)).collect();
            assert!(extra.is_empty(), "{loc} has keys unknown to en: {extra:?}");
        }
        assert!(i18n().message_ids("en").len() > 20);
    }

    #[test]
    fn every_builtin_template_is_translated_in_every_locale() {
        for tpl in builtin_templates() {
            for loc in SUPPORTED_LOCALES {
                for suffix in ["name", "description", "prompt"] {
                    let key = format!("template-{}-{suffix}", tpl.id);
                    let t = i18n().lookup(loc, &key, None).unwrap_or_else(|| panic!("{key} missing in {loc}"));
                    assert_eq!(t.locale, loc, "{key} fell back for {loc}");
                }
            }
        }
    }

    #[test]
    fn localizes_templates_without_touching_behaviour() {
        let tpl = template_by_id(TEMPLATE_DAILY).unwrap();
        let en = i18n().localize_template(&tpl, "en");
        let zh = i18n().localize_template(&tpl, "zh-CN");
        assert_eq!((en.name.as_str(), zh.name.as_str()), ("Daily assistant", "日常助手"));
        assert!(zh.config.persona.system_prompt.starts_with("你是"));
        // only text changes: plugins/permissions/locks are identical
        assert_eq!(
            (en.config.plugins.clone(), en.locked, en.rules.clone()),
            (tpl.config.plugins.clone(), tpl.locked, tpl.rules.clone())
        );
        assert_eq!(zh.config.plugins, tpl.config.plugins);
    }

    #[test]
    fn system_prompt_is_core_plus_language_plus_persona() {
        let p = i18n().system_prompt("zh-CN", "多说两句。");
        assert!(p.starts_with("你是 Kith"));
        assert!(p.contains("请使用简体中文回复"));
        assert!(p.ends_with("多说两句。"));
        let e = i18n().system_prompt("en", "");
        assert!(e.contains("Reply in English"));
        assert!(!e.ends_with("\n"));
    }
}
