//! Release discovery, manifest signature check, and streaming SHA-256-verified asset download.

use super::verify::{
    UpdateError, bytes_to_hex, is_loopback_http, resolve_public_key_bytes, validate_asset_name, validate_download_url,
    verify_manifest_signature,
};
use super::{
    AssetFormat, AssetKind, DEFAULT_GITHUB_REPO, DownloadProgress, MANIFEST_SCHEMA_VERSION, MAX_ASSET_BYTES,
    ReleaseAsset, ReleaseManifest, UpdateChannel, UpdateCheckOutcome, UpdateInfo,
};
use futures::StreamExt as _;
use reqwest::header::{ACCEPT, ETAG, IF_NONE_MATCH};
use reqwest::{Client, StatusCode};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const METADATA_TIMEOUT: Duration = Duration::from_secs(20);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);
const PROGRESS_BYTE_STEP: u64 = 64 * 1024;
const PROGRESS_TIME_STEP: Duration = Duration::from_millis(100);
const MANIFEST_NAME: &str = "release-manifest.json";
const MANIFEST_SIG_NAME: &str = "release-manifest.json.sig";

/// Configuration for one update check.
#[derive(Debug, Clone)]
pub struct CheckConfig {
    pub current_version: String,
    pub channel: UpdateChannel,
    pub kind: AssetKind,
    pub repo: String,
    pub manifest_url_override: Option<String>,
    pub public_key_override: Option<String>,
    pub etag: Option<String>,
}

impl CheckConfig {
    pub fn new(current_version: impl Into<String>, channel: UpdateChannel, kind: AssetKind) -> Self {
        let repo = std::env::var("KITH_UPDATE_REPO")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_GITHUB_REPO.to_owned());
        let manifest_url_override =
            std::env::var("KITH_UPDATE_MANIFEST_URL").ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        let public_key_override =
            std::env::var("KITH_UPDATE_PUBLIC_KEY").ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        Self {
            current_version: current_version.into(),
            channel,
            kind,
            repo,
            manifest_url_override,
            public_key_override,
            etag: None,
        }
    }
}

/// Return the release platform key matching the current binary target.
pub fn current_platform() -> Option<&'static str> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("macos-arm64")
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some("macos-x86_64")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("linux-x86_64")
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("windows-x86_64")
    } else {
        None
    }
}

/// Pick the preferred Linux desktop package format from `/etc/os-release` or installed tools.
pub fn detect_linux_package_format() -> AssetFormat {
    if let Ok(os_release) = std::fs::read_to_string("/etc/os-release")
        && let Some(format) = parse_linux_package_format(&os_release)
    {
        return format;
    }
    if command_exists("rpm") && !command_exists("dpkg") { AssetFormat::Rpm } else { AssetFormat::Deb }
}

fn parse_linux_package_format(os_release: &str) -> Option<AssetFormat> {
    let mut id = "";
    let mut id_like = "";
    for line in os_release.lines() {
        let trimmed = line.trim();
        if let Some(val) = trimmed.strip_prefix("ID=") {
            id = val.trim_matches('"');
        } else if let Some(val) = trimmed.strip_prefix("ID_LIKE=") {
            id_like = val.trim_matches('"');
        }
    }
    let combined = format!("{id} {id_like}").to_ascii_lowercase();
    if combined.split_whitespace().any(|t| matches!(t, "debian" | "ubuntu" | "linuxmint" | "pop")) {
        Some(AssetFormat::Deb)
    } else if combined
        .split_whitespace()
        .any(|t| matches!(t, "fedora" | "rhel" | "centos" | "rocky" | "almalinux" | "suse" | "opensuse"))
    {
        Some(AssetFormat::Rpm)
    } else {
        None
    }
}

fn command_exists(name: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| dir.join(name).is_file())
}

/// Select the matching package from `assets` for a target kind, platform, and Linux format.
pub fn select_asset(
    assets: &[ReleaseAsset],
    kind: AssetKind,
    platform: Option<&str>,
    linux_format: AssetFormat,
) -> Option<ReleaseAsset> {
    let platform = platform?;
    if kind == AssetKind::Desktop && platform.starts_with("linux-") {
        return assets
            .iter()
            .find(|a| a.kind == kind && a.platform == platform && a.format == linux_format)
            .or_else(|| assets.iter().find(|a| a.kind == kind && a.platform == platform))
            .cloned();
    }
    assets.iter().find(|a| a.kind == kind && a.platform == platform).cloned()
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
}

fn build_client(user_agent: &str, timeout: Duration) -> Result<Client, UpdateError> {
    Client::builder().user_agent(user_agent).timeout(timeout).build().map_err(|err| UpdateError::Http(err.to_string()))
}

enum DiscoveryResult {
    NotModified { etag: Option<String> },
    NoNewerRelease { etag: Option<String> },
    Found { manifest_bytes: Vec<u8>, sig_text: String, etag: Option<String> },
}

async fn fetch_bytes(
    client: &Client,
    url: &str,
    etag: Option<&str>,
) -> Result<(StatusCode, Option<String>, Vec<u8>), UpdateError> {
    let mut req = client.get(url);
    if let Some(tag) = etag {
        req = req.header(IF_NONE_MATCH, tag);
    }
    let resp = req.send().await.map_err(|err| UpdateError::Http(err.to_string()))?;
    let status = resp.status();
    let next_etag = resp.headers().get(ETAG).and_then(|v| v.to_str().ok()).map(str::to_owned);
    if status == StatusCode::NOT_MODIFIED || status == StatusCode::NOT_FOUND {
        return Ok((status, next_etag, Vec::new()));
    }
    if !status.is_success() {
        return Err(UpdateError::Http(format!("GET {url} returned HTTP {status}")));
    }
    let body = resp.bytes().await.map_err(|err| UpdateError::Http(err.to_string()))?;
    Ok((status, next_etag, body.to_vec()))
}

async fn discover_direct(
    client: &Client,
    manifest_url: &str,
    etag: Option<&str>,
    allow_loopback_http: bool,
) -> Result<DiscoveryResult, UpdateError> {
    validate_download_url(manifest_url, allow_loopback_http)?;
    let sig_url = format!("{manifest_url}.sig");
    validate_download_url(&sig_url, allow_loopback_http)?;

    let (status, next_etag, manifest_bytes) = fetch_bytes(client, manifest_url, etag).await?;
    if status == StatusCode::NOT_MODIFIED {
        return Ok(DiscoveryResult::NotModified { etag: next_etag.or_else(|| etag.map(str::to_owned)) });
    }
    if status == StatusCode::NOT_FOUND {
        return Err(UpdateError::ManifestMissing(manifest_url.to_owned()));
    }
    let (sig_status, _, sig_bytes) = fetch_bytes(client, &sig_url, None).await?;
    if sig_status == StatusCode::NOT_FOUND {
        return Err(UpdateError::ManifestMissing(sig_url));
    }
    let sig_text = String::from_utf8(sig_bytes)
        .map_err(|_| UpdateError::InvalidSignature("signature file is not valid UTF-8".into()))?;
    Ok(DiscoveryResult::Found { manifest_bytes, sig_text, etag: next_etag })
}

async fn discover_stable(client: &Client, repo: &str, etag: Option<&str>) -> Result<DiscoveryResult, UpdateError> {
    let manifest_url = format!("https://github.com/{repo}/releases/latest/download/{MANIFEST_NAME}");
    let sig_url = format!("https://github.com/{repo}/releases/latest/download/{MANIFEST_SIG_NAME}");
    let (status, next_etag, manifest_bytes) = fetch_bytes(client, &manifest_url, etag).await?;
    if status == StatusCode::NOT_MODIFIED {
        return Ok(DiscoveryResult::NotModified { etag: next_etag.or_else(|| etag.map(str::to_owned)) });
    }
    if status == StatusCode::NOT_FOUND {
        return Ok(DiscoveryResult::NoNewerRelease { etag: None });
    }
    let (sig_status, _, sig_bytes) = fetch_bytes(client, &sig_url, None).await?;
    if sig_status == StatusCode::NOT_FOUND {
        return Err(UpdateError::ManifestMissing(MANIFEST_SIG_NAME.to_owned()));
    }
    let sig_text = String::from_utf8(sig_bytes)
        .map_err(|_| UpdateError::InvalidSignature("signature file is not valid UTF-8".into()))?;
    Ok(DiscoveryResult::Found { manifest_bytes, sig_text, etag: next_etag })
}

async fn discover_prerelease(
    client: &Client,
    repo: &str,
    current_ver: &Version,
    etag: Option<&str>,
) -> Result<DiscoveryResult, UpdateError> {
    let api_url = format!("https://api.github.com/repos/{repo}/releases?per_page=10");
    let mut req = client.get(&api_url).header(ACCEPT, "application/vnd.github+json");
    if let Some(tag) = etag {
        req = req.header(IF_NONE_MATCH, tag);
    }
    let resp = req.send().await.map_err(|err| UpdateError::Http(err.to_string()))?;
    let status = resp.status();
    let next_etag = resp.headers().get(ETAG).and_then(|v| v.to_str().ok()).map(str::to_owned);
    if status == StatusCode::NOT_MODIFIED {
        return Ok(DiscoveryResult::NotModified { etag: next_etag.or_else(|| etag.map(str::to_owned)) });
    }
    if status == StatusCode::NOT_FOUND {
        return Ok(DiscoveryResult::NoNewerRelease { etag: None });
    }
    if !status.is_success() {
        return Err(UpdateError::Http(format!("GET {api_url} returned HTTP {status}")));
    }
    let releases: Vec<GitHubRelease> =
        resp.json().await.map_err(|err| UpdateError::InvalidManifest(err.to_string()))?;
    let Some((best_ver, best_release)) = select_newest_release(&releases) else {
        return Ok(DiscoveryResult::NoNewerRelease { etag: next_etag });
    };
    if best_ver <= *current_ver {
        return Ok(DiscoveryResult::NoNewerRelease { etag: next_etag });
    }
    let manifest_url = best_release
        .assets
        .iter()
        .find(|a| a.name == MANIFEST_NAME)
        .map(|a| a.browser_download_url.as_str())
        .ok_or_else(|| UpdateError::ManifestMissing(MANIFEST_NAME.to_owned()))?;
    let sig_url = best_release
        .assets
        .iter()
        .find(|a| a.name == MANIFEST_SIG_NAME)
        .map(|a| a.browser_download_url.as_str())
        .ok_or_else(|| UpdateError::ManifestMissing(MANIFEST_SIG_NAME.to_owned()))?;
    validate_download_url(manifest_url, false)?;
    validate_download_url(sig_url, false)?;

    let (m_status, _, manifest_bytes) = fetch_bytes(client, manifest_url, None).await?;
    if m_status == StatusCode::NOT_FOUND {
        return Err(UpdateError::ManifestMissing(MANIFEST_NAME.to_owned()));
    }
    let (s_status, _, sig_bytes) = fetch_bytes(client, sig_url, None).await?;
    if s_status == StatusCode::NOT_FOUND {
        return Err(UpdateError::ManifestMissing(MANIFEST_SIG_NAME.to_owned()));
    }
    let sig_text = String::from_utf8(sig_bytes)
        .map_err(|_| UpdateError::InvalidSignature("signature file is not valid UTF-8".into()))?;
    Ok(DiscoveryResult::Found { manifest_bytes, sig_text, etag: next_etag })
}

fn select_newest_release(releases: &[GitHubRelease]) -> Option<(Version, &GitHubRelease)> {
    releases
        .iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            let ver = Version::parse(r.tag_name.trim_start_matches('v')).ok()?;
            Some((ver, r))
        })
        .max_by(|(a, _), (b, _)| a.cmp(b))
}

/// Check for a newer signed release on the configured channel.
///
/// Always resolves the trusted Ed25519 public key first and verifies the detached signature over
/// the raw manifest bytes before parsing JSON.
pub async fn check_for_updates(cfg: &CheckConfig) -> Result<UpdateCheckOutcome, UpdateError> {
    let pubkey = resolve_public_key_bytes(cfg.public_key_override.as_deref())?;
    let current_ver = Version::parse(cfg.current_version.trim_start_matches('v'))
        .map_err(|_| UpdateError::InvalidVersion(cfg.current_version.clone()))?;
    let client = build_client(&format!("kith/{}", cfg.current_version), METADATA_TIMEOUT)?;

    let (discovery, allow_loopback_http) = if let Some(ref url) = cfg.manifest_url_override {
        let allow = is_loopback_http(url);
        (discover_direct(&client, url, cfg.etag.as_deref(), allow).await?, allow)
    } else if cfg.channel == UpdateChannel::Stable {
        (discover_stable(&client, &cfg.repo, cfg.etag.as_deref()).await?, false)
    } else {
        (discover_prerelease(&client, &cfg.repo, &current_ver, cfg.etag.as_deref()).await?, false)
    };

    let (manifest_bytes, sig_text, etag) = match discovery {
        DiscoveryResult::NotModified { etag } => return Ok(UpdateCheckOutcome::NotModified { etag }),
        DiscoveryResult::NoNewerRelease { etag } => {
            return Ok(UpdateCheckOutcome::UpToDate {
                current_version: cfg.current_version.clone(),
                channel: cfg.channel,
                etag,
            });
        }
        DiscoveryResult::Found { manifest_bytes, sig_text, etag } => (manifest_bytes, sig_text, etag),
    };

    verify_manifest_signature(&manifest_bytes, &sig_text, &pubkey)?;

    let manifest: ReleaseManifest =
        serde_json::from_slice(&manifest_bytes).map_err(|err| UpdateError::InvalidManifest(err.to_string()))?;
    if manifest.schema_version != MANIFEST_SCHEMA_VERSION {
        return Err(UpdateError::UnsupportedSchema(manifest.schema_version));
    }
    let latest_ver = Version::parse(manifest.version.trim_start_matches('v'))
        .map_err(|_| UpdateError::InvalidVersion(manifest.version.clone()))?;

    // Reject downgrades and keep prereleases off the stable channel even if a manifest mislabels them.
    if latest_ver <= current_ver || (cfg.channel == UpdateChannel::Stable && !latest_ver.pre.is_empty()) {
        return Ok(UpdateCheckOutcome::UpToDate {
            current_version: cfg.current_version.clone(),
            channel: cfg.channel,
            etag,
        });
    }

    let linux_format = if cfg!(target_os = "linux") { detect_linux_package_format() } else { AssetFormat::Deb };
    let asset = select_asset(&manifest.assets, cfg.kind, current_platform(), linux_format);
    if let Some(ref selected) = asset {
        validate_asset_name(&selected.name)?;
        validate_download_url(&selected.url, allow_loopback_http)?;
    }

    Ok(UpdateCheckOutcome::Available {
        info: Box::new(UpdateInfo {
            current_version: cfg.current_version.clone(),
            version: manifest.version,
            tag: manifest.tag,
            channel: manifest.channel,
            published_at: manifest.published_at,
            release_url: manifest.release_url,
            notes: manifest.notes,
            breaking_schema: manifest.breaking_schema,
            asset,
            allow_loopback_http,
        }),
        etag,
    })
}

fn verify_existing_file(path: &Path, expected_sha256: &str, expected_size: u64) -> Option<u64> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let len = meta.len();
    if expected_size > 0 && len != expected_size {
        return None;
    }
    let mut file = std::fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 32 * 1024];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual = bytes_to_hex(&hasher.finalize());
    actual.eq_ignore_ascii_case(expected_sha256.trim()).then_some(len)
}

/// Download `asset` into `download_dir`, verifying size and SHA-256 before moving it into place.
///
/// Reuses an existing cached file if its size and SHA-256 already match `asset`.
pub async fn download_and_verify_asset(
    asset: &ReleaseAsset,
    download_dir: &Path,
    allow_loopback_http: bool,
    mut on_progress: impl FnMut(DownloadProgress),
) -> Result<PathBuf, UpdateError> {
    validate_asset_name(&asset.name)?;
    validate_download_url(&asset.url, allow_loopback_http)?;
    let expected_sha = asset.sha256.trim().to_ascii_lowercase();
    if expected_sha.len() != 64 || !expected_sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(UpdateError::InvalidManifest(format!("invalid sha256 for `{}`", asset.name)));
    }
    if asset.size > MAX_ASSET_BYTES {
        return Err(UpdateError::AssetTooLarge(asset.size));
    }

    std::fs::create_dir_all(download_dir)?;
    let dest = download_dir.join(&asset.name);
    if let Some(len) = verify_existing_file(&dest, &expected_sha, asset.size) {
        on_progress(DownloadProgress { downloaded: len, total: Some(len) });
        return Ok(dest);
    }

    let client = build_client(concat!("kith/", env!("CARGO_PKG_VERSION")), DOWNLOAD_TIMEOUT)?;
    let resp = client.get(&asset.url).send().await.map_err(|err| UpdateError::Http(err.to_string()))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(UpdateError::Http(format!("GET {} returned HTTP {status}", asset.url)));
    }
    let total = resp.content_length().or_else(|| (asset.size > 0).then_some(asset.size));
    if let Some(len) = total
        && len > MAX_ASSET_BYTES
    {
        return Err(UpdateError::AssetTooLarge(len));
    }

    let mut tmp = tempfile::Builder::new().prefix(".kith-update-").suffix(".part").tempfile_in(download_dir)?;
    let mut hasher = Sha256::new();
    let mut downloaded = 0u64;
    let mut last_reported_bytes = 0u64;
    let mut last_reported_at = Instant::now();
    let mut stream = resp.bytes_stream();

    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|err| UpdateError::Http(err.to_string()))?;
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        if downloaded > MAX_ASSET_BYTES {
            return Err(UpdateError::AssetTooLarge(downloaded));
        }
        tmp.as_file_mut().write_all(&chunk)?;
        hasher.update(&chunk);
        if downloaded.saturating_sub(last_reported_bytes) >= PROGRESS_BYTE_STEP
            || last_reported_at.elapsed() >= PROGRESS_TIME_STEP
        {
            on_progress(DownloadProgress { downloaded, total });
            last_reported_bytes = downloaded;
            last_reported_at = Instant::now();
        }
    }
    tmp.as_file_mut().flush()?;

    if asset.size > 0 && downloaded != asset.size {
        return Err(UpdateError::ChecksumMismatch {
            name: asset.name.clone(),
            expected: format!("{} bytes", asset.size),
            actual: format!("{downloaded} bytes"),
        });
    }
    let actual_sha = bytes_to_hex(&hasher.finalize());
    if actual_sha != expected_sha {
        return Err(UpdateError::ChecksumMismatch {
            name: asset.name.clone(),
            expected: expected_sha,
            actual: actual_sha,
        });
    }

    #[cfg(windows)]
    if dest.exists() {
        let _ = std::fs::remove_file(&dest);
    }
    tmp.persist(&dest).map_err(|err| UpdateError::Io(err.error.to_string()))?;
    on_progress(DownloadProgress { downloaded, total: Some(downloaded) });
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use ring::rand::SystemRandom;
    use ring::signature::{Ed25519KeyPair, KeyPair as _};
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpListener;

    fn sample_asset(kind: AssetKind, platform: &str, format: AssetFormat, name: &str) -> ReleaseAsset {
        ReleaseAsset {
            kind,
            platform: platform.into(),
            format,
            name: name.into(),
            url: format!("https://example.com/{name}"),
            sha256: "0".repeat(64),
            size: 12,
        }
    }

    #[test]
    fn select_asset_matches_kind_platform_and_linux_format() {
        let assets = vec![
            sample_asset(AssetKind::Desktop, "macos-arm64", AssetFormat::Dmg, "a.dmg"),
            sample_asset(AssetKind::Desktop, "macos-x86_64", AssetFormat::Dmg, "b.dmg"),
            sample_asset(AssetKind::Desktop, "linux-x86_64", AssetFormat::Deb, "c.deb"),
            sample_asset(AssetKind::Desktop, "linux-x86_64", AssetFormat::Rpm, "c.rpm"),
            sample_asset(AssetKind::Desktop, "windows-x86_64", AssetFormat::Exe, "d.exe"),
            sample_asset(AssetKind::Server, "linux-x86_64", AssetFormat::TarGz, "s.tar.gz"),
        ];
        assert_eq!(
            select_asset(&assets, AssetKind::Desktop, Some("macos-arm64"), AssetFormat::Deb).unwrap().name,
            "a.dmg"
        );
        assert_eq!(
            select_asset(&assets, AssetKind::Desktop, Some("linux-x86_64"), AssetFormat::Deb).unwrap().name,
            "c.deb"
        );
        assert_eq!(
            select_asset(&assets, AssetKind::Desktop, Some("linux-x86_64"), AssetFormat::Rpm).unwrap().name,
            "c.rpm"
        );
        assert_eq!(
            select_asset(&assets, AssetKind::Server, Some("linux-x86_64"), AssetFormat::Rpm).unwrap().name,
            "s.tar.gz"
        );
        assert_eq!(select_asset(&assets, AssetKind::Server, Some("windows-x86_64"), AssetFormat::Deb), None);
    }

    #[test]
    fn linux_package_format_parses_os_release() {
        assert_eq!(parse_linux_package_format("ID=ubuntu\nID_LIKE=debian\n"), Some(AssetFormat::Deb));
        assert_eq!(parse_linux_package_format("ID=fedora\n"), Some(AssetFormat::Rpm));
        assert_eq!(parse_linux_package_format("ID=arch\n"), None);
    }

    async fn spawn_server(routes: Vec<(String, String, Vec<u8>)>) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else { break };
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    continue;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("");
                if let Some((_, content_type, body)) = routes.iter().find(|(p, _, _)| p == path) {
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes()).await;
                    let _ = stream.write_all(body).await;
                } else {
                    let _ = stream
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                }
            }
        });
        (format!("http://{addr}"), handle)
    }

    fn sign_manifest(pair: &Ed25519KeyPair, manifest: &ReleaseManifest) -> (Vec<u8>, Vec<u8>) {
        let bytes = serde_json::to_vec(manifest).unwrap();
        let sig = STANDARD.encode(pair.sign(&bytes).as_ref());
        (bytes, sig.into_bytes())
    }

    #[tokio::test]
    async fn check_and_download_verify_signature_checksum_and_cache() {
        let rng = SystemRandom::new();
        let doc = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let pair = Ed25519KeyPair::from_pkcs8(doc.as_ref()).unwrap();
        let pub_b64 = STANDARD.encode(pair.public_key().as_ref());

        let payload = b"fake-installer-bytes".to_vec();
        let sha = super::super::verify::sha256_hex(&payload);
        let platform = current_platform().unwrap();
        let asset_name = format!("Kith-Desktop-9.9.9-{platform}.bin");

        let mut manifest = ReleaseManifest {
            schema_version: MANIFEST_SCHEMA_VERSION,
            version: "9.9.9".into(),
            tag: "v9.9.9".into(),
            channel: UpdateChannel::Stable,
            published_at: Some("2026-12-29T00:00:00Z".into()),
            release_url: "https://github.com/johnny0x38e/kith/releases/tag/v9.9.9".into(),
            notes: "Release notes".into(),
            breaking_schema: true,
            assets: vec![ReleaseAsset {
                kind: AssetKind::Desktop,
                platform: platform.into(),
                format: AssetFormat::Dmg,
                name: asset_name.clone(),
                url: String::new(),
                sha256: sha,
                size: payload.len() as u64,
            }],
        };

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        manifest.assets[0].url = format!("{base_url}/{asset_name}");
        let (manifest_bytes, sig_bytes) = sign_manifest(&pair, &manifest);
        let routes: Vec<(String, String, Vec<u8>)> = vec![
            ("/release-manifest.json".into(), "application/json".into(), manifest_bytes),
            ("/release-manifest.json.sig".into(), "text/plain".into(), sig_bytes),
            (format!("/{asset_name}"), "application/octet-stream".into(), payload.clone()),
        ];
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else { break };
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("");
                if let Some((_, ct, body)) = routes.iter().find(|(p, _, _)| p == path) {
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nETag: \"t1\"\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes()).await;
                    let _ = stream.write_all(body).await;
                } else {
                    let _ = stream
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                }
            }
        });

        let cfg = CheckConfig {
            current_version: "0.1.0-alpha.16".into(),
            channel: UpdateChannel::Prerelease,
            kind: AssetKind::Desktop,
            repo: DEFAULT_GITHUB_REPO.into(),
            manifest_url_override: Some(format!("{base_url}/release-manifest.json")),
            public_key_override: Some(pub_b64.clone()),
            etag: None,
        };
        let outcome = check_for_updates(&cfg).await.unwrap();
        let UpdateCheckOutcome::Available { info, .. } = outcome else {
            panic!("expected available update, got {outcome:?}");
        };
        assert_eq!(info.version, "9.9.9");
        assert!(info.breaking_schema);
        assert!(info.allow_loopback_http);

        // Downgrade / equal version returns UpToDate.
        let same_cfg = CheckConfig { current_version: "9.9.9".into(), ..cfg.clone() };
        assert!(matches!(check_for_updates(&same_cfg).await.unwrap(), UpdateCheckOutcome::UpToDate { .. }));

        // Download & verify, then confirm cache hit on second call.
        let dir = tempfile::tempdir().unwrap();
        let asset = info.asset.unwrap();
        let mut ticks = 0usize;
        let path = download_and_verify_asset(&asset, dir.path(), true, |_| ticks += 1).await.unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), payload);
        assert!(ticks > 0);
        let cached = download_and_verify_asset(&asset, dir.path(), true, |_| {}).await.unwrap();
        assert_eq!(cached, path);

        // Corrupted expected checksum fails and leaves no .part file behind.
        let bad_dir = tempfile::tempdir().unwrap();
        let bad_asset = ReleaseAsset { sha256: "f".repeat(64), ..asset };
        let err = download_and_verify_asset(&bad_asset, bad_dir.path(), true, |_| {}).await.unwrap_err();
        assert!(matches!(err, UpdateError::ChecksumMismatch { .. }));
        assert_eq!(std::fs::read_dir(bad_dir.path()).unwrap().count(), 0);

        server.abort();
    }

    #[tokio::test]
    async fn stable_channel_rejects_prerelease_manifest() {
        let rng = SystemRandom::new();
        let doc = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let pair = Ed25519KeyPair::from_pkcs8(doc.as_ref()).unwrap();
        let pub_b64 = STANDARD.encode(pair.public_key().as_ref());

        let manifest = ReleaseManifest {
            schema_version: MANIFEST_SCHEMA_VERSION,
            version: "0.2.0-beta.1".into(),
            tag: "v0.2.0-beta.1".into(),
            channel: UpdateChannel::Stable,
            published_at: None,
            release_url: "https://github.com/johnny0x38e/kith/releases/tag/v0.2.0-beta.1".into(),
            notes: String::new(),
            breaking_schema: false,
            assets: vec![],
        };
        let (bytes, sig) = sign_manifest(&pair, &manifest);
        let (base, server) = spawn_server(vec![
            ("/release-manifest.json".into(), "application/json".into(), bytes),
            ("/release-manifest.json.sig".into(), "text/plain".into(), sig),
        ])
        .await;

        let cfg = CheckConfig {
            current_version: "0.1.0".into(),
            channel: UpdateChannel::Stable,
            kind: AssetKind::Desktop,
            repo: DEFAULT_GITHUB_REPO.into(),
            manifest_url_override: Some(format!("{base}/release-manifest.json")),
            public_key_override: Some(pub_b64),
            etag: None,
        };
        assert!(matches!(check_for_updates(&cfg).await.unwrap(), UpdateCheckOutcome::UpToDate { .. }));
        server.abort();
    }
}
