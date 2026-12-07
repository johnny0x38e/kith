//! Tests for provider traffic recording and offline cassette replay (K-033).

use kith_core::agent::{Agent, VecSink};
use kith_core::permission::{DenyAll, PermissionEngine};
use kith_core::provider::cassette::{
    CassetteMode, CassetteProvider, redact_headers, redact_json, redact_text, redact_url,
};
use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_core::session::SessionState;
use kith_protocol::event::{StopReason, Usage};
use kith_tools::ToolRegistry;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

fn fixture_cassette(name: &str) -> PathBuf {
    PathBuf::from(format!("{}/tests/fixtures/cassettes/{name}", env!("CARGO_MANIFEST_DIR")))
}

#[tokio::test]
async fn replays_checked_in_cassette_fixture_offline() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("greeting.txt"), "hello from cassette\n").unwrap();

    // Default mode (no KITH_RECORD_PROVIDER) replays offline and never invokes the live factory.
    let provider = Arc::new(
        CassetteProvider::from_env(fixture_cassette("read_file_turn.json"), vec![], || {
            panic!("live provider factory must not be called in replay mode")
        })
        .unwrap(),
    );
    let mut agent = Agent::new(provider, ToolRegistry::with_builtin(), Arc::new(DenyAll), Arc::new(VecSink::default()));
    agent.config.model = "deepseek-flash".into();

    let mut session = SessionState::new("s-replay", dir.path(), PermissionEngine::default());
    let stop = agent.run_turn(&mut session, "read greeting.txt".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(stop, StopReason::EndTurn);
    assert_eq!(session.messages.last().unwrap().text(), "greeting.txt contains: hello from cassette");
    assert_eq!(session.session_usage.input_tokens, 280);
    assert_eq!(session.session_usage.cache_read_tokens, 100);
}

#[tokio::test]
async fn records_scrubbed_cassette_and_replays_identically() {
    let dir = tempfile::tempdir().unwrap();
    let cassette_path = dir.path().join("recorded.json");
    let secret_key = "ds-live-super-secret-value-9999";

    let fake = Arc::new(FakeProvider::new(vec![FakeOutcome::text_with_usage(
        format!("answered using Bearer {secret_key} and sk-abcdefghijklmnop"),
        Usage { input_tokens: 42, output_tokens: 9, ..Usage::default() },
    )]));

    let recorder = Arc::new(CassetteProvider::record(fake, &cassette_path, vec![secret_key.into()]));
    let mut record_agent = Agent::new(recorder, ToolRegistry::new(), Arc::new(DenyAll), Arc::new(VecSink::default()));
    record_agent.config.system_prompt = format!("sys with {secret_key}");
    let mut s1 = SessionState::new("s-rec", dir.path(), PermissionEngine::default());
    let stop = record_agent
        .run_turn(&mut s1, format!("hello sk-1234567890abcdef and {secret_key}"), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(stop, StopReason::EndTurn);

    // Persisted cassette must never contain the secret key or sk-* token.
    let raw = std::fs::read_to_string(&cassette_path).unwrap();
    assert!(!raw.contains(secret_key), "secret leaked into cassette: {raw}");
    assert!(!raw.contains("sk-1234567890abcdef"), "sk- token leaked into cassette: {raw}");
    assert!(!raw.contains("sk-abcdefghijklmnop"), "response sk- token leaked into cassette: {raw}");
    assert!(raw.contains("<REDACTED>"));

    // Replay from the recorded cassette offline.
    let replayer = Arc::new(CassetteProvider::replay(&cassette_path).unwrap());
    let replay_agent = Agent::new(replayer, ToolRegistry::new(), Arc::new(DenyAll), Arc::new(VecSink::default()));
    let mut s2 = SessionState::new("s-rep", dir.path(), PermissionEngine::default());
    let stop2 = replay_agent.run_turn(&mut s2, "hello".into(), CancellationToken::new()).await.unwrap();
    assert_eq!(stop2, StopReason::EndTurn);
    assert_eq!(s2.messages.last().unwrap().text(), "answered using Bearer <REDACTED> and <REDACTED>");
    assert_eq!(s2.session_usage.input_tokens, 42);
}

#[test]
fn env_mode_and_redaction_helpers_strip_all_key_surfaces() {
    assert_eq!(CassetteMode::from_env_value(None), CassetteMode::Replay);
    assert_eq!(CassetteMode::from_env_value(Some("0")), CassetteMode::Replay);
    assert_eq!(CassetteMode::from_env_value(Some("1")), CassetteMode::Record);
    assert_eq!(CassetteMode::from_env_value(Some("true")), CassetteMode::Record);

    let secrets = vec!["my-custom-key".to_string()];
    let headers = redact_headers(
        [
            ("Authorization", "Bearer topsecret"),
            ("X-Api-Key", "ant-key-123"),
            ("Content-Type", "application/json"),
            ("X-Custom", "has my-custom-key inside"),
        ],
        &secrets,
    );
    assert_eq!(headers["authorization"], "<REDACTED>");
    assert_eq!(headers["x-api-key"], "<REDACTED>");
    assert_eq!(headers["content-type"], "application/json");
    assert_eq!(headers["x-custom"], "has <REDACTED> inside");

    let url = redact_url("https://api.example.com/v1/chat?model=flash&api_key=xyz&key=abc", &secrets);
    assert_eq!(url, "https://api.example.com/v1/chat?model=flash&api_key=<REDACTED>&key=<REDACTED>");

    let v = redact_json(&json!({"api_key": "raw", "nested": {"msg": "Bearer abc123"}}), &secrets);
    assert_eq!(v["api_key"], "<REDACTED>");
    assert_eq!(v["nested"]["msg"], "Bearer <REDACTED>");
    assert_eq!(redact_text("token sk-1234567890", &[]), "token <REDACTED>");
}
