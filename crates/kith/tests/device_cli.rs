#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::{Json, Router, routing::get};
use serde_json::{Value, json};
use std::process::Command;

#[tokio::test]
async fn device_commands_use_hours_and_do_not_reveal_tokens_in_lists() {
    let handler = get(|| async {
        Json(json!({"devices":[
            {"id":"a","label":"Desk","created_at":1,"expires_at":2},
            {"id":"b","label":"Desk","created_at":1},
            {"id":"c","label":"Other","created_at":1,"revoked_at":2}
        ]}))
    }).post(|Json(body): Json<Value>| async move {
        assert_eq!(body["expires_in_hours"], 7);
        assert!(body.get("expires_in_days").is_none());
        Json(json!({"device":{"id":"b","label":body["label"],"created_at":0,"expires_at":25200000},"token":"issued-once"}))
    });
    let app = Router::new()
        .route(
            "/v1/version",
            get(|| async {
                Json(json!({"name":"kithd","version":"test","protocol":1,"plugin_api":1,"device_expiry_hours":true}))
            }),
        )
        .route("/v1/auth/devices", handler);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    tokio::task::spawn_blocking(move || {
        let dir = tempfile::tempdir().unwrap();
        let invoke = |args: &[&str]| {
            Command::new(env!("CARGO_BIN_EXE_kith"))
                .env("KITH_LOCALE", "en")
                .env("KITH_HOME", dir.path())
                .env("KITH_TOKEN", "local-test-token")
                .env("KITH_URL", format!("http://{address}"))
                .args(args)
                .output()
                .unwrap()
        };
        let output = invoke(&["device", "add", "Desk", "--expires-in", "7h", "--quiet"]);
        assert!(output.status.success());
        assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), "issued-once");
        let output = invoke(&["device", "ls", "--json", "--active"]);
        let rows: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "b");
        assert!(rows[0].get("token").is_none());
        let output = invoke(&["device", "revoke", "Desk"]);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("ID"));
    })
    .await
    .unwrap();
    server.abort();
}
