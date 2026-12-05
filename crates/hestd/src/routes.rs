use axum::{Json, Router, routing::get};
use serde_json::{Value, json};

pub fn router() -> Router {
    Router::new().route("/healthz", get(|| async { "ok" })).route("/v1/version", get(version))
}

async fn version() -> Json<Value> {
    Json(json!({
        "name": "hestd",
        "version": env!("CARGO_PKG_VERSION"),
        "protocol": hestor_protocol::PROTOCOL_VERSION,
        "plugin_api": hestor_plugin_api::manifest::PLUGIN_API_VERSION,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn version_reports_protocol() {
        let Json(v) = version().await;
        assert_eq!(v["protocol"], hestor_protocol::PROTOCOL_VERSION);
    }
}
