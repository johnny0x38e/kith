#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith::doctor::{CheckStatus, run_doctor};
use kith::localize_client_error;
use kith_client::{Endpoint, HttpSseTransport};
use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_protocol::error::ErrorCode;
use kith_protocol::owner::OwnerConfig;
use kithd::auth::{AuthConfig, load_or_create_token};
use kithd::open_and_reconcile_store;
use kithd::routes::{AppState, api_router_with_auth};
use kithd::session::{SessionManager, SessionManagerConfig};
use std::process::Command;
use std::sync::Arc;
use tokio::net::TcpListener;

#[tokio::test]
async fn doctor_reports_healthy_daemon_and_flags_bad_token_or_corrupt_db() {
    let tmp = tempfile::tempdir().unwrap();
    let store = open_and_reconcile_store(tmp.path()).unwrap();
    let token = load_or_create_token(tmp.path()).unwrap();

    // Write a private provider key file so the provider_key check succeeds.
    kithd::write_private_file(
        &tmp.path().join(kith_paths::API_KEYS),
        "[keys]\nDEEPSEEK_API_KEY = \"sk-test-doctor-key-123456\"\n",
    )
    .unwrap();

    let mut cfg = SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![FakeOutcome::text("ok")])));
    cfg.data_layout = Some(kith_store::layout::DataLayout::new(tmp.path()));
    let sessions = SessionManager::new(store, cfg);
    let app = api_router_with_auth(AppState::new(sessions), AuthConfig::local(token.clone()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    // 1. Healthy environment: the five service checks pass. Sandbox may warn when the
    // platform mechanism is missing; it must not fail the report.
    let ok_ep = Endpoint { base_url: url.clone(), token: Some(token.clone()) };
    let report = run_doctor(tmp.path(), &ok_ep).await;
    assert!(!report.has_failures(), "expected healthy doctor report, got:\n{}", report.format_text());
    for name in ["kithd", "port", "token", "provider_key", "database"] {
        assert_eq!(report.get(name).unwrap().status, CheckStatus::Ok, "check `{name}` failed");
    }
    assert_ne!(report.get("sandbox").unwrap().status, CheckStatus::Fail);

    // CLI binary `kith doctor --json` succeeds and outputs all 6 checks.
    let url_clone = url.clone();
    let token_clone = token.clone();
    let home_clone = tmp.path().to_path_buf();
    let out = tokio::task::spawn_blocking(move || {
        Command::new(env!("CARGO_BIN_EXE_kith"))
            .env_remove("KITH_DATA_HOME")
            .args([
                "--home",
                home_clone.to_str().unwrap(),
                "--url",
                &url_clone,
                "--token",
                &token_clone,
                "doctor",
                "--json",
            ])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let parsed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(parsed["checks"].as_array().unwrap().len(), 6);

    // 2. Wrong token fails auth check.
    let bad_ep = Endpoint { base_url: url.clone(), token: Some("wrong-token".into()) };
    let bad_report = run_doctor(tmp.path(), &bad_ep).await;
    assert!(bad_report.has_failures());
    assert_eq!(bad_report.get("token").unwrap().status, CheckStatus::Fail);

    // 3. Structured error code from kithd renders in the client's UI language.
    let client = HttpSseTransport::new(ok_ep);
    let err = client
        .save_owner_config(&OwnerConfig { locale: Some("fr-FR".into()), ..OwnerConfig::default() })
        .await
        .unwrap_err();
    let payload = err.error_payload().expect("expected structured error payload");
    assert_eq!(payload.code, ErrorCode::InvalidLocale);
    assert_eq!(payload.params.get("locale").map(String::as_str), Some("fr-FR"));
    assert_eq!(localize_client_error("en", &err), "Unsupported language: fr-FR.");
    assert_eq!(localize_client_error("zh-CN", &err), "不支持的语言：fr-FR。");

    server.abort();

    // 4. Stopped daemon + corrupted database file are diagnosed offline.
    let corrupt_dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(corrupt_dir.path().join("data/database")).unwrap();
    std::fs::write(corrupt_dir.path().join("data/database/kith.db"), b"not a sqlite database file").unwrap();
    let dead_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead_addr = dead_listener.local_addr().unwrap();
    drop(dead_listener);
    let offline_ep = Endpoint { base_url: format!("http://{dead_addr}"), token: None };
    let offline_report = run_doctor(corrupt_dir.path(), &offline_ep).await;
    assert!(offline_report.has_failures());
    assert_eq!(offline_report.get("kithd").unwrap().status, CheckStatus::Fail);
    assert_eq!(offline_report.get("port").unwrap().status, CheckStatus::Warn);
    assert_eq!(offline_report.get("token").unwrap().status, CheckStatus::Fail);
    assert_eq!(offline_report.get("database").unwrap().status, CheckStatus::Fail);

    // 5. ChatGPT OAuth credentials satisfy provider_key without any API key file.
    let oauth_dir = tempfile::tempdir().unwrap();
    kithd::write_private_file(
        &oauth_dir.path().join(kith_paths::OPENAI),
        r#"{"use_plan":true,"registration":{"host":"urn:uuid:test","client_id":"cid","subject":"sub"},"email":"user@example.org","tokens":{"access_token":"a","refresh_token":"r","id_token":"i","scope":"openid chatgpt.tokens.use.direct","expires_at":4102444800},"models":[{"slug":"gpt-5.2","display_name":"GPT-5.2","visibility":"list"}]}"#,
    )
    .unwrap();
    let oauth_report = run_doctor(oauth_dir.path(), &offline_ep).await;
    let check = oauth_report.get("provider_key").unwrap();
    assert_eq!(check.status, CheckStatus::Ok, "detail: {}", check.detail);
    assert!(check.detail.contains("ChatGPT"), "detail: {}", check.detail);
}
