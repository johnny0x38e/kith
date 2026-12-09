//! Process plugin runtime (stdio JSON-RPC 2.0) and `PluginManager` host for `kithd` (K-068).
//!
//! Process plugins live under `<home>/plugins/<id>/plugin.toml` and speak line-delimited JSON-RPC
//! 2.0 over stdin/stdout (schema in [`kith_plugin_api::rpc`]).

use async_trait::async_trait;
use kith_plugin_api::hooks::{Hook, HookDecision, HookEvent};
use kith_plugin_api::host::{PluginHost, PluginState};
use kith_plugin_api::manifest::{Capability, PLUGIN_API_VERSION, PluginManifest, PluginRuntime};
use kith_plugin_api::rpc::{
    HookDecisionWire, HookEventPayload, InitializeParams, InitializeResult, JsonRpcRequest, JsonRpcResponse,
    METHOD_INITIALIZE, METHOD_SHUTDOWN, METHOD_TOOLS_CALL, METHOD_TOOLS_LIST, ProcessToolSpec, ToolsCallParams,
    ToolsCallResult, ToolsListResult, hook_event_name,
};
use kith_plugin_api::{Contributions, HostApi, Plugin, PluginContext, PluginError};
use kith_protocol::ids::{PluginId, SessionId};
use kith_tools::{ActionAssessment, Tool, ToolContext, ToolError, ToolOutput, ToolSpec};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex as AsyncMutex;

/// Filename inside `<plugins_dir>/<id>/` describing one installed plugin.
pub const PLUGIN_MANIFEST_FILE: &str = "plugin.toml";

/// Default timeout for a single plugin JSON-RPC call (`initialize`, `tools.list`, `tools.call`, `hook.*`).
pub const DEFAULT_RPC_TIMEOUT: Duration = Duration::from_secs(30);

const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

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
}

fn runtime_kind_label(runtime: &PluginRuntime) -> &'static str {
    match runtime {
        PluginRuntime::Builtin => "builtin",
        PluginRuntime::Process { .. } => "process",
        PluginRuntime::Wasm { .. } => "wasm",
    }
}

struct RpcChannel {
    child: Child,
    stdin: ChildStdin,
    stdout: Lines<BufReader<ChildStdout>>,
    next_id: u64,
}

impl RpcChannel {
    async fn call(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value, PluginError> {
        self.next_id += 1;
        let id = self.next_id;
        let req = JsonRpcRequest::new(id, method, params);
        let mut line = serde_json::to_string(&req).map_err(|e| PluginError::Other(e.to_string()))?;
        line.push('\n');

        let fut = async {
            self.stdin
                .write_all(line.as_bytes())
                .await
                .map_err(|e| PluginError::Unavailable(format!("write stdin failed: {e}")))?;
            self.stdin.flush().await.map_err(|e| PluginError::Unavailable(format!("flush stdin failed: {e}")))?;

            let Some(resp_line) = self
                .stdout
                .next_line()
                .await
                .map_err(|e| PluginError::Unavailable(format!("read stdout failed: {e}")))?
            else {
                return Err(PluginError::Unavailable("plugin closed stdout unexpectedly".into()));
            };

            let resp: JsonRpcResponse = serde_json::from_str(&resp_line)
                .map_err(|e| PluginError::Unavailable(format!("invalid JSON-RPC response: {e}")))?;
            if resp.id != id {
                return Err(PluginError::Unavailable(format!(
                    "mismatched JSON-RPC response id (expected {id}, got {})",
                    resp.id
                )));
            }
            if let Some(err) = resp.error {
                return Err(PluginError::Other(format!("plugin RPC error ({}): {}", err.code, err.message)));
            }
            Ok(resp.result.unwrap_or(Value::Null))
        };

        tokio::time::timeout(timeout, fut)
            .await
            .map_err(|_| PluginError::Unavailable(format!("plugin RPC `{method}` timed out")))?
    }

    async fn shutdown(mut self) {
        let _ = self.call(METHOD_SHUTDOWN, json!({}), SHUTDOWN_TIMEOUT).await;
        drop(self.stdin);
        let _ = tokio::time::timeout(SHUTDOWN_TIMEOUT, self.child.wait()).await;
        let _ = self.child.kill().await;
    }
}

struct ProcessTransport {
    plugin_id: PluginId,
    channel: AsyncMutex<Option<RpcChannel>>,
    rpc_timeout: Duration,
}

impl ProcessTransport {
    fn new(plugin_id: PluginId, channel: RpcChannel, rpc_timeout: Duration) -> Self {
        Self { plugin_id, channel: AsyncMutex::new(Some(channel)), rpc_timeout }
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value, PluginError> {
        let mut guard = self.channel.lock().await;
        let Some(chan) = guard.as_mut() else {
            return Err(PluginError::Unavailable(format!("plugin `{}` is stopped", self.plugin_id)));
        };
        let res = chan.call(method, params, self.rpc_timeout).await;
        if matches!(res, Err(PluginError::Unavailable(_))) {
            // Drop and kill the broken child process so callers immediately see Unavailable.
            if let Some(mut dead) = guard.take() {
                let _ = dead.child.kill().await;
            }
        }
        res
    }

    async fn close(&self) {
        let taken = self.channel.lock().await.take();
        if let Some(chan) = taken {
            chan.shutdown().await;
        }
    }
}

fn resolve_command_path(command: &str, plugin_dir: &Path) -> PathBuf {
    let p = Path::new(command);
    if p.is_absolute() || (!command.contains('/') && !command.contains('\\')) {
        p.to_path_buf()
    } else {
        plugin_dir.join(p)
    }
}

fn namespaced_tool_name(plugin_id: &PluginId, raw_name: &str) -> String {
    let prefix = format!("{}.", plugin_id.as_str());
    if raw_name.starts_with(&prefix) { raw_name.to_owned() } else { format!("{prefix}{raw_name}") }
}

/// Child-process plugin speaking line-delimited JSON-RPC 2.0 over stdio.
pub struct ProcessPlugin {
    manifest: PluginManifest,
    plugin_dir: PathBuf,
    rpc_timeout: Duration,
    active: AsyncMutex<Option<Arc<ProcessTransport>>>,
}

impl ProcessPlugin {
    pub fn new(manifest: PluginManifest, plugin_dir: impl Into<PathBuf>) -> Result<Self, PluginError> {
        manifest.validate()?;
        if !matches!(manifest.runtime, PluginRuntime::Process { .. }) {
            return Err(PluginError::Manifest(format!("plugin `{}` is not a process runtime plugin", manifest.id)));
        }
        Ok(Self {
            manifest,
            plugin_dir: plugin_dir.into(),
            rpc_timeout: DEFAULT_RPC_TIMEOUT,
            active: AsyncMutex::new(None),
        })
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.rpc_timeout = timeout;
        self
    }

    pub fn from_manifest_file(path: &Path) -> Result<Self, PluginError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| PluginError::Manifest(format!("cannot read {}: {e}", path.display())))?;
        let manifest: PluginManifest = toml::from_str(&text)
            .map_err(|e| PluginError::Manifest(format!("invalid TOML in {}: {e}", path.display())))?;
        let dir = path.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
        Self::new(manifest, dir)
    }
}

#[async_trait]
impl Plugin for ProcessPlugin {
    fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }

    async fn activate(&self, ctx: PluginContext) -> Result<Contributions, PluginError> {
        let PluginRuntime::Process { command, args } = &self.manifest.runtime else {
            return Err(PluginError::Manifest("expected process runtime".into()));
        };
        let resolved_cmd = resolve_command_path(command, &self.plugin_dir);
        let mut child = Command::new(&resolved_cmd)
            .args(args)
            .current_dir(&self.plugin_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| PluginError::Unavailable(format!("failed to spawn `{}`: {e}", resolved_cmd.display())))?;

        let Some(stdin) = child.stdin.take() else {
            let _ = child.kill().await;
            return Err(PluginError::Unavailable("plugin child stdin unavailable".into()));
        };
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill().await;
            return Err(PluginError::Unavailable("plugin child stdout unavailable".into()));
        };

        let chan = RpcChannel { child, stdin, stdout: BufReader::new(stdout).lines(), next_id: 0 };
        let transport = Arc::new(ProcessTransport::new(self.manifest.id.clone(), chan, self.rpc_timeout));

        let init_params = serde_json::to_value(InitializeParams {
            api_version: PLUGIN_API_VERSION,
            plugin_id: self.manifest.id.as_str().into(),
            granted_capabilities: ctx.granted.clone(),
        })
        .map_err(|e| PluginError::Other(e.to_string()))?;

        let init_val = match transport.call(METHOD_INITIALIZE, init_params).await {
            Ok(v) => v,
            Err(err) => {
                transport.close().await;
                return Err(err);
            }
        };
        let init_res: InitializeResult = serde_json::from_value(init_val).unwrap_or_default();

        let mut tools: Vec<Arc<dyn Tool>> = Vec::new();
        if ctx.granted.contains(&Capability::ProvideTools) {
            let list_val = match transport.call(METHOD_TOOLS_LIST, json!({})).await {
                Ok(v) => v,
                Err(err) => {
                    transport.close().await;
                    return Err(err);
                }
            };
            let list: ToolsListResult = match serde_json::from_value(list_val) {
                Ok(l) => l,
                Err(e) => {
                    transport.close().await;
                    return Err(PluginError::Unavailable(format!("invalid tools.list result: {e}")));
                }
            };
            for spec in list.tools {
                let exposed_name = namespaced_tool_name(&self.manifest.id, &spec.name);
                tools.push(Arc::new(ProcessTool {
                    exposed_name,
                    raw_name: spec.name.clone(),
                    spec,
                    transport: Arc::clone(&transport),
                }));
            }
        }

        let mut hooks: Vec<Arc<dyn Hook>> = Vec::new();
        if ctx.granted.contains(&Capability::Hooks) && !init_res.hooks.is_empty() {
            hooks.push(Arc::new(ProcessHook {
                plugin_id: self.manifest.id.clone(),
                subscribed: init_res.hooks,
                transport: Arc::clone(&transport),
            }));
        }

        let prev = self.active.lock().await.replace(transport);
        if let Some(old) = prev {
            old.close().await;
        }

        Ok(Contributions { tools, hooks, memory: None })
    }

    async fn deactivate(&self) -> Result<(), PluginError> {
        let taken = self.active.lock().await.take();
        if let Some(transport) = taken {
            transport.close().await;
        }
        Ok(())
    }
}

struct ProcessTool {
    exposed_name: String,
    raw_name: String,
    spec: ProcessToolSpec,
    transport: Arc<ProcessTransport>,
}

#[async_trait]
impl Tool for ProcessTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.exposed_name.clone(),
            description: self.spec.description.clone(),
            input_schema: self.spec.input_schema.clone(),
            read_only: self.spec.read_only,
        }
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let action = self.spec.action.clone().unwrap_or_else(|| self.exposed_name.clone());
        let resource = input
            .get("path")
            .or_else(|| input.get("url"))
            .or_else(|| input.get("resource"))
            .and_then(Value::as_str)
            .unwrap_or(&self.exposed_name)
            .to_owned();
        Ok(ActionAssessment {
            action,
            resource,
            risk: self.spec.effective_risk(),
            summary: format!("Run plugin tool `{}`", self.exposed_name),
        })
    }

    async fn call(&self, input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let params = serde_json::to_value(ToolsCallParams {
            name: self.raw_name.clone(),
            input,
            session_id: ctx.session_id.as_str().into(),
            cwd: ctx.cwd.to_string_lossy().into_owned(),
        })
        .map_err(|e| ToolError::InvalidInput(e.to_string()))?;

        let res = tokio::select! {
            () = ctx.cancel.cancelled() => return Err(ToolError::Cancelled),
            res = self.transport.call(METHOD_TOOLS_CALL, params) => res,
        };
        match res {
            Ok(val) => match serde_json::from_value::<ToolsCallResult>(val) {
                Ok(parsed) => Ok(ToolOutput { content: parsed.content, is_error: parsed.is_error }),
                Err(e) => Ok(ToolOutput::err(format!("invalid tools.call result: {e}"))),
            },
            Err(err) => Ok(ToolOutput::err(err.to_string())),
        }
    }
}

struct ProcessHook {
    plugin_id: PluginId,
    subscribed: Vec<String>,
    transport: Arc<ProcessTransport>,
}

#[async_trait]
impl Hook for ProcessHook {
    async fn on_event(&self, event: &HookEvent) -> HookDecision {
        let suffix = hook_event_name(event);
        if !self.subscribed.iter().any(|s| s == "*" || s == suffix) {
            return HookDecision::Continue;
        }
        let Ok(params) = serde_json::to_value(HookEventPayload::from(event)) else {
            return HookDecision::Continue;
        };
        let method = format!("hook.{suffix}");
        match self.transport.call(&method, params).await {
            Ok(val) => serde_json::from_value::<HookDecisionWire>(val)
                .map(HookDecision::from)
                .unwrap_or(HookDecision::Continue),
            Err(err) => {
                tracing::warn!(plugin = %self.plugin_id, method, error = %err, "process plugin hook failed");
                HookDecision::Continue
            }
        }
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

/// Immutable snapshot of active plugin tools and hooks captured at session creation time.
#[derive(Clone, Default)]
pub struct ActivePluginSnapshot {
    pub generation: u64,
    pub tools: Vec<Arc<dyn Tool>>,
    pub hooks: Vec<Arc<dyn Hook>>,
}

struct ManagedPlugin {
    manifest: PluginManifest,
    plugin: Arc<dyn Plugin>,
    plugin_dir: Option<PathBuf>,
    state: PluginState,
    contributions: Option<Arc<Contributions>>,
    last_error: Option<String>,
}

/// Runtime plugin host owned by `kithd` (`PluginHost` + directory discovery + atomic snapshots).
pub struct PluginManager {
    plugins_dir: Option<PathBuf>,
    entries: AsyncMutex<BTreeMap<PluginId, ManagedPlugin>>,
    snapshot: RwLock<ActivePluginSnapshot>,
    generation: AtomicU64,
    host_api: Arc<dyn HostApi>,
}

impl PluginManager {
    pub fn new(plugins_dir: Option<PathBuf>) -> Self {
        Self {
            plugins_dir,
            entries: AsyncMutex::new(BTreeMap::new()),
            snapshot: RwLock::new(ActivePluginSnapshot::default()),
            generation: AtomicU64::new(0),
            host_api: Arc::new(LocalHostApi::new()),
        }
    }

    /// Register a first-party builtin plugin as already active (e.g. `builtin.memory`).
    pub fn register_builtin_active(&self, manifest: PluginManifest, plugin: Arc<dyn Plugin>) {
        if let Ok(mut guard) = self.entries.try_lock() {
            guard.insert(
                manifest.id.clone(),
                ManagedPlugin {
                    manifest,
                    plugin,
                    plugin_dir: None,
                    state: PluginState::Active,
                    contributions: None,
                    last_error: None,
                },
            );
        }
    }

    /// Scan `plugins_dir` synchronously (used at startup) and install any new `plugin.toml` manifests.
    pub fn discover_sync(&self) {
        let Some(dir) = &self.plugins_dir else {
            return;
        };
        let discovered = scan_plugin_dir(dir);
        if let Ok(mut guard) = self.entries.try_lock() {
            for (plugin, pdir) in discovered {
                let manifest = plugin.manifest().clone();
                guard.entry(manifest.id.clone()).or_insert_with(|| ManagedPlugin {
                    manifest,
                    plugin: Arc::new(plugin),
                    plugin_dir: Some(pdir),
                    state: PluginState::Installed,
                    contributions: None,
                    last_error: None,
                });
            }
        }
    }

    /// Scan `plugins_dir` asynchronously and register newly dropped plugin directories as `Installed`.
    pub async fn refresh_from_dir(&self) {
        let Some(dir) = self.plugins_dir.clone() else {
            return;
        };
        let discovered = scan_plugin_dir(&dir);
        let mut guard = self.entries.lock().await;
        for (plugin, pdir) in discovered {
            let manifest = plugin.manifest().clone();
            guard.entry(manifest.id.clone()).or_insert_with(|| ManagedPlugin {
                manifest,
                plugin: Arc::new(plugin),
                plugin_dir: Some(pdir),
                state: PluginState::Installed,
                contributions: None,
                last_error: None,
            });
        }
    }

    /// Return the current atomic snapshot of active plugin tools and hooks.
    pub fn active_snapshot(&self) -> ActivePluginSnapshot {
        self.snapshot.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Return serializable summaries of all known plugins (refreshing directory discovery first).
    pub async fn list_summaries(&self) -> Vec<PluginSummary> {
        self.refresh_from_dir().await;
        let guard = self.entries.lock().await;
        guard.values().map(summarize_entry).collect()
    }

    /// Return the summary for one plugin id.
    pub async fn summary(&self, id: &PluginId) -> Option<PluginSummary> {
        let guard = self.entries.lock().await;
        guard.get(id).map(summarize_entry)
    }

    fn rebuild_snapshot(&self, entries: &BTreeMap<PluginId, ManagedPlugin>) {
        let mut tools = Vec::new();
        let mut hooks = Vec::new();
        for entry in entries.values() {
            if entry.state == PluginState::Active
                && let Some(contrib) = &entry.contributions
            {
                tools.extend(contrib.tools.iter().cloned());
                hooks.extend(contrib.hooks.iter().cloned());
            }
        }
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        *self.snapshot.write().unwrap_or_else(std::sync::PoisonError::into_inner) =
            ActivePluginSnapshot { generation, tools, hooks };
    }
}

fn summarize_entry(entry: &ManagedPlugin) -> PluginSummary {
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
    }
}

fn scan_plugin_dir(plugins_dir: &Path) -> Vec<(ProcessPlugin, PathBuf)> {
    let Ok(read_dir) = std::fs::read_dir(plugins_dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in read_dir.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let manifest_path = dir.join(PLUGIN_MANIFEST_FILE);
        if !manifest_path.is_file() {
            continue;
        }
        match ProcessPlugin::from_manifest_file(&manifest_path) {
            Ok(plugin) => out.push((plugin, dir)),
            Err(err) => {
                tracing::warn!(path = %manifest_path.display(), error = %err, "skipping invalid plugin manifest");
            }
        }
    }
    out
}

#[async_trait]
impl PluginHost for PluginManager {
    async fn install(&self, plugin: Arc<dyn Plugin>) -> Result<(), PluginError> {
        let manifest = plugin.manifest().clone();
        manifest.validate()?;
        let mut guard = self.entries.lock().await;
        guard.insert(
            manifest.id.clone(),
            ManagedPlugin {
                manifest,
                plugin,
                plugin_dir: None,
                state: PluginState::Installed,
                contributions: None,
                last_error: None,
            },
        );
        Ok(())
    }

    async fn enable(&self, id: &PluginId) -> Result<(), PluginError> {
        self.refresh_from_dir().await;
        let mut guard = self.entries.lock().await;
        let entry = guard.get_mut(id).ok_or_else(|| PluginError::Other(format!("plugin `{id}` not found")))?;
        if entry.state == PluginState::Active {
            return Ok(());
        }
        let ctx = PluginContext { host: Arc::clone(&self.host_api), granted: entry.manifest.capabilities.clone() };
        match entry.plugin.activate(ctx).await {
            Ok(contrib) => {
                entry.contributions = Some(Arc::new(contrib));
                entry.state = PluginState::Active;
                entry.last_error = None;
                self.rebuild_snapshot(&guard);
                Ok(())
            }
            Err(err) => {
                entry.state = PluginState::Failed;
                entry.last_error = Some(err.to_string());
                Err(err)
            }
        }
    }

    async fn disable(&self, id: &PluginId) -> Result<(), PluginError> {
        let mut guard = self.entries.lock().await;
        let entry = guard.get_mut(id).ok_or_else(|| PluginError::Other(format!("plugin `{id}` not found")))?;
        entry.contributions = None;
        entry.state = PluginState::Disabled;
        entry.last_error = None;
        let plugin = Arc::clone(&entry.plugin);
        self.rebuild_snapshot(&guard);
        drop(guard);
        plugin.deactivate().await
    }

    async fn reload(&self, id: &PluginId) -> Result<(), PluginError> {
        self.refresh_from_dir().await;
        let mut guard = self.entries.lock().await;
        let entry = guard.get_mut(id).ok_or_else(|| PluginError::Other(format!("plugin `{id}` not found")))?;

        // Re-read plugin.toml from disk when directory-backed so manifest/binary updates apply.
        let (candidate_plugin, candidate_manifest): (Arc<dyn Plugin>, PluginManifest) =
            if let Some(dir) = &entry.plugin_dir {
                let reloaded = ProcessPlugin::from_manifest_file(&dir.join(PLUGIN_MANIFEST_FILE))?;
                let manifest = reloaded.manifest().clone();
                if manifest.id != *id {
                    return Err(PluginError::Manifest(format!(
                        "manifest id changed from `{id}` to `{}` during reload",
                        manifest.id
                    )));
                }
                (Arc::new(reloaded), manifest)
            } else {
                (Arc::clone(&entry.plugin), entry.manifest.clone())
            };

        let ctx = PluginContext { host: Arc::clone(&self.host_api), granted: candidate_manifest.capabilities.clone() };
        match candidate_plugin.activate(ctx).await {
            Ok(contrib) => {
                let old_plugin = if Arc::ptr_eq(&entry.plugin, &candidate_plugin) {
                    None
                } else {
                    Some(std::mem::replace(&mut entry.plugin, candidate_plugin))
                };
                entry.manifest = candidate_manifest;
                entry.contributions = Some(Arc::new(contrib));
                entry.state = PluginState::Active;
                entry.last_error = None;
                self.rebuild_snapshot(&guard);
                drop(guard);
                if let Some(old) = old_plugin {
                    let _ = old.deactivate().await;
                }
                Ok(())
            }
            Err(err) => {
                // Keep previously active contributions intact on reload failure.
                if entry.state != PluginState::Active {
                    entry.state = PluginState::Failed;
                }
                entry.last_error = Some(err.to_string());
                Err(err)
            }
        }
    }

    async fn uninstall(&self, id: &PluginId) -> Result<(), PluginError> {
        let mut guard = self.entries.lock().await;
        let entry = guard.remove(id).ok_or_else(|| PluginError::Other(format!("plugin `{id}` not found")))?;
        self.rebuild_snapshot(&guard);
        drop(guard);
        entry.plugin.deactivate().await
    }

    async fn list(&self) -> Vec<(PluginManifest, PluginState)> {
        self.refresh_from_dir().await;
        let guard = self.entries.lock().await;
        guard.values().map(|e| (e.manifest.clone(), e.state)).collect()
    }
}
