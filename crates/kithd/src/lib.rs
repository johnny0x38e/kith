//! kithd library: session lifecycle management, HTTP/SSE routes, and auth placeholders.

pub mod artifacts;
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
mod services;
pub mod session;
mod tailscale;
pub mod tls;

use kith_core::audit::now_ms;
use kith_core::provider::ProviderRegistry;
use kith_store::layout::DataLayout;
use kith_store::{Store, StoreHandle};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

/// Per-home write lock for `config.toml`, `providers.toml`, and `credentials/api-keys.toml`.
///
/// Every read-modify-write of these files and every provider registry reload runs inside
/// [`with_config_lock`], so concurrent saves (owner settings, provider settings, OAuth refreshes)
/// cannot lose an update or apply a registry built from an older snapshot (K-259).
static CONFIG_LOCKS: LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn config_lock(home: &Path) -> Arc<Mutex<()>> {
    let key = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    let mut map = CONFIG_LOCKS.lock().unwrap_or_else(PoisonError::into_inner);
    Arc::clone(map.entry(key).or_default())
}

/// Run `work` while holding the settings write lock for `home`.
///
/// The lock is a process-wide re-entrant-free mutex; `work` must not call back into any function
/// that also acquires it.
pub fn with_config_lock<T>(home: &Path, work: impl FnOnce() -> T) -> T {
    let lock = config_lock(home);
    let _guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
    #[cfg(test)]
    test_hooks::after_lock(home);
    work()
}

/// Test-only hooks for pausing a settings write inside the lock, to prove that a second writer
/// waits for it (K-259).
#[cfg(test)]
pub(crate) mod test_hooks {
    use std::path::Path;
    use std::sync::{Arc, Mutex, PoisonError};

    type Hook = Arc<dyn Fn(&Path) + Send + Sync>;

    static AFTER_LOCK: Mutex<Option<Hook>> = Mutex::new(None);

    pub(crate) fn set_after_lock(hook: Option<Hook>) {
        *AFTER_LOCK.lock().unwrap_or_else(PoisonError::into_inner) = hook;
    }

    pub(crate) fn after_lock(home: &Path) {
        let hook = AFTER_LOCK.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(hook) = hook {
            hook(home);
        }
    }
}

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
    let config = load_config(home)?;
    load_provider_registry_with_config(home, &config)
}

pub(crate) fn load_provider_registry_with_config(
    home: &Path,
    config: &kith_protocol::config::Config,
) -> anyhow::Result<ProviderRegistry> {
    let mut cfg = provider_config::load_editable_config(home)?;
    let plan = oauth::configure(home, &mut cfg)?;
    let keys = provider_config::load_api_keys(home)?;
    match ProviderRegistry::from_config_with_env_cache_and_proxy(
        &cfg,
        move |name| std::env::var(name).ok().or_else(|| keys.get(name).cloned()),
        Some(&kith_paths::data(home).join(kith_paths::MODELS)),
        config.proxy_url.as_deref(),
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
pub fn load_config(home: &Path) -> anyhow::Result<kith_protocol::config::Config> {
    let path = home.join("config.toml");
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let config: kith_protocol::config::Config =
                toml::from_str(&text).map_err(|_| anyhow::anyhow!("invalid config.toml"))?;
            validate_proxy_url(config.proxy_url.as_deref())?;
            Ok(config)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(err) => Err(err.into()),
    }
}

/// Validate a proxy URL without exposing its contents in errors.
pub(crate) fn validate_proxy_url(value: Option<&str>) -> anyhow::Result<()> {
    let Some(raw) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(());
    };
    let invalid = || anyhow::anyhow!("invalid proxy URL or unsupported credentials");
    let url = reqwest::Url::parse(raw).map_err(|_| invalid())?;
    // Reject even empty userinfo, which URL parsing may normalize away.
    if raw.contains('@')
        || !url.username().is_empty()
        || url.password().is_some()
        || !matches!(url.scheme(), "http" | "https" | "socks5" | "socks5h")
        || url.host_str().is_none()
    {
        return Err(invalid());
    }
    reqwest::Proxy::all(url.as_str()).map_err(|_| invalid())?;
    Ok(())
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
pub fn write_config(home: &Path, config: &kith_protocol::config::Config) -> anyhow::Result<()> {
    validate_proxy_url(config.proxy_url.as_deref())?;
    let mut values = toml::Table::try_from(config)?;
    let path = home.join("config.toml");
    if path.exists() {
        let mut old: toml::Table =
            toml::from_str(&std::fs::read_to_string(path)?).map_err(|_| anyhow::anyhow!("invalid config.toml"))?;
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
        let db_dir = db_path.parent().unwrap_or(&db_path);
        anyhow::bail!(
            "数据库版本与当前 kithd 不一致，无法启动。预发布版本之间不迁移数据，请删除数据库文件夹 `{dir}` 后重新启动。\nThe database does not match this kithd, so kithd cannot start. Pre-release versions do not migrate data. Delete the database folder `{dir}` and restart.\nDatabase: {}\nDetail: {mismatch}",
            db_path.display(),
            dir = db_dir.display()
        );
    }
    let now = now_ms();
    let interrupted = store.reconcile_interrupted_sessions(now)?;
    if interrupted > 0 {
        tracing::info!(interrupted, "marked interrupted sessions from previous run");
    }
    let abandoned = kith_store::audit_repo::AuditRepository::new(&store.conn).reconcile_abandoned(now)?;
    if abandoned > 0 {
        tracing::info!(abandoned, "marked abandoned tool calls from previous run");
    }
    Ok(StoreHandle::spawn(store)?)
}

#[cfg(test)]
mod config_tests {
    use super::*;
    use kith_protocol::permission::PermissionMode;

    #[test]
    fn reads_current_settings_each_time_and_rejects_invalid_files() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        assert_eq!(load_config(home).unwrap().permissions.mode, PermissionMode::Auto);
        std::fs::write(home.join("config.toml"), "[permissions]\nmode = \"ask\"\n").unwrap();
        assert_eq!(load_config(home).unwrap().permissions.mode, PermissionMode::Ask);
        std::fs::write(home.join("config.toml"), "[permissions]\nmode = \"invalid\"\n").unwrap();
        assert!(load_config(home).is_err());
    }

    #[test]
    fn proxy_settings_are_validated_on_load_and_write_without_leaking_config() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        for proxy in ["http://user:secret@localhost:8080", "http://@localhost", "ftp://secret@host", "not-a-url-secret"]
        {
            std::fs::write(home.join("config.toml"), format!("proxy_url = '{proxy}'\n")).unwrap();
            let error = load_config(home).unwrap_err().to_string();
            assert!(!error.contains("secret") && !error.contains(proxy), "{error}");
            let config = kith_protocol::config::Config { proxy_url: Some(proxy.into()), ..Default::default() };
            let error = write_config(home, &config).unwrap_err().to_string();
            assert!(!error.contains("secret") && !error.contains(proxy), "{error}");
        }
        std::fs::write(home.join("config.toml"), "proxy_url = 'http://user:secret@localhost'\ninvalid = [\n").unwrap();
        let error = load_config(home).unwrap_err().to_string();
        assert!(!error.contains("secret"), "{error}");
        let error = write_config(home, &Default::default()).unwrap_err().to_string();
        assert!(!error.contains("secret"), "{error}");
        for proxy in ["", "http://localhost:8080", "socks5h://localhost:1080"] {
            std::fs::write(home.join("config.toml"), format!("proxy_url = '{proxy}'\n")).unwrap();
            assert_eq!(load_config(home).unwrap().proxy_url.as_deref(), Some(proxy));
        }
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
        let db_dir = db.parent().unwrap();
        assert!(err.contains(&format!("请删除数据库文件夹 `{}` 后重新启动", db_dir.display())), "{err}");
        assert!(err.contains(&format!("Delete the database folder `{}` and restart", db_dir.display())), "{err}");
        assert!(err.contains("预发布版本之间不迁移数据"), "{err}");
        assert!(err.contains("Pre-release versions do not migrate data"), "{err}");
        assert!(err.contains(&db.display().to_string()), "{err}");

        // A fresh home and a current database both start normally.
        let fresh = tempfile::tempdir().unwrap();
        drop(open_and_reconcile_store(fresh.path()).unwrap());
        drop(open_and_reconcile_store(fresh.path()).unwrap());
    }
}
