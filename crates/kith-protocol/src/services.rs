//! Local saved remote service management wire types.

use serde::{Deserialize, Serialize};

/// Safe summary of one saved remote service returned by `GET /v1/services`.
/// Raw device tokens are never sent to browser clients.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedServiceSummary {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub has_token: bool,
}

impl SavedServiceSummary {
    pub fn label(&self) -> String {
        if self.name.trim().is_empty() { self.url.clone() } else { self.name.clone() }
    }
}

/// Response body for `GET /v1/services`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedServicesResponse {
    #[serde(default)]
    pub services: Vec<SavedServiceSummary>,
}

/// Request body for `POST /v1/services` and `PUT /v1/services/{id}`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveServiceRequest {
    #[serde(default)]
    pub name: String,
    pub url: String,
    /// Remote device token. On `PUT /v1/services/{id}`, omitting or leaving this empty
    /// preserves the stored token when `url` is unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

impl std::fmt::Debug for SaveServiceRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SaveServiceRequest")
            .field("name", &self.name)
            .field("url", &self.url)
            .field("has_token", &self.token.as_deref().is_some_and(|t| !t.trim().is_empty()))
            .finish()
    }
}

/// Request body for `POST /v1/services/test`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestServiceRequest {
    /// Existing saved service id, if testing an edited service whose token was left unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

impl std::fmt::Debug for TestServiceRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestServiceRequest")
            .field("id", &self.id)
            .field("url", &self.url)
            .field("has_token", &self.token.as_deref().is_some_and(|t| !t.trim().is_empty()))
            .finish()
    }
}

/// Response body for `POST /v1/services/{id}/test` and `POST /v1/services/test`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceTestResult {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Whether `raw` uses plaintext HTTP outside loopback.
pub fn insecure_server(raw: &str) -> bool {
    let trimmed = raw.trim();
    let Some(rest) = trimmed.strip_prefix("http://").or_else(|| trimmed.strip_prefix("HTTP://")) else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = if let Some(inner) = authority.strip_prefix('[') {
        inner.split(']').next().unwrap_or("")
    } else {
        authority.rsplit_once(':').map_or(authority, |(h, _)| h)
    };
    let host_lower = host.to_ascii_lowercase();
    !matches!(host_lower.as_str(), "localhost" | "127.0.0.1" | "::1") && !host_lower.starts_with("127.")
}
