//! Kith CLI library: `kith run`, `kith chat`, `kith daemon`, and shared endpoint/locale helpers.

pub mod chat;
pub mod daemon;
pub mod plugin;
pub mod run;
pub mod service;

use kith_protocol::locale::{DEFAULT_LOCALE, normalize_locale};
use std::path::{Path, PathBuf};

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

/// Resolve CLI UI locale from explicit `--locale`/`KITH_LOCALE`, `LC_ALL`, or `LANG`.
pub fn resolve_cli_locale(explicit: Option<&str>) -> &'static str {
    if let Some(raw) = explicit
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
    DEFAULT_LOCALE
}
