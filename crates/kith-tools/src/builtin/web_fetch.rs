use crate::tool::*;
use async_trait::async_trait;
use futures::StreamExt;
use kith_protocol::permission::Risk;
use reqwest::{Client, Url, header, redirect};
use serde_json::{Value, json};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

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

/// Supplies the current proxy URL for each outgoing request.
pub type ProxySource = Arc<dyn Fn() -> Result<Option<String>, ToolError> + Send + Sync>;

/// URL and local DNS checks applied by [`WebFetchTool`].
///
/// These checks do not constrain a proxy's independent DNS resolution or the final destination
/// behind TUN Fake-IP DNS. DNS answers in the benchmarking range are deliberately accepted for
/// TUN compatibility, although the same IPs are rejected as literal URL hosts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebFetchPolicy {
    /// Enforce `allowed_domains` even when the list is empty (blocks all hosts).
    pub enforce_allowlist: bool,
    /// Optional domain allowlist (exact host like `docs.rs` or wildcard subdomain `*.rust-lang.org`).
    /// When `enforce_allowlist` is false and this list is empty, any public host is allowed while
    /// loopback, private, link-local, and cloud metadata addresses remain blocked.
    pub allowed_domains: Vec<String>,
    pub(crate) block_private_ips: bool,
    #[cfg(test)]
    pub(crate) allowed_test_loopback_port: Option<u16>,
}

impl Default for WebFetchPolicy {
    fn default() -> Self {
        Self {
            enforce_allowlist: false,
            allowed_domains: Vec::new(),
            block_private_ips: true,
            #[cfg(test)]
            allowed_test_loopback_port: None,
        }
    }
}

impl WebFetchPolicy {
    pub fn with_allowed_domains(allowed_domains: Vec<String>) -> Self {
        let enforce_allowlist = !allowed_domains.is_empty();
        Self { enforce_allowlist, allowed_domains, ..Self::default() }
    }

    /// Enforce an explicit domain allowlist (an empty list denies every host).
    pub fn with_allowlist(allowed_domains: Vec<String>) -> Self {
        Self { enforce_allowlist: true, allowed_domains, ..Self::default() }
    }
}

#[async_trait]
pub(crate) trait HostResolver: Send + Sync {
    async fn resolve(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, String>;
}

pub(crate) struct SystemResolver;

#[async_trait]
impl HostResolver for SystemResolver {
    async fn resolve(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
        tokio::net::lookup_host((host, port))
            .await
            .map(Iterator::collect)
            .map_err(|err| format!("dns lookup failed for `{host}`: {err}"))
    }
}

/// Fetch an HTTP(S) page and convert HTML responses into readable plain text.
#[derive(Clone)]
pub struct WebFetchTool {
    policy: WebFetchPolicy,
    resolver: Arc<dyn HostResolver>,
    proxy: Option<reqwest::Proxy>,
    proxy_source: Option<ProxySource>,
}

impl Default for WebFetchTool {
    fn default() -> Self {
        Self::with_policy(WebFetchPolicy::default())
    }
}

impl WebFetchTool {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_policy(policy: WebFetchPolicy) -> Self {
        Self { policy, resolver: Arc::new(SystemResolver), proxy: None, proxy_source: None }
    }

    /// Configure an explicit proxy, or preserve reqwest's proxy discovery for a missing or blank URL.
    ///
    /// Local DNS validation still runs, but a proxy may resolve the hostname independently; local
    /// DNS pinning cannot constrain that resolution. Only use a trusted proxy that enforces the
    /// required destination policy. This limitation also applies to discovered proxies and TUN DNS.
    pub fn with_policy_and_proxy(policy: WebFetchPolicy, proxy_url: Option<&str>) -> Result<Self, ToolError> {
        Ok(Self { policy, resolver: Arc::new(SystemResolver), proxy: parse_proxy(proxy_url)?, proxy_source: None })
    }

    /// Read the proxy once at the start of each call, leaving in-flight calls unchanged.
    pub fn with_proxy_source(mut self, source: ProxySource) -> Self {
        self.proxy_source = Some(source);
        self
    }

    #[cfg(test)]
    fn with_policy_and_resolver(policy: WebFetchPolicy, resolver: Arc<dyn HostResolver>) -> Self {
        Self { policy, resolver, proxy: None, proxy_source: None }
    }
}

fn normalize_host(raw: &str) -> String {
    raw.trim().trim_start_matches('[').trim_end_matches(']').trim_end_matches('.').to_ascii_lowercase()
}

/// Returns `true` if `host` matches at least one entry in `allowed_domains`.
///
/// Entries support exact hosts (`docs.rs`) and subdomain wildcards (`*.example.com` or `.example.com`).
pub fn host_matches_allowlist(host: &str, allowed_domains: &[String]) -> bool {
    let normalized = normalize_host(host);
    if normalized.is_empty() {
        return false;
    }
    allowed_domains.iter().any(|entry| {
        let pattern = normalize_host(entry);
        if pattern.is_empty() {
            return false;
        }
        if let Some(suffix) = pattern.strip_prefix("*.").or_else(|| pattern.strip_prefix('.')) {
            !suffix.is_empty()
                && normalized.len() > suffix.len()
                && normalized.ends_with(suffix)
                && normalized.as_bytes()[normalized.len() - suffix.len() - 1] == b'.'
        } else {
            normalized == pattern
        }
    })
}

fn is_blocked_hostname(host: &str) -> bool {
    let normalized = normalize_host(host);
    matches!(
        normalized.as_str(),
        "localhost" | "ip6-localhost" | "ip6-loopback" | "metadata.goog" | "metadata.google.internal" | "instance-data"
    ) || normalized.ends_with(".localhost")
        || normalized.ends_with(".local")
        || normalized.ends_with(".internal")
}

/// Returns `true` if `ip` is loopback, private, link-local, cloud metadata, or another
/// non-public / special-purpose address that `web_fetch` must not contact.
pub fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_blocked_ipv4(v4),
        IpAddr::V6(v6) => is_blocked_ipv6(v6),
    }
}

/// RFC 2544 benchmarking range (`198.18.0.0/15`), widely used by desktop TUN proxies
/// (Clash, Mihomo, Surge, sing-box) for Fake-IP DNS responses.
fn is_benchmark_fake_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            a == 198 && (b == 18 || b == 19)
        }
        IpAddr::V6(v6) => v6.to_ipv4_mapped().is_some_and(|v4| is_benchmark_fake_ip(IpAddr::V4(v4))),
    }
}

fn is_blocked_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    a == 0
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || (a == 100 && (64..=127).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || ip.is_documentation()
        || (a == 198 && (b == 18 || b == 19))
        || ip.is_multicast()
        || a >= 240
}

fn is_blocked_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_blocked_ipv4(v4);
    }
    if let Some(v4) = ip.to_ipv4() {
        return ip.is_unspecified() || ip.is_loopback() || is_blocked_ipv4(v4);
    }
    let seg = ip.segments();
    // NAT64 well-known prefix (64:ff9b::/96): inspect embedded IPv4 address.
    if seg[0] == 0x0064 && seg[1] == 0xff9b && seg[2] == 0 && seg[3] == 0 && seg[4] == 0 && seg[5] == 0 {
        let embedded = Ipv4Addr::new((seg[6] >> 8) as u8, seg[6] as u8, (seg[7] >> 8) as u8, seg[7] as u8);
        return is_blocked_ipv4(embedded);
    }
    // NAT64 local-use prefix (64:ff9b:1::/48).
    if seg[0] == 0x0064 && seg[1] == 0xff9b && seg[2] == 0x0001 {
        return true;
    }
    // 6to4 (2002::/16): inspect embedded IPv4 address.
    if seg[0] == 0x2002 {
        let embedded = Ipv4Addr::new((seg[1] >> 8) as u8, seg[1] as u8, (seg[2] >> 8) as u8, seg[2] as u8);
        return is_blocked_ipv4(embedded);
    }
    // Teredo (2001:0000::/32).
    if seg[0] == 0x2001 && seg[1] == 0 {
        return true;
    }
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_unique_local()
        || ip.is_unicast_link_local()
        // Deprecated site-local (fec0::/10).
        || (seg[0] & 0xffc0) == 0xfec0
        // Documentation (2001:db8::/32).
        || (seg[0] == 0x2001 && seg[1] == 0x0db8)
        // Discard-only (100::/64).
        || (seg[0] == 0x0100 && seg[1] == 0 && seg[2] == 0 && seg[3] == 0)
        // Benchmarking (2001:2::/48).
        || (seg[0] == 0x2001 && seg[1] == 0x0002 && seg[2] == 0)
}

pub(crate) fn parse_and_validate_url(raw: &str) -> Result<Url, ToolError> {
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

fn parse_ip_host(host: &str) -> Option<IpAddr> {
    normalize_host(host).parse::<IpAddr>().ok()
}

fn is_allowed_test_endpoint(ip: IpAddr, port: Option<u16>, policy: &WebFetchPolicy) -> bool {
    #[cfg(test)]
    {
        ip.is_loopback() && policy.allowed_test_loopback_port.is_some_and(|allowed| port == Some(allowed))
    }
    #[cfg(not(test))]
    {
        let _ = (ip, port, policy);
        false
    }
}

pub(crate) fn validate_url_policy(url: &Url, policy: &WebFetchPolicy) -> Result<(), ToolError> {
    let host_str = url.host_str().ok_or_else(|| ToolError::InvalidInput("url is missing a host".into()))?;
    if (policy.enforce_allowlist || !policy.allowed_domains.is_empty())
        && !host_matches_allowlist(host_str, &policy.allowed_domains)
    {
        return Err(ToolError::InvalidInput(format!("host `{host_str}` is not in the web_fetch domain allowlist")));
    }
    if !policy.block_private_ips {
        return Ok(());
    }
    if let Some(ip) = parse_ip_host(host_str) {
        if is_blocked_ip(ip) && !is_allowed_test_endpoint(ip, url.port_or_known_default(), policy) {
            return Err(ToolError::InvalidInput(format!("blocked private or restricted address `{ip}`")));
        }
        return Ok(());
    }
    if is_blocked_hostname(host_str) {
        return Err(ToolError::InvalidInput(format!("blocked restricted host `{host_str}`")));
    }
    Ok(())
}

pub(crate) fn parse_proxy(proxy_url: Option<&str>) -> Result<Option<reqwest::Proxy>, ToolError> {
    proxy_url
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(|raw| {
            let invalid = || ToolError::InvalidInput("invalid proxy URL".into());
            let url = Url::parse(raw).map_err(|_| invalid())?;
            if !matches!(url.scheme(), "http" | "https" | "socks5" | "socks5h") || url.host_str().is_none() {
                return Err(invalid());
            }
            reqwest::Proxy::all(url.as_str()).map_err(|_| invalid())
        })
        .transpose()
}

pub(crate) fn build_hop_client(
    timeout: Duration,
    pinned_host: Option<(&str, &[SocketAddr])>,
    no_proxy: bool,
    proxy: Option<&reqwest::Proxy>,
) -> Result<Client, ToolError> {
    let mut builder = Client::builder()
        .timeout(timeout)
        .redirect(redirect::Policy::none())
        .user_agent(concat!("kith/", env!("CARGO_PKG_VERSION")));
    if let Some(proxy) = proxy {
        builder = builder.proxy(proxy.clone());
    } else if no_proxy {
        builder = builder.no_proxy();
    }
    if let Some((host, addrs)) = pinned_host {
        builder = builder.resolve_to_addrs(host, addrs);
    }
    builder.build().map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))
}

/// Tests talk to raw loopback sockets; bypass any ambient HTTP proxy for those runs.
pub(crate) fn bypass_proxy_for_test(policy: &WebFetchPolicy) -> bool {
    #[cfg(test)]
    {
        policy.allowed_test_loopback_port.is_some() || !policy.block_private_ips
    }
    #[cfg(not(test))]
    {
        let _ = policy;
        false
    }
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
        validate_url_policy(&url, &self.policy)?;
        Ok(ActionAssessment {
            action: "net.fetch".into(),
            resource: url.to_string(),
            risk: Risk::Exec,
            summary: format!("Fetch {url}"),
        })
    }

    async fn call(&self, input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let url = parse_and_validate_url(str_field(&input, "url")?)?;
        validate_url_policy(&url, &self.policy)?;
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

        let dynamic_proxy = self
            .proxy_source
            .as_ref()
            .map(|source| source().and_then(|url| parse_proxy(url.as_deref())))
            .transpose()?;
        let proxy = dynamic_proxy.as_ref().unwrap_or(&self.proxy);
        let work = fetch_text(
            &self.policy,
            self.resolver.as_ref(),
            proxy.as_ref(),
            url,
            max_chars,
            Duration::from_millis(timeout_ms),
        );

        tokio::select! {
            _ = ctx.cancel.cancelled() => Err(ToolError::Cancelled),
            res = work => res,
        }
    }
}

pub(crate) async fn resolve_and_validate(
    url: &Url,
    policy: &WebFetchPolicy,
    resolver: &dyn HostResolver,
) -> Result<Option<(String, Vec<SocketAddr>)>, String> {
    validate_url_policy(url, policy).map_err(|err| err.to_string())?;
    let host_str = url.host_str().ok_or_else(|| format!("url `{url}` is missing a host"))?;
    let port = url.port_or_known_default().ok_or_else(|| format!("unable to determine port for `{url}`"))?;
    if let Some(ip) = parse_ip_host(host_str) {
        if policy.block_private_ips && is_blocked_ip(ip) && !is_allowed_test_endpoint(ip, Some(port), policy) {
            return Err(format!("blocked private or restricted address `{ip}`"));
        }
        return Ok(None);
    }
    let addrs = resolver.resolve(host_str, port).await?;
    if addrs.is_empty() {
        return Err(format!("dns lookup returned no addresses for `{host_str}`"));
    }
    if policy.block_private_ips {
        for addr in &addrs {
            if is_blocked_ip(addr.ip())
                && !is_benchmark_fake_ip(addr.ip())
                && !is_allowed_test_endpoint(addr.ip(), Some(addr.port()), policy)
            {
                return Err(format!(
                    "blocked private or restricted address `{}` resolved from `{host_str}`",
                    addr.ip()
                ));
            }
        }
    }
    Ok(Some((host_str.to_owned(), addrs)))
}

async fn fetch_text(
    policy: &WebFetchPolicy,
    resolver: &dyn HostResolver,
    proxy: Option<&reqwest::Proxy>,
    initial_url: Url,
    max_chars: usize,
    timeout: Duration,
) -> Result<ToolOutput, ToolError> {
    let deadline = Instant::now() + timeout;
    let mut current_url = initial_url;

    let resp = {
        let mut hop = 0usize;
        loop {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return Ok(ToolOutput::err(format!("fetch timed out for {current_url}")));
            };
            let pinned = match resolve_and_validate(&current_url, policy, resolver).await {
                Ok(pinned) => pinned,
                Err(reason) => return Ok(ToolOutput::err(format!("fetch blocked for {current_url}: {reason}"))),
            };
            let no_proxy = bypass_proxy_for_test(policy);
            let client =
                build_hop_client(remaining, pinned.as_ref().map(|(h, a)| (h.as_str(), a.as_slice())), no_proxy, proxy)?;
            let resp = match client
                .get(current_url.clone())
                .header(header::ACCEPT, "text/html,application/xhtml+xml,text/plain,application/json;q=0.9,*/*;q=0.5")
                .send()
                .await
            {
                Ok(r) => r,
                Err(e) => return Ok(ToolOutput::err(format!("fetch failed for {current_url}: {e}"))),
            };

            if resp.status().is_redirection() {
                if hop >= MAX_REDIRECTS {
                    return Ok(ToolOutput::err(format!(
                        "too many redirects (limit {MAX_REDIRECTS}) for {current_url}"
                    )));
                }
                let Some(loc_raw) = resp.headers().get(header::LOCATION) else {
                    break resp;
                };
                let Ok(loc) = loc_raw.to_str() else {
                    return Ok(ToolOutput::err(format!("invalid redirect Location header from {current_url}")));
                };
                let next_url = match current_url.join(loc) {
                    Ok(u) => u,
                    Err(e) => return Ok(ToolOutput::err(format!("invalid redirect target `{loc}`: {e}"))),
                };
                if let Err(err) = parse_and_validate_url(next_url.as_str()) {
                    return Ok(ToolOutput::err(format!("redirect blocked for {next_url}: {err}")));
                }
                current_url = next_url;
                hop += 1;
                continue;
            }

            break resp;
        }
    };

    let final_url = current_url;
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
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio_util::sync::CancellationToken;

    struct StaticResolver(HashMap<String, Vec<SocketAddr>>);

    #[async_trait]
    impl HostResolver for StaticResolver {
        async fn resolve(&self, host: &str, _port: u16) -> Result<Vec<SocketAddr>, String> {
            self.0.get(&normalize_host(host)).cloned().ok_or_else(|| format!("no test dns record for `{host}`"))
        }
    }

    fn loopback_test_tool() -> WebFetchTool {
        WebFetchTool::with_policy(WebFetchPolicy { block_private_ips: false, ..WebFetchPolicy::default() })
    }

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
    fn proxy_configuration_handles_blank_and_redacts_invalid_values() {
        assert!(parse_proxy(None).unwrap().is_none());
        assert!(parse_proxy(Some("  ")).unwrap().is_none());
        for scheme in ["http", "https", "socks5", "socks5h"] {
            assert!(parse_proxy(Some(&format!("{scheme}://127.0.0.1:8080"))).unwrap().is_some());
        }
        assert!(parse_proxy(Some("ftp://example.com")).is_err());
        let err = parse_proxy(Some("http://user:secret@[")).err().unwrap().to_string();
        assert!(!err.contains("secret"), "{err}");
    }

    #[tokio::test]
    async fn existing_fetch_tool_reads_proxy_for_each_call() {
        let response =
            b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".to_vec();
        let first = spawn_http_once(response.clone()).await;
        let second = spawn_http_once(response).await;
        let proxy = Arc::new(std::sync::Mutex::new(first));
        let source_proxy = Arc::clone(&proxy);
        let resolver = StaticResolver(HashMap::from([("public.example".into(), vec!["8.8.8.8:80".parse().unwrap()])]));
        let tool = WebFetchTool::with_policy_and_resolver(WebFetchPolicy::default(), Arc::new(resolver))
            .with_proxy_source(Arc::new(move || Ok(Some(source_proxy.lock().unwrap().clone()))));
        let ctx = ToolContext::new(SessionId::new("s"), std::env::temp_dir(), CancellationToken::new());
        let out = tool.call(json!({"url": "http://public.example/"}), &ctx).await.unwrap();
        assert!(!out.is_error, "{}", out.content);
        *proxy.lock().unwrap() = second;
        let out = tool.call(json!({"url": "http://public.example/"}), &ctx).await.unwrap();
        assert!(!out.is_error, "{}", out.content);
    }

    #[tokio::test]
    async fn explicit_proxy_keeps_dns_checks_and_revalidates_redirects() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0; 2048];
            let n = sock.read(&mut buf).await.unwrap();
            let request = String::from_utf8_lossy(&buf[..n]).into_owned();
            sock.write_all(
                b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1/private\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .await
            .unwrap();
            request
        });
        let resolver = StaticResolver(HashMap::from([
            ("public.example".into(), vec!["8.8.8.8:80".parse().unwrap()]),
            ("private.example".into(), vec!["127.0.0.1:80".parse().unwrap()]),
        ]));
        let mut tool = WebFetchTool::with_policy_and_resolver(WebFetchPolicy::default(), Arc::new(resolver));
        tool.proxy = parse_proxy(Some(&format!("http://{addr}"))).unwrap();
        let ctx = ToolContext::new(SessionId::new("s"), std::env::temp_dir(), CancellationToken::new());
        let blocked = tool.call(json!({"url": "http://private.example/"}), &ctx).await.unwrap();
        assert!(blocked.is_error && blocked.content.contains("blocked"));
        let out = tool.call(json!({"url": "http://public.example/start"}), &ctx).await.unwrap();
        assert!(out.is_error && out.content.contains("blocked"), "{}", out.content);
        let request = server.await.unwrap();
        assert!(request.starts_with("GET http://public.example/start HTTP/1.1"), "{request}");
    }

    #[test]
    fn assess_declares_net_fetch_exec_risk_and_rejects_bad_schemes() {
        let tool = WebFetchTool::default();
        let ctx = ToolContext::new(SessionId::new("s"), ".".into(), CancellationToken::new());
        let ok = tool.assess(&json!({"url": "https://example.com/docs"}), &ctx).unwrap();
        assert_eq!(ok.action, "net.fetch");
        assert_eq!(ok.resource, "https://example.com/docs");
        assert_eq!(ok.risk, Risk::Exec);
        assert!(!tool.spec().read_only);

        assert!(tool.assess(&json!({"url": "file:///etc/passwd"}), &ctx).is_err());
        assert!(tool.assess(&json!({"url": "ftp://example.com/a"}), &ctx).is_err());
        assert!(tool.assess(&json!({"url": "https://user:pass@example.com/"}), &ctx).is_err());
    }

    #[test]
    fn blocks_loopback_private_link_local_metadata_and_ipv6_mapped_addresses() {
        let blocked = [
            "127.0.0.1",
            "127.255.255.254",
            "10.0.0.1",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "100.100.100.200",
            "100.64.0.1",
            "0.0.0.0",
            "198.18.0.1",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "fc00::1",
            "fd00:ec2::254",
            "fe80::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            "::ffff:10.0.0.1",
            "64:ff9b::169.254.169.254",
            "2002:7f00:0001::1",
            "2001:db8::1",
        ];
        for raw in blocked {
            let ip: IpAddr = raw.parse().unwrap();
            assert!(is_blocked_ip(ip), "expected {raw} to be blocked");
        }

        let allowed = [
            "1.1.1.1",
            "8.8.8.8",
            "93.184.216.34",
            "2606:2800:220:1:248:1893:25c8:1946",
            "::ffff:93.184.216.34",
            "64:ff9b::93.184.216.34",
        ];
        for raw in allowed {
            let ip: IpAddr = raw.parse().unwrap();
            assert!(!is_blocked_ip(ip), "expected {raw} to be allowed");
        }
    }

    #[tokio::test]
    async fn default_policy_blocks_ssrf_targets_at_assess_and_call() {
        let tool = WebFetchTool::default();
        let ctx = ToolContext::new(SessionId::new("s"), std::env::temp_dir(), CancellationToken::new());
        let urls = [
            "http://127.0.0.1/admin",
            "http://2130706433/admin",
            "http://localhost/admin",
            "http://api.localhost/admin",
            "http://printer.local/",
            "http://10.0.0.5/",
            "http://172.16.1.2/",
            "http://192.168.1.10/",
            "http://169.254.169.254/latest/meta-data/",
            "http://100.100.100.200/latest/meta-data/",
            "http://metadata.google.internal/computeMetadata/v1/",
            "http://metadata.goog/",
            "http://[::1]/",
            "http://[::ffff:169.254.169.254]/",
            "http://[fd00:ec2::254]/latest/meta-data/",
        ];
        for url in urls {
            assert!(tool.assess(&json!({"url": url}), &ctx).is_err(), "assess should reject {url}");
            assert!(tool.call(json!({"url": url}), &ctx).await.is_err(), "call should reject {url}");
        }
    }

    #[tokio::test]
    async fn blocks_dns_resolution_to_private_or_metadata_ips() {
        let mut records = HashMap::new();
        records.insert("internal.example.com".into(), vec!["127.0.0.1:80".parse().unwrap()]);
        records.insert(
            "rebind.example.com".into(),
            vec!["93.184.216.34:80".parse().unwrap(), "169.254.169.254:80".parse().unwrap()],
        );
        records.insert("v6mapped.example.com".into(), vec!["[::ffff:10.0.0.1]:80".parse().unwrap()]);
        let tool = WebFetchTool::with_policy_and_resolver(WebFetchPolicy::default(), Arc::new(StaticResolver(records)));
        let ctx = ToolContext::new(SessionId::new("s"), std::env::temp_dir(), CancellationToken::new());

        for host in ["internal.example.com", "rebind.example.com", "v6mapped.example.com"] {
            let url = format!("http://{host}/");
            assert!(tool.assess(&json!({"url": url}), &ctx).is_ok());
            let out = tool.call(json!({"url": url}), &ctx).await.unwrap();
            assert!(out.is_error, "expected DNS SSRF block for {host}, got: {}", out.content);
            assert!(out.content.contains("blocked"), "unexpected message for {host}: {}", out.content);
        }
    }

    #[tokio::test]
    async fn blocks_redirects_to_private_addresses_and_disallowed_domains() {
        // Target server that must never receive a request.
        let secret_hit = Arc::new(AtomicBool::new(false));
        let secret_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let secret_addr = secret_listener.local_addr().unwrap();
        let hit_flag = Arc::clone(&secret_hit);
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = secret_listener.accept().await {
                hit_flag.store(true, Ordering::SeqCst);
                let _ = sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\nsecret").await;
            }
        });

        // Redirector server that points to the blocked loopback target.
        let redirect_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let redirect_addr = redirect_listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = redirect_listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 302 Found\r\nLocation: http://{secret_addr}/secret\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let mut records = HashMap::new();
        records.insert("allowed.example.com".into(), vec![redirect_addr]);
        let policy = WebFetchPolicy {
            enforce_allowlist: true,
            allowed_domains: vec!["allowed.example.com".into()],
            block_private_ips: true,
            allowed_test_loopback_port: Some(redirect_addr.port()),
        };
        let tool = WebFetchTool::with_policy_and_resolver(policy, Arc::new(StaticResolver(records)));
        let ctx = ToolContext::new(SessionId::new("s"), std::env::temp_dir(), CancellationToken::new());

        let out = tool
            .call(json!({"url": format!("http://allowed.example.com:{}/start", redirect_addr.port())}), &ctx)
            .await
            .unwrap();
        assert!(out.is_error, "expected redirect to secret target to be blocked, got: {}", out.content);
        assert!(out.content.contains("blocked"), "unexpected message: {}", out.content);
        assert!(!secret_hit.load(Ordering::SeqCst), "blocked redirect target was contacted");

        // Redirect to a domain outside the allowlist is also blocked.
        let hop_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let hop_addr = hop_listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = hop_listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                let resp = "HTTP/1.1 302 Found\r\nLocation: https://other.example.org/p\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
        let mut records = HashMap::new();
        records.insert("docs.example.com".into(), vec![hop_addr]);
        let policy = WebFetchPolicy {
            enforce_allowlist: true,
            allowed_domains: vec!["*.example.com".into()],
            block_private_ips: true,
            allowed_test_loopback_port: Some(hop_addr.port()),
        };
        let tool = WebFetchTool::with_policy_and_resolver(policy, Arc::new(StaticResolver(records)));
        let out = tool
            .call(json!({"url": format!("http://docs.example.com:{}/start", hop_addr.port())}), &ctx)
            .await
            .unwrap();
        assert!(out.is_error);
        assert!(out.content.contains("allowlist"), "unexpected message: {}", out.content);
    }

    #[tokio::test]
    async fn enforces_domain_allowlist_for_exact_and_wildcard_hosts() {
        let allowlist = vec!["docs.rs".into(), "*.rust-lang.org".into()];
        assert!(host_matches_allowlist("docs.rs", &allowlist));
        assert!(host_matches_allowlist("DOCS.RS.", &allowlist));
        assert!(host_matches_allowlist("doc.rust-lang.org", &allowlist));
        assert!(host_matches_allowlist("a.b.rust-lang.org", &allowlist));
        assert!(!host_matches_allowlist("rust-lang.org", &allowlist));
        assert!(!host_matches_allowlist("evilrust-lang.org", &allowlist));
        let empty_enforced = WebFetchPolicy::with_allowlist(Vec::new());
        let url = Url::parse("https://docs.rs/").unwrap();
        assert!(validate_url_policy(&url, &empty_enforced).is_err());
        assert!(!host_matches_allowlist("sub.docs.rs", &allowlist));
        assert!(!host_matches_allowlist("example.com", &allowlist));

        let mut records = HashMap::new();
        records.insert("docs.rs".into(), vec!["127.0.0.1:443".parse().unwrap()]);
        let tool = WebFetchTool::with_policy_and_resolver(
            WebFetchPolicy::with_allowed_domains(allowlist),
            Arc::new(StaticResolver(records)),
        );
        let ctx = ToolContext::new(SessionId::new("s"), std::env::temp_dir(), CancellationToken::new());

        // Disallowed host fails at assess.
        assert!(tool.assess(&json!({"url": "https://example.com/"}), &ctx).is_err());
        // Allowed host passes assess, yet DNS resolving to loopback is still blocked.
        assert!(tool.assess(&json!({"url": "https://docs.rs/tokio"}), &ctx).is_ok());
        let out = tool.call(json!({"url": "https://docs.rs/tokio"}), &ctx).await.unwrap();
        assert!(out.is_error);
        assert!(out.content.contains("blocked"));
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

        let out = loopback_test_tool().call(json!({"url": url, "max_chars": 120}), &ctx).await.unwrap();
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
        let out = loopback_test_tool().call(json!({"url": bin_url}), &ctx).await.unwrap();
        assert!(out.is_error);
        assert!(out.content.contains("binary"));

        let not_found =
            b"HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found"
                .to_vec();
        let err_url = spawn_http_once(not_found).await;
        let out = loopback_test_tool().call(json!({"url": err_url}), &ctx).await.unwrap();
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
        let err = loopback_test_tool().call(json!({"url": format!("http://{addr}/slow")}), &ctx).await.unwrap_err();
        assert!(matches!(err, ToolError::Cancelled));
    }

    #[tokio::test]
    async fn allows_fake_ip_dns_for_public_domains_while_blocking_literals_and_private_dns() {
        let policy = WebFetchPolicy::default();
        let fake_ip: SocketAddr = "198.18.0.92:443".parse().unwrap();
        let resolver = StaticResolver(HashMap::from([
            ("docs.example".into(), vec![fake_ip]),
            ("evil.example".into(), vec!["169.254.169.254:443".parse().unwrap()]),
        ]));

        let ok = resolve_and_validate(&Url::parse("https://docs.example/page").unwrap(), &policy, &resolver)
            .await
            .expect("public domain resolved to TUN Fake-IP should be allowed");
        assert_eq!(ok, Some(("docs.example".into(), vec![fake_ip])));

        let literal_err = resolve_and_validate(&Url::parse("http://198.18.0.92/page").unwrap(), &policy, &resolver)
            .await
            .unwrap_err();
        assert!(literal_err.contains("blocked"), "{literal_err}");

        let meta_err = resolve_and_validate(&Url::parse("https://evil.example/meta").unwrap(), &policy, &resolver)
            .await
            .unwrap_err();
        assert!(meta_err.contains("blocked"), "{meta_err}");
    }
}
