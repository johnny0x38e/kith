//! Regenerate the offline catalog from a pinned models.dev checkout.
use std::{env, error::Error, fs, path::Path, process::Command};
use toml::{Table, Value};

const REV: &str = "fe1b7f3e0293beed1b8aa896874b99050f3a7fe1";
type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args != ["catalog", "sync"] {
        return Err("usage: xtask catalog sync".into());
    }
    let temp = tempfile::tempdir()?;
    let local = env::var_os("MODELS_DEV_CHECKOUT");
    let root = local.as_deref().map(Path::new).unwrap_or(temp.path());
    if local.is_some() {
        let rev = Command::new("git").current_dir(root).args(["rev-parse", "HEAD"]).output()?;
        if String::from_utf8(rev.stdout)?.trim() != REV {
            return Err("wrong models.dev revision".into());
        }
    } else {
        for args in [
            &["init", "-q"][..],
            &["fetch", "-q", "--depth=1", "https://github.com/anomalyco/models.dev.git", REV],
            &["checkout", "-q", "--detach", REV],
        ] {
            if !Command::new("git").current_dir(root).args(args).status()?.success() {
                return Err("failed to fetch pinned models.dev data".into());
            }
        }
    }
    for provider in ["deepseek", "anthropic", "openai", "commandcode"] {
        let dir = root.join("providers").join(provider).join("models");
        let mut models = Table::new();
        visit(root, &dir, &dir, provider, &mut models)?;
        if models.is_empty() {
            return Err(format!("no chat models for {provider}").into());
        }
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("catalog").join(format!("{provider}.toml"));
        let data = toml::to_string(&models)?;
        fs::write(out, format!("generated_from = \"models.dev {REV} 2026-12-14\"\n\n{data}"))?;
    }
    Ok(())
}

fn visit(root: &Path, dir: &Path, path: &Path, provider: &str, models: &mut Table) -> Result<()> {
    for item in fs::read_dir(path)? {
        let file = item?.path();
        if file.is_dir() {
            visit(root, dir, &file, provider, models)?;
            continue;
        }
        if !file.extension().is_some_and(|ext| ext == "toml") {
            continue;
        }
        let model: Value = toml::from_str(&fs::read_to_string(&file)?)?;
        let base = match model.get("base_model").and_then(Value::as_str) {
            Some(id) => toml::from_str(&fs::read_to_string(root.join("models").join(format!("{id}.toml")))?)?,
            None => Value::Table(Table::new()),
        };
        let field = |group: &str, key: &str| [&model, &base].into_iter().find_map(|v| v.get(group)?.get(key));
        let has_text = |key| {
            field("modalities", key)
                .and_then(Value::as_array)
                .is_some_and(|a| a.iter().any(|v| v.as_str() == Some("text")))
        };
        if !has_text("input") || !has_text("output") {
            continue;
        }
        let mut entry = Table::new();
        let protocol = if provider == "anthropic"
            || (provider == "commandcode" && model.get("api").is_some_and(|a| a.get("messages").is_some()))
        {
            "messages"
        } else if provider == "openai"
            && model.get("api").is_some_and(|a| a.get("responses").is_some() && a.get("chat-completions").is_none())
        {
            "responses"
        } else {
            "chat"
        };
        entry.insert("protocol".into(), protocol.into());
        for (src, dest) in [("context", "context_window"), ("output", "max_output")] {
            if let Some(n) = field("limit", src).and_then(Value::as_integer) {
                entry.insert(dest.into(), n.into());
            }
        }
        if let Some(tools) = field("capabilities", "tools").and_then(|v| v.get("supported")) {
            entry.insert("tools".into(), tools.clone());
        }
        if let Some(inputs) = field("modalities", "input").and_then(Value::as_array) {
            entry.insert(
                "images".into(),
                inputs.iter().any(|v| v.as_str().is_some_and(|s| s.starts_with("image/"))).into(),
            );
        }
        if let Some(r) = field("capabilities", "reasoning") {
            if r.get("supported").and_then(Value::as_bool) == Some(false) {
                entry.insert("reasoning".into(), false.into());
            } else if let Some(levels) = r.get("effort").and_then(Value::as_array) {
                let mut levels = levels.clone();
                levels.retain(|v| {
                    matches!(v.as_str(), Some("none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max"))
                });
                if r.get("toggle").and_then(Value::as_bool) == Some(true) && !levels.contains(&Value::from("none")) {
                    levels.insert(0, "none".into());
                }
                if !levels.is_empty() {
                    let mut effort = Table::new();
                    effort.insert("kind".into(), "effort".into());
                    if let Some(default) = r.get("default").and_then(|d| d.get("value")).filter(|v| levels.contains(v))
                    {
                        effort.insert("default".into(), default.clone());
                    }
                    effort.insert("levels".into(), Value::Array(levels));
                    entry.insert("reasoning".into(), Value::Table(effort));
                }
            }
        }
        let id = file.strip_prefix(dir)?.with_extension("").to_string_lossy().replace('\\', "/");
        models.insert(id, Value::Table(entry));
    }
    Ok(())
}
