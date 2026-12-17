//! Kith CLI library: `kith run`, `kith chat`, `kith service`, and shared endpoint/locale helpers.

pub mod chat;
pub mod daemon;
pub mod doctor;
pub mod memory_cmd;
pub mod plugin;
pub mod run;
pub mod service;

use kith_protocol::locale::{DEFAULT_LOCALE, normalize_locale};
use std::path::{Path, PathBuf};

async fn session_cwd(
    client: &kith_client::HttpSseTransport,
    project: Option<kith_protocol::ids::ProjectId>,
    cwd: Option<String>,
    has_session: bool,
    no_project: bool,
) -> anyhow::Result<Option<String>> {
    if no_project {
        if project.is_some() || cwd.is_some() || has_session {
            anyhow::bail!("--no-project conflicts with --project, --cwd and --session");
        }
        return Ok(None);
    }
    if let Some(project) = project {
        if cwd.is_some() || has_session {
            anyhow::bail!("--project cannot be combined with --cwd or --session");
        }
        let project = client
            .list_projects()
            .await?
            .into_iter()
            .find(|item| item.id == project)
            .ok_or_else(|| anyhow::anyhow!("project not found: {project}"))?;
        return Ok(Some(project.root_path));
    }
    Ok(cwd.or_else(|| std::env::current_dir().ok().map(|path| path.to_string_lossy().into_owned())))
}

fn check_session_project(
    requested: Option<&kith_protocol::ids::ProjectId>,
    created: &kith_client::CreatedSession,
) -> anyhow::Result<()> {
    if let Some(requested) = requested
        && created.project_id.as_ref() != Some(requested)
    {
        anyhow::bail!("project root now belongs to a different project: {requested}");
    }
    Ok(())
}

/// Resolve `$KITH_HOME` (default `~/.kith`).
pub fn default_home() -> PathBuf {
    if let Ok(p) = std::env::var("KITH_HOME")
        && !p.trim().is_empty()
    {
        return PathBuf::from(p);
    }
    if let Ok(h) = std::env::var("HOME")
        && !h.trim().is_empty()
    {
        return PathBuf::from(h).join(".kith");
    }
    if let Ok(h) = std::env::var("USERPROFILE")
        && !h.trim().is_empty()
    {
        return PathBuf::from(h).join(".kith");
    }
    PathBuf::from(".kith")
}

/// Resolve the Bearer token: explicit flag/env takes precedence, otherwise read `<home>/token`.
pub fn resolve_token(explicit: Option<String>, home: &Path) -> Option<String> {
    if let Some(tok) = explicit.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        return Some(tok);
    }
    let path = home.join("token");
    std::fs::read_to_string(path).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Render a [`kith_client::ClientError`] in `locale` when it carries a stable error code.
pub fn localize_client_error(locale: &str, error: &kith_client::ClientError) -> String {
    match error.error_payload() {
        Some(payload) => kith_i18n::I18n::global().localize_error(locale, &payload),
        None => error.to_string(),
    }
}

/// Render an [`anyhow::Error`], localizing any wrapped [`kith_client::ClientError`].
pub fn localize_anyhow_error(locale: &str, error: &anyhow::Error) -> String {
    if let Some(client_err) = error.downcast_ref::<kith_client::ClientError>() {
        localize_client_error(locale, client_err)
    } else {
        error.to_string()
    }
}

/// Resolve CLI UI locale from the request, owner settings, or process environment.
pub fn resolve_cli_locale(explicit: Option<&str>, owner: Option<&str>) -> &'static str {
    if let Some(raw) = explicit
        && let Some(loc) = normalize_locale(raw)
    {
        return loc;
    }
    if let Some(raw) = owner
        && let Some(loc) = normalize_locale(raw)
    {
        return loc;
    }
    for var in ["KITH_LOCALE", "LC_ALL", "LANG"] {
        if let Ok(raw) = std::env::var(var) {
            let tag = raw.split('.').next().unwrap_or(&raw).replace('_', "-");
            if let Some(loc) = normalize_locale(&tag) {
                return loc;
            }
        }
    }
    if let Some(tag) = sys_locale::get_locale()
        && let Some(loc) = normalize_locale(&tag)
    {
        return loc;
    }
    DEFAULT_LOCALE
}
