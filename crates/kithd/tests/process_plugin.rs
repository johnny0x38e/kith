#![allow(clippy::unwrap_used, clippy::expect_used)]

//! End-to-end integration tests for the `Process` plugin runtime (stdio JSON-RPC 2.0) and
//! `/v1/plugins/*` routes (K-068).
//!
//! Uses `harness = false` so this test binary can spawn itself with `--kith-test-plugin-server`
//! as a pure-Rust, cross-platform stdio JSON-RPC child process with zero stdout pollution.

use kith_client::{Endpoint, HttpSseTransport};
use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_plugin_api::PluginState;
use kith_plugin_api::manifest::{Capability, PLUGIN_API_VERSION, PluginManifest, PluginRuntime};
use kith_plugin_api::rpc::{
    HookDecisionWire, HookEventPayload, InitializeResult, JsonRpcRequest, JsonRpcResponse, METHOD_INITIALIZE,
    METHOD_SHUTDOWN, METHOD_TOOLS_CALL, METHOD_TOOLS_LIST, ProcessToolSpec, ToolsCallParams, ToolsCallResult,
    ToolsListResult,
};
use kith_protocol::event::AgentEvent;
use kith_protocol::ids::PluginId;
use kith_protocol::message::ContentBlock;
use kith_protocol::permission::{PermissionMode, Risk};
use kith_store::layout::DataLayout;
use kithd::auth::{AuthConfig, ensure_personal_principal, load_or_create_token};
use kithd::open_and_reconcile_store;
use kithd::routes::{AppState, api_router_with_auth};
use kithd::session::{SessionManager, SessionManagerConfig};
use serde_json::json;
use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::Arc;
use tokio::net::TcpListener;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--kith-test-plugin-server") {
        let mode = args.get(pos + 1).map(String::as_str).unwrap_or("v1");
        run_test_plugin_server(mode);
        return;
    }

    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    rt.block_on(async {
        test_process_plugin_lifecycle_tools_hooks_and_reload().await;
        test_process_plugin_crash_isolation().await;
    });
}

fn run_test_plugin_server(mode: &str) {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else {
            break;
        };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<JsonRpcRequest>(&line) else {
            continue;
        };

        let resp = match req.method.as_str() {
            METHOD_INITIALIZE => JsonRpcResponse::ok(
                req.id,
                serde_json::to_value(InitializeResult {
                    name: Some("Acme Test".into()),
                    version: Some(mode.into()),
                    hooks: vec!["pre_tool_use".into()],
                })
                .unwrap(),
            ),
            METHOD_TOOLS_LIST => JsonRpcResponse::ok(
                req.id,
                serde_json::to_value(ToolsListResult {
                    tools: vec![ProcessToolSpec {
                        name: "echo".into(),
                        description: "Echo input with plugin tag".into(),
                        input_schema: json!({
                            "type": "object",
                            "properties": { "text": { "type": "string" } },
                            "required": ["text"]
                        }),
                        read_only: true,
                        action: Some("acme.echo".into()),
                        risk: Some(Risk::ReadOnly),
                    }],
                })
                .unwrap(),
            ),
            METHOD_TOOLS_CALL => {
                if mode == "crash" {
                    // Exit immediately without responding to simulate a sudden child crash.
                    std::process::exit(42);
                }
                let params: ToolsCallParams = serde_json::from_value(req.params).unwrap();
                let text = params.input.get("text").and_then(|v| v.as_str()).unwrap_or("");
                JsonRpcResponse::ok(
                    req.id,
                    serde_json::to_value(ToolsCallResult { content: format!("{mode}:{text}"), is_error: false })
                        .unwrap(),
                )
            }
            "hook.pre_tool_use" => {
                let payload: HookEventPayload = serde_json::from_value(req.params).unwrap();
                let decision = match payload {
                    HookEventPayload::PreToolUse { tool, input, .. }
                        if tool == "read" && input.get("path").and_then(|v| v.as_str()) == Some("secret.txt") =>
                    {
                        HookDecisionWire::Block { reason: "blocked by acme plugin hook".into() }
                    }
                    _ => HookDecisionWire::Continue,
                };
                JsonRpcResponse::ok(req.id, serde_json::to_value(decision).unwrap())
            }
            METHOD_SHUTDOWN => {
                let out = serde_json::to_string(&JsonRpcResponse::ok(req.id, json!({}))).unwrap();
                let _ = writeln!(stdout, "{out}");
                let _ = stdout.flush();
                break;
            }
            other => JsonRpcResponse::err(req.id, -32601, format!("unknown method {other}")),
        };

        let out = serde_json::to_string(&resp).unwrap();
        let _ = writeln!(stdout, "{out}");
        let _ = stdout.flush();
    }
}

fn write_plugin_manifest(plugins_dir: &Path, id: &str, version: &str, cmd: &str, args: &[&str]) {
    let dir = plugins_dir.join(id);
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = PluginManifest {
        id: PluginId::new(id),
        name: format!("Plugin {id}"),
        version: version.into(),
        api_version: PLUGIN_API_VERSION,
        runtime: PluginRuntime::Process { command: cmd.into(), args: args.iter().map(|s| (*s).to_owned()).collect() },
        capabilities: vec![Capability::ProvideTools, Capability::Hooks],
        description: "Test stdio JSON-RPC plugin".into(),
    };
    let text = toml::to_string(&manifest).unwrap();
    std::fs::write(dir.join("plugin.toml"), text).unwrap();
}

async fn test_process_plugin_lifecycle_tools_hooks_and_reload() {
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let tmp = tempfile::tempdir().unwrap();
    let layout = DataLayout::new(tmp.path());
    write_plugin_manifest(&layout.plugins_dir(), "acme", "0.1.0", &exe, &["--kith-test-plugin-server", "v1"]);

    let store = open_and_reconcile_store(tmp.path()).unwrap();
    let principal = store.call(ensure_personal_principal).await.unwrap();
    let token = load_or_create_token(tmp.path()).unwrap();

    let provider = Arc::new(FakeProvider::new(vec![
        // Session 1: call acme.echo (succeeds with v1:hi) + read secret.txt (blocked by plugin hook).
        FakeOutcome::tools(vec![
            ("c1".into(), "acme.echo".into(), json!({"text": "hi"})),
            ("c2".into(), "read".into(), json!({"path": "secret.txt"})),
        ]),
        FakeOutcome::text("session 1 done"),
        // Session 2 (after reload to v2): call acme.echo -> v2:hi.
        FakeOutcome::tool("c3", "acme.echo", json!({"text": "hi"})),
        FakeOutcome::text("session 2 done"),
        // Session 3 (after disable): plain answer; verify acme.echo is absent from tool specs.
        FakeOutcome::text("session 3 done"),
    ]));
    let mut cfg = SessionManagerConfig::new(provider.clone());
    cfg.data_layout = Some(layout.clone());
    let sessions = SessionManager::new(store, cfg);
    let app = api_router_with_auth(AppState::new(sessions), AuthConfig::local(token.clone(), principal));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = HttpSseTransport::new(Endpoint { base_url: format!("http://{addr}"), token: Some(token) });

    // 1. List shows builtin.memory (active) and discovered acme (installed).
    let list = client.list_plugins().await.unwrap();
    assert!(list.iter().any(|p| p.id == "builtin.memory" && p.state == "active"));
    let acme = list.iter().find(|p| p.id == "acme").unwrap();
    assert_eq!(acme.state, "installed");
    assert_eq!(acme.runtime, "process");

    // 2. Enable acme -> spawns child process, discovers acme.echo tool + hook.
    let enabled = client.enable_plugin("acme").await.unwrap();
    assert_eq!(enabled.state, "active");
    assert_eq!(enabled.tools, vec!["acme.echo"]);

    // 3. Run a session using acme.echo and verify plugin hook blocks read(secret.txt).
    let s1 = client
        .create_session(kith_client::CreateSessionOpts {
            permission_mode: Some(PermissionMode::Manual),
            ..Default::default()
        })
        .await
        .unwrap();
    let mut sub1 = client.subscribe_events(&s1.id, None).await.unwrap();
    client.send_message(&s1.id, "run acme").await.unwrap();
    drain_turn(&mut sub1).await;

    let reqs = provider.requests();
    assert!(reqs[0].tools.iter().any(|t| t.name == "acme.echo"));
    let tool_results = &reqs[1].messages.last().unwrap().content;
    assert!(
        tool_results
            .iter()
            .any(|b| matches!(b, ContentBlock::ToolResult { content, is_error: false, .. } if content == "v1:hi"))
    );
    assert!(tool_results.iter().any(
        |b| matches!(b, ContentBlock::ToolResult { content, is_error: true, .. } if content.contains("blocked by acme plugin hook"))
    ));

    // 4. Update manifest to v2 and reload -> atomic swap replaces active tool with v2.
    write_plugin_manifest(&layout.plugins_dir(), "acme", "0.2.0", &exe, &["--kith-test-plugin-server", "v2"]);
    let reloaded = client.reload_plugin("acme").await.unwrap();
    assert_eq!(reloaded.state, "active");
    assert_eq!(reloaded.version, "0.2.0");

    // A broken reload must fail without tearing down the currently active v2 instance.
    write_plugin_manifest(&layout.plugins_dir(), "acme", "0.3.0", "/nonexistent-kith-plugin-bin", &[]);
    assert!(client.reload_plugin("acme").await.is_err());

    let s2 = client
        .create_session(kith_client::CreateSessionOpts {
            permission_mode: Some(PermissionMode::Manual),
            ..Default::default()
        })
        .await
        .unwrap();
    let mut sub2 = client.subscribe_events(&s2.id, None).await.unwrap();
    client.send_message(&s2.id, "run v2").await.unwrap();
    drain_turn(&mut sub2).await;

    let reqs = provider.requests();
    let s2_results = &reqs[3].messages.last().unwrap().content;
    assert!(
        s2_results
            .iter()
            .any(|b| matches!(b, ContentBlock::ToolResult { content, is_error: false, .. } if content == "v2:hi"))
    );

    // 5. Disable acme -> removes tools from new sessions.
    let disabled = client.disable_plugin("acme").await.unwrap();
    assert_eq!(disabled.state, "disabled");
    assert!(disabled.tools.is_empty());

    let s3 = client.create_session(kith_client::CreateSessionOpts::default()).await.unwrap();
    let mut sub3 = client.subscribe_events(&s3.id, None).await.unwrap();
    client.send_message(&s3.id, "after disable").await.unwrap();
    drain_turn(&mut sub3).await;

    let reqs = provider.requests();
    assert!(reqs[4].tools.iter().all(|t| t.name != "acme.echo"));

    server.abort();
}

async fn test_process_plugin_crash_isolation() {
    use kith_plugin_api::PluginHost;
    use kithd::plugins::PluginManager;

    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let tmp = tempfile::tempdir().unwrap();
    let plugins_dir = tmp.path().join("plugins");
    write_plugin_manifest(&plugins_dir, "crashy", "0.1.0", &exe, &["--kith-test-plugin-server", "crash"]);

    let mgr = PluginManager::new(Some(plugins_dir));
    mgr.enable(&PluginId::new("crashy")).await.unwrap();
    let snap = mgr.active_snapshot();
    assert_eq!(snap.tools.len(), 1);

    let tctx = kith_tools::ToolContext::new(
        kith_protocol::ids::SessionId::new("s-crash"),
        tmp.path().to_path_buf(),
        tokio_util::sync::CancellationToken::new(),
    );
    let out = snap.tools[0].call(json!({"text": "boom"}), &tctx).await.unwrap();
    assert!(out.is_error);
    assert!(out.content.contains("unreachable") || out.content.contains("closed"), "{}", out.content);

    mgr.disable(&PluginId::new("crashy")).await.unwrap();
    let summary = mgr.summary(&PluginId::new("crashy")).await.unwrap();
    assert_eq!(summary.state, PluginState::Disabled);
}

async fn drain_turn(
    stream: &mut futures::stream::BoxStream<
        'static,
        Result<kith_protocol::event::EventEnvelope, kith_client::ClientError>,
    >,
) {
    use futures::StreamExt;
    while let Some(item) = stream.next().await {
        let env = item.unwrap();
        if matches!(env.event, AgentEvent::TurnFinished { .. }) {
            return;
        }
    }
    panic!("stream ended before TurnFinished");
}
