//! `kith plugin *`: list, toggle, and reload plugins managed by `kithd` (K-068, K-158).

use kith_client::{HttpSseTransport, PluginSummary, WorkMode};
use kith_i18n::{FluentValue, I18n};
use kith_protocol::ids::ProjectId;
use std::io::Write;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginAction {
    /// List plugins; effective state is computed for `project` and `work_mode` when given.
    List {
        project: Option<ProjectId>,
        work_mode: Option<WorkMode>,
    },
    /// Global: persist "on" and start now. Project: set the project override to on.
    Enable {
        id: String,
        project: Option<ProjectId>,
    },
    /// Global: persist "off" and stop. Project: set the project override to off.
    Disable {
        id: String,
        project: Option<ProjectId>,
    },
    /// Clear the global or project override so the next layer decides.
    Reset {
        id: String,
        project: Option<ProjectId>,
    },
    Reload(String),
}

fn tri(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "on",
        Some(false) => "off",
        None => "-",
    }
}

pub fn format_plugin_line(p: &PluginSummary) -> String {
    let toggles = if p.toggleable && p.project_only {
        format!("\tproject={} effective={}", tri(p.project), if p.effective.unwrap_or(false) { "on" } else { "off" })
    } else if p.toggleable {
        format!(
            "\tglobal={} project={} effective={}",
            tri(p.global),
            tri(p.project),
            if p.effective.unwrap_or(false) { "on" } else { "off" }
        )
    } else if p.effective.is_some() {
        "\tconfig.toml".to_owned()
    } else {
        String::new()
    };
    let tools = if p.tools.is_empty() { String::new() } else { format!(" tools=[{}]", p.tools.join(", ")) };
    let err = p.error.as_deref().map(|e| format!(" error={e}")).unwrap_or_default();
    format!("{}\t{}\t{}\t{}{toggles}{tools}{err}", p.id, p.state, p.runtime, p.version)
}

fn state_line(i18n: &I18n, locale: &str, key: &str, summary: &PluginSummary) -> String {
    i18n.t_args(
        locale,
        key,
        &[("id", FluentValue::from(summary.id.as_str())), ("state", FluentValue::from(summary.state.as_str()))],
    )
}

fn project_line(i18n: &I18n, locale: &str, summary: &PluginSummary, project: &ProjectId) -> String {
    i18n.t_args(
        locale,
        "cli-plugin-project-set",
        &[
            ("id", FluentValue::from(summary.id.as_str())),
            ("project", FluentValue::from(project.as_str())),
            ("value", FluentValue::from(tri(summary.project))),
            ("effective", FluentValue::from(if summary.effective.unwrap_or(false) { "on" } else { "off" })),
        ],
    )
}

pub async fn execute_plugin<WOut: Write>(
    client: &HttpSseTransport,
    action: PluginAction,
    locale: &str,
    out: &mut WOut,
) -> anyhow::Result<()> {
    let i18n = I18n::global();
    match action {
        PluginAction::List { project, work_mode } => {
            let plugins = client.list_plugins_for(project.as_ref(), work_mode).await?;
            if plugins.is_empty() {
                writeln!(out, "{}", i18n.t(locale, "cli-plugin-empty"))?;
            } else {
                for p in &plugins {
                    writeln!(out, "{}", format_plugin_line(p))?;
                }
            }
        }
        PluginAction::Enable { id, project: None } => {
            let summary = client.enable_plugin(&id).await?;
            writeln!(out, "{}", state_line(i18n, locale, "cli-plugin-enabled", &summary))?;
        }
        PluginAction::Disable { id, project: None } => {
            let summary = client.disable_plugin(&id).await?;
            writeln!(out, "{}", state_line(i18n, locale, "cli-plugin-disabled", &summary))?;
        }
        PluginAction::Reset { id, project: None } => {
            let summary = client.set_plugin_global(&id, None).await?;
            writeln!(
                out,
                "{}",
                i18n.t_args(
                    locale,
                    "cli-plugin-reset",
                    &[
                        ("id", FluentValue::from(summary.id.as_str())),
                        ("effective", FluentValue::from(if summary.effective.unwrap_or(false) { "on" } else { "off" })),
                    ],
                )
            )?;
        }
        PluginAction::Enable { id, project: Some(project) } => {
            let summary = client.set_project_plugin(&project, &id, Some(true)).await?;
            writeln!(out, "{}", project_line(i18n, locale, &summary, &project))?;
        }
        PluginAction::Disable { id, project: Some(project) } => {
            let summary = client.set_project_plugin(&project, &id, Some(false)).await?;
            writeln!(out, "{}", project_line(i18n, locale, &summary, &project))?;
        }
        PluginAction::Reset { id, project: Some(project) } => {
            let summary = client.set_project_plugin(&project, &id, None).await?;
            writeln!(out, "{}", project_line(i18n, locale, &summary, &project))?;
        }
        PluginAction::Reload(id) => {
            let summary = client.reload_plugin(&id).await?;
            writeln!(out, "{}", state_line(i18n, locale, "cli-plugin-reloaded", &summary))?;
        }
    }
    out.flush()?;
    Ok(())
}
