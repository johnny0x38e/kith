#![allow(clippy::unwrap_used, clippy::expect_used)]

use futures::StreamExt;
use kith_client::{ClientError, CreateSessionOpts, Endpoint, HttpSseTransport, Transport};
use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_protocol::command::ClientCommand;
use kith_protocol::event::{AgentEvent, EventEnvelope, ItemDelta, ItemStart, StopReason};
use kith_protocol::permission::{PermissionMode, PermissionReply};
use kithd::auth::{AuthConfig, load_or_create_token};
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
    store: kith_store::StoreHandle,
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
        Self::start_with_capacity(outcomes, kithd::session::DEFAULT_EVENT_CHANNEL_CAPACITY).await
    }

    async fn start_with_capacity(outcomes: Vec<FakeOutcome>, event_channel_capacity: usize) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let work_dir = tmp.path().join("work");
        std::fs::create_dir_all(&work_dir).unwrap();

        let store = open_and_reconcile_store(tmp.path()).unwrap();
        let token = load_or_create_token(tmp.path()).unwrap();

        let mut cfg = SessionManagerConfig::new(Arc::new(FakeProvider::new(outcomes))).without_model_titles();
        cfg.default_cwd = work_dir.clone();
        cfg.user_home = Some(tmp.path().to_path_buf());
        cfg.event_channel_capacity = event_channel_capacity;
        let sessions = SessionManager::new(store.clone(), cfg);
        let app = api_router_with_auth(AppState::new(sessions), AuthConfig::local(token.clone()));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        Self { base_url: format!("http://{addr}"), token, work_dir, store, _tmp: tmp, handle }
    }

    fn client(&self) -> HttpSseTransport {
        HttpSseTransport::new(Endpoint { base_url: self.base_url.clone(), token: Some(self.token.clone()) })
    }
}

#[tokio::test]
async fn history_pages_reconstruct_snapshot_at_the_original_leaf() {
    use kith_core::session::{Entry, EntryKind};
    use kith_protocol::ids::EntryId;
    use kith_protocol::message::{ContentBlock, Message, Role};

    let daemon = LiveDaemon::start(vec![]).await;
    let client = daemon.client();
    let session = client.create_session(CreateSessionOpts::default()).await.unwrap().id;
    let sid = session.clone();
    daemon
        .store
        .call(move |store| {
            let mut parent = None;
            for index in 0..130 {
                let message = if index % 2 == 0 {
                    Message::user_text(format!("prompt {index}"))
                } else {
                    Message::assistant(vec![ContentBlock::Text { text: format!("reply {index}") }])
                };
                let id = EntryId::new(format!("entry-{index}"));
                store.append_entry(
                    &sid,
                    &Entry { id: id.clone(), parent, kind: EntryKind::Message(message) },
                    index,
                )?;
                parent = Some(id);
            }
            Ok(())
        })
        .await
        .unwrap();

    let full = client.get_session(&session).await.unwrap();
    let tail = client.get_session_tail(&session).await.unwrap();
    assert!(!full.truncated);
    assert_eq!(full.messages.len(), 130);
    assert_eq!(tail.messages.len(), 50);
    assert!(tail.truncated);
    assert_eq!(tail.entries, full.entries);
    let mut resume = tail.resume_cursor();
    assert!(resume.generation.is_some());
    resume.generation = Some("previous-service".into());
    let mut stream = client.subscribe_from(&session, &resume).await.unwrap();
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(2), stream.next()).await.unwrap(),
        Some(Err(ClientError::ResyncRequired { .. }))
    ));

    let sid = session.clone();
    let parent = full.leaf_entry_id.clone();
    daemon
        .store
        .call(move |store| {
            store.append_entry(
                &sid,
                &Entry {
                    id: EntryId::new("new-message"),
                    parent,
                    kind: EntryKind::Message(Message::user_text("new prompt")),
                },
                200,
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let mut messages = tail.messages;
    let mut cursor = tail.history_cursor.clone();
    let expected_outline: Vec<usize> = full
        .messages
        .iter()
        .take(cursor.as_ref().map_or(0, |c| c.before))
        .enumerate()
        .filter(|(_, message)| kith_protocol::history::is_user_prompt(message))
        .map(|(index, _)| index)
        .collect();
    assert_eq!(tail.history_outline.iter().map(|entry| entry.message_index).collect::<Vec<_>>(), expected_outline);
    while let Some(before) = cursor {
        let mut page = client.get_history(&session, &before, None).await.unwrap();
        assert_eq!(page.messages.first().unwrap().role, Role::User);
        assert_eq!(page.truncated, page.history_cursor.is_some());
        page.messages.append(&mut messages);
        messages = page.messages;
        cursor = page.history_cursor;
    }
    assert_eq!(messages, full.messages);
    if let Some(before) = tail.history_cursor {
        let all_older = client.get_history(&session, &before, Some(0)).await.unwrap();
        assert!(!all_older.truncated);
        assert_eq!(all_older.messages, full.messages[..before.before]);
        assert!(client.get_history(&session, &before, Some(before.before)).await.is_err());
    }
    assert_eq!(client.get_session(&session).await.unwrap().messages.len(), 131);
}

#[tokio::test]
async fn http_client_global_skill_toggle_roundtrips() {
    let daemon = LiveDaemon::start(vec![]).await;
    let skill_dir = daemon._tmp.path().join(".agents/skills/example");
    std::fs::create_dir_all(&skill_dir).unwrap();
    std::fs::write(skill_dir.join("SKILL.md"), "---\nname: example\ndescription: Example\n---\n").unwrap();
    let client = daemon.client();

    let skills = client.list_skills(None).await.unwrap();
    assert!(skills.iter().find(|skill| skill.skill.name == "example").unwrap().effective);
    let skills = client.set_skill_global("example", Some(false)).await.unwrap();
    assert!(!skills.iter().find(|skill| skill.skill.name == "example").unwrap().effective);
    let skills = client.list_skills(None).await.unwrap();
    assert!(!skills.iter().find(|skill| skill.skill.name == "example").unwrap().effective);
    let skills = client.set_skill_global("example", None).await.unwrap();
    assert!(skills.iter().find(|skill| skill.skill.name == "example").unwrap().effective);
}

#[tokio::test]
async fn http_client_manages_global_and_project_mcp_documents() {
    let temp = tempfile::tempdir().unwrap();
    let project_dir = temp.path().join("project");
    std::fs::create_dir_all(&project_dir).unwrap();
    let store = open_and_reconcile_store(temp.path()).unwrap();
    let token = load_or_create_token(temp.path()).unwrap();
    let mut config = SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![]))).without_model_titles();
    config.data_layout = Some(kith_store::layout::DataLayout::new(temp.path()));
    config.plugin_config.watch_dir = false;
    let app = api_router_with_auth(AppState::new(SessionManager::new(store, config)), AuthConfig::local(token.clone()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = HttpSseTransport::new(Endpoint { base_url: format!("http://{addr}"), token: Some(token) });
    let project = client.add_project(project_dir.to_str().unwrap()).await.unwrap();
    let global = client.mcp_document(None).await.unwrap().document;
    let document = r#"{"mcpServers":{"global":{"command":"server"}}}"#.to_owned();
    client
        .save_mcp_document(
            None,
            &kith_protocol::mcp::SaveMcpDocument { previous: global.clone(), document: document.clone() },
        )
        .await
        .unwrap();
    assert_eq!(client.mcp_document(None).await.unwrap().document, document);
    client.set_plugin_global("global", Some(true)).await.unwrap();
    assert_eq!(
        client.list_plugins_for(None).await.unwrap().iter().find(|p| p.id == "global").unwrap().effective,
        Some(true)
    );
    assert!(
        client
            .save_mcp_document(
                None,
                &kith_protocol::mcp::SaveMcpDocument { previous: document.clone(), document: "{}".into() }
            )
            .await
            .is_err()
    );
    assert_eq!(client.mcp_document(None).await.unwrap().document, document);
    assert!(
        client
            .save_mcp_document(None, &kith_protocol::mcp::SaveMcpDocument { previous: global, document: "{}".into() })
            .await
            .is_err()
    );
    let initial = client.mcp_document(Some(&project.id)).await.unwrap().document;
    let local = r#"{"mcpServers":{"local":{"url":"https://example.org/mcp"}}}"#.to_owned();
    client
        .save_mcp_document(
            Some(&project.id),
            &kith_protocol::mcp::SaveMcpDocument { previous: initial, document: local.clone() },
        )
        .await
        .unwrap();
    assert_eq!(client.mcp_document(Some(&project.id)).await.unwrap().document, local);
    let id = format!("project_mcp.{}.local", project.id);
    let before = client.list_plugins_for(Some(&project.id)).await.unwrap();
    assert_eq!(before.iter().find(|p| p.id == id).unwrap().effective, Some(false));
    client.set_project_plugin(&project.id, &id, Some(true)).await.unwrap();
    let after = client.list_plugins_for(Some(&project.id)).await.unwrap();
    assert_eq!(after.iter().find(|p| p.id == id).unwrap().effective, Some(true));
    server.abort();
}

#[tokio::test]
async fn http_client_set_mode_updates_the_session_snapshot() {
    let daemon = LiveDaemon::start(vec![]).await;
    let client = daemon.client();
    let created = client
        .create_session(CreateSessionOpts { permission_mode: Some(PermissionMode::Ask), ..Default::default() })
        .await
        .unwrap();

    let updated = client.set_mode(&created.id, PermissionMode::Auto).await.unwrap();
    assert_eq!(updated.session_id, created.id);
    assert_eq!(updated.permission_mode, PermissionMode::Auto);
    let snap = client.get_session(&created.id).await.unwrap();
    assert_eq!(snap.permission_mode, PermissionMode::Auto);

    Transport::send(&client, ClientCommand::SetMode { session_id: created.id.clone(), mode: PermissionMode::Ask })
        .await
        .unwrap();
    let snap = client.get_session(&created.id).await.unwrap();
    assert_eq!(snap.permission_mode, PermissionMode::Ask);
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
        .create_session(CreateSessionOpts { permission_mode: Some(PermissionMode::Ask), ..Default::default() })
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
    // `TurnFinished` is emitted before the runner marks the session idle and drains the queue.
    let snap = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let snap = client.get_session(&created.id).await.unwrap();
            if snap.status == "idle" {
                return snap;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .expect("session did not become idle after TurnFinished");
    assert_eq!(snap.messages.last().unwrap().text(), "wrote out.txt");
}

#[tokio::test]
async fn reconnect_mid_multi_step_turn_preserves_every_durable_event_without_duplicates() {
    let daemon = LiveDaemon::start(vec![
        FakeOutcome::tool("tc-read", "read", json!({ "path": "seed.txt" })),
        FakeOutcome::tool("tc-write", "write", json!({ "path": "seed.txt", "content": "updated" })),
        FakeOutcome::Stream(vec![
            Ok(kith_core::provider::ProviderEvent::TextDelta("all ".into())),
            Ok(kith_core::provider::ProviderEvent::TextDelta("done".into())),
            Ok(kith_core::provider::ProviderEvent::Done(kith_core::provider::ProviderStop::EndTurn)),
        ]),
    ])
    .await;
    std::fs::write(daemon.work_dir.join("seed.txt"), "initial").unwrap();

    let client = daemon.client();
    let created = client
        .create_session(CreateSessionOpts { permission_mode: Some(PermissionMode::Ask), ..Default::default() })
        .await
        .unwrap();

    // Reference observer stays connected throughout the entire turn.
    let mut observer = client.subscribe_events(&created.id, None).await.unwrap();
    let observer_task = tokio::spawn(async move {
        let mut durable: Vec<EventEnvelope> = Vec::new();
        loop {
            let env = tokio::time::timeout(Duration::from_secs(5), observer.next())
                .await
                .expect("observer timeout")
                .expect("observer closed")
                .unwrap();
            let done = matches!(env.event, AgentEvent::TurnFinished { .. });
            if env.event.is_durable() {
                durable.push(env);
            }
            if done {
                break;
            }
        }
        durable
    });

    // Flaky client connects, sends message, and drops its SSE connection twice mid-turn.
    let mut flaky = client.subscribe_events(&created.id, None).await.unwrap();
    client.send_message(&created.id, "read and update seed.txt").await.unwrap();

    let mut collected: Vec<EventEnvelope> = Vec::new();
    let mut last_seq = 0u64;

    // Disconnect #1: drop connection right after seeing the `read` tool start.
    loop {
        let env = tokio::time::timeout(Duration::from_secs(5), flaky.next()).await.unwrap().unwrap().unwrap();
        assert!(env.seq > last_seq, "non-monotonic seq {} after {}", env.seq, last_seq);
        last_seq = env.seq;
        let trigger = matches!(
            &env.event,
            AgentEvent::ItemStarted { item: ItemStart::ToolCall { name, .. }, .. } if name == "read"
        );
        collected.push(env);
        if trigger {
            break;
        }
    }
    drop(flaky);

    // Reconnect #1 with Last-Event-ID = last_seq, approve the `write` tool, then disconnect again.
    let mut flaky = client.subscribe_events(&created.id, Some(last_seq)).await.unwrap();
    loop {
        let env = tokio::time::timeout(Duration::from_secs(5), flaky.next()).await.unwrap().unwrap().unwrap();
        assert!(env.seq > last_seq, "duplicate/out-of-order seq {} after {}", env.seq, last_seq);
        last_seq = env.seq;
        let perm_id = match &env.event {
            AgentEvent::PermissionRequested { request } => Some(request.id.clone()),
            _ => None,
        };
        collected.push(env);
        if let Some(pid) = perm_id {
            client.resolve_permission(&created.id, &pid, PermissionReply::AllowOnce).await.unwrap();
            break;
        }
    }
    drop(flaky);

    // Reconnect #2 with Last-Event-ID = last_seq and read through TurnFinished.
    let mut flaky = client.subscribe_events(&created.id, Some(last_seq)).await.unwrap();
    loop {
        let env = tokio::time::timeout(Duration::from_secs(5), flaky.next()).await.unwrap().unwrap().unwrap();
        assert!(env.seq > last_seq, "duplicate/out-of-order seq {} after {}", env.seq, last_seq);
        last_seq = env.seq;
        let done = matches!(env.event, AgentEvent::TurnFinished { .. });
        collected.push(env);
        if done {
            break;
        }
    }

    let expected_durable = observer_task.await.unwrap();
    let flaky_durable: Vec<EventEnvelope> = collected.into_iter().filter(|e| e.event.is_durable()).collect();

    assert_eq!(flaky_durable.len(), expected_durable.len(), "durable event count mismatch across reconnects");
    for (got, want) in flaky_durable.iter().zip(expected_durable.iter()) {
        assert_eq!(got.seq, want.seq);
        assert_eq!(got.event, want.event);
    }
    assert_eq!(std::fs::read_to_string(daemon.work_dir.join("seed.txt")).unwrap(), "updated");
}

#[tokio::test]
async fn slow_http_sse_client_recovers_via_resync_and_snapshot() {
    let mut burst: Vec<Result<kith_core::provider::ProviderEvent, kith_core::provider::ProviderError>> =
        (0..25).map(|i| Ok(kith_core::provider::ProviderEvent::TextDelta(format!("c{i} ")))).collect();
    burst.push(Ok(kith_core::provider::ProviderEvent::Done(kith_core::provider::ProviderStop::EndTurn)));

    let daemon =
        LiveDaemon::start_with_capacity(vec![FakeOutcome::Stream(burst), FakeOutcome::text("turn-2")], 2).await;
    let client = daemon.client();
    let created = client.create_session(CreateSessionOpts::default()).await.unwrap();

    // Open SSE stream but do not drain it while turn 1 overflows capacity=2.
    let mut slow = client.subscribe_events(&created.id, None).await.unwrap();
    client.send_message(&created.id, "burst").await.unwrap();

    // Wait for turn 1 to finish via snapshot polling.
    let snap = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let s = client.get_session(&created.id).await.unwrap();
            if s.status == "idle" && s.messages.len() == 2 {
                return s;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .unwrap();

    // Draining the lagged stream yields ResyncRequired.
    let mut saw_resync = false;
    while let Some(item) = tokio::time::timeout(Duration::from_secs(5), slow.next()).await.unwrap() {
        if let Err(ClientError::ResyncRequired { skipped }) = item {
            assert!(skipped > 0);
            saw_resync = true;
            break;
        }
    }
    assert!(saw_resync, "expected ClientError::ResyncRequired from lagged SSE stream");

    // Reconnect from snapshot's last_event_seq and receive turn 2 cleanly.
    let mut resumed = client.subscribe_events(&created.id, Some(snap.last_event_seq)).await.unwrap();
    client.send_message(&created.id, "after resync").await.unwrap();
    let mut got_turn2 = false;
    loop {
        let env = tokio::time::timeout(Duration::from_secs(5), resumed.next()).await.unwrap().unwrap().unwrap();
        assert!(env.seq > snap.last_event_seq);
        if matches!(&env.event, AgentEvent::ItemDelta { delta: ItemDelta::Text { text }, .. } if text == "turn-2") {
            got_turn2 = true;
        }
        if matches!(env.event, AgentEvent::TurnFinished { reason: StopReason::EndTurn }) {
            break;
        }
    }
    assert!(got_turn2);
}
