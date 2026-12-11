#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith::plugin::{PluginAction, execute_plugin};
use kith_client::{Endpoint, HttpSseTransport};
use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_store::layout::DataLayout;
use kithd::auth::{AuthConfig, load_or_create_token};
use kithd::open_and_reconcile_store;
use kithd::routes::{AppState, api_router_with_auth};
use kithd::session::{SessionManager, SessionManagerConfig};
use std::sync::Arc;
use tokio::net::TcpListener;

#[tokio::test]
async fn kith_plugin_cli_lists_toggles_and_reloads() {
    let tmp = tempfile::tempdir().unwrap();
    let store = open_and_reconcile_store(tmp.path()).unwrap();
    let token = load_or_create_token(tmp.path()).unwrap();

    let layout = DataLayout::new(tmp.path());
    let acme_dir = layout.plugins_dir().join("acme");
    std::fs::create_dir_all(&acme_dir).unwrap();
    std::fs::write(
        acme_dir.join("plugin.toml"),
        r#"id = "acme"
name = "Acme"
version = "0.1.0"
api_version = 1
capabilities = []
description = "test"

[runtime]
kind = "process"
command = "/nonexistent-kith-plugin-bin"
args = []
"#,
    )
    .unwrap();

    let mut cfg = SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![FakeOutcome::text("ok")])));
    cfg.data_layout = Some(layout);
    cfg.plugin_config.watch_dir = false;
    let sessions = SessionManager::new(store, cfg);
    let app = api_router_with_auth(AppState::new(sessions), AuthConfig::local(token.clone()));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = HttpSseTransport::new(Endpoint { base_url: format!("http://{addr}"), token: Some(token) });

    let mut out = Vec::new();
    execute_plugin(&client, PluginAction::List, "en", &mut out).await.unwrap();
    let list_text = String::from_utf8(out).unwrap();
    assert!(list_text.contains("builtin.memory\tactive\tbuiltin"), "{list_text}");

    assert!(list_text.contains("acme\tinstalled\tprocess"), "{list_text}");

    // builtin.memory follows `[memory] enabled` in config.toml, not plugin toggles.
    let mut out = Vec::new();
    assert!(execute_plugin(&client, PluginAction::Disable("builtin.memory".into()), "en", &mut out).await.is_err());

    let mut out = Vec::new();
    execute_plugin(&client, PluginAction::Disable("acme".into()), "zh-CN", &mut out).await.unwrap();
    assert!(String::from_utf8(out).unwrap().contains("已禁用插件 acme"));

    // Enabling persists the override and starts the process; a missing binary fails the call.
    let mut out = Vec::new();
    assert!(execute_plugin(&client, PluginAction::Enable("acme".into()), "en", &mut out).await.is_err());

    let mut out = Vec::new();
    execute_plugin(&client, PluginAction::Reload("builtin.memory".into()), "zh-CN", &mut out).await.unwrap();
    assert!(String::from_utf8(out).unwrap().contains("已重新加载插件 builtin.memory"));

    server.abort();
}
