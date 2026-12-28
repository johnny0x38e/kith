//! Process adapter between the plugin protocol and a remote MCP server.

use super::mcp_http::HttpConnection;
use kith_plugin_api::manifest::PluginManifest;
use kith_plugin_api::rpc::{
    JsonRpcRequest, JsonRpcResponse, ProcessToolSpec, ToolsCallParams, ToolsCallResult, ToolsListResult,
};
use kith_protocol::ids::SessionId;
use kith_tools::{Tool, ToolContext};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio_util::sync::CancellationToken;

pub const MCP_HTTP_BRIDGE_ARG: &str = "--kith-mcp-http-adapter";

#[derive(Serialize, Deserialize)]
pub(super) struct BridgeInit {
    pub manifest: PluginManifest,
    pub headers: Vec<(String, String)>,
    pub proxy_url: Option<String>,
    pub timeout_ms: u64,
}

struct BridgeState {
    connection: Arc<HttpConnection>,
    tools: Vec<(String, Arc<dyn Tool>)>,
}

/// Run the internal adapter over stdin and stdout.
pub async fn run_mcp_http_bridge() -> anyhow::Result<()> {
    let mut input = BufReader::new(tokio::io::stdin()).lines();
    let mut output = tokio::io::stdout();
    let mut state: Option<BridgeState> = None;
    while let Some(line) = input.next_line().await? {
        let request: JsonRpcRequest = serde_json::from_str(&line)?;
        let mut stop = false;
        let result: Result<Value, String> = match request.method.as_str() {
            "initialize" => match serde_json::from_value::<BridgeInit>(request.params) {
                Ok(config) => {
                    match HttpConnection::connect(
                        &config.manifest,
                        &config.headers,
                        config.proxy_url.as_deref(),
                        Duration::from_millis(config.timeout_ms),
                    )
                    .await
                    {
                        Ok((connection, contributions)) => {
                            let prefix = format!("{}.", config.manifest.id);
                            let tools = contributions
                                .tools
                                .into_iter()
                                .map(|tool| {
                                    let name = tool.spec().name;
                                    (name.strip_prefix(&prefix).unwrap_or(&name).to_owned(), tool)
                                })
                                .collect();
                            state = Some(BridgeState { connection, tools });
                            Ok(json!({}))
                        }
                        Err(err) => Err(err.to_string()),
                    }
                }
                Err(_) => Err("invalid MCP adapter configuration".into()),
            },
            "tools.list" => match &state {
                Some(state) => {
                    let tools = state
                        .tools
                        .iter()
                        .map(|(name, tool)| {
                            let spec = tool.spec();
                            ProcessToolSpec {
                                name: name.clone(),
                                description: spec.description,
                                input_schema: spec.input_schema,
                                read_only: false,
                                action: None,
                                risk: None,
                            }
                        })
                        .collect();
                    serde_json::to_value(ToolsListResult { tools }).map_err(|_| "invalid MCP tool list".into())
                }
                None => Err("MCP adapter not initialized".into()),
            },
            "tools.call" => match (&state, serde_json::from_value::<ToolsCallParams>(request.params)) {
                (Some(state), Ok(params)) => match state.tools.iter().find(|(name, _)| name == &params.name) {
                    Some((_, tool)) => {
                        let ctx = ToolContext::new(
                            SessionId::new(params.session_id),
                            PathBuf::from(params.cwd),
                            CancellationToken::new(),
                        );
                        let result = match tool.call(params.input, &ctx).await {
                            Ok(result) => ToolsCallResult { content: result.content, is_error: result.is_error },
                            Err(_) => ToolsCallResult { content: "MCP tool call failed".into(), is_error: true },
                        };
                        stop = state.connection.is_closed();
                        serde_json::to_value(result).map_err(|_| "invalid MCP tool result".into())
                    }
                    None => Err("unknown MCP tool".into()),
                },
                _ => Err("invalid MCP tool request".into()),
            },
            "shutdown" => {
                stop = true;
                Ok(json!({}))
            }
            _ => Err("unsupported MCP adapter method".into()),
        };
        let response = match result {
            Ok(value) => JsonRpcResponse::ok(request.id, value),
            Err(message) => JsonRpcResponse::err(request.id, -32000, message),
        };
        output.write_all(serde_json::to_string(&response)?.as_bytes()).await?;
        output.write_all(b"\n").await?;
        output.flush().await?;
        if stop {
            break;
        }
    }
    if let Some(state) = state {
        state.connection.close().await;
    }
    Ok(())
}
