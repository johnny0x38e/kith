//! Authentication wire types shared by `kithd`, `kith-client`, CLI, and UI (K-079, K-145).

use serde::{Deserialize, Serialize};

/// Non-secret metadata for a single issued device token (`GET /v1/auth/devices`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceTokenSummary {
    pub id: String,
    pub label: String,
    pub created_at: i64,
    #[serde(default)]
    pub last_used_at: Option<i64>,
    #[serde(default)]
    pub expires_at: Option<i64>,
    #[serde(default)]
    pub revoked_at: Option<i64>,
}

/// Request body for `POST /v1/auth/devices`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueDeviceTokenRequest {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_in_days: Option<u64>,
    /// Mutually exclusive with days. Omit both for a non-expiring token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_in_hours: Option<u64>,
}

/// One-time response body for `POST /v1/auth/devices` (`201 Created`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssuedDeviceToken {
    pub device: DeviceTokenSummary,
    pub token: String,
}

/// Issue a short-lived login link for a browser origin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueLoginCodeRequest {
    pub origin: String,
    /// Shared links always have ordinary remote permissions.
    pub share: bool,
}

/// One-time login code returned only to the authenticated caller.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssuedLoginCode {
    pub url: String,
    pub expires_in_seconds: u64,
}

impl std::fmt::Debug for IssuedLoginCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IssuedLoginCode").field("expires_in_seconds", &self.expires_in_seconds).finish_non_exhaustive()
    }
}
