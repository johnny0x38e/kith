//! Streamable HTTP MCP connections exposed through the plugin host.

use async_trait::async_trait;
use kith_plugin_api::manifest::{McpHttpTransport, PluginManifest, PluginRuntime};
use kith_plugin_api::rpc::ProcessToolSpec;
use kith_plugin_api::{Contributions, PluginError};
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
use std::time::Duration;
use tokio::sync::Mutex;

pub(super) struct ResolvedHttpSettings {
    pub headers: Vec<(String, String)>,
    pub proxy_url: Option<String>,
}

/// Resolve MCP HTTP credentials and proxy settings in the unsandboxed `kithd` parent before
/// launching the sandboxed adapter, so the child never needs to read masked config/credential
/// files or inherit `kithd`'s environment.
pub(super) fn resolve_http_settings(
    manifest: &PluginManifest,
    plugin_dir: &Path,
    data_home: Option<&Path>,
) -> Result<ResolvedHttpSettings, PluginError> {
    let PluginRuntime::McpHttp { url, headers, static_headers, .. } = &manifest.runtime else {
        return Err(PluginError::Manifest("expected MCP HTTP runtime".into()));
    };
    validate_endpoint_url(url)?;
    let home = data_home
        .or_else(|| plugin_dir.parent().and_then(Path::parent))
        .ok_or_else(|| PluginError::Manifest("MCP plugin directory has no data directory".into()))?;
    let keys = crate::provider_config::load_api_keys(home)
        .map_err(|_| PluginError::Unavailable("cannot read MCP credentials".into()))?;
    let mut seen = std::collections::BTreeSet::new();
    let mut resolved_headers = Vec::with_capacity(static_headers.len() + headers.len());
    for (name, value) in static_headers {
        let name = validate_header_name(name)?;
        if matches!(name.as_str(), "authorization" | "proxy-authorization" | "cookie" | "x-api-key") {
            return Err(PluginError::Manifest(format!("MCP header `{name}` must use a credential reference")));
        }
        HeaderValue::from_str(value)
            .map_err(|_| PluginError::Manifest(format!("invalid value for MCP header `{name}`")))?;
        seen.insert(name.as_str().to_owned());
        resolved_headers.push((name.as_str().to_owned(), value.clone()));
    }
    for (name, source) in headers {
        let name = validate_header_name(name)?;
        if !seen.insert(name.as_str().to_owned()) {
            return Err(PluginError::Manifest(format!("MCP header `{name}` is configured twice")));
        }
        let value = std::env::var(source)
            .ok()
            .or_else(|| keys.get(source).cloned())
            .ok_or_else(|| PluginError::Unavailable(format!("missing MCP credential `{source}`")))?;
        HeaderValue::from_str(&value)
            .map_err(|_| PluginError::Manifest(format!("invalid value for MCP header `{name}`")))?;
        resolved_headers.push((name.as_str().to_owned(), value));
    }
    let proxy_url = resolve_proxy_url(home)?;
    Ok(ResolvedHttpSettings { headers: resolved_headers, proxy_url })
}

fn resolve_proxy_url(home: &Path) -> Result<Option<String>, PluginError> {
    // Config parsing and proxy errors can contain credentials; never expose their details.
    let config =
        crate::load_config(home).map_err(|_| PluginError::Unavailable("cannot read MCP proxy settings".into()))?;
    let Some(value) = config.proxy_url.as_deref().map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    validate_proxy_url(value)?;
    Ok(Some(value.to_owned()))
}

fn validate_endpoint_url(url: &str) -> Result<reqwest_mcp::Url, PluginError> {
    let parsed = reqwest_mcp::Url::parse(url).map_err(|_| PluginError::Manifest("invalid MCP URL".into()))?;
    if !matches!(parsed.scheme(), "http" | "https")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.fragment().is_some()
    {
        return Err(PluginError::Manifest("MCP URL must be HTTP(S) without credentials or fragment".into()));
    }
    Ok(parsed)
}

fn validate_proxy_url(value: &str) -> Result<(), PluginError> {
    let url = reqwest_mcp::Url::parse(value).map_err(|_| PluginError::Unavailable("invalid MCP proxy URL".into()))?;
    if !matches!(url.scheme(), "http" | "https" | "socks5" | "socks5h") || url.host_str().is_none() {
        return Err(PluginError::Unavailable("invalid MCP proxy URL".into()));
    }
    Ok(())
}

pub(super) struct HttpConnection {
    service: Mutex<Option<RunningService<RoleClient, ClientConfig>>>,
    peer: Peer<RoleClient>,
    timeout: Duration,
}

impl HttpConnection {
    pub(super) async fn connect(
        manifest: &PluginManifest,
        resolved_headers: &[(String, String)],
        proxy_url: Option<&str>,
        timeout: Duration,
    ) -> Result<(Arc<Self>, Contributions), PluginError> {
        let PluginRuntime::McpHttp { url, transport, .. } = &manifest.runtime else {
            return Err(PluginError::Manifest("expected MCP HTTP runtime".into()));
        };
        let parsed = validate_endpoint_url(url)?;
        let mut values = HeaderMap::new();
        for (name, value) in resolved_headers {
            let name = validate_header_name(name)?;
            let mut value = HeaderValue::from_str(value)
                .map_err(|_| PluginError::Manifest(format!("invalid value for MCP header `{name}`")))?;
            value.set_sensitive(true);
            values.insert(name, value);
        }
        let client = http_client(proxy_url, &parsed, values)?;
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
        let connection = Arc::new(Self { service: Mutex::new(Some(service)), peer, timeout });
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

    pub(super) fn is_closed(&self) -> bool {
        self.peer.is_transport_closed()
    }
}

// The client belongs to one MCP connection; settings are resolved by `kithd` on each connect.
fn http_client(
    proxy_url: Option<&str>,
    endpoint: &reqwest_mcp::Url,
    headers: HeaderMap,
) -> Result<reqwest_mcp::Client, PluginError> {
    let mut builder =
        reqwest_mcp::Client::builder().redirect(reqwest_mcp::redirect::Policy::none()).default_headers(headers);
    if let Some(value) = proxy_url.map(str::trim).filter(|value| !value.is_empty()) {
        validate_proxy_url(value)?;
        let proxy = reqwest_mcp::Proxy::all(value)
            .map_err(|_| PluginError::Unavailable("invalid MCP proxy URL".into()))?
            .no_proxy(reqwest_mcp::NoProxy::from_string("localhost,127.0.0.0/8,::1"));
        builder = builder.proxy(proxy);
    }
    // Disable even environment/system proxies for loopback. Redirects are disabled and
    // legacy SSE accepts only same-origin endpoints, so all requests share this origin.
    if is_loopback(endpoint) {
        builder = builder.no_proxy();
    }
    builder.build().map_err(|_| PluginError::Unavailable("cannot build MCP HTTP client".into()))
}

fn is_loopback(url: &reqwest_mcp::Url) -> bool {
    let Some(host) = url.host_str() else { return false };
    let host = host.trim_end_matches('.');
    if host.eq_ignore_ascii_case("localhost") || host.to_ascii_lowercase().ends_with(".localhost") {
        return true;
    }
    match host.trim_start_matches('[').trim_end_matches(']').parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => ip.is_loopback(),
        Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|ip| ip.is_loopback()),
        Err(_) => false,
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
            Ok(Err(_)) => Ok(ToolOutput::err("MCP HTTP tool call failed")),
            Err(_) => Ok(ToolOutput::err("MCP HTTP tool call timed out")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use std::sync::atomic::{AtomicUsize, Ordering};

    async fn server(router: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        format!("http://{address}")
    }

    #[test]
    fn recognizes_loopback_without_matching_remote_hosts() {
        for host in ["localhost", "localhost.", "foo.localhost", "127.0.0.2", "[::1]", "[::ffff:127.0.0.1]"] {
            assert!(is_loopback(&reqwest_mcp::Url::parse(&format!("http://{host}/")).unwrap()), "{host}");
        }
        for host in ["localhost.example", "example.com", "128.0.0.1", "[::2]"] {
            assert!(!is_loopback(&reqwest_mcp::Url::parse(&format!("http://{host}/")).unwrap()), "{host}");
        }
    }

    #[tokio::test]
    async fn proxy_routes_remote_bypasses_local_and_reloads_on_new_client() {
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&calls);
        let proxy = server(Router::new().fallback(move || {
            let seen = Arc::clone(&seen);
            async move {
                seen.fetch_add(1, Ordering::SeqCst);
                "proxy"
            }
        }))
        .await;
        let local = server(Router::new().fallback(|| async { "local" })).await;
        let home = tempfile::tempdir().unwrap();
        let mut config = kith_protocol::config::Config { proxy_url: Some(proxy), ..Default::default() };
        crate::write_config(home.path(), &config).unwrap();
        let remote = reqwest_mcp::Url::parse("http://mcp-proxy-test.invalid/").unwrap();
        let proxy_url = resolve_proxy_url(home.path()).unwrap();
        let client = http_client(proxy_url.as_deref(), &remote, HeaderMap::new()).unwrap();
        assert_eq!(client.get(remote.clone()).send().await.unwrap().text().await.unwrap(), "proxy");
        let local_url = reqwest_mcp::Url::parse(&local).unwrap();
        let mut headers = HeaderMap::new();
        headers.insert("authorization", HeaderValue::from_static("Bearer local-secret"));
        let local_client = http_client(proxy_url.as_deref(), &local_url, headers).unwrap();
        assert_eq!(local_client.get(local_url.clone()).send().await.unwrap().text().await.unwrap(), "local");
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        std::fs::write(home.path().join("config.toml"), "proxy_url = 'http://user:secret@127.0.0.1:1'\n").unwrap();
        let error = resolve_proxy_url(home.path()).unwrap_err().to_string();
        assert!(!error.contains("secret") && !error.contains("user"));
        assert_eq!(client.get(remote).send().await.unwrap().text().await.unwrap(), "proxy");
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        std::fs::write(home.path().join("config.toml"), "proxy_url = 'ftp://user:secret@example.com'\n").unwrap();
        let error = resolve_proxy_url(home.path()).unwrap_err().to_string();
        assert!(!error.contains("secret") && !error.contains("user"));
        let error =
            http_client(Some("ftp://user:secret@example.com"), &local_url, HeaderMap::new()).unwrap_err().to_string();
        assert!(!error.contains("secret") && !error.contains("user"));
        config.proxy_url = None;
        crate::write_config(home.path(), &config).unwrap();
        let proxy_url = resolve_proxy_url(home.path()).unwrap();
        let direct = http_client(proxy_url.as_deref(), &local_url, HeaderMap::new()).unwrap();
        assert_eq!(direct.get(local_url).send().await.unwrap().text().await.unwrap(), "local");
    }

    #[test]
    fn resolve_http_settings_loads_credentials_and_proxy_on_host() {
        let home = tempfile::tempdir().unwrap();
        crate::provider_config::set_api_key(home.path(), "MCP_TEST_SECRET", Some("Bearer tok-123")).unwrap();
        let config =
            kith_protocol::config::Config { proxy_url: Some("http://127.0.0.1:8080".into()), ..Default::default() };
        crate::write_config(home.path(), &config).unwrap();

        let manifest: PluginManifest = serde_json::from_value(serde_json::json!({
            "id": "remote-mcp",
            "name": "Remote MCP",
            "version": "1.0.0",
            "api_version": 1,
            "capabilities": [],
            "description": "",
            "runtime": {
                "kind": "mcp_http",
                "url": "https://example.org/mcp",
                "headers": { "Authorization": "MCP_TEST_SECRET" },
                "static_headers": { "X-Client": "kith" }
            }
        }))
        .unwrap();

        let resolved = resolve_http_settings(&manifest, home.path(), Some(home.path())).unwrap();
        assert_eq!(resolved.proxy_url.as_deref(), Some("http://127.0.0.1:8080"));
        assert!(resolved.headers.contains(&("x-client".to_owned(), "kith".to_owned())));
        assert!(resolved.headers.contains(&("authorization".to_owned(), "Bearer tok-123".to_owned())));
    }
}
