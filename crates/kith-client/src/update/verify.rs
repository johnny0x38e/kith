//! Ed25519 signature verification, SHA-256 helpers, and URL/filename validation for updates.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::signature::{ED25519, UnparsedPublicKey};
use sha2::{Digest, Sha256};
use std::path::Path;

const EMBEDDED_PUBLIC_KEY_FILE: &str =
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packaging/update-public-key.b64"));

/// Errors returned while checking, verifying, downloading, or installing updates.
#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("update signing public key is not configured in this build")]
    SigningKeyUnconfigured,
    #[error("invalid Ed25519 public key: {0}")]
    InvalidPublicKey(String),
    #[error("manifest signature verification failed: {0}")]
    InvalidSignature(String),
    #[error("release manifest is missing required files: {0}")]
    ManifestMissing(String),
    #[error("unsupported manifest schema version {0}")]
    UnsupportedSchema(u32),
    #[error("invalid manifest: {0}")]
    InvalidManifest(String),
    #[error("invalid version string `{0}`")]
    InvalidVersion(String),
    #[error("unsafe asset filename `{0}`")]
    InvalidAssetName(String),
    #[error("disallowed download URL `{0}`")]
    InvalidUrl(String),
    #[error("no matching package for platform `{0}`")]
    AssetUnavailable(String),
    #[error("asset exceeded maximum allowed size ({0} bytes)")]
    AssetTooLarge(u64),
    #[error("SHA-256 checksum mismatch for `{name}` (expected {expected}, got {actual})")]
    ChecksumMismatch { name: String, expected: String, actual: String },
    #[error("HTTP request failed: {0}")]
    Http(String),
    #[error("I/O error: {0}")]
    Io(String),
    #[error("installation cancelled by user")]
    Cancelled,
    #[error("installation failed: {0}")]
    Install(String),
}

impl From<std::io::Error> for UpdateError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

/// Extract the first non-comment, non-empty line from a public key file and decode 32 raw bytes.
pub fn parse_public_key_text(text: &str) -> Result<Option<[u8; 32]>, UpdateError> {
    let Some(line) = text.lines().map(str::trim).find(|line| !line.is_empty() && !line.starts_with('#')) else {
        return Ok(None);
    };
    let bytes = STANDARD.decode(line).map_err(|err| UpdateError::InvalidPublicKey(err.to_string()))?;
    let key: [u8; 32] = bytes
        .try_into()
        .map_err(|v: Vec<u8>| UpdateError::InvalidPublicKey(format!("expected 32 raw bytes, got {}", v.len())))?;
    Ok(Some(key))
}

/// Resolve the trusted Ed25519 public key from an explicit override, `KITH_UPDATE_PUBLIC_KEY`,
/// or the embedded `packaging/update-public-key.b64` file.
///
/// Fails closed with [`UpdateError::SigningKeyUnconfigured`] when no key is configured.
pub fn resolve_public_key_bytes(override_b64: Option<&str>) -> Result<[u8; 32], UpdateError> {
    if let Some(raw) = override_b64.map(str::trim).filter(|s| !s.is_empty()) {
        return parse_public_key_text(raw)?.ok_or(UpdateError::SigningKeyUnconfigured);
    }
    if let Ok(env_val) = std::env::var("KITH_UPDATE_PUBLIC_KEY")
        && !env_val.trim().is_empty()
    {
        return parse_public_key_text(&env_val)?.ok_or(UpdateError::SigningKeyUnconfigured);
    }
    parse_public_key_text(EMBEDDED_PUBLIC_KEY_FILE)?.ok_or(UpdateError::SigningKeyUnconfigured)
}

/// Verify a detached Base64-encoded Ed25519 signature over raw manifest bytes.
pub fn verify_manifest_signature(
    manifest_bytes: &[u8],
    signature_b64: &str,
    public_key: &[u8; 32],
) -> Result<(), UpdateError> {
    let trimmed: String = signature_b64.chars().filter(|ch| !ch.is_whitespace()).collect();
    if trimmed.is_empty() {
        return Err(UpdateError::InvalidSignature("signature is empty".into()));
    }
    let sig =
        STANDARD.decode(trimmed).map_err(|err| UpdateError::InvalidSignature(format!("invalid base64: {err}")))?;
    if sig.len() != 64 {
        return Err(UpdateError::InvalidSignature(format!("expected 64-byte Ed25519 signature, got {}", sig.len())));
    }
    UnparsedPublicKey::new(&ED25519, public_key)
        .verify(manifest_bytes, &sig)
        .map_err(|_| UpdateError::InvalidSignature("signature does not match manifest".into()))
}

/// Validate that a release asset name is a single safe filename segment.
pub fn validate_asset_name(name: &str) -> Result<(), UpdateError> {
    let invalid = name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
        || name.contains("..");
    if invalid {
        return Err(UpdateError::InvalidAssetName(name.to_owned()));
    }
    let mut components = Path::new(name).components();
    let matches_single_normal =
        matches!(components.next(), Some(std::path::Component::Normal(_))) && components.next().is_none();
    if !matches_single_normal {
        return Err(UpdateError::InvalidAssetName(name.to_owned()));
    }
    Ok(())
}

/// Return true if `url` uses plain `http://` targeting a loopback host.
pub fn is_loopback_http(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url.trim()) else {
        return false;
    };
    if parsed.scheme() != "http" {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    host.eq_ignore_ascii_case("localhost")
        || host.trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Require `https://`, allowing loopback `http://` only when explicitly enabled for local tests.
pub fn validate_download_url(url: &str, allow_loopback_http: bool) -> Result<(), UpdateError> {
    let parsed = reqwest::Url::parse(url.trim()).map_err(|_| UpdateError::InvalidUrl(url.to_owned()))?;
    match parsed.scheme() {
        "https" => Ok(()),
        "http" if allow_loopback_http && is_loopback_http(url) => Ok(()),
        _ => Err(UpdateError::InvalidUrl(url.to_owned())),
    }
}

/// Compute lowercase hex SHA-256 digest of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    bytes_to_hex(&digest)
}

pub(super) fn bytes_to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{Ed25519KeyPair, KeyPair as _};

    fn ephemeral_keypair() -> (Ed25519KeyPair, [u8; 32]) {
        let rng = SystemRandom::new();
        let doc = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let pair = Ed25519KeyPair::from_pkcs8(doc.as_ref()).unwrap();
        let pub_bytes: [u8; 32] = pair.public_key().as_ref().try_into().unwrap();
        (pair, pub_bytes)
    }

    #[test]
    fn embedded_public_key_is_valid_and_empty_key_fails_closed() {
        assert!(parse_public_key_text(EMBEDDED_PUBLIC_KEY_FILE).is_ok());
        assert_eq!(parse_public_key_text("# comment\n\n").unwrap(), None);
        assert_eq!(parse_public_key_text("").unwrap(), None);
    }

    #[test]
    fn public_key_parser_checks_length_and_base64() {
        let (_, pub_bytes) = ephemeral_keypair();
        let b64 = STANDARD.encode(pub_bytes);
        assert_eq!(parse_public_key_text(&format!("# header\n{b64}\n")).unwrap(), Some(pub_bytes));
        assert!(matches!(parse_public_key_text("not-base64!!!"), Err(UpdateError::InvalidPublicKey(_))));
        assert!(matches!(parse_public_key_text(&STANDARD.encode([1u8; 16])), Err(UpdateError::InvalidPublicKey(_))));
    }

    #[test]
    fn ed25519_verification_accepts_valid_and_rejects_tampered_or_wrong_key() {
        let (pair, pub_bytes) = ephemeral_keypair();
        let (_, other_pub) = ephemeral_keypair();
        let payload = br#"{"schema_version":1,"version":"0.2.0"}"#;
        let sig = STANDARD.encode(pair.sign(payload).as_ref());

        verify_manifest_signature(payload, &sig, &pub_bytes).unwrap();
        assert!(matches!(
            verify_manifest_signature(br#"{"schema_version":1,"version":"0.2.1"}"#, &sig, &pub_bytes),
            Err(UpdateError::InvalidSignature(_))
        ));
        assert!(matches!(verify_manifest_signature(payload, &sig, &other_pub), Err(UpdateError::InvalidSignature(_))));
        assert!(matches!(verify_manifest_signature(payload, "", &pub_bytes), Err(UpdateError::InvalidSignature(_))));
    }

    #[test]
    fn asset_name_validation_blocks_traversal() {
        validate_asset_name("Kith-Desktop-0.1.0-macos-arm64.dmg").unwrap();
        for bad in ["", ".", "..", "../evil.dmg", "dir/file.dmg", "dir\\file.exe", "a..b.zip", "a\0b"] {
            assert!(validate_asset_name(bad).is_err(), "expected {bad:?} to be rejected");
        }
    }

    #[test]
    fn download_url_validation_requires_https_except_loopback_override() {
        validate_download_url("https://github.com/johnny0x38e/kith/releases/download/v0.1.0/a.dmg", false).unwrap();
        assert!(validate_download_url("http://example.com/a.dmg", false).is_err());
        assert!(validate_download_url("http://example.com/a.dmg", true).is_err());
        assert!(validate_download_url("http://127.0.0.1:8080/a.dmg", false).is_err());
        validate_download_url("http://127.0.0.1:8080/a.dmg", true).unwrap();
        validate_download_url("http://localhost:8080/a.dmg", true).unwrap();
        validate_download_url("http://[::1]:8080/a.dmg", true).unwrap();
    }
}
