#![allow(clippy::unwrap_used, clippy::expect_used)]

use futures::StreamExt;
use kith_client::{ClientError, CreateSessionOpts, Endpoint, HttpSseTransport, Transport};
use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_protocol::command::ClientCommand;
use kith_protocol::event::{AgentEvent, ItemDelta, StopReason};
use kith_protocol::permission::{PermissionMode, PermissionReply};
use kithd::auth::{AuthConfig, ensure_personal_principal, load_or_create_token};
use kithd::open_and_reconcile_store;
use kithd::routes::{AppState, api_router_with_auth};
use kithd::session::{SessionManager, SessionManagerConfig};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;

struct LiveDaemon {
    base_url: String,
    token: String,
    work_dir: std::path::PathBuf,
    _tmp: tempfile::TempDir,
    handle: tokio::task::JoinHandle<()>,
}

impl Drop for LiveDaemon {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl LiveDaemon {
    async fn start(outcomes: Vec<FakeOutcome>) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let work_dir = tmp.path().join("work");
        std::fs::create_dir_all(&work_dir).unwrap();

        let store = open_and_reconcile_store(tmp.path()).unwrap();
        let principal = store.call(ensure_personal_principal).await.unwrap();
        let token = load_or_create_token(tmp.path()).unwrap();

        let mut cfg = SessionManagerConfig::new(Arc::new(FakeProvider::new(outcomes)));
        cfg.default_cwd = work_dir.clone();
        let sessions = SessionManager::new(store, cfg);
        let app = api_router_with_auth(AppState::new(sessions), AuthConfig::local(token.clone(), principal));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        Self { base_url: format!("http://{addr}"), token, work_dir, _tmp: tmp, handle }
    }

    fn client(&self) -> HttpSseTransport {
        HttpSseTransport::new(Endpoint { base_url: self.base_url.clone(), token: Some(self.token.clone()) })
    }
}

#[tokio::test]
async fn http_sse_client_roundtrips_sessions_messages_events_and_approvals() {
    let daemon = LiveDaemon::start(vec![
        FakeOutcome::Stream(vec![
            Ok(kith_core::provider::ProviderEvent::TextDelta("hello ".into())),
            Ok(kith_core::provider::ProviderEvent::TextDelta("client".into())),
            Ok(kith_core::provider::ProviderEvent::Done(kith_core::provider::ProviderStop::EndTurn)),
        ]),
        FakeOutcome::tool("tc-1", "write", json!({ "path": "out.txt", "content": "via-client" })),
        FakeOutcome::text("wrote out.txt"),
    ])
    .await;

    let client = daemon.client();
    client.healthz().await.unwrap();
    let ver = client.version().await.unwrap();
    assert_eq!(ver.name, "kithd");
    assert_eq!(ver.protocol, kith_protocol::PROTOCOL_VERSION);

    // Wrong token is rejected with ClientError::Unauthorized.
    let bad = HttpSseTransport::new(Endpoint { base_url: daemon.base_url.clone(), token: Some("wrong".into()) });
    assert!(matches!(bad.create_session(CreateSessionOpts::default()).await, Err(ClientError::Unauthorized)));

    // Create session and verify it appears in list_sessions.
    let created = client
        .create_session(CreateSessionOpts { permission_mode: Some(PermissionMode::Manual), ..Default::default() })
        .await
        .unwrap();
    let list = client.list_sessions(None, None).await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, created.id);

    // Subscribe to live SSE stream and send a message via the Transport trait.
    let mut stream = Transport::subscribe(&client, &created.id, None).await.unwrap();
    Transport::send(&client, ClientCommand::SendMessage { session_id: created.id.clone(), text: "hi".into() })
        .await
        .unwrap();

    let mut deltas = String::new();
    let mut last_seq = 0;
    loop {
        let env = tokio::time::timeout(Duration::from_secs(5), stream.next())
            .await
            .expect("timed out")
            .expect("stream ended")
            .unwrap();
        assert!(env.seq > last_seq);
        last_seq = env.seq;
        match env.event {
            AgentEvent::ItemDelta { delta: ItemDelta::Text { text }, .. } => deltas.push_str(&text),
            AgentEvent::TurnFinished { reason } => {
                assert_eq!(reason, StopReason::EndTurn);
                break;
            }
            _ => {}
        }
    }
    assert_eq!(deltas, "hello client");

    // Turn 2 triggers a write tool approval; approve via client and verify file written.
    client.send_message(&created.id, "write out.txt").await.unwrap();
    loop {
        let env = tokio::time::timeout(Duration::from_secs(5), stream.next())
            .await
            .expect("timed out")
            .expect("stream ended")
            .unwrap();
        match env.event {
            AgentEvent::PermissionRequested { request } => {
                Transport::send(
                    &client,
                    ClientCommand::ResolvePermission {
                        session_id: created.id.clone(),
                        request_id: request.id,
                        reply: PermissionReply::AllowOnce,
                    },
                )
                .await
                .unwrap();
            }
            AgentEvent::TurnFinished { reason } => {
                assert_eq!(reason, StopReason::EndTurn);
                break;
            }
            _ => {}
        }
    }

    assert_eq!(std::fs::read_to_string(daemon.work_dir.join("out.txt")).unwrap(), "via-client");
    let snap = client.get_session(&created.id).await.unwrap();
    assert_eq!(snap.status, "idle");
    assert_eq!(snap.messages.last().unwrap().text(), "wrote out.txt");
}
