//! Child-process plugin runtime (stdio JSON-RPC 2.0) with exit monitoring and in-flight call
//! draining (K-068, K-084).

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
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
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
}

struct TransportSpawnConfig {
    plugin_id: PluginId,
    instance_id: u64,
    rpc_timeout: Duration,
    drain_timeout: Duration,
    crash_sink: Option<CrashSink>,
}

impl ProcessTransport {
    fn spawn(
        cfg: TransportSpawnConfig,
        mut child: tokio::process::Child,
        stdin: ChildStdin,
        stdout: ChildStdout,
    ) -> Arc<Self> {
        let TransportSpawnConfig { plugin_id, instance_id, rpc_timeout, drain_timeout, crash_sink } = cfg;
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
            let _ = io.call(METHOD_SHUTDOWN, json!({}), SHUTDOWN_TIMEOUT).await;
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
    drain_timeout: Duration,
    instance_id: u64,
    crash_sink: Option<CrashSink>,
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
            drain_timeout: DEFAULT_DRAIN_TIMEOUT,
            instance_id: 0,
            crash_sink: None,
            active: AsyncMutex::new(None),
        })
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.rpc_timeout = timeout;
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

        let transport = ProcessTransport::spawn(
            TransportSpawnConfig {
                plugin_id: self.manifest.id.clone(),
                instance_id: self.instance_id,
                rpc_timeout: self.rpc_timeout,
                drain_timeout: self.drain_timeout,
                crash_sink: self.crash_sink.clone(),
            },
            child,
            stdin,
            stdout,
        );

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
