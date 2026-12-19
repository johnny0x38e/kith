//! kithd library: session lifecycle management, HTTP/SSE routes, and auth placeholders.

pub mod auth;
mod files;
mod git;
pub(crate) mod host;
pub mod listen;
pub mod logging;
mod oauth;
pub mod plugins;
pub mod project;
pub mod provider_config;
pub mod routes;
pub mod session;
pub mod tls;

use kith_core::audit::now_ms;
use kith_core::provider::ProviderRegistry;
use kith_store::layout::DataLayout;
use kith_store::{Store, StoreHandle};
use std::path::{Path, PathBuf};

/// `MakeWriter` wrapper that masks secret tokens and private keys in `tracing` logs (K-143).
#[derive(Clone)]
pub struct RedactingMakeWriter<M> {
    inner: M,
}

impl<M> RedactingMakeWriter<M> {
    pub fn new(inner: M) -> Self {
        Self { inner }
    }
}

impl<'a, M> tracing_subscriber::fmt::MakeWriter<'a> for RedactingMakeWriter<M>
where
    M: tracing_subscriber::fmt::MakeWriter<'a>,
{
    type Writer = kith_core::redact::RedactingWriter<M::Writer>;

    fn make_writer(&'a self) -> Self::Writer {
        kith_core::redact::RedactingWriter::new(self.inner.make_writer())
    }
}

/// Name of the optional non-secret provider configuration file under `$KITH_HOME`.
pub const PROVIDERS_CONFIG_FILE: &str = "providers.toml";

/// Relative path of the private API key file under `$KITH_HOME` (`credentials/api-keys.toml`).
pub const API_KEYS_FILE: &str = kith_paths::API_KEYS;

/// Name of the daemon PID file relative to the application data directory.
pub const PID_FILE_NAME: &str = kith_paths::PID;

/// RAII guard that writes `<data>/run/kithd.pid` on creation and removes it on drop (if it still
/// belongs to this process).
pub struct PidFileGuard {
    path: PathBuf,
    pid: u32,
}

impl PidFileGuard {
    pub fn acquire(home: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(home)?;
        let path = kith_paths::data(home).join(PID_FILE_NAME);
        kith_paths::ensure_parent(&path)?;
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
    let mut cfg = provider_config::load_editable_config(home)?;
    let plan = oauth::configure(home, &mut cfg)?;
    let keys = provider_config::load_api_keys(home)?;
    match ProviderRegistry::from_config_with_env_and_cache(
        &cfg,
        move |name| std::env::var(name).ok().or_else(|| keys.get(name).cloned()),
        Some(&kith_paths::data(home).join(kith_paths::MODELS)),
    ) {
        Ok(registry) => Ok(match plan {
            Some(p) => registry.with_provider("openai", p),
            None => registry,
        }),
        // Start so the settings page can store the missing key; turns explain the missing provider.
        Err(kith_core::provider::ProviderError::Auth(message)) => {
            tracing::warn!(%message, "provider key missing; starting without a configured provider");
            Ok(ProviderRegistry::unconfigured())
        }
        Err(err) => Err(err.into()),
    }
}

/// Read the owner settings used when starting a session.
pub fn load_owner_config(home: &Path) -> anyhow::Result<kith_protocol::owner::OwnerConfig> {
    let path = home.join("config.toml");
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(toml::from_str(&text)?),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(err) => Err(err.into()),
    }
}

/// Write a 0600 file atomically, replacing an existing target.
pub fn write_private_file(path: &Path, text: &str) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    use std::io::Write as _;
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    temp.write_all(text.as_bytes())?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

/// Write owner settings to `<home>/config.toml`, replacing the file atomically.
pub fn write_owner_config(home: &Path, config: &kith_protocol::owner::OwnerConfig) -> anyhow::Result<()> {
    let mut values = toml::Table::try_from(config)?;
    let path = home.join("config.toml");
    if path.exists() {
        let mut old: toml::Table = toml::from_str(&std::fs::read_to_string(path)?)?;
        if let Some(providers) = old.remove("providers") {
            values.insert("providers".into(), providers);
        }
    }
    let text = toml::to_string_pretty(&values)?;
    write_private_file(&home.join("config.toml"), &text)
}

/// Open the SQLite store under `home` and reconcile sessions and tool calls left unfinished by a
/// prior crash (L9, data-model §8).
pub fn open_and_reconcile_store(home: &Path) -> anyhow::Result<StoreHandle> {
    std::fs::create_dir_all(home)?;
    let layout = DataLayout::new(home);
    let db_path = layout.db_path();
    kith_paths::ensure_parent(&db_path)?;
    let store = Store::open(&db_path)?;
    if let Some(mismatch) = store.schema_mismatch()? {
        anyhow::bail!(
            "数据库版本与当前 kithd 不一致（预发布版本的表结构已变更），无法启动。\nThe database does not match this kithd (the pre-release table layout has changed), so kithd cannot start.\nDatabase: {}\nDetail: {mismatch}",
            db_path.display()
        );
    }
    let now = now_ms();
    let interrupted = store.reconcile_interrupted_sessions(now)?;
    if interrupted > 0 {
        tracing::info!(interrupted, "marked interrupted sessions from previous run");
    }
    let abandoned = kith_store::owner_audit_repo::OwnerAuditRepository::new(&store.conn).reconcile_abandoned(now)?;
    if abandoned > 0 {
        tracing::info!(abandoned, "marked abandoned tool calls from previous run");
    }
    Ok(StoreHandle::spawn(store)?)
}

#[cfg(test)]
mod owner_config_tests {
    use super::*;
    use kith_protocol::permission::PermissionMode;

    #[test]
    fn reads_current_settings_each_time_and_rejects_invalid_files() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        assert_eq!(load_owner_config(home).unwrap().permissions.mode, PermissionMode::Auto);
        std::fs::write(home.join("config.toml"), "[permissions]\nmode = \"ask\"\n").unwrap();
        assert_eq!(load_owner_config(home).unwrap().permissions.mode, PermissionMode::Ask);
        std::fs::write(home.join("config.toml"), "[permissions]\nmode = \"invalid\"\n").unwrap();
        assert!(load_owner_config(home).is_err());
    }

    #[test]
    fn redacting_make_writer_masks_secrets_in_tracing_logs() {
        use std::sync::{Arc, Mutex};

        #[derive(Clone, Default)]
        struct BufWriter(Arc<Mutex<Vec<u8>>>);

        impl std::io::Write for BufWriter {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for BufWriter {
            type Writer = Self;

            fn make_writer(&'a self) -> Self::Writer {
                self.clone()
            }
        }

        let buf = BufWriter::default();
        let subscriber =
            tracing_subscriber::fmt().with_ansi(false).with_writer(RedactingMakeWriter::new(buf.clone())).finish();
        let secret = "sk-ant-api03-abcdefghijklmnopqrstuvwx";
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(api_key = secret, "calling provider");
        });
        let output = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
        assert!(!output.contains(secret), "secret leaked in log: {output}");
        assert!(output.contains(kith_core::redact::REDACTED), "expected redaction marker in log: {output}");
    }
}

#[cfg(test)]
mod stale_schema_tests {
    use super::*;

    #[test]
    fn startup_rejects_a_database_with_an_outdated_pre_release_schema() {
        let dir = tempfile::tempdir().unwrap();
        let layout = DataLayout::new(dir.path());
        kith_paths::ensure_parent(&layout.db_path()).unwrap();
        let db = layout.db_path();
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version TEXT PRIMARY KEY, applied_at INTEGER NOT NULL);
             INSERT INTO schema_migrations VALUES ('0001_init', 0);
             CREATE TABLE sessions (id TEXT PRIMARY KEY, profile_id TEXT, title TEXT, status TEXT);",
        )
        .unwrap();
        drop(conn);
        let err = open_and_reconcile_store(dir.path()).err().expect("stale database rejected").to_string();
        assert!(err.contains("数据库版本与当前 kithd 不一致"), "{err}");
        assert!(err.contains("does not match this kithd"), "{err}");
        assert!(err.contains("Detail: table ") && err.contains(" is missing"), "{err}");
        let without_path = err.replace(&db.display().to_string(), "");
        assert!(!without_path.to_lowercase().contains("delete") && !without_path.contains("删除"), "{err}");
        assert!(err.contains(&db.display().to_string()), "{err}");

        // A fresh home and a current database both start normally.
        let fresh = tempfile::tempdir().unwrap();
        drop(open_and_reconcile_store(fresh.path()).unwrap());
        drop(open_and_reconcile_store(fresh.path()).unwrap());
    }
}
