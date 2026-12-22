//! Web search: query a search backend and return titles, URLs and snippets.

mod tavily;

use crate::builtin::web_fetch::{WebFetchPolicy, parse_and_validate_url, validate_url_policy};
use crate::tool::*;
use async_trait::async_trait;
use kith_protocol::permission::Risk;
use serde_json::{Value, json};
use std::sync::Arc;

pub use tavily::TavilyBackend;

/// Default number of results requested per search.
pub const DEFAULT_WEB_SEARCH_MAX_RESULTS: usize = 5;

/// Hard upper bound on `max_results` accepted by [`WebSearchTool`] (Tavily returns at most 20).
pub const MAX_WEB_SEARCH_RESULTS: usize = 20;

/// Maximum query length accepted by [`WebSearchTool`].
pub const MAX_WEB_SEARCH_QUERY_CHARS: usize = 1024;

/// Output character cap returned directly to the model; the rest spills to a temp file.
pub const MAX_WEB_SEARCH_CHARS: usize = 20_000;

/// One search hit: title, URL and a short snippet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResult {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

/// Pluggable search provider. `web_search` ships the Tavily backend; other providers can be added
/// behind this trait later (2026-12-17 Johnny decision).
#[async_trait]
pub trait SearchBackend: Send + Sync {
    /// Run `query` and return at most `max_results` hits. Errors are recoverable strings the tool
    /// surfaces to the model; implementations must never include API keys in them.
    async fn search(&self, query: &str, max_results: usize) -> Result<Vec<SearchResult>, String>;
}

/// Search the web through a [`SearchBackend`] and return a capped result listing.
#[derive(Clone)]
pub struct WebSearchTool {
    policy: WebFetchPolicy,
    backend: Arc<dyn SearchBackend>,
}

impl WebSearchTool {
    /// Build the tool around the Tavily backend. `policy` carries the `web_fetch` domain allowlist
    /// and SSRF settings: it filters result URLs. The fixed provider endpoint is not subject to
    /// that policy or local DNS pinning; redirects are disabled.
    pub fn tavily(api_key: String, policy: WebFetchPolicy) -> Result<Self, ToolError> {
        Ok(Self::with_backend(policy, Arc::new(TavilyBackend::new(api_key)?)))
    }

    /// Build the Tavily tool with an explicit proxy, retaining discovery when the URL is blank.
    pub fn tavily_with_proxy(
        api_key: String,
        policy: WebFetchPolicy,
        proxy_url: Option<&str>,
    ) -> Result<Self, ToolError> {
        Ok(Self::with_backend(policy, Arc::new(TavilyBackend::with_proxy(api_key, proxy_url)?)))
    }

    pub fn with_backend(policy: WebFetchPolicy, backend: Arc<dyn SearchBackend>) -> Self {
        Self { policy, backend }
    }
}

fn validated_query(input: &Value) -> Result<String, ToolError> {
    let raw = str_field(input, "query")?.trim();
    if raw.is_empty() {
        return Err(ToolError::InvalidInput("query must not be empty".into()));
    }
    if raw.chars().count() > MAX_WEB_SEARCH_QUERY_CHARS {
        return Err(ToolError::InvalidInput(format!("query is longer than {MAX_WEB_SEARCH_QUERY_CHARS} chars")));
    }
    Ok(raw.to_owned())
}

fn one_line(query: &str) -> String {
    query.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[async_trait]
impl Tool for WebSearchTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "web_search".into(),
            description: "Search the web and return titles, URLs and snippets (output capped).".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "max_results": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_WEB_SEARCH_RESULTS
                    }
                },
                "required": ["query"]
            }),
            read_only: false,
        }
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let query = validated_query(input)?;
        Ok(ActionAssessment {
            action: "net.search".into(),
            resource: query.clone(),
            risk: Risk::Exec,
            summary: format!("Search the web for {}", one_line(&query)),
        })
    }

    async fn call(&self, input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let query = validated_query(&input)?;
        let max_results = match input.get("max_results") {
            None | Some(Value::Null) => DEFAULT_WEB_SEARCH_MAX_RESULTS,
            Some(v) => {
                let n = v
                    .as_u64()
                    .ok_or_else(|| ToolError::InvalidInput("max_results must be a non-negative integer".into()))?;
                usize::try_from(n).unwrap_or(MAX_WEB_SEARCH_RESULTS).clamp(1, MAX_WEB_SEARCH_RESULTS)
            }
        };

        let results = tokio::select! {
            _ = ctx.cancel.cancelled() => return Err(ToolError::Cancelled),
            res = self.backend.search(&query, max_results) => match res {
                Ok(results) => results,
                Err(msg) => return Ok(ToolOutput::err(format!("web_search failed: {msg}"))),
            },
        };

        // Result URLs go through the same URL and domain policy as `web_fetch`; no DNS lookup here
        // because results are text, and `web_fetch` re-checks them if the model follows up.
        let mut kept = Vec::new();
        let mut omitted = 0usize;
        for hit in results {
            match parse_and_validate_url(&hit.url).and_then(|url| validate_url_policy(&url, &self.policy)) {
                Ok(()) => kept.push(hit),
                Err(_) => omitted += 1,
            }
        }

        let mut full = format!("Search results for {}:\n", one_line(&query));
        if kept.is_empty() {
            full.push_str("\n(no results)\n");
        }
        for (idx, hit) in kept.iter().enumerate() {
            let title = if hit.title.is_empty() { hit.url.as_str() } else { hit.title.as_str() };
            let n = idx + 1;
            full.push_str(&format!("\n{n}. {title}\n{}\n", hit.url));
            if !hit.snippet.is_empty() {
                full.push_str(&format!("{}\n", hit.snippet));
            }
        }
        if omitted > 0 {
            full.push_str(&format!("\n[{omitted} results omitted by the domain allowlist or blocked addresses]\n"));
        }

        let (prefix, total_chars) = truncate_chars(&full, MAX_WEB_SEARCH_CHARS);
        if total_chars > MAX_WEB_SEARCH_CHARS {
            let spill_note = match spill_to_temp("web_search", &full) {
                Ok(path) => format!("; full text saved to {}", path.display()),
                Err(_) => String::new(),
            };
            return Ok(ToolOutput::ok(format!(
                "{prefix}\n[output truncated to {MAX_WEB_SEARCH_CHARS} chars (total {total_chars}){spill_note}]"
            )));
        }
        Ok(ToolOutput::ok(full))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::ids::SessionId;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tokio_util::sync::CancellationToken;

    #[derive(Default)]
    struct MockBackend {
        results: Vec<SearchResult>,
        error: Option<String>,
        delay: Option<Duration>,
        captured: Option<CapturedQuery>,
    }

    type CapturedQuery = Arc<Mutex<Option<(String, usize)>>>;

    #[async_trait]
    impl SearchBackend for MockBackend {
        async fn search(&self, query: &str, max_results: usize) -> Result<Vec<SearchResult>, String> {
            if let Some(captured) = &self.captured {
                *captured.lock().unwrap() = Some((query.to_owned(), max_results));
            }
            if let Some(delay) = self.delay {
                tokio::time::sleep(delay).await;
            }
            match &self.error {
                Some(err) => Err(err.clone()),
                None => Ok(self.results.clone()),
            }
        }
    }

    fn hit(n: usize) -> SearchResult {
        SearchResult {
            title: format!("Hit {n}"),
            url: format!("https://example.com/{n}"),
            snippet: format!("snippet {n}"),
        }
    }

    fn tool(policy: WebFetchPolicy, backend: MockBackend) -> WebSearchTool {
        WebSearchTool::with_backend(policy, Arc::new(backend))
    }

    fn ctx() -> ToolContext {
        ToolContext::new(SessionId::new("s"), std::env::temp_dir(), CancellationToken::new())
    }

    #[test]
    fn assess_declares_net_search_and_rejects_bad_queries() {
        let tool = tool(WebFetchPolicy::default(), MockBackend::default());
        let ok = tool.assess(&json!({"query": "  rust ownership  "}), &ctx()).unwrap();
        assert_eq!(ok.action, "net.search");
        assert_eq!(ok.resource, "rust ownership");
        assert_eq!(ok.risk, Risk::Exec);
        assert_eq!(ok.summary, "Search the web for rust ownership");
        assert!(!tool.spec().read_only);

        assert!(tool.assess(&json!({"query": "   "}), &ctx()).is_err());
        assert!(tool.assess(&json!({}), &ctx()).is_err());
        assert!(tool.assess(&json!({"query": "x".repeat(2000)}), &ctx()).is_err());
    }

    #[tokio::test]
    async fn returns_numbered_results_and_clamps_max_results() {
        let captured = Arc::new(Mutex::new(None));
        let backend = MockBackend {
            results: vec![hit(1), hit(2)],
            captured: Some(Arc::clone(&captured)),
            ..MockBackend::default()
        };
        let out = tool(WebFetchPolicy::default(), backend)
            .call(json!({"query": "rust ownership", "max_results": 999}), &ctx())
            .await
            .unwrap();
        assert!(!out.is_error, "{}", out.content);
        assert!(out.content.contains("Search results for rust ownership:"), "{}", out.content);
        assert!(out.content.contains("1. Hit 1"));
        assert!(out.content.contains("https://example.com/1"));
        assert!(out.content.contains("snippet 1"));
        assert!(out.content.contains("2. Hit 2"));
        assert_eq!(*captured.lock().unwrap(), Some(("rust ownership".into(), MAX_WEB_SEARCH_RESULTS)));

        let captured = Arc::new(Mutex::new(None));
        let backend = MockBackend { captured: Some(Arc::clone(&captured)), ..MockBackend::default() };
        tool(WebFetchPolicy::default(), backend).call(json!({"query": "q"}), &ctx()).await.unwrap();
        assert_eq!(*captured.lock().unwrap(), Some(("q".into(), DEFAULT_WEB_SEARCH_MAX_RESULTS)));

        let captured = Arc::new(Mutex::new(None));
        let backend = MockBackend { captured: Some(Arc::clone(&captured)), ..MockBackend::default() };
        tool(WebFetchPolicy::default(), backend).call(json!({"query": "q", "max_results": 0}), &ctx()).await.unwrap();
        assert_eq!(*captured.lock().unwrap(), Some(("q".into(), 1)));

        let err = tool(WebFetchPolicy::default(), MockBackend::default())
            .call(json!({"query": "q", "max_results": -1}), &ctx())
            .await
            .unwrap_err();
        assert!(matches!(err, ToolError::InvalidInput(_)));
        let err = tool(WebFetchPolicy::default(), MockBackend::default())
            .call(json!({"query": "q", "max_results": "5"}), &ctx())
            .await
            .unwrap_err();
        assert!(matches!(err, ToolError::InvalidInput(_)));
    }

    #[tokio::test]
    async fn filters_result_urls_with_allowlist_and_blocked_addresses() {
        let policy = WebFetchPolicy::with_allowed_domains(vec!["docs.rs".into(), "*.rust-lang.org".into()]);
        let results = vec![
            SearchResult { title: "Tokio".into(), url: "https://docs.rs/tokio/".into(), snippet: "async".into() },
            SearchResult {
                title: "The Book".into(),
                url: "https://doc.rust-lang.org/book/".into(),
                snippet: "ownership".into(),
            },
            SearchResult { title: "Evil".into(), url: "https://evil.example.org/p".into(), snippet: "x".into() },
            SearchResult {
                title: "Metadata".into(),
                url: "http://169.254.169.254/latest/meta-data/".into(),
                snippet: "x".into(),
            },
            SearchResult { title: "Passwd".into(), url: "file:///etc/passwd".into(), snippet: "x".into() },
            SearchResult { title: "Creds".into(), url: "https://user:pass@example.com/".into(), snippet: "x".into() },
        ];
        let out = tool(policy, MockBackend { results, ..MockBackend::default() })
            .call(json!({"query": "q"}), &ctx())
            .await
            .unwrap();
        assert!(!out.is_error, "{}", out.content);
        assert!(out.content.contains("1. Tokio"), "{}", out.content);
        assert!(out.content.contains("2. The Book"), "{}", out.content);
        assert!(!out.content.contains("evil.example.org"), "{}", out.content);
        assert!(!out.content.contains("169.254"), "{}", out.content);
        assert!(!out.content.contains("passwd"), "{}", out.content);
        assert!(!out.content.contains("example.com/"), "{}", out.content);
        assert!(
            out.content.contains("[4 results omitted by the domain allowlist or blocked addresses]"),
            "{}",
            out.content
        );
    }

    #[tokio::test]
    async fn caps_output_and_spills_to_temp_file() {
        let big = "x".repeat(3_000);
        let results = (1..=10)
            .map(|n| SearchResult {
                title: format!("Hit {n}"),
                url: format!("https://example.com/{n}"),
                snippet: big.clone(),
            })
            .collect();
        let out = tool(WebFetchPolicy::default(), MockBackend { results, ..MockBackend::default() })
            .call(json!({"query": "q"}), &ctx())
            .await
            .unwrap();
        assert!(!out.is_error, "{}", out.content);
        assert!(out.content.contains("output truncated to 20000 chars"), "{}", out.content);

        let marker = "full text saved to ";
        let start = out.content.find(marker).expect("missing spill path") + marker.len();
        let end = out.content[start..].find(']').expect("missing closing bracket") + start;
        let spill = &out.content[start..end];
        let saved = std::fs::read_to_string(spill).unwrap();
        assert!(saved.len() > 20_000);
        let _ = std::fs::remove_file(spill);
    }

    #[tokio::test]
    async fn backend_errors_are_recoverable_and_empty_results_are_not_errors() {
        let backend = MockBackend { error: Some("search request failed: boom".into()), ..MockBackend::default() };
        let out = tool(WebFetchPolicy::default(), backend).call(json!({"query": "q"}), &ctx()).await.unwrap();
        assert!(out.is_error);
        assert!(out.content.contains("web_search failed: search request failed: boom"), "{}", out.content);

        let out =
            tool(WebFetchPolicy::default(), MockBackend::default()).call(json!({"query": "q"}), &ctx()).await.unwrap();
        assert!(!out.is_error, "{}", out.content);
        assert!(out.content.contains("(no results)"), "{}", out.content);
    }

    #[tokio::test]
    async fn respects_cancellation_token() {
        let backend = MockBackend { delay: Some(Duration::from_secs(10)), ..MockBackend::default() };
        let cancel = CancellationToken::new();
        let cancel_clone = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            cancel_clone.cancel();
        });
        let ctx = ToolContext::new(SessionId::new("s"), std::env::temp_dir(), cancel);
        let err = tool(WebFetchPolicy::default(), backend).call(json!({"query": "q"}), &ctx).await.unwrap_err();
        assert!(matches!(err, ToolError::Cancelled));
    }
}
