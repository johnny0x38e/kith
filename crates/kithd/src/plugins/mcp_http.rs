//! Streamable HTTP MCP connections exposed through the plugin host.

use async_trait::async_trait;
use kith_plugin_api::manifest::{McpHttpTransport, PluginManifest, PluginRuntime};
use kith_plugin_api::rpc::ProcessToolSpec;
use kith_plugin_api::{Contributions, PluginError};
use kith_protocol::ids::PluginId;
use kith_tools::{ActionAssessment, Tool, ToolContext, ToolError, ToolOutput, ToolSpec};
use reqwest_mcp::header::{HeaderMap, HeaderName, HeaderValue};
use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, ClientConfig, ProtocolVersion};
use rmcp::service::{Peer, RoleClient, RunningService};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::Mutex;

pub(super) struct HttpConnection {
    service: Mutex<Option<RunningService<RoleClient, ClientConfig>>>,
    peer: Peer<RoleClient>,
    timeout: Duration,
    plugin_id: PluginId,
    instance_id: u64,
    crash_sink: Option<super::process::CrashSink>,
    reported: AtomicBool,
}

impl HttpConnection {
    pub(super) async fn connect(
        manifest: &PluginManifest,
        plugin_dir: &Path,
        data_home: Option<&Path>,
        timeout: Duration,
        instance_id: u64,
        crash_sink: Option<super::process::CrashSink>,
    ) -> Result<(Arc<Self>, Contributions), PluginError> {
        let PluginRuntime::McpHttp { url, headers, static_headers, transport } = &manifest.runtime else {
            return Err(PluginError::Manifest("expected MCP HTTP runtime".into()));
        };
        let parsed = reqwest_mcp::Url::parse(url).map_err(|_| PluginError::Manifest("invalid MCP URL".into()))?;
        if !matches!(parsed.scheme(), "http" | "https")
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.fragment().is_some()
        {
            return Err(PluginError::Manifest("MCP URL must be HTTP(S) without credentials or fragment".into()));
        }
        let home = data_home
            .or_else(|| plugin_dir.parent().and_then(Path::parent))
            .ok_or_else(|| PluginError::Manifest("MCP plugin directory has no data directory".into()))?;
        let keys = crate::provider_config::load_api_keys(home)
            .map_err(|_| PluginError::Unavailable("cannot read MCP credentials".into()))?;
        let mut values = HeaderMap::new();
        for (name, value) in static_headers {
            let name = validate_header_name(name)?;
            if matches!(name.as_str(), "authorization" | "proxy-authorization" | "cookie" | "x-api-key") {
                return Err(PluginError::Manifest(format!("MCP header `{name}` must use a credential reference")));
            }
            let mut value = HeaderValue::from_str(value)
                .map_err(|_| PluginError::Manifest(format!("invalid value for MCP header `{name}`")))?;
            value.set_sensitive(true);
            values.insert(name, value);
        }
        for (name, source) in headers {
            let name = validate_header_name(name)?;
            if values.contains_key(&name) {
                return Err(PluginError::Manifest(format!("MCP header `{name}` is configured twice")));
            }
            let value = std::env::var(source)
                .ok()
                .or_else(|| keys.get(source).cloned())
                .ok_or_else(|| PluginError::Unavailable(format!("missing MCP credential `{source}`")))?;
            let mut value = HeaderValue::from_str(&value)
                .map_err(|_| PluginError::Manifest(format!("invalid value for MCP header `{name}`")))?;
            value.set_sensitive(true);
            values.insert(name, value);
        }
        let client = reqwest_mcp::Client::builder()
            .redirect(reqwest_mcp::redirect::Policy::none())
            .default_headers(values)
            .build()
            .map_err(|_| PluginError::Unavailable("cannot build MCP HTTP client".into()))?;
        let service = tokio::time::timeout(timeout, async {
            match *transport {
                McpHttpTransport::Streamable => {
                    let mut config = StreamableHttpClientTransportConfig::with_uri(url.to_owned());
                    config.reinit_on_expired_session = false;
                    let transport = StreamableHttpClientTransport::with_client(client, config);
                    ClientConfig::default()
                        .with_protocol_version(ProtocolVersion::V_2025_11_25)
                        .serve(transport)
                        .await
                        .map_err(|_| PluginError::Unavailable("MCP HTTP initialization failed".into()))
                }
                McpHttpTransport::Sse => {
                    let transport = super::mcp_sse::LegacySseTransport::connect(client, &parsed)
                        .await
                        .map_err(|_| PluginError::Unavailable("MCP SSE connection failed".into()))?;
                    ClientConfig::default()
                        .with_protocol_version(ProtocolVersion::V_2024_11_05)
                        .serve(transport)
                        .await
                        .map_err(|_| PluginError::Unavailable("MCP SSE initialization failed".into()))
                }
            }
        })
        .await
        .map_err(|_| PluginError::Unavailable("MCP HTTP initialization timed out".into()))??;
        let peer = service.peer().clone();
        let tools = tokio::time::timeout(timeout, peer.list_all_tools())
            .await
            .map_err(|_| PluginError::Unavailable("MCP HTTP tools/list timed out".into()))?
            .map_err(|_| PluginError::Unavailable("MCP HTTP tools/list failed".into()))?;
        let connection = Arc::new(Self {
            service: Mutex::new(Some(service)),
            peer,
            timeout,
            plugin_id: manifest.id.clone(),
            instance_id,
            crash_sink,
            reported: AtomicBool::new(false),
        });
        let tools: Vec<Arc<dyn Tool>> = tools
            .into_iter()
            .map(|tool| {
                let name = tool.name.to_string();
                let spec = ProcessToolSpec {
                    name: name.clone(),
                    description: tool.description.map_or_else(String::new, |s| s.to_string()),
                    input_schema: Value::Object((*tool.input_schema).clone()),
                    read_only: false,
                    action: None,
                    risk: None,
                };
                let prefix = format!("{}.", manifest.id);
                let exposed_name = if name.starts_with(&prefix) { name.clone() } else { format!("{prefix}{name}") };
                Arc::new(HttpTool { spec, exposed_name, connection: Arc::clone(&connection) }) as Arc<dyn Tool>
            })
            .collect();
        Ok((connection, Contributions { tools, ..Default::default() }))
    }

    pub(super) async fn close(&self) {
        if let Some(mut service) = self.service.lock().await.take() {
            let _ = service.close_with_timeout(self.timeout).await;
        }
    }

    fn report_closed(&self) {
        if self.peer.is_transport_closed()
            && !self.reported.swap(true, Ordering::AcqRel)
            && let Some(sink) = &self.crash_sink
        {
            let _ = sink.send(super::process::CrashNotice {
                plugin_id: self.plugin_id.clone(),
                instance_id: self.instance_id,
                reason: "MCP HTTP connection closed".into(),
            });
        }
    }
}

fn validate_header_name(name: &str) -> Result<HeaderName, PluginError> {
    let name =
        HeaderName::from_bytes(name.as_bytes()).map_err(|_| PluginError::Manifest("invalid MCP header name".into()))?;
    if matches!(name.as_str(), "host" | "content-type" | "accept" | "content-length" | "connection")
        || name.as_str().starts_with("mcp-")
    {
        return Err(PluginError::Manifest("MCP header overrides a transport header".into()));
    }
    Ok(name)
}

struct HttpTool {
    spec: ProcessToolSpec,
    exposed_name: String,
    connection: Arc<HttpConnection>,
}

#[async_trait]
impl Tool for HttpTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.exposed_name.clone(),
            description: self.spec.description.clone(),
            input_schema: self.spec.input_schema.clone(),
            read_only: false,
        }
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let resource = input
            .get("path")
            .or_else(|| input.get("url"))
            .or_else(|| input.get("resource"))
            .and_then(Value::as_str)
            .unwrap_or(&self.exposed_name)
            .to_owned();
        Ok(ActionAssessment {
            action: self.exposed_name.clone(),
            resource,
            risk: self.spec.effective_risk(),
            summary: format!("Run plugin tool `{}`", self.exposed_name),
        })
    }

    async fn call(&self, input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let arguments = input
            .as_object()
            .cloned()
            .ok_or_else(|| ToolError::InvalidInput("MCP tool arguments must be an object".into()))?;
        let params = CallToolRequestParams::new(self.spec.name.clone()).with_arguments(arguments);
        let result = tokio::select! {
            () = ctx.cancel.cancelled() => return Err(ToolError::Cancelled),
            result = tokio::time::timeout(self.connection.timeout, self.connection.peer.call_tool(params)) => result,
        };
        match result {
            Ok(Ok(result)) => {
                let value =
                    serde_json::to_value(result).map_err(|_| ToolError::InvalidInput("invalid MCP result".into()))?;
                Ok(super::process::mcp_tool_result(value).unwrap_or_else(ToolOutput::err))
            }
            Ok(Err(_)) => {
                self.connection.report_closed();
                Ok(ToolOutput::err("MCP HTTP tool call failed"))
            }
            Err(_) => Ok(ToolOutput::err("MCP HTTP tool call timed out")),
        }
    }
}
