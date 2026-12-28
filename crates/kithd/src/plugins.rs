//! Process plugin runtime (stdio JSON-RPC 2.0), directory watcher, atomic snapshot swapping, and
//! crash recovery supervisor for `kithd` (K-068, K-084).
//!
//! Process plugins live under `<home>/plugins/<id>/plugin.toml` and speak line-delimited JSON-RPC
//! 2.0 over stdin/stdout (schema in [`kith_plugin_api::rpc`]).

mod mcp_bridge;
pub mod mcp_config;
mod mcp_http;
mod mcp_sse;
mod prefs;
mod process;
mod watcher;

pub use mcp_bridge::{MCP_HTTP_BRIDGE_ARG, run_mcp_http_bridge};
pub use prefs::{MemoryPluginPrefs, PluginPrefs, PluginPrefsView, effective};
pub use process::{DEFAULT_DRAIN_TIMEOUT, DEFAULT_RPC_TIMEOUT, ProcessPlugin};

use async_trait::async_trait;
use kith_plugin_api::hooks::Hook;
use kith_plugin_api::host::{PluginHost, PluginLifecycleEvent, PluginState, RestartPolicy};
use kith_plugin_api::manifest::{PluginManifest, PluginRuntime};
use kith_plugin_api::{Contributions, HostApi, Plugin, PluginContext, PluginError};
use kith_protocol::ids::{PluginId, ProjectId, SessionId};
use kith_tools::Tool;
use process::{CrashNotice, CrashSink};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, UNIX_EPOCH};
use tokio::sync::{Mutex as AsyncMutex, Notify, broadcast, mpsc};
use tokio_util::sync::CancellationToken;

/// Filename inside `<plugins_dir>/<id>/` describing one installed plugin.
pub const PLUGIN_MANIFEST_FILE: &str = "plugin.toml";

/// Default debounce delay for coalescing rapid filesystem events in `<home>/plugins/`.
pub const DEFAULT_WATCH_DEBOUNCE: Duration = Duration::from_millis(150);

const EVENT_BROADCAST_CAPACITY: usize = 128;

/// Runtime tuning knobs for [`PluginManager`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginManagerConfig {
    pub restart_policy: RestartPolicy,
    pub drain_timeout: Duration,
    pub watch_debounce: Duration,
    pub rpc_timeout: Duration,
    pub watch_dir: bool,
}

impl Default for PluginManagerConfig {
    fn default() -> Self {
        Self {
            restart_policy: RestartPolicy::default(),
            drain_timeout: DEFAULT_DRAIN_TIMEOUT,
            watch_debounce: DEFAULT_WATCH_DEBOUNCE,
            rpc_timeout: DEFAULT_RPC_TIMEOUT,
            watch_dir: true,
        }
    }
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Serializable status summary for one plugin managed by [`PluginManager`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginSummary {
    pub id: PluginId,
    pub name: String,
    pub version: String,
    pub runtime: String,
    pub state: PluginState,
    pub description: String,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub restart_count: u32,
    /// Sandbox status line for the last child spawn (K-180): `[sandbox] off`,
    /// `[sandbox] on (…, …)`, or `[sandbox] unavailable (…)`; absent before the first spawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<String>,
}

/// A plugin's toggle layers and the resulting effective state for one project
/// (`GET /v1/plugins?project=`, K-158).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginToggleState {
    #[serde(flatten)]
    pub summary: PluginSummary,
    /// False for `builtin.memory`, which follows `kith memory on/off`.
    pub toggleable: bool,
    pub global: Option<bool>,
    pub project: Option<bool>,
    pub effective: bool,
}

fn runtime_kind_label(runtime: &PluginRuntime) -> &'static str {
    match runtime {
        PluginRuntime::Builtin => "builtin",
        PluginRuntime::Process { .. } => "process",
        PluginRuntime::McpStdio { .. } => "mcp_stdio",
        PluginRuntime::McpHttp { .. } => "mcp_http",
        PluginRuntime::Wasm { .. } => "wasm",
    }
}

/// Minimal in-memory [`HostApi`] for plugins managed by [`PluginManager`].
struct LocalHostApi {
    kv: RwLock<HashMap<String, Vec<u8>>>,
}

impl LocalHostApi {
    fn new() -> Self {
        Self { kv: RwLock::new(HashMap::new()) }
    }
}

#[async_trait]
impl HostApi for LocalHostApi {
    async fn kv_get(&self, key: &str) -> Result<Option<Vec<u8>>, PluginError> {
        Ok(self.kv.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(key).cloned())
    }

    async fn kv_put(&self, key: &str, value: Vec<u8>) -> Result<(), PluginError> {
        self.kv.write().unwrap_or_else(std::sync::PoisonError::into_inner).insert(key.to_owned(), value);
        Ok(())
    }

    async fn spawn_session(&self, _prompt: String) -> Result<SessionId, PluginError> {
        Err(PluginError::CapabilityDenied("spawn_session not enabled for this plugin".into()))
    }
}

/// Reference-counted lease tracking active turn snapshots using a specific plugin instance.
pub(super) struct LeaseCounter {
    active: AtomicUsize,
    zero: Notify,
}

impl LeaseCounter {
    fn new() -> Self {
        Self { active: AtomicUsize::new(0), zero: Notify::new() }
    }

    fn count(&self) -> usize {
        self.active.load(Ordering::Acquire)
    }

    async fn wait_zero(&self) {
        loop {
            let notified = self.zero.notified();
            if self.active.load(Ordering::Acquire) == 0 {
                return;
            }
            notified.await;
        }
    }
}

struct InstanceLease {
    counter: Arc<LeaseCounter>,
}

impl InstanceLease {
    fn acquire(counter: Arc<LeaseCounter>) -> Self {
        counter.active.fetch_add(1, Ordering::AcqRel);
        Self { counter }
    }
}

impl Clone for InstanceLease {
    fn clone(&self) -> Self {
        Self::acquire(Arc::clone(&self.counter))
    }
}

impl Drop for InstanceLease {
    fn drop(&mut self) {
        if self.counter.active.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.counter.zero.notify_waiters();
        }
    }
}

/// One active plugin's contributions, kept apart so a turn can lease only the plugins effective
/// for its session (K-158).
#[derive(Clone)]
pub struct PluginSlice {
    pub manifest: PluginManifest,
    pub tools: Vec<Arc<dyn Tool>>,
    pub hooks: Vec<Arc<dyn Hook>>,
    /// Prompt section (`initialize` result, else manifest `prompt`), capped; empty when none.
    pub prompt: String,
    /// Optional `<plugin>/skills` directory, discovered on each turn while the plugin is active.
    pub skill_dir: Option<PathBuf>,
}

/// Upper bound for one plugin's prompt section.
pub const MAX_PLUGIN_PROMPT_BYTES: usize = 16 * 1024;

fn plugin_prompt(manifest: &PluginManifest, contrib: &Contributions) -> String {
    let raw = contrib.prompt.as_deref().unwrap_or(manifest.prompt.as_str()).trim();
    if raw.len() <= MAX_PLUGIN_PROMPT_BYTES {
        return raw.to_owned();
    }
    let mut end = MAX_PLUGIN_PROMPT_BYTES;
    while !raw.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n[plugin prompt truncated]", &raw[..end])
}

struct SnapshotSlot {
    slice: PluginSlice,
    counter: Option<Arc<LeaseCounter>>,
    /// Present for per-project stdio MCP instances; `None` for shared plugins and HTTP MCP.
    cwd: Option<PathBuf>,
}

#[derive(Default)]
struct SnapshotTemplate {
    generation: u64,
    slots: Vec<SnapshotSlot>,
}

/// Immutable snapshot of active plugin tools and hooks captured at turn start.
///
/// Holding this snapshot keeps any replaced or disabled plugin instances alive until the turn
/// finishes (or the drain timeout elapses). Only the plugins included in the snapshot are leased.
#[derive(Clone, Default)]
pub struct ActivePluginSnapshot {
    pub generation: u64,
    pub tools: Vec<Arc<dyn Tool>>,
    pub hooks: Vec<Arc<dyn Hook>>,
    pub plugins: Vec<PluginSlice>,
    _leases: Vec<InstanceLease>,
}

/// Whether a plugin is toggled through plugin preferences. Builtin memory uses `kith memory`.
fn is_toggleable(id: &PluginId) -> bool {
    id.as_str() != kith_protocol::plugins::MEMORY
}

fn not_toggleable(id: &PluginId) -> PluginError {
    PluginError::Other(format!("plugin `{id}` follows `kith memory on/off`"))
}

pub(super) struct StdioInstance {
    pub(super) plugin: Arc<dyn Plugin>,
    pub(super) state: PluginState,
    pub(super) contributions: Option<Arc<Contributions>>,
    pub(super) last_error: Option<String>,
    pub(super) instance_id: u64,
    pub(super) lease_counter: Option<Arc<LeaseCounter>>,
    pub(super) activated_at: Option<Instant>,
    pub(super) consecutive_restarts: u32,
    pub(super) restart_cancel: Option<CancellationToken>,
    pub(super) op_gen: u64,
}

impl StdioInstance {
    pub(super) fn cancel_pending_restart(&mut self) {
        if let Some(cancel) = self.restart_cancel.take() {
            cancel.cancel();
        }
    }

    fn sandbox_status(&self) -> Option<String> {
        self.plugin.sandbox_status()
    }
}

fn normalize_cwd(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

struct ManagedPlugin {
    manifest: PluginManifest,
    plugin: Arc<dyn Plugin>,
    plugin_dir: Option<PathBuf>,
    subdir_name: Option<String>,
    state: PluginState,
    contributions: Option<Arc<Contributions>>,
    last_error: Option<String>,
    instance_id: u64,
    lease_counter: Option<Arc<LeaseCounter>>,
    last_fingerprint: Option<[u8; 32]>,
    activated_at: Option<Instant>,
    consecutive_restarts: u32,
    restart_cancel: Option<CancellationToken>,
    /// Monotonic counter incremented on state-changing operations to reject stale async commits.
    op_gen: u64,
    /// Per-workspace child processes for `McpStdio` servers, keyed by normalized cwd.
    pub(super) stdio_instances: BTreeMap<PathBuf, StdioInstance>,
}

impl ManagedPlugin {
    fn cancel_pending_restart(&mut self) {
        if let Some(cancel) = self.restart_cancel.take() {
            cancel.cancel();
        }
    }

    /// Sandbox status of the current child process, if a process plugin reported one.
    fn sandbox_status(&self) -> Option<String> {
        self.plugin.sandbox_status()
    }
}

struct DrainTarget {
    plugin: Arc<dyn Plugin>,
    lease: Option<Arc<LeaseCounter>>,
}

enum RestartStep {
    Recovered { generation: u64 },
    Cancelled,
    RetryableError(String),
}

pub(crate) struct PluginManagerInner {
    plugins_dir: Option<PathBuf>,
    config: PluginManagerConfig,
    entries: AsyncMutex<BTreeMap<PluginId, ManagedPlugin>>,
    project_ops: AsyncMutex<()>,
    snapshot: RwLock<SnapshotTemplate>,
    generation: AtomicU64,
    next_instance_id: AtomicU64,
    host_api: Arc<dyn HostApi>,
    crash_tx: CrashSink,
    crash_rx: Mutex<Option<mpsc::UnboundedReceiver<CrashNotice>>>,
    watcher_started: AtomicBool,
    events: broadcast::Sender<PluginLifecycleEvent>,
    shutdown: CancellationToken,
    prefs: RwLock<Arc<dyn PluginPrefs>>,
    /// OS sandbox and project roots for plugin and MCP child processes (K-180), read as one
    /// consistent snapshot. Off in bare test managers.
    sandbox_policy: RwLock<PluginSandboxPolicy>,
}

/// Consistent snapshot of the plugin-child sandbox policy (K-180).
#[derive(Debug, Clone)]
pub(crate) struct PluginSandboxPolicy {
    pub runtime: kith_sandbox::SandboxRuntime,
    /// Project roots every plugin process may write inside; refreshed with `runtime`.
    pub project_roots: Vec<PathBuf>,
}

impl Default for PluginSandboxPolicy {
    fn default() -> Self {
        Self { runtime: kith_sandbox::SandboxRuntime::off(), project_roots: Vec::new() }
    }
}

/// Runtime plugin host owned by `kithd` (`PluginHost` + directory watching + atomic snapshots +
/// crash recovery).
pub struct PluginManager {
    inner: Arc<PluginManagerInner>,
}

impl Drop for PluginManager {
    fn drop(&mut self) {
        self.inner.shutdown.cancel();
    }
}

impl PluginManager {
    pub fn new(plugins_dir: Option<PathBuf>) -> Self {
        Self::with_config(plugins_dir, PluginManagerConfig::default())
    }

    pub fn with_config(plugins_dir: Option<PathBuf>, config: PluginManagerConfig) -> Self {
        let (crash_tx, crash_rx) = mpsc::unbounded_channel();
        let (events, _) = broadcast::channel(EVENT_BROADCAST_CAPACITY);
        let inner = Arc::new(PluginManagerInner {
            plugins_dir,
            config,
            entries: AsyncMutex::new(BTreeMap::new()),
            project_ops: AsyncMutex::new(()),
            snapshot: RwLock::new(SnapshotTemplate::default()),
            generation: AtomicU64::new(0),
            next_instance_id: AtomicU64::new(1),
            host_api: Arc::new(LocalHostApi::new()),
            crash_tx,
            crash_rx: Mutex::new(Some(crash_rx)),
            watcher_started: AtomicBool::new(false),
            events,
            shutdown: CancellationToken::new(),
            prefs: RwLock::new(Arc::new(MemoryPluginPrefs::default())),
            sandbox_policy: RwLock::new(PluginSandboxPolicy::default()),
        });
        inner.ensure_supervisor_started();
        Self { inner }
    }

    /// Subscribe to real-time plugin lifecycle events (discover, reload, crash, restart, failed).
    pub fn subscribe_events(&self) -> broadcast::Receiver<PluginLifecycleEvent> {
        self.inner.events.subscribe()
    }

    /// Start watching `plugins_dir` for new, edited, or removed plugins (idempotent).
    pub fn start_watching(&self) -> Result<(), PluginError> {
        self.inner.ensure_supervisor_started();
        if !self.inner.config.watch_dir {
            return Ok(());
        }
        let Some(dir) = self.inner.plugins_dir.clone() else {
            return Ok(());
        };
        if tokio::runtime::Handle::try_current().is_err() {
            return Ok(());
        }
        if self.inner.watcher_started.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        if let Err(err) = watcher::spawn_directory_watcher(
            dir,
            self.inner.config.watch_debounce,
            self.inner.shutdown.clone(),
            Arc::downgrade(&self.inner),
        ) {
            self.inner.watcher_started.store(false, Ordering::Release);
            return Err(PluginError::Other(format!("failed to watch plugins directory: {err}")));
        }
        Ok(())
    }

    /// Stop background watchers/supervisors and deactivate all running plugins cleanly.
    pub async fn shutdown(&self) {
        self.inner.shutdown.cancel();
        let to_deactivate: Vec<Arc<dyn Plugin>> = {
            let mut guard = self.inner.entries.lock().await;
            let mut list = Vec::new();
            for entry in guard.values_mut() {
                entry.cancel_pending_restart();
                for (_, mut inst) in std::mem::take(&mut entry.stdio_instances) {
                    inst.cancel_pending_restart();
                    if inst.state == PluginState::Active {
                        list.push(inst.plugin);
                    }
                }
                if entry.state == PluginState::Active {
                    entry.state = PluginState::Disabled;
                    entry.contributions = None;
                    entry.lease_counter = None;
                    list.push(Arc::clone(&entry.plugin));
                }
            }
            self.inner.rebuild_snapshot(&guard);
            list
        };
        for plugin in to_deactivate {
            let _ = plugin.deactivate().await;
        }
    }

    /// Register a first-party builtin plugin as already active (e.g. `builtin.memory`).
    pub fn register_builtin_active(&self, manifest: PluginManifest, plugin: Arc<dyn Plugin>) {
        if let Ok(mut guard) = self.inner.entries.try_lock() {
            guard.insert(
                manifest.id.clone(),
                ManagedPlugin {
                    manifest,
                    plugin,
                    plugin_dir: None,
                    subdir_name: None,
                    state: PluginState::Active,
                    contributions: None,
                    last_error: None,
                    instance_id: self.inner.alloc_instance_id(),
                    lease_counter: None,
                    last_fingerprint: None,
                    activated_at: Some(Instant::now()),
                    consecutive_restarts: 0,
                    restart_cancel: None,
                    op_gen: 1,
                    stdio_instances: BTreeMap::new(),
                },
            );
        }
    }

    /// Scan `plugins_dir` synchronously (used at startup) and install any new `plugin.toml` manifests.
    pub fn discover_sync(&self) {
        let Some(dir) = &self.inner.plugins_dir else {
            return;
        };
        let discovered = scan_plugin_dir(dir, &self.inner.config);
        if let Ok(mut guard) = self.inner.entries.try_lock() {
            for (plugin, pdir, subdir, fingerprint) in discovered {
                let plugin = plugin.with_sandbox_policy(self.inner.sandbox_policy(), None);
                let manifest = plugin.manifest().clone();
                guard.entry(manifest.id.clone()).or_insert_with(|| ManagedPlugin {
                    manifest,
                    plugin: Arc::new(plugin),
                    plugin_dir: Some(pdir),
                    subdir_name: Some(subdir),
                    state: PluginState::Installed,
                    contributions: None,
                    last_error: None,
                    instance_id: 0,
                    lease_counter: None,
                    last_fingerprint: fingerprint,
                    activated_at: None,
                    consecutive_restarts: 0,
                    restart_cancel: None,
                    op_gen: 0,
                    stdio_instances: BTreeMap::new(),
                });
            }
            if let Some(home) = mcp_config::home(dir) {
                match mcp_config::read(home) {
                    Ok(servers) => self.inner.insert_servers(&mut guard, home, servers),
                    Err(err) => tracing::warn!(error = %err, "invalid MCP configuration"),
                }
            }
        }
    }

    /// Scan `plugins_dir` asynchronously and register newly dropped plugin directories as `Installed`.
    pub async fn refresh_from_dir(&self) {
        self.inner.refresh_from_dir().await;
    }

    /// Return an atomic snapshot of every active shared plugin (and default-workspace stdio MCP
    /// instances) with turn-lifetime leases.
    pub fn active_snapshot(&self) -> ActivePluginSnapshot {
        let default_cwd = self.inner.default_stdio_cwd();
        self.snapshot_filtered(|_| true, default_cwd.as_deref())
    }

    /// Return a snapshot of the active plugins in `ids` only, scoping stdio MCP instances to `cwd`
    /// (or the default workspace when `cwd` is `None`).
    pub fn snapshot_for(&self, ids: &BTreeSet<PluginId>, cwd: Option<&Path>) -> ActivePluginSnapshot {
        let target_cwd = cwd.map(normalize_cwd).or_else(|| self.inner.default_stdio_cwd());
        self.snapshot_filtered(|id| ids.contains(id), target_cwd.as_deref())
    }

    fn snapshot_filtered(&self, keep: impl Fn(&PluginId) -> bool, target_cwd: Option<&Path>) -> ActivePluginSnapshot {
        let tmpl = self.inner.snapshot.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut snap = ActivePluginSnapshot { generation: tmpl.generation, ..ActivePluginSnapshot::default() };
        for slot in tmpl.slots.iter().filter(|slot| {
            keep(&slot.slice.manifest.id)
                && match (&slot.cwd, target_cwd) {
                    (None, _) => true,
                    (Some(slot_cwd), Some(want)) => slot_cwd == want,
                    (Some(_), None) => false,
                }
        }) {
            snap.tools.extend(slot.slice.tools.iter().cloned());
            snap.hooks.extend(slot.slice.hooks.iter().cloned());
            snap.plugins.push(slot.slice.clone());
            if let Some(counter) = &slot.counter {
                snap._leases.push(InstanceLease::acquire(Arc::clone(counter)));
            }
        }
        snap
    }

    /// Replace the preference store (the daemon attaches SQLite; the default keeps them in memory).
    pub fn set_prefs(&self, prefs: Arc<dyn PluginPrefs>) {
        *self.inner.prefs.write().unwrap_or_else(std::sync::PoisonError::into_inner) = prefs;
    }

    fn prefs(&self) -> Arc<dyn PluginPrefs> {
        Arc::clone(&self.inner.prefs.read().unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Overrides that apply in `project` (global rows plus that project's rows).
    pub async fn prefs_view(&self, project: Option<&ProjectId>) -> Result<PluginPrefsView, PluginError> {
        self.prefs().view(project).await
    }

    /// Record every discovered plugin in the preference registry (keeps existing overrides).
    pub async fn sync_registry(&self) {
        let manifests: Vec<PluginManifest> = {
            let guard = self.inner.entries.lock().await;
            guard.values().filter(|e| is_toggleable(&e.manifest.id)).map(|e| e.manifest.clone()).collect()
        };
        let prefs = self.prefs();
        for manifest in manifests {
            if let Err(err) = prefs.register(&manifest).await {
                tracing::warn!(plugin = %manifest.id, error = %err, "failed to register plugin");
            }
        }
    }

    /// Plugins effective for a session in `project`:
    /// - Global MCP servers (`<KITH_HOME>/mcp.json`) default to enabled (`project ?? global ?? true`).
    /// - Regular plugins default to disabled (`project ?? global ?? false`).
    pub async fn effective_ids(&self, project: Option<&ProjectId>) -> BTreeSet<PluginId> {
        let view = match self.prefs_view(project).await {
            Ok(view) => view,
            Err(err) => {
                tracing::warn!(error = %err, "failed to read plugin preferences; using defaults");
                PluginPrefsView::default()
            }
        };
        let guard = self.inner.entries.lock().await;
        guard
            .values()
            .filter(|e| {
                is_toggleable(&e.manifest.id)
                    && view.effective_with_default(&e.manifest.id, mcp_config::is_mcp(&e.manifest))
            })
            .map(|e| e.manifest.id.clone())
            .collect()
    }

    /// Set the OS sandbox policy and the project roots plugin child processes may write.
    /// Already-running child processes keep the policy they started with until restarted.
    pub fn set_sandbox(&self, sandbox: kith_sandbox::SandboxRuntime, project_roots: Vec<PathBuf>) {
        *self.inner.sandbox_policy.write().unwrap_or_else(std::sync::PoisonError::into_inner) =
            PluginSandboxPolicy { runtime: sandbox, project_roots };
    }

    /// Start `id` if it is not running yet (on-demand start at turn begin). Does not touch
    /// preferences. For `McpStdio` servers, starts a dedicated instance for `cwd` (or the
    /// default workspace `<KITH_HOME>/workspace` when `cwd` is `None`).
    pub async fn ensure_active_for(&self, id: &PluginId, cwd: Option<&Path>) -> Result<(), PluginError> {
        let _operation = self.inner.project_ops.lock().await;
        let is_stdio = {
            let guard = self.inner.entries.lock().await;
            let entry = guard.get(id).ok_or_else(|| PluginError::Other(format!("plugin `{id}` not found")))?;
            if mcp_config::is_mcp_stdio(&entry.manifest) {
                true
            } else if entry.state == PluginState::Active {
                return Ok(());
            } else {
                false
            }
        };
        if is_stdio {
            let target_cwd = self.inner.resolve_stdio_cwd(cwd)?;
            {
                let guard = self.inner.entries.lock().await;
                if guard
                    .get(id)
                    .and_then(|e| e.stdio_instances.get(&target_cwd))
                    .is_some_and(|inst| inst.state == PluginState::Active)
                {
                    return Ok(());
                }
            }
            self.inner.enable_stdio_internal(id, &target_cwd, false).await
        } else {
            self.inner.enable_internal(id).await
        }
    }

    /// Start `id` using the default workspace when it is a stdio MCP server.
    pub async fn ensure_active(&self, id: &PluginId) -> Result<(), PluginError> {
        self.ensure_active_for(id, None).await
    }

    /// Stop and drain any stdio MCP instance running for `cwd` (optionally limited to one plugin).
    pub async fn stop_stdio_for_cwd(&self, cwd: &Path, only_plugin: Option<&PluginId>) {
        let target = normalize_cwd(cwd);
        let drain: Vec<DrainTarget> = {
            let mut guard = self.inner.entries.lock().await;
            let mut list = Vec::new();
            for (id, entry) in guard.iter_mut() {
                if only_plugin.is_some_and(|want| want != id) {
                    continue;
                }
                if let Some(mut inst) = entry.stdio_instances.remove(&target) {
                    inst.cancel_pending_restart();
                    list.push(DrainTarget { plugin: inst.plugin, lease: inst.lease_counter });
                }
            }
            if !list.is_empty() {
                self.inner.rebuild_snapshot(&guard);
            }
            list
        };
        for DrainTarget { plugin, lease } in drain {
            self.inner.drain_and_deactivate(plugin, lease).await;
        }
    }

    /// Toggle layers and effective state of every plugin for `project`.
    pub async fn toggle_states(
        &self,
        project: Option<&ProjectId>,
        project_root: Option<&Path>,
    ) -> Result<Vec<PluginToggleState>, PluginError> {
        self.inner.refresh_from_dir().await;
        self.sync_registry().await;
        let view = self.prefs_view(project).await?;
        let guard = self.inner.entries.lock().await;
        Ok(guard
            .values()
            .map(|entry| {
                let summary = summarize_entry(entry, project_root);
                let is_mcp = mcp_config::is_mcp(&entry.manifest);
                let toggleable = is_toggleable(&summary.id);
                PluginToggleState {
                    toggleable,
                    global: view.global.get(&summary.id).copied(),
                    project: view.project.get(&summary.id).copied(),
                    effective: if toggleable {
                        view.effective_with_default(&summary.id, is_mcp)
                    } else {
                        summary.state == PluginState::Active
                    },
                    summary,
                }
            })
            .collect())
    }

    /// Set (`Some`) or clear (`None`) the global override without starting anything (the next
    /// turn that needs the plugin starts it). Turning it off also stops a running instance.
    pub async fn set_global(&self, id: &PluginId, enabled: Option<bool>) -> Result<(), PluginError> {
        if !is_toggleable(id) {
            return Err(not_toggleable(id));
        }
        if self.summary(id).await.is_none() {
            return Err(PluginError::Other(format!("plugin `{id}` not found")));
        }
        self.prefs().set_global(id, enabled).await?;
        if enabled == Some(false) {
            self.inner.disable_internal(id).await?;
        }
        Ok(())
    }

    /// Clear the global override so the plugin falls back to the default (off). A running
    /// instance keeps running until disabled or idle; turns only see it while it is effective.
    pub async fn reset_global(&self, id: &PluginId) -> Result<(), PluginError> {
        self.set_global(id, None).await
    }

    /// Set (`Some`) or clear (`None`) a project override. The process is started on demand by
    /// the next turn that needs it and is left running for other projects.
    pub async fn set_project_override(
        &self,
        project: &ProjectId,
        id: &PluginId,
        enabled: Option<bool>,
    ) -> Result<(), PluginError> {
        let _operation = self.inner.project_ops.lock().await;
        if !is_toggleable(id) {
            return Err(not_toggleable(id));
        }
        if self.summary(id).await.is_none() {
            return Err(PluginError::Other(format!("plugin `{id}` not found")));
        }
        self.prefs().set_project(project, id, enabled).await?;
        Ok(())
    }

    /// Return serializable summaries of all known plugins (refreshing directory discovery first).
    pub async fn list_summaries(&self) -> Vec<PluginSummary> {
        self.inner.refresh_from_dir().await;
        self.sync_registry().await;
        let guard = self.inner.entries.lock().await;
        guard.values().map(|e| summarize_entry(e, None)).collect()
    }

    /// Return the summary for one plugin id.
    pub async fn summary(&self, id: &PluginId) -> Option<PluginSummary> {
        let guard = self.inner.entries.lock().await;
        guard.get(id).map(|e| summarize_entry(e, None))
    }
}

impl PluginManagerInner {
    fn alloc_instance_id(&self) -> u64 {
        self.next_instance_id.fetch_add(1, Ordering::Relaxed)
    }

    fn emit_event(&self, event: PluginLifecycleEvent) {
        let _ = self.events.send(event);
    }

    fn ensure_supervisor_started(self: &Arc<Self>) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let rx = self.crash_rx.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        let Some(mut rx) = rx else {
            return;
        };
        let weak = Arc::downgrade(self);
        let shutdown = self.shutdown.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => break,
                    maybe_crash = rx.recv() => {
                        let Some(notice) = maybe_crash else {
                            break;
                        };
                        let Some(inner) = weak.upgrade() else {
                            break;
                        };
                        inner.handle_crash_notice(notice).await;
                    }
                }
            }
        });
    }

    fn default_stdio_cwd(&self) -> Option<PathBuf> {
        let dir = self.plugins_dir.as_deref()?;
        let home = mcp_config::home(dir).or_else(|| dir.parent())?;
        Some(normalize_cwd(&home.join("workspace")))
    }

    fn resolve_stdio_cwd(&self, cwd: Option<&Path>) -> Result<PathBuf, PluginError> {
        if let Some(cwd) = cwd {
            return Ok(normalize_cwd(cwd));
        }
        let Some(dir) = self.plugins_dir.as_deref() else {
            return Err(PluginError::Unavailable("no workspace directory available for stdio MCP server".into()));
        };
        let home = mcp_config::home(dir).or_else(|| dir.parent()).unwrap_or(dir);
        let workspace = home.join("workspace");
        std::fs::create_dir_all(&workspace)
            .map_err(|e| PluginError::Unavailable(format!("cannot create default workspace: {e}")))?;
        Ok(normalize_cwd(&workspace))
    }

    fn rebuild_snapshot(&self, entries: &BTreeMap<PluginId, ManagedPlugin>) -> u64 {
        let mut slots = Vec::new();
        for entry in entries.values() {
            if mcp_config::is_mcp_stdio(&entry.manifest) {
                for (cwd, inst) in &entry.stdio_instances {
                    if inst.state == PluginState::Active
                        && let Some(contrib) = &inst.contributions
                    {
                        slots.push(SnapshotSlot {
                            slice: PluginSlice {
                                manifest: entry.manifest.clone(),
                                tools: contrib.tools.clone(),
                                hooks: contrib.hooks.clone(),
                                prompt: plugin_prompt(&entry.manifest, contrib),
                                skill_dir: None,
                            },
                            counter: inst.lease_counter.clone(),
                            cwd: Some(cwd.clone()),
                        });
                    }
                }
            } else if entry.state == PluginState::Active
                && let Some(contrib) = &entry.contributions
            {
                slots.push(SnapshotSlot {
                    slice: PluginSlice {
                        manifest: entry.manifest.clone(),
                        tools: contrib.tools.clone(),
                        hooks: contrib.hooks.clone(),
                        prompt: plugin_prompt(&entry.manifest, contrib),
                        skill_dir: entry.plugin_dir.as_ref().map(|dir| dir.join("skills")).filter(|dir| dir.is_dir()),
                    },
                    counter: entry.lease_counter.clone(),
                    cwd: None,
                });
            }
        }
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        *self.snapshot.write().unwrap_or_else(std::sync::PoisonError::into_inner) =
            SnapshotTemplate { generation, slots };
        generation
    }

    fn build_process_plugin(
        &self,
        dir: &Path,
        instance_id: u64,
        current: &PluginManifest,
    ) -> Result<ProcessPlugin, PluginError> {
        let is_mcp = mcp_config::is_mcp(current);
        let mut plugin = if is_mcp {
            ProcessPlugin::new(current.clone(), dir)?
        } else {
            ProcessPlugin::from_manifest_file(&dir.join(PLUGIN_MANIFEST_FILE))?
        }
        .with_data_home(self.plugins_dir.as_ref().and_then(|path| path.parent()).map(Path::to_path_buf))
        .with_timeout(self.config.rpc_timeout)
        .with_drain_timeout(self.config.drain_timeout)
        .with_crash_monitoring(instance_id, self.crash_tx.clone());
        plugin = if is_mcp {
            // Global MCP servers never get write access to KITH_HOME.
            plugin.with_sandbox_policy(self.sandbox_policy(), None).with_cwd(dir.to_path_buf())
        } else {
            plugin.with_sandbox_policy(self.sandbox_policy(), None)
        };
        Ok(plugin)
    }

    /// Build a sandboxed per-project stdio MCP child process whose working directory and only
    /// writable project root is `cwd` (the project root, or `<KITH_HOME>/workspace`).
    fn build_stdio_mcp_plugin(
        &self,
        cwd: &Path,
        instance_id: u64,
        current: &PluginManifest,
    ) -> Result<ProcessPlugin, PluginError> {
        let policy = self.sandbox_policy();
        let scoped_policy = PluginSandboxPolicy { runtime: policy.runtime, project_roots: vec![cwd.to_path_buf()] };
        let plugin = ProcessPlugin::new(current.clone(), cwd)?
            .with_data_home(self.plugins_dir.as_ref().and_then(|path| path.parent()).map(Path::to_path_buf))
            .with_timeout(self.config.rpc_timeout)
            .with_drain_timeout(self.config.drain_timeout)
            .with_crash_monitoring(instance_id, self.crash_tx.clone())
            .with_sandbox_policy(scoped_policy, None)
            .with_cwd(cwd.to_path_buf());
        Ok(plugin)
    }

    fn build_process_candidate(
        &self,
        dir: &Path,
        instance_id: u64,
        current: &PluginManifest,
    ) -> Result<(Arc<dyn Plugin>, PluginManifest), PluginError> {
        let plugin = self.build_process_plugin(dir, instance_id, current)?;
        let manifest = plugin.manifest().clone();
        Ok((Arc::new(plugin), manifest))
    }

    pub(super) fn sandbox_policy(&self) -> PluginSandboxPolicy {
        self.sandbox_policy.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    async fn refresh_from_dir(self: &Arc<Self>) {
        let Some(dir) = self.plugins_dir.clone() else {
            return;
        };
        if let Some(home) = mcp_config::home(&dir) {
            self.refresh_servers(home).await;
        }
        let discovered = scan_plugin_dir(&dir, &self.config);
        let mut newly_discovered = Vec::new();
        {
            let mut guard = self.entries.lock().await;
            for (plugin, pdir, subdir, fingerprint) in discovered {
                let plugin = plugin.with_sandbox_policy(self.sandbox_policy(), None);
                let manifest = plugin.manifest().clone();
                let id = manifest.id.clone();
                if let std::collections::btree_map::Entry::Vacant(slot) = guard.entry(id.clone()) {
                    slot.insert(ManagedPlugin {
                        manifest,
                        plugin: Arc::new(plugin),
                        plugin_dir: Some(pdir),
                        subdir_name: Some(subdir),
                        state: PluginState::Installed,
                        contributions: None,
                        last_error: None,
                        instance_id: 0,
                        lease_counter: None,
                        last_fingerprint: fingerprint,
                        activated_at: None,
                        consecutive_restarts: 0,
                        restart_cancel: None,
                        op_gen: 0,
                        stdio_instances: BTreeMap::new(),
                    });
                    newly_discovered.push(id);
                }
            }
        }
        for id in newly_discovered {
            self.emit_event(PluginLifecycleEvent::Discovered { id });
        }
    }

    pub(crate) async fn reconcile_all_dirs(self: &Arc<Self>) {
        let Some(plugins_dir) = self.plugins_dir.clone() else {
            return;
        };
        let mut subdirs = std::collections::BTreeSet::new();
        if let Ok(read_dir) = std::fs::read_dir(&plugins_dir) {
            for entry in read_dir.flatten() {
                if entry.path().is_dir()
                    && let Some(name) = entry.file_name().to_str()
                {
                    subdirs.insert(name.to_owned());
                }
            }
        }
        {
            let guard = self.entries.lock().await;
            for entry in guard.values() {
                if let Some(sub) = &entry.subdir_name {
                    subdirs.insert(sub.clone());
                }
            }
        }
        for sub in subdirs {
            self.reconcile_subdir(&sub).await;
        }
    }

    pub(crate) async fn reconcile_subdir(self: &Arc<Self>, subdir: &str) {
        let Some(plugins_dir) = self.plugins_dir.clone() else {
            return;
        };
        let dir = plugins_dir.join(subdir);
        let manifest_path = dir.join(PLUGIN_MANIFEST_FILE);

        // Case 1: directory or plugin.toml removed from disk -> uninstall and drain old instance.
        if !manifest_path.is_file() {
            let removed = {
                let mut guard = self.entries.lock().await;
                let existing_id =
                    guard.iter().find(|(_, e)| e.subdir_name.as_deref() == Some(subdir)).map(|(id, _)| id.clone());
                if let Some(id) = existing_id {
                    if let Some(mut entry) = guard.remove(&id) {
                        entry.cancel_pending_restart();
                        self.rebuild_snapshot(&guard);
                        Some((id, entry.plugin, entry.lease_counter))
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            if let Some((id, old_plugin, old_lease)) = removed {
                tracing::info!(plugin = %id, subdir, "plugin removed on disk; unloading");
                self.emit_event(PluginLifecycleEvent::Uninstalled { id });
                self.drain_and_deactivate(old_plugin, old_lease).await;
            }
            return;
        }

        // Case 2: manifest exists -> parse and compare against tracked state.
        let fingerprint = compute_dir_fingerprint(&dir);
        let parsed = ProcessPlugin::from_manifest_file(&manifest_path);
        match parsed {
            Err(err) => {
                let active_id = {
                    let mut guard = self.entries.lock().await;
                    let existing = guard.values_mut().find(|e| e.subdir_name.as_deref() == Some(subdir));
                    if let Some(entry) = existing {
                        entry.last_error = Some(err.to_string());
                        Some(entry.manifest.id.clone())
                    } else {
                        None
                    }
                };
                if let Some(id) = active_id {
                    tracing::warn!(plugin = %id, error = %err, "ignoring invalid plugin.toml update; keeping previous state");
                    self.emit_event(PluginLifecycleEvent::ReloadFailed { id, error: err.to_string() });
                } else {
                    tracing::warn!(path = %manifest_path.display(), error = %err, "skipping invalid plugin manifest");
                }
            }
            Ok(parsed_plugin) => {
                let manifest = parsed_plugin.manifest().clone();
                let new_id = manifest.id.clone();

                enum Action {
                    None,
                    Discovered(PluginId),
                    Reload(PluginId),
                }

                let action = {
                    let mut guard = self.entries.lock().await;
                    if guard.get(&new_id).is_some_and(|entry| entry.subdir_name.is_none()) {
                        return;
                    }
                    let existing_id = guard
                        .iter()
                        .find(|(_, e)| e.subdir_name.as_deref() == Some(subdir))
                        .map(|(id, _)| id.clone())
                        .or_else(|| guard.contains_key(&new_id).then(|| new_id.clone()));

                    match existing_id {
                        None => {
                            let plugin = parsed_plugin
                                .with_timeout(self.config.rpc_timeout)
                                .with_drain_timeout(self.config.drain_timeout)
                                .with_sandbox_policy(self.sandbox_policy(), None);
                            guard.insert(
                                new_id.clone(),
                                ManagedPlugin {
                                    manifest,
                                    plugin: Arc::new(plugin),
                                    plugin_dir: Some(dir.clone()),
                                    subdir_name: Some(subdir.to_owned()),
                                    state: PluginState::Installed,
                                    contributions: None,
                                    last_error: None,
                                    instance_id: 0,
                                    lease_counter: None,
                                    last_fingerprint: fingerprint,
                                    activated_at: None,
                                    consecutive_restarts: 0,
                                    restart_cancel: None,
                                    op_gen: 0,
                                    stdio_instances: BTreeMap::new(),
                                },
                            );
                            Action::Discovered(new_id)
                        }
                        Some(id) => {
                            if let Some(entry) = guard.get_mut(&id) {
                                if entry.last_fingerprint == fingerprint {
                                    Action::None
                                } else {
                                    match entry.state {
                                        PluginState::Active | PluginState::Failed => Action::Reload(id),
                                        PluginState::Installed | PluginState::Disabled => {
                                            if id == new_id {
                                                entry.manifest = manifest;
                                                entry.plugin = Arc::new(
                                                    parsed_plugin
                                                        .with_timeout(self.config.rpc_timeout)
                                                        .with_drain_timeout(self.config.drain_timeout)
                                                        .with_sandbox_policy(self.sandbox_policy(), None),
                                                );
                                                entry.last_fingerprint = fingerprint;
                                                entry.last_error = None;
                                            } else {
                                                let prev_state = entry.state;
                                                guard.remove(&id);
                                                guard.insert(
                                                    new_id.clone(),
                                                    ManagedPlugin {
                                                        manifest,
                                                        plugin: Arc::new(
                                                            parsed_plugin
                                                                .with_timeout(self.config.rpc_timeout)
                                                                .with_drain_timeout(self.config.drain_timeout)
                                                                .with_sandbox_policy(self.sandbox_policy(), None),
                                                        ),
                                                        plugin_dir: Some(dir.clone()),
                                                        subdir_name: Some(subdir.to_owned()),
                                                        state: prev_state,
                                                        contributions: None,
                                                        last_error: None,
                                                        instance_id: 0,
                                                        lease_counter: None,
                                                        last_fingerprint: fingerprint,
                                                        activated_at: None,
                                                        consecutive_restarts: 0,
                                                        restart_cancel: None,
                                                        op_gen: 0,
                                                        stdio_instances: BTreeMap::new(),
                                                    },
                                                );
                                            }
                                            Action::None
                                        }
                                    }
                                }
                            } else {
                                Action::None
                            }
                        }
                    }
                };

                match action {
                    Action::None => {}
                    Action::Discovered(id) => {
                        tracing::info!(plugin = %id, subdir, "discovered new plugin in plugins directory");
                        self.emit_event(PluginLifecycleEvent::Discovered { id });
                    }
                    Action::Reload(id) => {
                        if let Err(err) = self.reload_internal(&id).await {
                            tracing::warn!(plugin = %id, error = %err, "auto-reload on directory change failed");
                        }
                    }
                }
            }
        }
    }

    async fn enable_stdio_internal(
        self: &Arc<Self>,
        id: &PluginId,
        cwd: &Path,
        force_restart: bool,
    ) -> Result<(), PluginError> {
        self.ensure_supervisor_started();
        self.refresh_from_dir().await;

        let target_cwd = normalize_cwd(cwd);
        let (candidate_plugin, candidate_manifest, candidate_instance_id, expected_op_gen) = {
            let mut guard = self.entries.lock().await;
            let entry = guard.get_mut(id).ok_or_else(|| PluginError::Other(format!("plugin `{id}` not found")))?;
            if !force_restart
                && entry.stdio_instances.get(&target_cwd).is_some_and(|inst| inst.state == PluginState::Active)
            {
                return Ok(());
            }
            if let Some(inst) = entry.stdio_instances.get_mut(&target_cwd) {
                inst.cancel_pending_restart();
                inst.consecutive_restarts = 0;
                inst.op_gen += 1;
            }
            let expected_op_gen = entry.stdio_instances.get(&target_cwd).map_or(1, |inst| inst.op_gen);
            let instance_id = self.alloc_instance_id();
            let plugin = self.build_stdio_mcp_plugin(&target_cwd, instance_id, &entry.manifest)?;
            let manifest = entry.manifest.clone();
            if !entry.stdio_instances.contains_key(&target_cwd) {
                entry.stdio_instances.insert(
                    target_cwd.clone(),
                    StdioInstance {
                        plugin: Arc::new(ProcessPlugin::new(manifest.clone(), &target_cwd)?),
                        state: PluginState::Installed,
                        contributions: None,
                        last_error: None,
                        instance_id: 0,
                        lease_counter: None,
                        activated_at: None,
                        consecutive_restarts: 0,
                        restart_cancel: None,
                        op_gen: expected_op_gen,
                    },
                );
            }
            (Arc::new(plugin) as Arc<dyn Plugin>, manifest, instance_id, expected_op_gen)
        };

        let ctx = PluginContext { host: Arc::clone(&self.host_api), granted: candidate_manifest.capabilities.clone() };
        match candidate_plugin.activate(ctx).await {
            Ok(contrib) => {
                let version = candidate_manifest.version.clone();
                let mut stale_candidate = None;
                let mut old_to_drain = None;
                let mut generation = 0;
                {
                    let mut guard = self.entries.lock().await;
                    if let Some(entry) = guard.get_mut(id)
                        && let Some(inst) = entry.stdio_instances.get_mut(&target_cwd)
                        && inst.op_gen == expected_op_gen
                    {
                        let old_lease = inst.lease_counter.replace(Arc::new(LeaseCounter::new()));
                        let old_plugin = if inst.state == PluginState::Active {
                            Some(std::mem::replace(&mut inst.plugin, candidate_plugin))
                        } else {
                            inst.plugin = candidate_plugin;
                            None
                        };
                        inst.contributions = Some(Arc::new(contrib));
                        inst.state = PluginState::Active;
                        inst.last_error = None;
                        inst.instance_id = candidate_instance_id;
                        inst.activated_at = Some(Instant::now());
                        inst.consecutive_restarts = 0;
                        generation = self.rebuild_snapshot(&guard);
                        if let Some(old) = old_plugin {
                            old_to_drain = Some(DrainTarget { plugin: old, lease: old_lease });
                        }
                    } else {
                        stale_candidate = Some(candidate_plugin);
                    }
                }
                if let Some(stale) = stale_candidate {
                    let _ = stale.deactivate().await;
                    return Ok(());
                }
                if let Some(DrainTarget { plugin: old, lease }) = old_to_drain {
                    self.drain_and_deactivate(old, lease).await;
                }
                self.emit_event(PluginLifecycleEvent::Activated { id: id.clone(), version, generation });
                Ok(())
            }
            Err(err) => {
                let mut guard = self.entries.lock().await;
                if let Some(entry) = guard.get_mut(id)
                    && let Some(inst) = entry.stdio_instances.get_mut(&target_cwd)
                    && inst.op_gen == expected_op_gen
                {
                    inst.state = PluginState::Failed;
                    inst.last_error = Some(err.to_string());
                }
                Err(err)
            }
        }
    }

    async fn enable_internal(self: &Arc<Self>, id: &PluginId) -> Result<(), PluginError> {
        self.ensure_supervisor_started();
        self.refresh_from_dir().await;

        let (candidate_plugin, candidate_manifest, candidate_instance_id, fingerprint, expected_op_gen) = {
            let mut guard = self.entries.lock().await;
            let entry = guard.get_mut(id).ok_or_else(|| PluginError::Other(format!("plugin `{id}` not found")))?;
            if entry.state == PluginState::Active {
                return Ok(());
            }
            entry.cancel_pending_restart();
            entry.consecutive_restarts = 0;
            entry.op_gen += 1;
            let expected_op_gen = entry.op_gen;
            let instance_id = self.alloc_instance_id();

            if let Some(dir) = &entry.plugin_dir {
                let (plugin, manifest) = self.build_process_candidate(dir, instance_id, &entry.manifest)?;
                if manifest.id != *id {
                    return Err(PluginError::Manifest(format!("manifest id changed from `{id}` to `{}`", manifest.id)));
                }
                let fp = entry.subdir_name.as_ref().and_then(|_| compute_dir_fingerprint(dir));
                (plugin, manifest, instance_id, fp, expected_op_gen)
            } else {
                (
                    Arc::clone(&entry.plugin),
                    entry.manifest.clone(),
                    instance_id,
                    entry.last_fingerprint,
                    expected_op_gen,
                )
            }
        };

        let ctx = PluginContext { host: Arc::clone(&self.host_api), granted: candidate_manifest.capabilities.clone() };
        let res = candidate_plugin.activate(ctx).await;

        match res {
            Ok(contrib) => {
                let version = candidate_manifest.version.clone();
                let mut stale_candidate = None;
                let mut generation = 0;
                {
                    let mut guard = self.entries.lock().await;
                    if let Some(entry) = guard.get_mut(id)
                        && entry.op_gen == expected_op_gen
                    {
                        entry.plugin = candidate_plugin;
                        entry.manifest = candidate_manifest;
                        entry.contributions = Some(Arc::new(contrib));
                        entry.state = PluginState::Active;
                        entry.last_error = None;
                        entry.instance_id = candidate_instance_id;
                        entry.lease_counter = Some(Arc::new(LeaseCounter::new()));
                        entry.last_fingerprint = fingerprint;
                        entry.activated_at = Some(Instant::now());
                        entry.consecutive_restarts = 0;
                        generation = self.rebuild_snapshot(&guard);
                    } else {
                        stale_candidate = Some(candidate_plugin);
                    }
                }
                if let Some(stale) = stale_candidate {
                    let _ = stale.deactivate().await;
                    return Ok(());
                }
                self.emit_event(PluginLifecycleEvent::Activated { id: id.clone(), version, generation });
                Ok(())
            }
            Err(err) => {
                let mut guard = self.entries.lock().await;
                if let Some(entry) = guard.get_mut(id)
                    && entry.op_gen == expected_op_gen
                {
                    entry.state = PluginState::Failed;
                    entry.last_error = Some(err.to_string());
                }
                Err(err)
            }
        }
    }

    async fn disable_internal(&self, id: &PluginId) -> Result<(), PluginError> {
        let drain: Vec<DrainTarget> = {
            let mut guard = self.entries.lock().await;
            let entry = guard.get_mut(id).ok_or_else(|| PluginError::Other(format!("plugin `{id}` not found")))?;
            entry.cancel_pending_restart();
            entry.consecutive_restarts = 0;
            entry.op_gen += 1;
            entry.contributions = None;
            entry.state = PluginState::Disabled;
            entry.last_error = None;
            let mut list = Vec::new();
            for (_, mut inst) in std::mem::take(&mut entry.stdio_instances) {
                inst.cancel_pending_restart();
                list.push(DrainTarget { plugin: inst.plugin, lease: inst.lease_counter });
            }
            if !mcp_config::is_mcp_stdio(&entry.manifest) {
                let lease = entry.lease_counter.take();
                list.push(DrainTarget { plugin: Arc::clone(&entry.plugin), lease });
            }
            self.rebuild_snapshot(&guard);
            list
        };
        self.emit_event(PluginLifecycleEvent::Disabled { id: id.clone() });
        for DrainTarget { plugin, lease } in drain {
            self.drain_and_deactivate(plugin, lease).await;
        }
        Ok(())
    }

    async fn reload_internal(self: &Arc<Self>, id: &PluginId) -> Result<(), PluginError> {
        self.ensure_supervisor_started();
        self.refresh_from_dir().await;

        let stdio_cwds: Option<Vec<PathBuf>> = {
            let guard = self.entries.lock().await;
            let entry = guard.get(id).ok_or_else(|| PluginError::Other(format!("plugin `{id}` not found")))?;
            if mcp_config::is_mcp_stdio(&entry.manifest) {
                Some(entry.stdio_instances.keys().cloned().collect())
            } else {
                None
            }
        };
        if let Some(cwds) = stdio_cwds {
            let targets = if cwds.is_empty() { vec![self.resolve_stdio_cwd(None)?] } else { cwds };
            for cwd in targets {
                self.enable_stdio_internal(id, &cwd, true).await?;
            }
            return Ok(());
        }

        let (candidate_plugin, candidate_manifest, candidate_instance_id, fingerprint, expected_op_gen) = {
            let mut guard = self.entries.lock().await;
            let entry = guard.get_mut(id).ok_or_else(|| PluginError::Other(format!("plugin `{id}` not found")))?;
            entry.cancel_pending_restart();
            entry.op_gen += 1;
            let expected_op_gen = entry.op_gen;
            let instance_id = self.alloc_instance_id();

            if let Some(dir) = &entry.plugin_dir {
                let (plugin, manifest) = match self.build_process_candidate(dir, instance_id, &entry.manifest) {
                    Ok(pair) => pair,
                    Err(err) => {
                        entry.last_error = Some(err.to_string());
                        let err_msg = err.to_string();
                        drop(guard);
                        self.emit_event(PluginLifecycleEvent::ReloadFailed { id: id.clone(), error: err_msg });
                        return Err(err);
                    }
                };
                if manifest.id != *id {
                    let err = PluginError::Manifest(format!(
                        "manifest id changed from `{id}` to `{}` during reload",
                        manifest.id
                    ));
                    entry.last_error = Some(err.to_string());
                    let err_msg = err.to_string();
                    drop(guard);
                    self.emit_event(PluginLifecycleEvent::ReloadFailed { id: id.clone(), error: err_msg });
                    return Err(err);
                }
                let fp = entry.subdir_name.as_ref().and_then(|_| compute_dir_fingerprint(dir));
                (plugin, manifest, instance_id, fp, expected_op_gen)
            } else {
                (
                    Arc::clone(&entry.plugin),
                    entry.manifest.clone(),
                    instance_id,
                    entry.last_fingerprint,
                    expected_op_gen,
                )
            }
        };

        let ctx = PluginContext { host: Arc::clone(&self.host_api), granted: candidate_manifest.capabilities.clone() };
        match candidate_plugin.activate(ctx).await {
            Ok(contrib) => {
                let version = candidate_manifest.version.clone();
                let mut old_to_drain: Option<DrainTarget> = None;
                let mut stale_candidate = None;
                let mut generation = 0;

                {
                    let mut guard = self.entries.lock().await;
                    if let Some(entry) = guard.get_mut(id)
                        && entry.op_gen == expected_op_gen
                    {
                        let old_lease = entry.lease_counter.replace(Arc::new(LeaseCounter::new()));
                        let old_plugin = if Arc::ptr_eq(&entry.plugin, &candidate_plugin) {
                            None
                        } else {
                            Some(std::mem::replace(&mut entry.plugin, candidate_plugin))
                        };
                        entry.manifest = candidate_manifest;
                        entry.contributions = Some(Arc::new(contrib));
                        entry.state = PluginState::Active;
                        entry.last_error = None;
                        entry.instance_id = candidate_instance_id;
                        entry.last_fingerprint = fingerprint;
                        entry.activated_at = Some(Instant::now());
                        entry.consecutive_restarts = 0;
                        generation = self.rebuild_snapshot(&guard);
                        if let Some(old) = old_plugin {
                            old_to_drain = Some(DrainTarget { plugin: old, lease: old_lease });
                        }
                    } else {
                        stale_candidate = Some(candidate_plugin);
                    }
                }

                if let Some(stale) = stale_candidate {
                    let _ = stale.deactivate().await;
                    return Ok(());
                }
                self.emit_event(PluginLifecycleEvent::Reloaded { id: id.clone(), version, generation });
                if let Some(DrainTarget { plugin: old_plugin, lease: old_lease }) = old_to_drain {
                    self.drain_and_deactivate(old_plugin, old_lease).await;
                }
                Ok(())
            }
            Err(err) => {
                let err_msg = err.to_string();
                {
                    let mut guard = self.entries.lock().await;
                    if let Some(entry) = guard.get_mut(id)
                        && entry.op_gen == expected_op_gen
                    {
                        // Keep previously active contributions intact on reload failure.
                        if entry.state != PluginState::Active {
                            entry.state = PluginState::Failed;
                        }
                        entry.last_error = Some(err_msg.clone());
                    }
                }
                self.emit_event(PluginLifecycleEvent::ReloadFailed { id: id.clone(), error: err_msg });
                Err(err)
            }
        }
    }

    async fn uninstall_internal(&self, id: &PluginId) -> Result<(), PluginError> {
        let drain: Vec<DrainTarget> = {
            let mut guard = self.entries.lock().await;
            let mut entry = guard.remove(id).ok_or_else(|| PluginError::Other(format!("plugin `{id}` not found")))?;
            entry.cancel_pending_restart();
            let mut list = Vec::new();
            for (_, mut inst) in entry.stdio_instances {
                inst.cancel_pending_restart();
                list.push(DrainTarget { plugin: inst.plugin, lease: inst.lease_counter });
            }
            if !mcp_config::is_mcp_stdio(&entry.manifest) {
                list.push(DrainTarget { plugin: entry.plugin, lease: entry.lease_counter.take() });
            }
            self.rebuild_snapshot(&guard);
            list
        };
        self.emit_event(PluginLifecycleEvent::Uninstalled { id: id.clone() });
        for DrainTarget { plugin, lease } in drain {
            self.drain_and_deactivate(plugin, lease).await;
        }
        Ok(())
    }

    /// Deactivate a replaced or disabled plugin once all active turn snapshots holding its lease
    /// have finished (or `drain_timeout` expires).
    async fn drain_and_deactivate(&self, plugin: Arc<dyn Plugin>, lease: Option<Arc<LeaseCounter>>) {
        let Some(counter) = lease else {
            let _ = plugin.deactivate().await;
            return;
        };
        if counter.count() == 0 {
            let _ = plugin.deactivate().await;
            return;
        }
        let timeout = self.config.drain_timeout;
        let plugin_id = plugin.manifest().id.clone();
        tokio::spawn(async move {
            if tokio::time::timeout(timeout, counter.wait_zero()).await.is_err() {
                tracing::warn!(
                    plugin = %plugin_id,
                    remaining_leases = counter.count(),
                    "plugin snapshot drain timed out; forcing deactivate"
                );
            }
            let _ = plugin.deactivate().await;
        });
    }

    async fn handle_crash_notice(self: &Arc<Self>, notice: CrashNotice) {
        let policy = self.config.restart_policy.clone();
        // Check if the crash belongs to a per-project stdio MCP instance.
        let stdio_crash_cwd: Option<PathBuf> = {
            let mut guard = self.entries.lock().await;
            let Some(entry) = guard.get_mut(&notice.plugin_id) else {
                return;
            };
            if mcp_config::is_mcp_stdio(&entry.manifest) {
                let matched = entry
                    .stdio_instances
                    .iter_mut()
                    .find(|(_, inst)| {
                        inst.instance_id == notice.instance_id
                            && inst.state == PluginState::Active
                            && inst.restart_cancel.is_none()
                    })
                    .map(|(cwd, inst)| {
                        inst.state = PluginState::Failed;
                        inst.contributions = None;
                        inst.lease_counter = None;
                        inst.last_error = Some(notice.reason.clone());
                        cwd.clone()
                    });
                if matched.is_some() {
                    self.rebuild_snapshot(&guard);
                }
                matched
            } else {
                None
            }
        };
        if let Some(_cwd) = stdio_crash_cwd {
            tracing::warn!(plugin = %notice.plugin_id, error = %notice.reason, "stdio MCP instance crashed; will restart on next turn");
            self.emit_event(PluginLifecycleEvent::Failed { id: notice.plugin_id, error: notice.reason });
            return;
        }

        let (start_attempt, restart_cancel, exhausted_err) = {
            let mut guard = self.entries.lock().await;
            let Some(entry) = guard.get_mut(&notice.plugin_id) else {
                return;
            };
            // Ignore stale crash events from already-replaced, disabled, or recovering instances.
            if entry.instance_id != notice.instance_id
                || entry.state != PluginState::Active
                || entry.restart_cancel.is_some()
            {
                return;
            }

            if entry.activated_at.is_some_and(|at| at.elapsed() >= policy.stable_reset_after) {
                entry.consecutive_restarts = 0;
            }

            entry.state = PluginState::Failed;
            entry.contributions = None;
            entry.lease_counter = None;

            let result = if policy.max_restarts == 0 || entry.consecutive_restarts >= policy.max_restarts {
                let err = if policy.max_restarts == 0 {
                    notice.reason.clone()
                } else {
                    format!(
                        "plugin crashed repeatedly (exceeded max restarts {}): {}",
                        policy.max_restarts, notice.reason
                    )
                };
                entry.last_error = Some(err.clone());
                (0, None, Some(err))
            } else {
                let next_attempt = entry.consecutive_restarts + 1;
                entry.last_error = Some(notice.reason.clone());
                let cancel = self.shutdown.child_token();
                entry.restart_cancel = Some(cancel.clone());
                (next_attempt, Some(cancel), None)
            };
            self.rebuild_snapshot(&guard);
            result
        };

        if let Some(error) = exhausted_err {
            tracing::error!(plugin = %notice.plugin_id, %error, "process plugin entered failed state");
            self.emit_event(PluginLifecycleEvent::Failed { id: notice.plugin_id, error });
            return;
        }

        let Some(restart_cancel) = restart_cancel else {
            return;
        };

        let first_delay = policy.delay_for_attempt(start_attempt);
        self.emit_event(PluginLifecycleEvent::Crashed {
            id: notice.plugin_id.clone(),
            attempt: start_attempt,
            max_attempts: policy.max_restarts,
            next_retry_ms: u64::try_from(first_delay.as_millis()).unwrap_or(u64::MAX),
            error: notice.reason.clone(),
        });

        let weak = Arc::downgrade(self);
        let id = notice.plugin_id;
        let initial_reason = notice.reason;
        tokio::spawn(async move {
            let mut attempt = start_attempt;
            let mut last_err = initial_reason;
            loop {
                let delay = policy.delay_for_attempt(attempt);
                tracing::warn!(
                    plugin = %id,
                    attempt,
                    max_restarts = policy.max_restarts,
                    delay_ms = u64::try_from(delay.as_millis()).unwrap_or(u64::MAX),
                    error = %last_err,
                    "scheduling process plugin auto-restart"
                );
                tokio::select! {
                    () = restart_cancel.cancelled() => return,
                    () = tokio::time::sleep(delay) => {}
                }
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                match inner.try_restart_once(&id, attempt, &restart_cancel).await {
                    RestartStep::Recovered { generation } => {
                        tracing::info!(plugin = %id, attempt, generation, "process plugin auto-restarted");
                        inner.emit_event(PluginLifecycleEvent::Restarted { id: id.clone(), attempt, generation });
                        return;
                    }
                    RestartStep::Cancelled => return,
                    RestartStep::RetryableError(err) => {
                        last_err = err;
                        if attempt >= policy.max_restarts {
                            inner.mark_restart_exhausted(&id, &restart_cancel, &last_err).await;
                            return;
                        }
                        attempt += 1;
                        let next_delay = policy.delay_for_attempt(attempt);
                        inner.emit_event(PluginLifecycleEvent::Crashed {
                            id: id.clone(),
                            attempt,
                            max_attempts: policy.max_restarts,
                            next_retry_ms: u64::try_from(next_delay.as_millis()).unwrap_or(u64::MAX),
                            error: last_err.clone(),
                        });
                    }
                }
            }
        });
    }

    async fn try_restart_once(
        self: &Arc<Self>,
        id: &PluginId,
        attempt: u32,
        restart_cancel: &CancellationToken,
    ) -> RestartStep {
        let (candidate_plugin, candidate_manifest, candidate_instance_id, fingerprint) = {
            let guard = self.entries.lock().await;
            if restart_cancel.is_cancelled() {
                return RestartStep::Cancelled;
            }
            let Some(entry) = guard.get(id) else {
                return RestartStep::Cancelled;
            };
            if entry.state != PluginState::Failed {
                return RestartStep::Cancelled;
            }
            let instance_id = self.alloc_instance_id();
            if let Some(dir) = &entry.plugin_dir {
                match self.build_process_candidate(dir, instance_id, &entry.manifest) {
                    Ok((plugin, manifest)) => {
                        if manifest.id != *id {
                            return RestartStep::RetryableError(format!(
                                "manifest id changed from `{id}` to `{}` during restart",
                                manifest.id
                            ));
                        }
                        let fp = entry.subdir_name.as_ref().and_then(|_| compute_dir_fingerprint(dir));
                        (plugin, manifest, instance_id, fp)
                    }
                    Err(err) => return RestartStep::RetryableError(err.to_string()),
                }
            } else {
                (Arc::clone(&entry.plugin), entry.manifest.clone(), instance_id, entry.last_fingerprint)
            }
        };

        let ctx = PluginContext { host: Arc::clone(&self.host_api), granted: candidate_manifest.capabilities.clone() };
        let res = tokio::select! {
            () = restart_cancel.cancelled() => {
                return RestartStep::Cancelled;
            }
            res = candidate_plugin.activate(ctx) => res,
        };

        match res {
            Ok(contrib) => {
                let mut stale_candidate = None;
                let mut generation = 0;
                {
                    let mut guard = self.entries.lock().await;
                    if restart_cancel.is_cancelled() {
                        stale_candidate = Some(candidate_plugin);
                    } else if let Some(entry) = guard.get_mut(id)
                        && entry.state == PluginState::Failed
                    {
                        entry.plugin = candidate_plugin;
                        entry.manifest = candidate_manifest;
                        entry.contributions = Some(Arc::new(contrib));
                        entry.state = PluginState::Active;
                        entry.last_error = None;
                        entry.instance_id = candidate_instance_id;
                        entry.lease_counter = Some(Arc::new(LeaseCounter::new()));
                        entry.last_fingerprint = fingerprint;
                        entry.activated_at = Some(Instant::now());
                        entry.consecutive_restarts = attempt;
                        entry.restart_cancel = None;
                        generation = self.rebuild_snapshot(&guard);
                    } else {
                        stale_candidate = Some(candidate_plugin);
                    }
                }
                if let Some(stale) = stale_candidate {
                    let _ = stale.deactivate().await;
                    return RestartStep::Cancelled;
                }
                RestartStep::Recovered { generation }
            }
            Err(err) => {
                let mut guard = self.entries.lock().await;
                if let Some(entry) = guard.get_mut(id)
                    && !restart_cancel.is_cancelled()
                    && entry.state == PluginState::Failed
                {
                    entry.consecutive_restarts = attempt;
                    entry.last_error = Some(err.to_string());
                }
                RestartStep::RetryableError(err.to_string())
            }
        }
    }

    async fn mark_restart_exhausted(&self, id: &PluginId, restart_cancel: &CancellationToken, last_err: &str) {
        let max_restarts = self.config.restart_policy.max_restarts;
        let final_err = format!("plugin failed after {max_restarts} restart attempts: {last_err}");
        let should_emit = {
            let mut guard = self.entries.lock().await;
            if restart_cancel.is_cancelled() {
                false
            } else if let Some(entry) = guard.get_mut(id)
                && entry.state == PluginState::Failed
            {
                entry.restart_cancel = None;
                entry.consecutive_restarts = max_restarts;
                entry.last_error = Some(final_err.clone());
                true
            } else {
                false
            }
        };
        if should_emit {
            tracing::error!(plugin = %id, error = %final_err, "process plugin restart budget exhausted");
            self.emit_event(PluginLifecycleEvent::Failed { id: id.clone(), error: final_err });
        }
    }
}

fn summarize_entry(entry: &ManagedPlugin, project_root: Option<&Path>) -> PluginSummary {
    if mcp_config::is_mcp_stdio(&entry.manifest) {
        let scoped = project_root.and_then(|root| entry.stdio_instances.get(&normalize_cwd(root)));
        let any_active = entry.stdio_instances.values().find(|inst| inst.state == PluginState::Active);
        let any_failed = entry.stdio_instances.values().find(|inst| inst.state == PluginState::Failed);
        let tools = scoped
            .or(any_active)
            .and_then(|inst| inst.contributions.as_ref())
            .map(|c| c.tools.iter().map(|t| t.spec().name).collect())
            .unwrap_or_default();
        let state = scoped
            .map(|inst| inst.state)
            .or_else(|| any_active.map(|inst| inst.state))
            .or_else(|| any_failed.map(|inst| inst.state))
            .unwrap_or(entry.state);
        let error = scoped
            .and_then(|inst| inst.last_error.clone())
            .or_else(|| any_failed.and_then(|inst| inst.last_error.clone()))
            .or_else(|| entry.last_error.clone());
        let restart_count = scoped.map_or(0, |inst| inst.consecutive_restarts);
        let sandbox = scoped
            .and_then(StdioInstance::sandbox_status)
            .or_else(|| any_active.and_then(StdioInstance::sandbox_status));
        return PluginSummary {
            id: entry.manifest.id.clone(),
            name: entry.manifest.name.clone(),
            version: entry.manifest.version.clone(),
            runtime: runtime_kind_label(&entry.manifest.runtime).into(),
            state,
            description: entry.manifest.description.clone(),
            tools,
            error,
            restart_count,
            sandbox,
        };
    }
    let tools =
        entry.contributions.as_ref().map(|c| c.tools.iter().map(|t| t.spec().name).collect()).unwrap_or_default();
    PluginSummary {
        id: entry.manifest.id.clone(),
        name: entry.manifest.name.clone(),
        version: entry.manifest.version.clone(),
        runtime: runtime_kind_label(&entry.manifest.runtime).into(),
        state: entry.state,
        description: entry.manifest.description.clone(),
        tools,
        error: entry.last_error.clone(),
        restart_count: entry.consecutive_restarts,
        sandbox: entry.sandbox_status(),
    }
}

fn scan_plugin_dir(
    plugins_dir: &Path,
    config: &PluginManagerConfig,
) -> Vec<(ProcessPlugin, PathBuf, String, Option<[u8; 32]>)> {
    let Ok(read_dir) = std::fs::read_dir(plugins_dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in read_dir.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Some(subdir) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let manifest_path = dir.join(PLUGIN_MANIFEST_FILE);
        if !manifest_path.is_file() {
            continue;
        }
        match ProcessPlugin::from_manifest_file(&manifest_path) {
            Ok(plugin) => {
                let fp = compute_dir_fingerprint(&dir);
                let plugin = plugin.with_timeout(config.rpc_timeout).with_drain_timeout(config.drain_timeout);
                out.push((plugin, dir, subdir, fp));
            }
            Err(err) => {
                tracing::warn!(path = %manifest_path.display(), error = %err, "skipping invalid plugin manifest");
            }
        }
    }
    out
}

/// Compute a fast content + metadata fingerprint of a plugin directory so the filesystem watcher
/// ignores spurious or duplicate OS events while catching both manifest edits and binary updates.
fn compute_dir_fingerprint(dir: &Path) -> Option<[u8; 32]> {
    let manifest_bytes = std::fs::read(dir.join(PLUGIN_MANIFEST_FILE)).ok()?;
    let mut hasher = Sha256::new();
    hasher.update(b"manifest:");
    hasher.update(manifest_bytes.len().to_le_bytes());
    hasher.update(&manifest_bytes);

    let mut files = Vec::new();
    collect_dir_entries(dir, dir, 0, &mut files);
    files.sort_by(|a, b| a.0.cmp(&b.0));
    for (rel, len, mtime_nanos) in files {
        hasher.update(b"|file:");
        hasher.update(rel.as_bytes());
        hasher.update(len.to_le_bytes());
        hasher.update(mtime_nanos.to_le_bytes());
    }
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    Some(out)
}

fn collect_dir_entries(root: &Path, current: &Path, depth: usize, out: &mut Vec<(String, u64, u128)>) {
    if depth > 3 {
        return;
    }
    let Ok(read_dir) = std::fs::read_dir(current) else {
        return;
    };
    for entry in read_dir.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if name.to_str().is_some_and(|s| s.starts_with('.')) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            collect_dir_entries(root, &path, depth + 1, out);
        } else if meta.is_file() {
            let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            let mtime =
                meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
            out.push((rel, meta.len(), mtime));
        }
    }
}

#[async_trait]
impl PluginHost for PluginManager {
    async fn install(&self, plugin: Arc<dyn Plugin>) -> Result<(), PluginError> {
        let manifest = plugin.manifest().clone();
        manifest.validate()?;
        let mut guard = self.inner.entries.lock().await;
        guard.insert(
            manifest.id.clone(),
            ManagedPlugin {
                manifest,
                plugin,
                plugin_dir: None,
                subdir_name: None,
                state: PluginState::Installed,
                contributions: None,
                last_error: None,
                instance_id: 0,
                lease_counter: None,
                last_fingerprint: None,
                activated_at: None,
                consecutive_restarts: 0,
                restart_cancel: None,
                op_gen: 0,
                stdio_instances: BTreeMap::new(),
            },
        );
        Ok(())
    }

    /// Turn the plugin on globally (persisted override) and start it now.
    async fn enable(&self, id: &PluginId) -> Result<(), PluginError> {
        if !is_toggleable(id) {
            return Err(not_toggleable(id));
        }
        if self.summary(id).await.is_none() {
            self.inner.refresh_from_dir().await;
        }
        if self.summary(id).await.is_none() {
            return Err(PluginError::Other(format!("plugin `{id}` not found")));
        }
        self.prefs().set_global(id, Some(true)).await?;
        self.ensure_active_for(id, None).await
    }

    /// Turn the plugin off globally (persisted override) and stop it.
    async fn disable(&self, id: &PluginId) -> Result<(), PluginError> {
        if !is_toggleable(id) {
            return Err(not_toggleable(id));
        }
        if self.summary(id).await.is_none() {
            return Err(PluginError::Other(format!("plugin `{id}` not found")));
        }
        self.prefs().set_global(id, Some(false)).await?;
        self.inner.disable_internal(id).await
    }

    async fn reload(&self, id: &PluginId) -> Result<(), PluginError> {
        self.inner.reload_internal(id).await
    }

    async fn uninstall(&self, id: &PluginId) -> Result<(), PluginError> {
        self.inner.uninstall_internal(id).await
    }

    async fn list(&self) -> Vec<(PluginManifest, PluginState)> {
        self.inner.refresh_from_dir().await;
        let guard = self.inner.entries.lock().await;
        guard.values().map(|e| (e.manifest.clone(), e.state)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(prompt: &str) -> PluginManifest {
        serde_json::from_value(serde_json::json!({
            "id": "acme", "name": "Acme", "version": "0.1.0", "api_version": 1,
            "runtime": {"kind": "builtin"}, "capabilities": [], "description": "", "prompt": prompt
        }))
        .unwrap()
    }

    #[test]
    fn initialize_prompt_overrides_manifest_and_long_prompts_are_capped() {
        let none = Contributions::default();
        assert_eq!(plugin_prompt(&manifest("  from manifest \n"), &none), "from manifest");
        let init = Contributions { prompt: Some("from initialize".into()), ..Contributions::default() };
        assert_eq!(plugin_prompt(&manifest("from manifest"), &init), "from initialize");
        assert_eq!(plugin_prompt(&manifest(""), &none), "");

        let long = "界".repeat(MAX_PLUGIN_PROMPT_BYTES);
        let capped = plugin_prompt(&manifest(&long), &none);
        assert!(capped.ends_with("[plugin prompt truncated]"));
        assert!(capped.len() <= MAX_PLUGIN_PROMPT_BYTES + 32);
    }

    #[test]
    fn build_process_plugin_preserves_global_mcp_non_writable_sandbox() {
        let home = tempfile::tempdir().unwrap();
        let manager = PluginManager::new(Some(home.path().join("plugins")));
        let mcp_manifest: PluginManifest = serde_json::from_value(serde_json::json!({
            "id": "global-mcp",
            "name": "Global MCP",
            "version": "1.0.0",
            "api_version": 1,
            "capabilities": [],
            "description": "",
            "runtime": { "kind": "mcp_stdio", "command": "echo" }
        }))
        .unwrap();

        let global = manager.inner.build_process_plugin(home.path(), 1, &mcp_manifest).unwrap();
        let global_sb = global.plugin_sandbox(false);
        assert_eq!(global_sb.plugin_dir, None);
        assert_eq!(global_sb.cwd_override, Some(home.path().to_path_buf()));

        let project_dir = home.path().join("proj-kith");
        let project = manager.inner.build_stdio_mcp_plugin(&project_dir, 2, &mcp_manifest).unwrap();
        let project_sb = project.plugin_sandbox(false);
        assert_eq!(project_sb.plugin_dir, None);
        assert_eq!(project_sb.project_roots, vec![project_dir.clone()]);
        assert_eq!(project_sb.cwd_override, Some(project_dir));

        let plugin_dir = home.path().join("plugins").join("ordinary");
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
            plugin_dir.join(PLUGIN_MANIFEST_FILE),
            "id = 'ordinary'\nname = 'Ordinary'\nversion = '1.0.0'\napi_version = 1\ncapabilities = []\ndescription = ''\n[runtime]\nkind = 'process'\ncommand = 'echo'\nargs = []\n",
        )
        .unwrap();
        let ordinary_manifest =
            ProcessPlugin::from_manifest_file(&plugin_dir.join(PLUGIN_MANIFEST_FILE)).unwrap().manifest().clone();
        let ordinary = manager.inner.build_process_plugin(&plugin_dir, 3, &ordinary_manifest).unwrap();
        let ordinary_sb = ordinary.plugin_sandbox(false);
        assert_eq!(ordinary_sb.plugin_dir, Some(plugin_dir));
        assert_eq!(ordinary_sb.cwd_override, None);
    }
}
