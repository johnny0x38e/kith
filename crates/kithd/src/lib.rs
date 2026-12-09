//! kithd library: session lifecycle management, HTTP/SSE routes, and auth placeholders.

pub mod auth;
pub mod plugins;
pub mod routes;
pub mod session;

use kith_core::audit::now_ms;
use kith_core::provider::{ProviderRegistry, ProvidersConfig};
use kith_store::layout::DataLayout;
use kith_store::{Store, StoreHandle};
use std::path::{Path, PathBuf};

/// Name of the optional non-secret provider configuration file under `$KITH_HOME`.
pub const PROVIDERS_CONFIG_FILE: &str = "providers.toml";

/// Name of the daemon PID file under `$KITH_HOME`.
pub const PID_FILE_NAME: &str = "kithd.pid";

/// RAII guard that writes `<home>/kithd.pid` on creation and removes it on drop (if it still
/// belongs to this process).
pub struct PidFileGuard {
    path: PathBuf,
    pid: u32,
}

impl PidFileGuard {
    pub fn acquire(home: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(home)?;
        let path = home.join(PID_FILE_NAME);
        let pid = std::process::id();
        std::fs::write(&path, format!("{pid}\n"))?;
        Ok(Self { path, pid })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PidFileGuard {
    fn drop(&mut self) {
        if let Ok(text) = std::fs::read_to_string(&self.path)
            && text.trim().parse::<u32>().ok() == Some(self.pid)
        {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Load provider configuration from `<home>/providers.toml` if present, otherwise auto-discover
/// from process environment variables (`DEEPSEEK_API_KEY`, `OPENAI_API_KEY`, `KITH_MODEL`).
/// API keys are read from environment variables only and are never persisted to SQLite.
pub fn load_provider_registry(home: &Path) -> anyhow::Result<ProviderRegistry> {
    let path = home.join(PROVIDERS_CONFIG_FILE);
    let cfg = if path.exists() {
        let text = std::fs::read_to_string(&path)?;
        ProvidersConfig::from_toml(&text)?
    } else {
        ProvidersConfig::from_env()
    };
    Ok(ProviderRegistry::from_config(&cfg)?)
}

/// Open the SQLite store under `home` and reconcile sessions and tool calls left unfinished by a
/// prior crash (L9, data-model §8).
pub fn open_and_reconcile_store(home: &Path) -> anyhow::Result<StoreHandle> {
    std::fs::create_dir_all(home)?;
    let layout = DataLayout::new(home);
    let store = Store::open(layout.db_path())?;
    let now = now_ms();
    let interrupted = store.reconcile_interrupted_sessions(now)?;
    if interrupted > 0 {
        tracing::info!(interrupted, "marked interrupted sessions from previous run");
    }
    let abandoned = store.reconcile_abandoned_tool_calls(now)?;
    if abandoned > 0 {
        tracing::info!(abandoned, "marked abandoned tool calls from previous run");
    }
    Ok(StoreHandle::spawn(store)?)
}
