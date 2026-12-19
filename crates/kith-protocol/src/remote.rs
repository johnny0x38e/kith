//! Local `kithd` remote-entrance status and updates (K-232).

use serde::{Deserialize, Serialize};

/// Transport used by the managed remote entrance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RemoteScheme {
    /// Plain HTTP. Tokens and conversation content travel unencrypted.
    Http,
    /// HTTPS with the configured TLS certificate.
    #[default]
    Https,
}

/// Current managed remote entrance (`GET /v1/remote`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteAccessStatus {
    /// Whether Kith is currently accepting non-loopback connections.
    pub enabled: bool,
    /// Whether the next process start should reopen the remote entrance.
    pub restore_on_start: bool,
    pub scheme: RemoteScheme,
    /// Whether a TLS certificate and key are available for HTTPS.
    pub tls_available: bool,
    pub port: u16,
    /// Loopback URL used by the local Desktop client.
    pub loopback_url: String,
    /// Candidate remote URLs. Listening does not guarantee another device can connect.
    pub candidate_urls: Vec<String>,
    /// Last error from opening or restoring the remote entrance, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Partial update for `PUT /v1/remote`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct UpdateRemoteAccessRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_on_start: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheme: Option<RemoteScheme>,
}
