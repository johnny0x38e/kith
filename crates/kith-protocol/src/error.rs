//! Stable wire error codes and structured error payloads shared by kithd and all clients (K-144).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Machine-readable error code returned inside `{ "error": { "code": ..., "message": ..., "params": ... } }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Unauthorized,
    Forbidden,
    NotFound,
    Conflict,
    InvalidRequest,
    InvalidLocale,
    RateLimited,
    ProviderAuth,
    ContextOverflow,
    InvalidManifest,
    CapabilityDenied,
    PluginUnavailable,
    PluginError,
    InternalError,
    #[serde(other)]
    Unknown,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unauthorized => "unauthorized",
            Self::Forbidden => "forbidden",
            Self::NotFound => "not_found",
            Self::Conflict => "conflict",
            Self::InvalidRequest => "invalid_request",
            Self::InvalidLocale => "invalid_locale",
            Self::RateLimited => "rate_limited",
            Self::ProviderAuth => "provider_auth",
            Self::ContextOverflow => "context_overflow",
            Self::InvalidManifest => "invalid_manifest",
            Self::CapabilityDenied => "capability_denied",
            Self::PluginUnavailable => "plugin_unavailable",
            Self::PluginError => "plugin_error",
            Self::InternalError => "internal_error",
            Self::Unknown => "unknown",
        }
    }

    /// Fluent message key for rendering this error in the client's UI language.
    pub fn i18n_key(self) -> Option<&'static str> {
        match self {
            Self::Unauthorized => Some("error-unauthorized"),
            Self::Forbidden => Some("error-forbidden"),
            Self::NotFound => Some("error-not-found"),
            Self::Conflict => Some("error-conflict"),
            Self::InvalidRequest => Some("error-invalid-request"),
            Self::InvalidLocale => Some("error-invalid-locale"),
            Self::RateLimited => Some("error-rate-limited"),
            Self::ProviderAuth => Some("error-provider-auth"),
            Self::ContextOverflow => Some("error-context-overflow"),
            Self::InvalidManifest => Some("error-invalid-manifest"),
            Self::CapabilityDenied => Some("error-capability-denied"),
            Self::PluginUnavailable => Some("error-plugin-unavailable"),
            Self::PluginError => Some("error-plugin-error"),
            Self::InternalError => Some("error-internal"),
            Self::Unknown => None,
        }
    }
}

/// Structured API error body carried on HTTP error responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorPayload {
    pub code: ErrorCode,
    pub message: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
}

impl ErrorPayload {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), params: BTreeMap::new() }
    }

    pub fn with_param(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.params.insert(key.into(), value.into());
        self
    }
}

/// Top-level JSON envelope `{ "error": { ... } }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorEnvelope {
    pub error: ErrorPayload,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_payload_round_trips_and_unknown_code_deserializes_gracefully() {
        let payload = ErrorPayload::new(ErrorCode::InvalidLocale, "unsupported locale").with_param("locale", "fr-FR");
        let json = serde_json::to_value(ErrorEnvelope { error: payload.clone() }).unwrap();
        assert_eq!(json["error"]["code"], "invalid_locale");
        assert_eq!(json["error"]["params"]["locale"], "fr-FR");
        let parsed: ErrorEnvelope = serde_json::from_value(json).unwrap();
        assert_eq!(parsed.error, payload);

        let future: ErrorEnvelope =
            serde_json::from_str(r#"{"error":{"code":"future_code","message":"later"}}"#).unwrap();
        assert_eq!(future.error.code, ErrorCode::Unknown);
        assert_eq!(future.error.message, "later");
    }
}
