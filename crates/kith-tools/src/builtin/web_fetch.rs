use crate::tool::*;
use async_trait::async_trait;
use futures::StreamExt;
use kith_protocol::permission::Risk;
use reqwest::{Client, Url, header, redirect};
use serde_json::{Value, json};
use std::time::Duration;

/// Default output character cap returned directly to the model.
pub const DEFAULT_WEB_FETCH_MAX_CHARS: usize = 20_000;

/// Hard upper bound on `max_chars` accepted by [`WebFetchTool`].
pub const MAX_WEB_FETCH_CHARS: usize = 30_000;

/// Maximum raw response body bytes read before stopping the stream.
pub const MAX_WEB_FETCH_BYTES: usize = 2 * 1024 * 1024;

/// Default request timeout in milliseconds.
pub const DEFAULT_WEB_FETCH_TIMEOUT_MS: u64 = 30_000;

/// Maximum request timeout in milliseconds.
pub const MAX_WEB_FETCH_TIMEOUT_MS: u64 = 60_000;

const MAX_REDIRECTS: usize = 5;

/// Fetch an HTTP(S) page and convert HTML responses into readable plain text.
pub struct WebFetchTool;

fn parse_and_validate_url(raw: &str) -> Result<Url, ToolError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ToolError::InvalidInput("url must not be empty".into()));
    }
    let url = Url::parse(trimmed).map_err(|e| ToolError::InvalidInput(format!("invalid url `{trimmed}`: {e}")))?;
    match url.scheme() {
        "http" | "https" => {}
        other => {
            return Err(ToolError::InvalidInput(format!("unsupported url scheme `{other}`; only http/https allowed")));
        }
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err(ToolError::InvalidInput(format!("url `{trimmed}` is missing a host")));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ToolError::InvalidInput("embedded credentials in url are not allowed".into()));
    }
    Ok(url)
}

fn build_client(timeout: Duration) -> Result<Client, ToolError> {
    let policy = redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= MAX_REDIRECTS {
            attempt.error("too many redirects")
        } else if !matches!(attempt.url().scheme(), "http" | "https") {
            attempt.error("redirect to non-http(s) scheme blocked")
        } else {
            attempt.follow()
        }
    });
    Client::builder()
        .timeout(timeout)
        .redirect(policy)
        .user_agent(concat!("kith/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))
}

#[async_trait]
impl Tool for WebFetchTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "web_fetch".into(),
            description: "Fetch an HTTP(S) URL and return readable text (HTML stripped, output capped).".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "url": { "type": "string" },
                    "max_chars": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_WEB_FETCH_CHARS
                    },
                    "timeout_ms": {
                        "type": "integer",
                        "minimum": 100,
                        "maximum": MAX_WEB_FETCH_TIMEOUT_MS
                    }
                },
                "required": ["url"]
            }),
            read_only: false,
        }
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let url = parse_and_validate_url(str_field(input, "url")?)?;
        Ok(ActionAssessment {
            action: "net.fetch".into(),
            resource: url.to_string(),
            risk: Risk::Exec,
            summary: format!("Fetch {url}"),
        })
    }

    async fn call(&self, input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let url = parse_and_validate_url(str_field(&input, "url")?)?;
        let max_chars = input
            .get("max_chars")
            .and_then(Value::as_u64)
            .map(|n| (n as usize).clamp(1, MAX_WEB_FETCH_CHARS))
            .unwrap_or(DEFAULT_WEB_FETCH_MAX_CHARS);
        let timeout_ms = input
            .get("timeout_ms")
            .and_then(Value::as_u64)
            .map(|n| n.clamp(100, MAX_WEB_FETCH_TIMEOUT_MS))
            .unwrap_or(DEFAULT_WEB_FETCH_TIMEOUT_MS);

        let client = build_client(Duration::from_millis(timeout_ms))?;
        let work = fetch_text(&client, url, max_chars);

        tokio::select! {
            _ = ctx.cancel.cancelled() => Err(ToolError::Cancelled),
            res = work => res,
        }
    }
}

async fn fetch_text(client: &Client, url: Url, max_chars: usize) -> Result<ToolOutput, ToolError> {
    let resp = match client
        .get(url.clone())
        .header(header::ACCEPT, "text/html,application/xhtml+xml,text/plain,application/json;q=0.9,*/*;q=0.5")
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => return Ok(ToolOutput::err(format!("fetch failed for {url}: {e}"))),
    };

    let final_url = resp.url().clone();
    let status = resp.status();
    let content_type =
        resp.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    let mime = content_type.split(';').next().unwrap_or("").trim();

    if !status.is_success() {
        return Ok(ToolOutput::err(format!("HTTP {} for {final_url}", status.as_u16())));
    }

    if is_binary_mime(mime) {
        return Ok(ToolOutput::err(format!(
            "refusing to return binary response ({mime}) from {final_url}; download with a dedicated tool instead"
        )));
    }

    let mut bytes = Vec::new();
    let mut bytes_truncated = false;
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = match chunk {
            Ok(c) => c,
            Err(e) => return Ok(ToolOutput::err(format!("error reading response body from {final_url}: {e}"))),
        };
        let remaining = MAX_WEB_FETCH_BYTES.saturating_sub(bytes.len());
        if chunk.len() > remaining {
            bytes.extend_from_slice(&chunk[..remaining]);
            bytes_truncated = true;
            break;
        }
        bytes.extend_from_slice(&chunk);
    }

    if bytes.iter().take(4096).any(|&b| b == 0) {
        return Ok(ToolOutput::err(format!("response from {final_url} appears to be binary data")));
    }

    let raw_text = String::from_utf8_lossy(&bytes);
    let is_html = mime == "text/html" || mime == "application/xhtml+xml" || looks_like_html(&raw_text);

    let (title, body) = if is_html { html_to_text(&raw_text) } else { (None, raw_text.into_owned()) };

    let mut full = String::new();
    full.push_str(&format!("URL: {final_url}\n"));
    if let Some(title) = title.filter(|t| !t.is_empty()) {
        full.push_str(&format!("Title: {title}\n"));
    }
    full.push('\n');
    full.push_str(body.trim());

    let (prefix, total_chars) = truncate_chars(&full, max_chars);
    let mut display = if total_chars > max_chars {
        let spill_note = match spill_to_temp("web_fetch", &full) {
            Ok(path) => format!("; full text saved to {}", path.display()),
            Err(_) => String::new(),
        };
        format!("{prefix}\n[output truncated to {max_chars} chars (total {total_chars}){spill_note}]")
    } else {
        full
    };

    if bytes_truncated {
        display.push_str(&format!("\n[response body capped at {MAX_WEB_FETCH_BYTES} bytes]"));
    }

    Ok(ToolOutput::ok(display))
}

fn is_binary_mime(mime: &str) -> bool {
    mime.starts_with("image/")
        || mime.starts_with("audio/")
        || mime.starts_with("video/")
        || mime.starts_with("font/")
        || matches!(
            mime,
            "application/octet-stream"
                | "application/pdf"
                | "application/zip"
                | "application/gzip"
                | "application/x-tar"
                | "application/wasm"
        )
}

fn looks_like_html(text: &str) -> bool {
    let head = text.trim_start();
    let lower: String = head.chars().take(32).collect::<String>().to_ascii_lowercase();
    lower.starts_with("<!doctype html") || lower.starts_with("<html")
}

/// Convert an HTML document into clean plain text and extract its `<title>` when present.
pub fn html_to_text(html: &str) -> (Option<String>, String) {
    let bytes = html.as_bytes();
    let mut i = 0;
    let mut skip_tag: Option<&'static str> = None;
    let mut in_title = false;
    let mut in_pre = false;
    let mut title = String::new();
    let mut out = String::new();

    while i < bytes.len() {
        if bytes[i] == b'<' {
            // HTML comment `<!-- ... -->`
            if html[i..].starts_with("<!--") {
                if let Some(end) = html[i + 4..].find("-->") {
                    i += 4 + end + 3;
                } else {
                    break;
                }
                continue;
            }
            let Some(close_rel) = html[i + 1..].find('>') else {
                break;
            };
            let tag_inner = &html[i + 1..i + 1 + close_rel];
            i += close_rel + 2;

            let trimmed = tag_inner.trim();
            if trimmed.is_empty() || trimmed.starts_with('!') || trimmed.starts_with('?') {
                continue;
            }
            let is_closing = trimmed.starts_with('/');
            let name_part = trimmed.trim_start_matches('/').trim_end_matches('/');
            let tag_name = name_part
                .split(|c: char| c.is_ascii_whitespace() || c == '/')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();

            if let Some(active_skip) = skip_tag {
                if is_closing && tag_name == active_skip {
                    skip_tag = None;
                }
                continue;
            }

            match tag_name.as_str() {
                "script" if !is_closing => skip_tag = Some("script"),
                "style" if !is_closing => skip_tag = Some("style"),
                "noscript" if !is_closing => skip_tag = Some("noscript"),
                "svg" if !is_closing => skip_tag = Some("svg"),
                "template" if !is_closing => skip_tag = Some("template"),
                "title" => in_title = !is_closing,
                "pre" => {
                    in_pre = !is_closing;
                    push_newline(&mut out, 2);
                }
                "br" => out.push('\n'),
                "hr" => {
                    push_newline(&mut out, 2);
                    out.push_str("---\n");
                }
                "li" if !is_closing => {
                    push_newline(&mut out, 1);
                    out.push_str("- ");
                }
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "blockquote" => {
                    push_newline(&mut out, 2);
                }
                "div" | "section" | "article" | "header" | "footer" | "nav" | "main" | "aside" | "ul" | "ol" | "dl"
                | "dt" | "dd" | "tr" | "table" => {
                    push_newline(&mut out, 1);
                }
                "td" | "th" if is_closing => out.push('\t'),
                _ => {}
            }
            continue;
        }

        // Consume text until next `<`.
        let next_tag = html[i..].find('<').map(|rel| i + rel).unwrap_or(html.len());
        let chunk = &html[i..next_tag];
        i = next_tag;

        if skip_tag.is_some() {
            continue;
        }

        let decoded = decode_html_entities(chunk);
        if in_title {
            append_collapsed_inline(&mut title, &decoded);
        } else if in_pre {
            out.push_str(&decoded);
        } else {
            append_collapsed_inline(&mut out, &decoded);
        }
    }

    let clean_title = title.trim().to_owned();
    let clean_body = normalize_lines(&out);
    ((!clean_title.is_empty()).then_some(clean_title), clean_body)
}

fn push_newline(out: &mut String, count: usize) {
    if out.is_empty() {
        return;
    }
    let trimmed_len = out.trim_end_matches([' ', '\t']).len();
    out.truncate(trimmed_len);
    let existing = out.bytes().rev().take_while(|&b| b == b'\n').count();
    for _ in existing..count {
        out.push('\n');
    }
}

fn append_collapsed_inline(out: &mut String, text: &str) {
    let mut prev_space = out.is_empty() || out.ends_with([' ', '\n', '\t']);
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
}

fn normalize_lines(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut blank_run = 0usize;
    for line in raw.lines() {
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !out.is_empty() {
                out.push('\n');
            }
        } else {
            blank_run = 0;
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(trimmed);
        }
    }
    out
}

fn decode_html_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        if let Some(semi) = rest[1..].find(';').filter(|&pos| pos <= 12) {
            let entity = &rest[1..1 + semi];
            if let Some(decoded) = decode_one_entity(entity) {
                out.push_str(&decoded);
                rest = &rest[1 + semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &rest[1..];
    }
    out.push_str(rest);
    out
}

fn decode_one_entity(entity: &str) -> Option<String> {
    if let Some(num) = entity.strip_prefix('#') {
        let code = if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
            u32::from_str_radix(hex, 16).ok()?
        } else {
            num.parse::<u32>().ok()?
        };
        return char::from_u32(code).map(|c| c.to_string());
    }
    let mapped = match entity {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => " ",
        "mdash" => "—",
        "ndash" => "–",
        "hellip" => "…",
        "copy" => "©",
        _ => return None,
    };
    Some(mapped.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::ids::SessionId;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio_util::sync::CancellationToken;

    async fn spawn_http_once(response: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 2048];
                let _ = sock.read(&mut buf).await;
                let _ = sock.write_all(&response).await;
                let _ = sock.shutdown().await;
            }
        });
        format!("http://{addr}/page")
    }

    #[test]
    fn assess_declares_net_fetch_exec_risk_and_rejects_bad_schemes() {
        let ctx = ToolContext::new(SessionId::new("s"), ".".into(), CancellationToken::new());
        let ok = WebFetchTool.assess(&json!({"url": "https://example.com/docs"}), &ctx).unwrap();
        assert_eq!(ok.action, "net.fetch");
        assert_eq!(ok.resource, "https://example.com/docs");
        assert_eq!(ok.risk, Risk::Exec);
        assert!(!WebFetchTool.spec().read_only);

        assert!(WebFetchTool.assess(&json!({"url": "file:///etc/passwd"}), &ctx).is_err());
        assert!(WebFetchTool.assess(&json!({"url": "ftp://example.com/a"}), &ctx).is_err());
        assert!(WebFetchTool.assess(&json!({"url": "https://user:pass@example.com/"}), &ctx).is_err());
    }

    #[test]
    fn html_to_text_extracts_title_strips_scripts_and_decodes_entities() {
        let html = r#"<!doctype html>
<html>
  <head>
    <title>Kith &amp; Docs</title>
    <style>body { color: red; }</style>
    <script>console.log("secret");</script>
  </head>
  <body>
    <h1>Welcome</h1>
    <p>Hello &lt;world&gt; &#x27;ok&#39;!</p>
    <ul><li>One</li><li>Two</li></ul>
  </body>
</html>"#;
        let (title, body) = html_to_text(html);
        assert_eq!(title.as_deref(), Some("Kith & Docs"));
        assert!(body.contains("Welcome"));
        assert!(body.contains("Hello <world> 'ok'!"));
        assert!(body.contains("- One\n- Two"));
        assert!(!body.contains("console.log"));
        assert!(!body.contains("color: red"));
    }

    #[tokio::test]
    async fn fetches_html_and_caps_output_chars() {
        let body =
            format!("<html><head><title>Demo</title></head><body><p>{}</p></body></html>", "hello world ".repeat(100));
        let raw = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let url = spawn_http_once(raw.into_bytes()).await;
        let ctx = ToolContext::new(SessionId::new("s"), std::env::temp_dir(), CancellationToken::new());

        let out = WebFetchTool.call(json!({"url": url, "max_chars": 120}), &ctx).await.unwrap();
        assert!(!out.is_error, "{}", out.content);
        assert!(out.content.contains("Title: Demo"));
        assert!(out.content.contains("output truncated to 120 chars"));

        let marker = "full text saved to ";
        let start = out.content.find(marker).expect("missing spill path") + marker.len();
        let end = out.content[start..].find(']').expect("missing closing bracket") + start;
        let spill = &out.content[start..end];
        let saved = std::fs::read_to_string(spill).unwrap();
        assert!(saved.len() > 500);
        let _ = std::fs::remove_file(spill);
    }

    #[tokio::test]
    async fn rejects_binary_content_and_reports_http_errors_recoverably() {
        let bin =
            b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: 4\r\nConnection: close\r\n\r\n\x89PNG"
                .to_vec();
        let bin_url = spawn_http_once(bin).await;
        let ctx = ToolContext::new(SessionId::new("s"), std::env::temp_dir(), CancellationToken::new());
        let out = WebFetchTool.call(json!({"url": bin_url}), &ctx).await.unwrap();
        assert!(out.is_error);
        assert!(out.content.contains("binary"));

        let not_found =
            b"HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found"
                .to_vec();
        let err_url = spawn_http_once(not_found).await;
        let out = WebFetchTool.call(json!({"url": err_url}), &ctx).await.unwrap();
        assert!(out.is_error);
        assert!(out.content.contains("HTTP 404"));
    }

    #[tokio::test]
    async fn respects_cancellation_token() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let _server = tokio::spawn(async move {
            if let Ok((_sock, _)) = listener.accept().await {
                tokio::time::sleep(Duration::from_secs(10)).await;
            }
        });

        let cancel = CancellationToken::new();
        let cancel_clone = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            cancel_clone.cancel();
        });

        let ctx = ToolContext::new(SessionId::new("s"), std::env::temp_dir(), cancel);
        let err = WebFetchTool.call(json!({"url": format!("http://{addr}/slow")}), &ctx).await.unwrap_err();
        assert!(matches!(err, ToolError::Cancelled));
    }
}
