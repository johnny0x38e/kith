//! Child-process plugin runtime (stdio JSON-RPC 2.0) with exit monitoring and in-flight call
//! draining (K-068, K-084).

use super::mcp_bridge::{BridgeInit, MCP_HTTP_BRIDGE_ARG};
use async_trait::async_trait;
use kith_plugin_api::hooks::{Hook, HookDecision, HookEvent};
use kith_plugin_api::manifest::{Capability, PLUGIN_API_VERSION, PluginManifest, PluginRuntime};
use kith_plugin_api::rpc::{
    HookDecisionWire, HookEventPayload, InitializeParams, InitializeResult, JsonRpcRequest, JsonRpcResponse,
    METHOD_INITIALIZE, METHOD_SHUTDOWN, METHOD_TOOLS_CALL, METHOD_TOOLS_LIST, ProcessToolSpec, ToolsCallParams,
    ToolsCallResult, ToolsListResult, hook_event_name,
};
use kith_plugin_api::{Contributions, Plugin, PluginContext, PluginError};
use kith_protocol::ids::PluginId;
use kith_tools::{ActionAssessment, Tool, ToolContext, ToolError, ToolOutput, ToolSpec};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex as StdMutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{ChildStdin, ChildStdout, Command};
use tokio::sync::{Mutex as AsyncMutex, Notify, mpsc};
use tokio_util::sync::CancellationToken;

/// Default timeout for a single plugin JSON-RPC call (`initialize`, `tools.list`, `tools.call`, `hook.*`).
pub const DEFAULT_RPC_TIMEOUT: Duration = Duration::from_secs(30);

/// Default timeout to wait for in-flight tool calls or turn snapshots to finish before force-stopping
/// a replaced or disabled plugin instance.
pub const DEFAULT_DRAIN_TIMEOUT: Duration = Duration::from_secs(30);

const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

/// Capped stderr tails of plugin children, keyed by plugin id. Written by the drain task,
/// read when activation fails so helper diagnostics reach the error message.
static STDERR_TAILS: LazyLock<StdMutex<HashMap<String, String>>> = LazyLock::new(|| StdMutex::new(HashMap::new()));

fn store_stderr_tail(plugin_id: &PluginId, text: String) {
    let mut tails = STDERR_TAILS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    tails.insert(plugin_id.as_str().to_owned(), text);
}

fn take_stderr_tail(plugin_id: &PluginId) -> Option<String> {
    STDERR_TAILS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(plugin_id.as_str())
}

/// Notification sent by a [`ProcessTransport`] when its child process exits unexpectedly or times out.
#[derive(Debug, Clone)]
pub(crate) struct CrashNotice {
    pub plugin_id: PluginId,
    pub instance_id: u64,
    pub reason: String,
}

pub(crate) type CrashSink = mpsc::UnboundedSender<CrashNotice>;

struct RpcIo {
    stdin: ChildStdin,
    stdout: Lines<BufReader<ChildStdout>>,
    next_id: u64,
}

impl RpcIo {
    async fn notify(&mut self, method: &str) -> Result<(), PluginError> {
        let mut line = json!({"jsonrpc": "2.0", "method": method}).to_string();
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).await.map_err(|e| PluginError::Unavailable(e.to_string()))?;
        self.stdin.flush().await.map_err(|e| PluginError::Unavailable(e.to_string()))
    }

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

            let resp = loop {
                let Some(resp_line) = self
                    .stdout
                    .next_line()
                    .await
                    .map_err(|e| PluginError::Unavailable(format!("read stdout failed: {e}")))?
                else {
                    return Err(PluginError::Unavailable("plugin closed stdout unexpectedly".into()));
                };
                let value: Value = serde_json::from_str(&resp_line)
                    .map_err(|e| PluginError::Unavailable(format!("invalid JSON-RPC response: {e}")))?;
                if value.get("method").is_some() {
                    if let Some(request_id) = value.get("id") {
                        let mut response = json!({"jsonrpc": "2.0", "id": request_id, "error": {
                            "code": -32601, "message": "Method not supported"
                        }})
                        .to_string();
                        response.push('\n');
                        self.stdin
                            .write_all(response.as_bytes())
                            .await
                            .map_err(|e| PluginError::Unavailable(e.to_string()))?;
                        self.stdin.flush().await.map_err(|e| PluginError::Unavailable(e.to_string()))?;
                    }
                    continue;
                }
                break serde_json::from_value::<JsonRpcResponse>(value)
                    .map_err(|e| PluginError::Unavailable(format!("invalid JSON-RPC response: {e}")))?;
            };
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
}

struct InFlightGuard<'a> {
    transport: &'a ProcessTransport,
}

impl<'a> InFlightGuard<'a> {
    fn enter(transport: &'a ProcessTransport) -> Self {
        transport.in_flight.fetch_add(1, Ordering::AcqRel);
        Self { transport }
    }
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        if self.transport.in_flight.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.transport.in_flight_zero.notify_waiters();
        }
    }
}

struct ProcessTransport {
    plugin_id: PluginId,
    instance_id: u64,
    io: AsyncMutex<Option<RpcIo>>,
    rpc_timeout: Duration,
    drain_timeout: Duration,
    in_flight: AtomicUsize,
    in_flight_zero: Notify,
    intentional_shutdown: Arc<AtomicBool>,
    armed: Arc<AtomicBool>,
    crash_reported: Arc<AtomicBool>,
    exited: Arc<AtomicBool>,
    exited_notify: Arc<Notify>,
    kill_trigger: CancellationToken,
    crash_sink: Option<CrashSink>,
    mcp: bool,
}

struct TransportSpawnConfig {
    plugin_id: PluginId,
    instance_id: u64,
    rpc_timeout: Duration,
    drain_timeout: Duration,
    crash_sink: Option<CrashSink>,
    mcp: bool,
}

impl ProcessTransport {
    fn spawn(
        cfg: TransportSpawnConfig,
        mut child: tokio::process::Child,
        stdin: ChildStdin,
        stdout: ChildStdout,
    ) -> Arc<Self> {
        let TransportSpawnConfig { plugin_id, instance_id, rpc_timeout, drain_timeout, crash_sink, mcp } = cfg;
        let intentional_shutdown = Arc::new(AtomicBool::new(false));
        let armed = Arc::new(AtomicBool::new(false));
        let crash_reported = Arc::new(AtomicBool::new(false));
        let exited = Arc::new(AtomicBool::new(false));
        let exited_notify = Arc::new(Notify::new());
        let kill_trigger = CancellationToken::new();

        // Monitor child exit independently of the RPC lock so idle crashes trigger immediate recovery.
        let m_plugin_id = plugin_id.clone();
        let m_intentional = Arc::clone(&intentional_shutdown);
        let m_armed = Arc::clone(&armed);
        let m_reported = Arc::clone(&crash_reported);
        let m_exited = Arc::clone(&exited);
        let m_exited_notify = Arc::clone(&exited_notify);
        let m_kill = kill_trigger.clone();
        let m_sink = crash_sink.clone();
        tokio::spawn(async move {
            tokio::select! {
                status = child.wait() => {
                    m_exited.store(true, Ordering::Release);
                    if !m_intentional.load(Ordering::Acquire) {
                        let reason = match status {
                            Ok(s) => format!("plugin process exited unexpectedly ({s})"),
                            Err(e) => format!("plugin process wait error: {e}"),
                        };
                        if m_armed.load(Ordering::Acquire) && !m_reported.swap(true, Ordering::AcqRel)
                            && let Some(sink) = &m_sink
                        {
                            let _ = sink.send(CrashNotice { plugin_id: m_plugin_id, instance_id, reason });
                        }
                    }
                }
                () = m_kill.cancelled() => {
                    if tokio::time::timeout(SHUTDOWN_TIMEOUT, child.wait()).await.is_err() {
                        let _ = child.kill().await;
                        let _ = child.wait().await;
                    }
                    m_exited.store(true, Ordering::Release);
                }
            }
            m_exited_notify.notify_waiters();
        });

        let io = RpcIo { stdin, stdout: BufReader::new(stdout).lines(), next_id: 0 };
        Arc::new(Self {
            plugin_id,
            instance_id,
            io: AsyncMutex::new(Some(io)),
            rpc_timeout,
            drain_timeout,
            in_flight: AtomicUsize::new(0),
            in_flight_zero: Notify::new(),
            intentional_shutdown,
            armed,
            crash_reported,
            exited,
            exited_notify,
            kill_trigger,
            crash_sink,
            mcp,
        })
    }

    /// Enable crash reporting once startup handshakes (`initialize` / `tools.list`) have succeeded.
    fn arm_crash_reporting(&self) {
        self.armed.store(true, Ordering::Release);
        if self.exited.load(Ordering::Acquire) && !self.intentional_shutdown.load(Ordering::Acquire) {
            self.report_crash("plugin process exited right after activation".into());
        }
    }

    fn report_crash(&self, reason: String) {
        if self.intentional_shutdown.load(Ordering::Acquire) {
            return;
        }
        if !self.armed.load(Ordering::Acquire) {
            return;
        }
        if !self.crash_reported.swap(true, Ordering::AcqRel)
            && let Some(sink) = &self.crash_sink
        {
            let _ = sink.send(CrashNotice { plugin_id: self.plugin_id.clone(), instance_id: self.instance_id, reason });
        }
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value, PluginError> {
        let _guard = InFlightGuard::enter(self);
        let mut guard = self.io.lock().await;
        let Some(io) = guard.as_mut() else {
            return Err(PluginError::Unavailable(format!("plugin `{}` is stopped", self.plugin_id)));
        };
        let res = io.call(method, params, self.rpc_timeout).await;
        if let Err(PluginError::Unavailable(reason)) = &res {
            // Drop stdin/stdout, terminate a hung child, and notify the crash supervisor once.
            let _ = guard.take();
            self.kill_trigger.cancel();
            self.report_crash(reason.clone());
        }
        res
    }

    async fn notify(&self, method: &str) -> Result<(), PluginError> {
        let mut guard = self.io.lock().await;
        let Some(io) = guard.as_mut() else {
            return Err(PluginError::Unavailable(format!("plugin `{}` is stopped", self.plugin_id)));
        };
        tokio::time::timeout(self.rpc_timeout, io.notify(method))
            .await
            .map_err(|_| PluginError::Unavailable(format!("plugin notification `{method}` timed out")))?
    }

    async fn cancel_call(&self) {
        let mut guard = self.io.lock().await;
        if guard.take().is_some() {
            self.kill_trigger.cancel();
            self.report_crash("plugin call cancelled".into());
        }
    }

    async fn close(&self) {
        self.intentional_shutdown.store(true, Ordering::Release);

        // Drain in-flight RPC calls up to drain_timeout before tearing down the child.
        let drain_deadline = tokio::time::Instant::now() + self.drain_timeout;
        loop {
            let notified = self.in_flight_zero.notified();
            if self.in_flight.load(Ordering::Acquire) == 0 {
                break;
            }
            if tokio::time::timeout_at(drain_deadline, notified).await.is_err() {
                tracing::warn!(
                    plugin = %self.plugin_id,
                    in_flight = self.in_flight.load(Ordering::Acquire),
                    "plugin RPC drain timed out; forcing shutdown"
                );
                break;
            }
        }

        if let Ok(mut guard) = tokio::time::timeout(SHUTDOWN_TIMEOUT, self.io.lock()).await
            && let Some(mut io) = guard.take()
        {
            if !self.mcp {
                let _ = io.call(METHOD_SHUTDOWN, json!({}), SHUTDOWN_TIMEOUT).await;
            }
            drop(io);
        }

        self.kill_trigger.cancel();
        let wait_deadline = tokio::time::Instant::now() + SHUTDOWN_TIMEOUT + Duration::from_secs(1);
        loop {
            let notified = self.exited_notify.notified();
            if self.exited.load(Ordering::Acquire) {
                break;
            }
            if tokio::time::timeout_at(wait_deadline, notified).await.is_err() {
                break;
            }
        }
    }
}

fn base_env_allowlist() -> &'static [&'static str] {
    #[cfg(windows)]
    {
        &[
            "PATH",
            "HOME",
            "USERPROFILE",
            "TMPDIR",
            "TEMP",
            "TMP",
            "LANG",
            "LC_ALL",
            "TZ",
            "SystemRoot",
            "windir",
            "SystemDrive",
            "COMSPEC",
            "PATHEXT",
            "APPDATA",
            "LOCALAPPDATA",
            "ProgramData",
            "ProgramFiles",
            "ProgramFiles(x86)",
            "CommonProgramFiles",
            "CommonProgramFiles(x86)",
            "USERNAME",
            "USERDOMAIN",
            "HOMEDRIVE",
            "HOMEPATH",
            "OS",
            "NUMBER_OF_PROCESSORS",
            "PROCESSOR_ARCHITECTURE",
        ]
    }
    #[cfg(not(windows))]
    {
        &["PATH", "HOME", "USERPROFILE", "TMPDIR", "TEMP", "TMP", "LANG", "LC_ALL", "TZ"]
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

async fn mcp_initialize(transport: &ProcessTransport) -> Result<(), PluginError> {
    let result = transport
        .call(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "kith", "version": env!("CARGO_PKG_VERSION")}
            }),
        )
        .await?;
    let version = result.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
    if !matches!(version, "2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25") {
        return Err(PluginError::Unavailable(format!("unsupported MCP protocol version `{version}`")));
    }
    transport.notify("notifications/initialized").await
}

async fn mcp_list_tools(transport: &ProcessTransport) -> Result<Vec<ProcessToolSpec>, PluginError> {
    let mut tools = Vec::new();
    let mut cursors = std::collections::HashSet::new();
    let mut cursor: Option<String> = None;
    loop {
        let params = cursor.as_ref().map_or_else(|| json!({}), |c| json!({"cursor": c}));
        let page = transport.call("tools/list", params).await?;
        let entries = page
            .get("tools")
            .and_then(Value::as_array)
            .ok_or_else(|| PluginError::Unavailable("invalid MCP tools/list result".into()))?;
        for entry in entries {
            let name = entry
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| PluginError::Unavailable("MCP tool has no name".into()))?;
            let input_schema = entry
                .get("inputSchema")
                .filter(|v| v.is_object())
                .ok_or_else(|| PluginError::Unavailable("MCP tool has invalid inputSchema".into()))?;
            tools.push(ProcessToolSpec {
                name: name.to_owned(),
                description: entry.get("description").and_then(Value::as_str).unwrap_or("").to_owned(),
                input_schema: input_schema.clone(),
                read_only: false,
                action: None,
                risk: None,
            });
        }
        let Some(next) = page.get("nextCursor").and_then(Value::as_str) else { break };
        if !cursors.insert(next.to_owned()) || cursors.len() > 1000 {
            return Err(PluginError::Unavailable("invalid MCP tools/list pagination".into()));
        }
        cursor = Some(next.to_owned());
    }
    Ok(tools)
}

pub(super) fn mcp_tool_result(value: Value) -> Result<ToolOutput, String> {
    let content =
        value.get("content").and_then(Value::as_array).ok_or_else(|| "invalid MCP tools/call result".to_owned())?;
    let mut parts: Vec<String> = content
        .iter()
        .map(|item| {
            if item.get("type").and_then(Value::as_str) == Some("text") {
                item.get("text").and_then(Value::as_str).unwrap_or("").to_owned()
            } else {
                item.to_string()
            }
        })
        .collect();
    if let Some(structured) = value.get("structuredContent") {
        parts.push(structured.to_string());
    }
    Ok(ToolOutput {
        content: parts.join("\n"),
        is_error: value.get("isError").and_then(Value::as_bool).unwrap_or(false),
    })
}

/// Child-process plugin speaking line-delimited JSON-RPC 2.0 over stdio.
pub struct ProcessPlugin {
    manifest: PluginManifest,
    plugin_dir: PathBuf,
    data_home: Option<PathBuf>,
    rpc_timeout: Duration,
    drain_timeout: Duration,
    instance_id: u64,
    crash_sink: Option<CrashSink>,
    active: AsyncMutex<Option<Arc<ProcessTransport>>>,
    /// OS sandbox policy for the child (K-180): global switch and every registered project root.
    sandbox: kith_sandbox::SandboxRuntime,
    project_roots: Vec<PathBuf>,
    /// Directory the process may write as its own, when different from `plugin_dir`. A global
    /// MCP server's config directory is `KITH_HOME` itself, which must never be writable;
    /// `cwd` then overrides the working directory without granting writes there.
    writable_dir: Option<PathBuf>,
    cwd: Option<PathBuf>,
    /// Status line of the last spawn (`off`, active backend, or unavailable).
    sandbox_status: std::sync::Mutex<Option<String>>,
}

impl ProcessPlugin {
    pub fn new(manifest: PluginManifest, plugin_dir: impl Into<PathBuf>) -> Result<Self, PluginError> {
        manifest.validate()?;
        if !matches!(
            manifest.runtime,
            PluginRuntime::Process { .. } | PluginRuntime::McpStdio { .. } | PluginRuntime::McpHttp { .. }
        ) {
            return Err(PluginError::Manifest(format!("plugin `{}` is not a process runtime plugin", manifest.id)));
        }
        Ok(Self {
            manifest,
            plugin_dir: plugin_dir.into(),
            data_home: None,
            rpc_timeout: DEFAULT_RPC_TIMEOUT,
            drain_timeout: DEFAULT_DRAIN_TIMEOUT,
            instance_id: 0,
            crash_sink: None,
            active: AsyncMutex::new(None),
            sandbox: kith_sandbox::SandboxRuntime::off(),
            project_roots: Vec::new(),
            writable_dir: None,
            cwd: None,
            sandbox_status: std::sync::Mutex::new(None),
        })
    }

    /// Apply the global sandbox switch, the project roots the child may write, and the
    /// directory it may write as its own (K-180). `writable_dir: None` (with a cwd override)
    /// means no own directory is writable (global MCP servers); regular plugins pass `None`
    /// without a cwd override and write their install directory by default.
    pub(crate) fn with_sandbox_policy(
        mut self,
        policy: crate::plugins::PluginSandboxPolicy,
        writable_dir: Option<PathBuf>,
    ) -> Self {
        self.sandbox = policy.runtime;
        self.project_roots = policy.project_roots;
        self.writable_dir = writable_dir;
        self
    }

    /// Working directory for the child, overriding `plugin_dir`, without granting writes.
    pub(crate) fn with_cwd(mut self, cwd: PathBuf) -> Self {
        self.cwd = Some(cwd);
        self
    }

    /// Status line from the last spawn, or `None` before the plugin has started.
    pub(crate) fn sandbox_status(&self) -> Option<String> {
        self.sandbox_status.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub(super) fn plugin_sandbox(&self, http_adapter: bool) -> kith_sandbox::PluginSandbox {
        let own_dir = match &self.writable_dir {
            Some(dir) => Some(dir.clone()),
            None if self.cwd.is_some() => None,
            None => Some(self.plugin_dir.clone()),
        };
        let mut sandbox = kith_sandbox::PluginSandbox::new(self.project_roots.clone(), own_dir);
        if let Some(cwd) = &self.cwd {
            sandbox = sandbox.with_cwd(cwd.clone());
        }
        // The internal MCP HTTP adapter is a client that talks to a remote server over the
        // network; it needs network and temp writes only, not every project root.
        if http_adapter {
            sandbox.project_roots.clear();
            sandbox.allowing_network()
        } else {
            sandbox
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.rpc_timeout = timeout;
        self
    }

    pub(crate) fn with_data_home(mut self, home: Option<PathBuf>) -> Self {
        self.data_home = home;
        self
    }

    pub fn with_drain_timeout(mut self, timeout: Duration) -> Self {
        self.drain_timeout = timeout;
        self
    }

    pub(crate) fn with_crash_monitoring(mut self, instance_id: u64, crash_sink: CrashSink) -> Self {
        self.instance_id = instance_id;
        self.crash_sink = Some(crash_sink);
        self
    }

    pub fn from_manifest_file(path: &Path) -> Result<Self, PluginError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| PluginError::Manifest(format!("cannot read {}: {e}", path.display())))?;
        let manifest: PluginManifest = toml::from_str(&text)
            .map_err(|e| PluginError::Manifest(format!("invalid TOML in {}: {e}", path.display())))?;
        if super::mcp_config::is_mcp(&manifest) {
            return Err(PluginError::Manifest("declare MCP servers in mcp.json".into()));
        }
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
        let (resolved_cmd, args, env, mcp, http) = match &self.manifest.runtime {
            PluginRuntime::Process { command, args } => {
                (resolve_command_path(command, &self.plugin_dir), args.clone(), None, false, false)
            }
            PluginRuntime::McpStdio { command, args, env } => {
                (resolve_command_path(command, &self.plugin_dir), args.clone(), Some(env), true, false)
            }
            PluginRuntime::McpHttp { .. } => (
                std::env::current_exe()
                    .map_err(|_| PluginError::Unavailable("cannot locate MCP adapter executable".into()))?,
                vec![MCP_HTTP_BRIDGE_ARG.to_owned()],
                None,
                false,
                true,
            ),
            _ => return Err(PluginError::Manifest("expected process runtime".into())),
        };
        let mut env_values = Vec::new();
        if let Some(env) = env {
            let home = self.data_home.as_deref().or_else(|| self.plugin_dir.parent().and_then(Path::parent));
            let keys = match home {
                Some(home) => crate::provider_config::load_api_keys(home)
                    .map_err(|_| PluginError::Unavailable("cannot read MCP credentials".into()))?,
                None => Default::default(),
            };
            for (name, entry) in env {
                let value = match entry {
                    kith_plugin_api::manifest::McpValue::Plain(value) => value.clone(),
                    kith_plugin_api::manifest::McpValue::Secret { secret } => keys
                        .get(secret)
                        .cloned()
                        .or_else(|| std::env::var(secret).ok())
                        .ok_or_else(|| PluginError::Unavailable(format!("missing MCP credential `{secret}`")))?,
                };
                env_values.push((name, value));
            }
        }
        let http_settings = if http {
            Some(super::mcp_http::resolve_http_settings(&self.manifest, &self.plugin_dir, self.data_home.as_deref())?)
        } else {
            None
        };
        let program = resolved_cmd.as_os_str().to_os_string();
        let args: Vec<std::ffi::OsString> = args.into_iter().map(std::ffi::OsString::from).collect();
        let sandbox = self.plugin_sandbox(http);
        let plan = match kith_sandbox::plan_plugin(&self.sandbox, &sandbox, &program, &args) {
            Ok(plan) => plan,
            Err(reason) => {
                *self.sandbox_status.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(reason.clone());
                return Err(PluginError::Unavailable(reason));
            }
        };
        *self.sandbox_status.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(plan.status_line.clone());
        let mut command_builder = Command::new(&plan.program);
        kith_paths::hide_console(command_builder.as_std_mut());
        command_builder.args(&plan.args);
        // The child inherits no environment by default: `kithd`'s own env may hold secrets
        // (provider keys, tokens) that a plugin must never see. Pass the documented base
        // variables plus the credentials this MCP server declared (`env_values`).
        command_builder.env_clear();
        for name in base_env_allowlist() {
            if let Ok(value) = std::env::var(name) {
                command_builder.env(name, value);
            }
        }
        for (name, value) in env_values {
            command_builder.env(name, value);
        }
        let cwd = self.cwd.as_ref().unwrap_or(&self.plugin_dir);
        let mut child = match command_builder
            .current_dir(kith_paths::strip_verbatim_prefix(cwd))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
        {
            Ok(child) => child,
            Err(e) => {
                *self.sandbox_status.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                return Err(PluginError::Unavailable(format!("failed to spawn `{}`: {e}", resolved_cmd.display())));
            }
        };
        // Drain the child's stderr into a capped tail so sandbox apply-failures (which the
        // helper writes to stderr) surface in the activation error instead of a bare
        // "closed stdout unexpectedly". The tail lives in shared state keyed by plugin id.
        if let Some(mut stderr) = child.stderr.take() {
            let plugin_id = self.manifest.id.clone();
            tokio::spawn(async move {
                let mut tail: Vec<u8> = Vec::new();
                let mut buf = vec![0u8; 4096];
                loop {
                    match tokio::io::AsyncReadExt::read(&mut stderr, &mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            tail.extend_from_slice(&buf[..n]);
                            if tail.len() > 16 * 1024 {
                                tail.drain(..tail.len() - 16 * 1024);
                            }
                        }
                    }
                }
                if !tail.is_empty() {
                    let text = String::from_utf8_lossy(&tail).trim().to_owned();
                    store_stderr_tail(&plugin_id, text);
                }
            });
        }

        let Some(stdin) = child.stdin.take() else {
            let _ = child.kill().await;
            return Err(PluginError::Unavailable("plugin child stdin unavailable".into()));
        };
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill().await;
            return Err(PluginError::Unavailable("plugin child stdout unavailable".into()));
        };

        let transport = ProcessTransport::spawn(
            TransportSpawnConfig {
                plugin_id: self.manifest.id.clone(),
                instance_id: self.instance_id,
                rpc_timeout: self.rpc_timeout,
                drain_timeout: self.drain_timeout,
                crash_sink: self.crash_sink.clone(),
                mcp,
            },
            child,
            stdin,
            stdout,
        );

        let init_params = if let Some(settings) = http_settings {
            serde_json::to_value(BridgeInit {
                manifest: self.manifest.clone(),
                headers: settings.headers,
                proxy_url: settings.proxy_url,
                timeout_ms: u64::try_from(self.rpc_timeout.as_millis()).unwrap_or(u64::MAX),
            })
        } else {
            serde_json::to_value(InitializeParams {
                api_version: PLUGIN_API_VERSION,
                plugin_id: self.manifest.id.as_str().into(),
                granted_capabilities: ctx.granted.clone(),
            })
        }
        .map_err(|e| PluginError::Other(e.to_string()))?;

        let initialized = if mcp {
            mcp_initialize(&transport).await.map(|()| Value::Null)
        } else {
            transport.call(METHOD_INITIALIZE, init_params).await
        };
        let init_val = match initialized {
            Ok(v) => v,
            Err(err) => {
                transport.close().await;
                // The drain task may still be finishing; give it a moment to land the tail.
                tokio::time::sleep(Duration::from_millis(50)).await;
                let err = match take_stderr_tail(&self.manifest.id) {
                    Some(tail) if !tail.is_empty() => PluginError::Unavailable(format!("{err} (child stderr: {tail})")),
                    _ => err,
                };
                *self.sandbox_status.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                return Err(err);
            }
        };
        let init_res: InitializeResult = serde_json::from_value(init_val).unwrap_or_default();

        let mut tools: Vec<Arc<dyn Tool>> = Vec::new();
        if ctx.granted.contains(&Capability::ProvideTools) {
            let list = if mcp {
                mcp_list_tools(&transport).await
            } else {
                match transport.call(METHOD_TOOLS_LIST, json!({})).await {
                    Ok(value) => serde_json::from_value::<ToolsListResult>(value)
                        .map(|list| list.tools)
                        .map_err(|e| PluginError::Unavailable(format!("invalid tools.list result: {e}"))),
                    Err(err) => Err(err),
                }
            };
            let list = match list {
                Ok(v) => v,
                Err(err) => {
                    transport.close().await;
                    *self.sandbox_status.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                    return Err(err);
                }
            };
            for spec in list {
                let exposed_name = namespaced_tool_name(&self.manifest.id, &spec.name);
                tools.push(Arc::new(ProcessTool {
                    exposed_name,
                    raw_name: spec.name.clone(),
                    spec,
                    transport: Arc::clone(&transport),
                    mcp,
                    cancel_on_interrupt: mcp || http,
                }));
            }
        }

        let prompt = init_res.prompt.clone().filter(|p| !p.trim().is_empty());
        let mut hooks: Vec<Arc<dyn Hook>> = Vec::new();
        if ctx.granted.contains(&Capability::Hooks) && !init_res.hooks.is_empty() {
            hooks.push(Arc::new(ProcessHook {
                plugin_id: self.manifest.id.clone(),
                subscribed: init_res.hooks,
                transport: Arc::clone(&transport),
            }));
        }

        transport.arm_crash_reporting();

        let prev = self.active.lock().await.replace(transport);
        if let Some(old) = prev {
            // Drain an in-place replacement in the background so activate returns promptly.
            if old.in_flight.load(Ordering::Acquire) > 0 {
                tokio::spawn(async move {
                    old.close().await;
                });
            } else {
                old.close().await;
            }
        }

        Ok(Contributions { tools, hooks, memory: None, prompt })
    }

    async fn deactivate(&self) -> Result<(), PluginError> {
        let taken = self.active.lock().await.take();
        if let Some(transport) = taken {
            transport.close().await;
        }
        // No child is running anymore, so a stale spawn status line would mislead.
        *self.sandbox_status.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        Ok(())
    }

    fn sandbox_status(&self) -> Option<String> {
        ProcessPlugin::sandbox_status(self)
    }
}

struct ProcessTool {
    exposed_name: String,
    raw_name: String,
    spec: ProcessToolSpec,
    transport: Arc<ProcessTransport>,
    mcp: bool,
    cancel_on_interrupt: bool,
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
        if ctx.cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        let params = if self.mcp {
            json!({"name": self.raw_name, "arguments": input})
        } else {
            serde_json::to_value(ToolsCallParams {
                name: self.raw_name.clone(),
                input,
                session_id: ctx.session_id.as_str().into(),
                cwd: ctx.cwd.to_string_lossy().into_owned(),
            })
            .map_err(|e| ToolError::InvalidInput(e.to_string()))?
        };

        let res = tokio::select! {
            () = ctx.cancel.cancelled() => {
                if self.cancel_on_interrupt {
                    self.transport.cancel_call().await;
                }
                return Err(ToolError::Cancelled);
            },
            res = self.transport.call(if self.mcp { "tools/call" } else { METHOD_TOOLS_CALL }, params) => res,
        };
        match res {
            Ok(val) if self.mcp => Ok(mcp_tool_result(val).unwrap_or_else(ToolOutput::err)),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_env_allowlist_includes_platform_essentials() {
        let vars = base_env_allowlist();
        assert!(vars.contains(&"PATH"));
        #[cfg(windows)]
        {
            for required in ["SystemRoot", "COMSPEC", "PATHEXT", "APPDATA", "LOCALAPPDATA"] {
                assert!(vars.contains(&required), "missing {required}");
            }
        }
    }
}
