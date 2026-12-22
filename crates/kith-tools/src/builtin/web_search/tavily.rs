//! Tavily search backend (`POST https://api.tavily.com/search`).

use super::{SearchBackend, SearchResult};
use crate::builtin::web_fetch::{ProxySource, build_hop_client, parse_and_validate_url, parse_proxy};
use crate::tool::ToolError;
use async_trait::async_trait;
use futures::StreamExt;
use reqwest::{Url, header};
use serde_json::{Value, json};
use std::fmt;

/// Default Tavily Search endpoint.
pub const DEFAULT_TAVILY_ENDPOINT: &str = "https://api.tavily.com/search";

/// Request timeout for one search call.
pub const TAVILY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Maximum raw response body bytes accepted from Tavily before aborting the stream.
pub const MAX_TAVILY_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

/// Search backend for Tavily. The API key travels in the `Authorization` header only and must
/// never reach logs, tool output or the model context.
pub struct TavilyBackend {
    endpoint: Url,
    api_key: String,
    max_response_bytes: usize,
    no_proxy: bool,
    proxy: Option<reqwest::Proxy>,
    proxy_source: Option<ProxySource>,
}

impl fmt::Debug for TavilyBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TavilyBackend")
            .field("endpoint", &self.endpoint.as_str())
            .field("api_key", &"<redacted>")
            .field("max_response_bytes", &self.max_response_bytes)
            .finish()
    }
}

impl TavilyBackend {
    pub fn new(api_key: String) -> Result<Self, ToolError> {
        // The endpoint is fixed provider infrastructure, not model-supplied input: follow the
        // system proxy / TUN Fake-IP stack directly rather than pinning local DNS, while keeping
        // redirects disabled and filtering every returned result URL through `WebFetchPolicy`.
        Self::with_proxy(api_key, None)
    }

    /// Use an explicit proxy for the fixed Tavily endpoint, or retain proxy discovery when blank.
    /// The proxy is trusted infrastructure and may resolve the endpoint independently.
    pub fn with_proxy(api_key: String, proxy_url: Option<&str>) -> Result<Self, ToolError> {
        let mut backend = Self::with(api_key, DEFAULT_TAVILY_ENDPOINT, MAX_TAVILY_RESPONSE_BYTES, false)?;
        backend.proxy = parse_proxy(proxy_url)?;
        Ok(backend)
    }

    /// Read the proxy once for each search; existing requests keep their original client.
    pub fn with_proxy_source(mut self, source: ProxySource) -> Self {
        self.proxy_source = Some(source);
        self
    }

    #[cfg(test)]
    fn for_test_endpoint(api_key: String, endpoint: &str, max_response_bytes: usize) -> Result<Self, ToolError> {
        Self::with(api_key, endpoint, max_response_bytes, true)
    }

    fn with(api_key: String, endpoint: &str, max_response_bytes: usize, no_proxy: bool) -> Result<Self, ToolError> {
        Ok(Self {
            endpoint: parse_and_validate_url(endpoint)?,
            api_key,
            max_response_bytes,
            no_proxy,
            proxy: None,
            proxy_source: None,
        })
    }

    fn scrub_key(&self, text: &str) -> String {
        if self.api_key.is_empty() { text.to_owned() } else { text.replace(&self.api_key, "[REDACTED]") }
    }
}

#[async_trait]
impl SearchBackend for TavilyBackend {
    async fn search(&self, query: &str, max_results: usize) -> Result<Vec<SearchResult>, String> {
        let dynamic_proxy = self
            .proxy_source
            .as_ref()
            .map(|source| source().and_then(|url| parse_proxy(url.as_deref())))
            .transpose()
            .map_err(|e| self.scrub_key(&e.to_string()))?;
        let proxy = dynamic_proxy.as_ref().unwrap_or(&self.proxy);
        let client = build_hop_client(TAVILY_TIMEOUT, None, self.no_proxy, proxy.as_ref())
            .map_err(|e| self.scrub_key(&e.to_string()))?;
        let body = json!({
            "query": query,
            "max_results": max_results,
            "include_answer": false,
            "include_raw_content": false,
        });
        let resp = client
            .post(self.endpoint.clone())
            .header(header::AUTHORIZATION, format!("Bearer {}", self.api_key))
            .json(&body)
            .send()
            .await
            .map_err(|e| self.scrub_key(&format!("search request failed: {e}")))?;
        let status = resp.status();
        let mut bytes = Vec::new();
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| self.scrub_key(&format!("error reading search response: {e}")))?;
            if bytes.len().saturating_add(chunk.len()) > self.max_response_bytes {
                return Err(format!("search response exceeded {} bytes", self.max_response_bytes));
            }
            bytes.extend_from_slice(&chunk);
        }
        let text = String::from_utf8(bytes).map_err(|_| "invalid UTF-8 in search response".to_owned())?;
        if !status.is_success() {
            return Err(self.scrub_key(&format!("HTTP {}{}", status.as_u16(), error_detail(&text))));
        }
        parse_results(&text).map_err(|e| self.scrub_key(&e))
    }
}

/// Extract Tavily's `detail` error text, and nothing else, from an error response body.
fn error_detail(body: &str) -> String {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return String::new();
    };
    let Some(detail) = value.get("detail") else {
        return String::new();
    };
    let text = match detail {
        Value::String(s) => s.clone(),
        Value::Object(map) => map.get("error").and_then(Value::as_str).unwrap_or("").to_owned(),
        _ => String::new(),
    };
    if text.is_empty() { String::new() } else { format!(": {}", text.chars().take(200).collect::<String>()) }
}

/// Map a Tavily Search response body to [`SearchResult`]s; entries without a URL are skipped.
fn parse_results(body: &str) -> Result<Vec<SearchResult>, String> {
    let value: Value = serde_json::from_str(body).map_err(|e| format!("invalid search response: {e}"))?;
    let results = value.get("results").and_then(Value::as_array).ok_or("invalid search response: missing `results`")?;
    let mut out = Vec::with_capacity(results.len());
    for entry in results {
        let Some(url) = entry.get("url").and_then(Value::as_str).map(str::trim).filter(|u| !u.is_empty()) else {
            continue;
        };
        out.push(SearchResult {
            title: entry.get("title").and_then(Value::as_str).unwrap_or("").trim().to_owned(),
            url: url.to_owned(),
            snippet: entry.get("content").and_then(Value::as_str).unwrap_or("").trim().to_owned(),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    async fn read_request(sock: &mut TcpStream) -> Vec<u8> {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let n = sock.read(&mut chunk).await.unwrap_or(0);
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&buf[..pos]).to_ascii_lowercase();
                let len: usize = head
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0);
                if buf.len() >= pos + 4 + len {
                    break;
                }
            }
        }
        buf
    }

    /// One-shot loopback server: capture the request, then write `response` and close.
    async fn spawn_http(response: Vec<u8>) -> (SocketAddr, Arc<Mutex<Vec<u8>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let captured = Arc::new(Mutex::new(Vec::new()));
        let slot = Arc::clone(&captured);
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                *slot.lock().unwrap() = read_request(&mut sock).await;
                let _ = sock.write_all(&response).await;
                let _ = sock.shutdown().await;
            }
        });
        (addr, captured)
    }

    fn json_response(status: &str, body: &str) -> Vec<u8> {
        format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).into_bytes()
    }

    fn request_body(raw: &[u8]) -> Value {
        let pos = raw.windows(4).position(|w| w == b"\r\n\r\n").expect("request has headers");
        serde_json::from_slice(&raw[pos + 4..]).expect("request body is json")
    }

    #[test]
    fn default_backend_uses_system_proxy() {
        let backend = TavilyBackend::new("tvly-test-key".into()).unwrap();
        assert!(!backend.no_proxy);
        assert_eq!(backend.endpoint.as_str(), DEFAULT_TAVILY_ENDPOINT);
        assert!(backend.proxy.is_none());
        assert!(TavilyBackend::with_proxy("key".into(), Some("http://127.0.0.1:8080")).unwrap().proxy.is_some());
        assert!(TavilyBackend::with_proxy("key".into(), Some(" ")).unwrap().proxy.is_none());
    }

    #[tokio::test]
    async fn existing_backend_reads_proxy_for_each_search() {
        let response = json_response("200 OK", r#"{"results":[]}"#);
        let (first, first_request) = spawn_http(response.clone()).await;
        let (second, second_request) = spawn_http(response).await;
        let proxy = Arc::new(Mutex::new(format!("http://{first}")));
        let source_proxy = Arc::clone(&proxy);
        let backend = TavilyBackend::for_test_endpoint(
            "test-key".into(),
            "http://search.example/search",
            MAX_TAVILY_RESPONSE_BYTES,
        )
        .unwrap()
        .with_proxy_source(Arc::new(move || Ok(Some(source_proxy.lock().unwrap().clone()))));
        backend.search("first", 1).await.unwrap();
        *proxy.lock().unwrap() = format!("http://{second}");
        backend.search("second", 1).await.unwrap();
        assert_eq!(request_body(&first_request.lock().unwrap())["query"], "first");
        assert_eq!(request_body(&second_request.lock().unwrap())["query"], "second");
    }

    #[tokio::test]
    async fn explicit_proxy_is_used_and_redirects_remain_disabled() {
        let response = b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1/private\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec();
        let (addr, captured) = spawn_http(response).await;
        let mut backend = TavilyBackend::for_test_endpoint(
            "test-key".into(),
            "http://search.example/search",
            MAX_TAVILY_RESPONSE_BYTES,
        )
        .unwrap();
        backend.proxy = parse_proxy(Some(&format!("http://{addr}"))).unwrap();
        let err = backend.search("q", 1).await.unwrap_err();
        assert!(err.contains("302"), "{err}");
        let raw = captured.lock().unwrap();
        let request = String::from_utf8_lossy(&raw);
        assert!(request.starts_with("POST http://search.example/search HTTP/1.1"), "{request}");
    }

    #[tokio::test]
    async fn posts_bearer_auth_query_and_parses_results() {
        let body = r#"{"query":"rust ownership","results":[
            {"title":"The Rust Book","url":"https://doc.rust-lang.org/book/","content":"Ownership is ...","score":0.9},
            {"title":"Rustonomicon","url":"https://doc.rust-lang.org/nomicon/","content":"unsafe guts","score":0.5}
        ],"response_time":"0.5"}"#;
        let (addr, captured) = spawn_http(json_response("200 OK", body)).await;
        let endpoint = format!("http://{addr}/search");
        let backend =
            TavilyBackend::for_test_endpoint("test-key-123".into(), &endpoint, MAX_TAVILY_RESPONSE_BYTES).unwrap();

        let results = backend.search("rust ownership", 5).await.unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].title, "The Rust Book");
        assert_eq!(results[0].url, "https://doc.rust-lang.org/book/");
        assert_eq!(results[0].snippet, "Ownership is ...");
        assert_eq!(results[1].title, "Rustonomicon");

        let raw = captured.lock().unwrap().clone();
        let head = String::from_utf8_lossy(&raw).to_ascii_lowercase();
        assert!(head.starts_with("post /search http/1.1"), "{head}");
        assert!(head.contains("authorization: bearer test-key-123"), "{head}");
        let body = request_body(&raw);
        assert_eq!(body["query"], "rust ownership");
        assert_eq!(body["max_results"], 5);
        assert_eq!(body["include_answer"], false);
        assert_eq!(body["include_raw_content"], false);
    }

    #[tokio::test]
    async fn reports_http_errors_with_detail_but_never_the_key() {
        let (addr, _captured) = spawn_http(json_response(
            "401 Unauthorized",
            r#"{"detail":{"error":"Unauthorized: missing or invalid API key."}}"#,
        ))
        .await;
        let endpoint = format!("http://{addr}/search");
        let backend =
            TavilyBackend::for_test_endpoint("test-key-123".into(), &endpoint, MAX_TAVILY_RESPONSE_BYTES).unwrap();

        let err = backend.search("q", 1).await.unwrap_err();
        assert!(err.contains("401"), "{err}");
        assert!(err.contains("Unauthorized"), "{err}");
        assert!(!err.contains("test-key-123"), "{err}");
    }

    #[test]
    fn rejects_malformed_search_responses() {
        assert!(parse_results("not json").unwrap_err().contains("invalid search response"));
        assert!(parse_results(r#"{"results":"nope"}"#).unwrap_err().contains("missing `results`"));
        let parsed = parse_results(
            r#"{"results":[{"title":"no url"},{"url":"https://a.example/x","title":"T","content":"C"}]}"#,
        )
        .unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].url, "https://a.example/x");
    }

    #[tokio::test]
    async fn never_follows_redirects() {
        let secret_hit = Arc::new(Mutex::new(false));
        let flag = Arc::clone(&secret_hit);
        let secret = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let secret_addr = secret.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = secret.accept().await {
                *flag.lock().unwrap() = true;
                let _ = sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\nsecret").await;
            }
        });

        let resp = format!(
            "HTTP/1.1 302 Found\r\nLocation: http://{secret_addr}/x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let (addr, _captured) = spawn_http(resp.into_bytes()).await;
        let endpoint = format!("http://{addr}/search");
        let backend =
            TavilyBackend::for_test_endpoint("test-key-123".into(), &endpoint, MAX_TAVILY_RESPONSE_BYTES).unwrap();

        let err = backend.search("q", 1).await.unwrap_err();
        assert!(err.contains("302"), "{err}");
        assert!(!*secret_hit.lock().unwrap(), "redirect target was contacted");
    }

    #[tokio::test]
    async fn debug_and_echoed_error_detail_never_leak_api_key() {
        let key = "tvly-secret-test-key-123456";
        let (addr, _captured) =
            spawn_http(json_response("401 Unauthorized", &format!(r#"{{"detail":"invalid token {key}"}}"#))).await;
        let endpoint = format!("http://{addr}/search");
        let backend = TavilyBackend::for_test_endpoint(key.into(), &endpoint, MAX_TAVILY_RESPONSE_BYTES).unwrap();

        let dbg = format!("{backend:?}");
        assert!(dbg.contains("<redacted>"), "{dbg}");
        assert!(!dbg.contains(key), "{dbg}");

        let err = backend.search("q", 1).await.unwrap_err();
        assert!(err.contains("401"), "{err}");
        assert!(err.contains("[REDACTED]"), "{err}");
        assert!(!err.contains(key), "{err}");
    }

    #[tokio::test]
    async fn rejects_oversized_search_responses() {
        let big = format!(r#"{{"results":[{{"url":"https://a.example","content":"{}"}}]}}"#, "a".repeat(2048));
        let (addr, _captured) = spawn_http(json_response("200 OK", &big)).await;
        let endpoint = format!("http://{addr}/search");
        let backend = TavilyBackend::for_test_endpoint("test-key-123".into(), &endpoint, 512).unwrap();

        let err = backend.search("q", 1).await.unwrap_err();
        assert!(err.contains("exceeded 512 bytes"), "{err}");
    }
}
