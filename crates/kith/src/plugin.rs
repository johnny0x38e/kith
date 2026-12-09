//! `kith plugin *`: list, enable, disable, and reload plugins managed by `kithd` (K-068).

use kith_client::{HttpSseTransport, PluginSummary};
use kith_i18n::{FluentValue, I18n};
use std::io::Write;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginAction {
    List,
    Enable(String),
    Disable(String),
    Reload(String),
}

pub fn format_plugin_line(p: &PluginSummary) -> String {
    let tools = if p.tools.is_empty() { String::new() } else { format!(" tools=[{}]", p.tools.join(", ")) };
    let err = p.error.as_deref().map(|e| format!(" error={e}")).unwrap_or_default();
    format!("{}\t{}\t{}\t{}{tools}{err}", p.id, p.state, p.runtime, p.version)
}

pub async fn execute_plugin<WOut: Write>(
    client: &HttpSseTransport,
    action: PluginAction,
    locale: &str,
    out: &mut WOut,
) -> anyhow::Result<()> {
    let i18n = I18n::global();
    match action {
        PluginAction::List => {
            let plugins = client.list_plugins().await?;
            if plugins.is_empty() {
                writeln!(out, "{}", i18n.t(locale, "cli-plugin-empty"))?;
            } else {
                for p in &plugins {
                    writeln!(out, "{}", format_plugin_line(p))?;
                }
            }
        }
        PluginAction::Enable(id) => {
            let summary = client.enable_plugin(&id).await?;
            writeln!(
                out,
                "{}",
                i18n.t_args(
                    locale,
                    "cli-plugin-enabled",
                    &[
                        ("id", FluentValue::from(summary.id.as_str())),
                        ("state", FluentValue::from(summary.state.as_str())),
                    ],
                )
            )?;
        }
        PluginAction::Disable(id) => {
            let summary = client.disable_plugin(&id).await?;
            writeln!(
                out,
                "{}",
                i18n.t_args(
                    locale,
                    "cli-plugin-disabled",
                    &[
                        ("id", FluentValue::from(summary.id.as_str())),
                        ("state", FluentValue::from(summary.state.as_str())),
                    ],
                )
            )?;
        }
        PluginAction::Reload(id) => {
            let summary = client.reload_plugin(&id).await?;
            writeln!(
                out,
                "{}",
                i18n.t_args(
                    locale,
                    "cli-plugin-reloaded",
                    &[
                        ("id", FluentValue::from(summary.id.as_str())),
                        ("state", FluentValue::from(summary.state.as_str())),
                    ],
                )
            )?;
        }
    }
    out.flush()?;
    Ok(())
}
