//! `kith memory on|off`: the global memory switch, or the current project's switch.

use kith_client::HttpSseTransport;
use kith_i18n::{FluentValue, I18n};
use kith_protocol::model::Project;
use std::path::Path;

pub async fn set_memory(
    client: &HttpSseTransport,
    enabled: bool,
    project: bool,
    locale: &str,
) -> anyhow::Result<String> {
    let i18n = I18n::global();
    let value = if enabled { "on" } else { "off" };
    if !project {
        let previous = client.config().await?;
        let mut config = previous.clone();
        config.memory.global = enabled;
        client.save_config(&kith_protocol::config::SaveConfigRequest { previous, config }).await?;
        return Ok(i18n.t_args(locale, "cli-memory-global", &[("value", FluentValue::from(value))]));
    }
    let cwd = std::env::current_dir()?;
    let projects = client.list_projects().await?;
    let Some(found) = current_project(&projects, &cwd) else {
        anyhow::bail!("{}", i18n.t(locale, "cli-memory-no-project"));
    };
    let updated = client.set_project_memory(&found.id, enabled).await?;
    Ok(i18n.t_args(
        locale,
        "cli-memory-project",
        &[("project", FluentValue::from(updated.id.as_str())), ("value", FluentValue::from(value))],
    ))
}

/// The registered project whose root contains `cwd`, preferring the longest root.
fn current_project(projects: &[Project], cwd: &Path) -> Option<Project> {
    let cwd = cwd.canonicalize().ok()?;
    let mut best: Option<(usize, Project)> = None;
    for project in projects {
        let Ok(root) = Path::new(&project.root_path).canonicalize() else { continue };
        if cwd.starts_with(&root) {
            let len = root.components().count();
            if best.as_ref().is_none_or(|(best_len, _)| len > *best_len) {
                best = Some((len, project.clone()));
            }
        }
    }
    best.map(|(_, project)| project)
}
