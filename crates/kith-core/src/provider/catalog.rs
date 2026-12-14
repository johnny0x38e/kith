//! Embedded model metadata. Each layer replaces only the fields it knows.
use super::ModelInfo;
use kith_protocol::reasoning::{Capability, ModelOptions, Reasoning, ReasoningOverride, Source};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::LazyLock};

#[derive(Deserialize)]
struct Base {
    provider: String,
    model: String,
}

#[derive(Deserialize)]
struct Entry {
    base: Option<Base>,
    protocol: Option<String>,
    #[serde(flatten)]
    options: ModelOptions,
}

type Entries = BTreeMap<String, BTreeMap<String, Entry>>;

struct Catalog {
    snapshot: Entries,
    patch: Entries,
}

static CATALOG: LazyLock<Result<Catalog, toml::de::Error>> = LazyLock::new(|| {
    let mut snapshot = Entries::new();
    for (provider, data) in [
        ("openai", include_str!("../../catalog/openai.toml")),
        ("anthropic", include_str!("../../catalog/anthropic.toml")),
        ("deepseek", include_str!("../../catalog/deepseek.toml")),
        ("commandcode", include_str!("../../catalog/commandcode.toml")),
    ] {
        let mut table: toml::Table = toml::from_str(data)?;
        table.remove("generated_from");
        snapshot.insert(provider.into(), toml::Value::Table(table).try_into()?);
    }
    Ok(Catalog { snapshot, patch: toml::from_str(include_str!("../../catalog/patch.toml"))? })
});

#[derive(Clone, Debug)]
pub struct Resolved {
    pub info: ModelInfo,
    pub protocol: Option<String>,
}

impl Resolved {
    pub fn apply(&mut self, opts: &ModelOptions, source: Source) {
        let model = &mut self.info;
        if let Some(n) = opts.context_window {
            model.context_window = n;
        }
        if let Some(n) = opts.max_output {
            model.max_output = n;
        }
        let caps = &mut model.capabilities;
        for (field, value) in
            [(&mut caps.tools, opts.tools), (&mut caps.images, opts.images), (&mut caps.fast, opts.fast)]
        {
            if let Some(value) = value {
                *field =
                    if value { Capability::Supported { source, value } } else { Capability::Unsupported { source } };
            }
        }
        if let Some(desc) = &opts.reasoning {
            caps.reasoning = match desc {
                ReasoningOverride::Enabled(false) => Capability::Unsupported { source },
                ReasoningOverride::Enabled(true) => {
                    Capability::Supported { source, value: Reasoning::Toggle { default: false } }
                }
                ReasoningOverride::Description(value) => Capability::Supported { source, value: value.clone() },
            };
        }
    }
}

impl Catalog {
    fn resolve(&self, provider: &str, id: &str, result: &mut Resolved, seen: &mut Vec<(String, String)>) {
        let key = (provider.to_owned(), id.to_owned());
        if seen.contains(&key) {
            return;
        }
        seen.push(key);
        let snapshot = self.snapshot.get(provider).and_then(|models| models.get(id));
        let patch = self.patch.get(provider).and_then(|models| models.get(id));
        if let Some(base) = patch.and_then(|e| e.base.as_ref()).or_else(|| snapshot?.base.as_ref()) {
            self.resolve(&base.provider, &base.model, result, seen);
        }
        for (item, source) in [(snapshot, Source::Catalog), (patch, Source::Patch)] {
            if let Some(entry) = item {
                if entry.protocol.is_some() {
                    result.protocol.clone_from(&entry.protocol);
                }
                result.apply(&entry.options, source);
            }
        }
    }
}

pub fn lookup(provider: &str, id: &str) -> Resolved {
    let mut result = Resolved {
        info: ModelInfo { id: id.into(), context_window: 0, max_output: 0, capabilities: Default::default() },
        protocol: None,
    };
    if let Ok(catalog) = &*CATALOG {
        catalog.resolve(provider, id, &mut result, &mut Vec::new());
    }
    result
}

pub fn models(provider: &str) -> Vec<Resolved> {
    let Ok(catalog) = &*CATALOG else { return Vec::new() };
    let ids: std::collections::BTreeSet<_> = [&catalog.snapshot, &catalog.patch]
        .into_iter()
        .filter_map(|layer| layer.get(provider))
        .flat_map(|models| models.keys())
        .collect();
    ids.into_iter().map(|id| lookup(provider, id)).filter(|m| m.protocol.as_deref() != Some("responses")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_sources_and_overrides() {
        if let Err(err) = &*CATALOG {
            panic!("{err}");
        }
        assert!(!models("openai").is_empty());
        let mut model = lookup("anthropic", "claude-sonnet-4-5");
        assert_eq!(
            model.info.capabilities.reasoning,
            lookup("anthropic", "claude-haiku-4-5").info.capabilities.reasoning
        );
        assert!(matches!(model.info.capabilities.reasoning, Capability::Supported { source: Source::Patch, .. }));
        let disabled = ModelOptions { reasoning: Some(ReasoningOverride::Enabled(false)), ..Default::default() };
        model.apply(&disabled, Source::Api);
        assert_eq!(model.info.capabilities.reasoning, Capability::Unsupported { source: Source::Api });
        model.apply(
            &ModelOptions { reasoning: Some(ReasoningOverride::Enabled(true)), ..Default::default() },
            Source::User,
        );
        assert!(matches!(model.info.capabilities.reasoning, Capability::Supported { source: Source::User, .. }));
        assert_eq!(model.info.max_output, 64000);
        assert_eq!(lookup("custom", "claude-sonnet-4-5").info.capabilities.reasoning, Capability::Unknown);
        assert_eq!(lookup("commandcode", "deepseek/deepseek-v4-flash").info.id, "deepseek/deepseek-v4-flash");
    }
}
