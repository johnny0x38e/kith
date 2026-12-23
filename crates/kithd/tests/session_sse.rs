#![allow(clippy::unwrap_used, clippy::expect_used)]

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use futures::stream;
use http_body_util::BodyExt;
use kith_core::provider::{
    ChatRequest, FakeOutcome, FakeProvider, ModelInfo, Provider, ProviderError, ProviderEvent, ProviderStop,
    ProviderStream,
};
use kith_protocol::event::{AgentEvent, EventEnvelope, ItemDelta, StopReason};
use kith_store::{Store, StoreHandle};
use kithd::auth::AuthConfig;
use kithd::routes::{AppState, CreateSessionResponse, api_router_with_auth};
use kithd::session::{SessionManager, SessionManagerConfig};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::sync::{Notify, mpsc};
use tower::ServiceExt;

#[derive(Debug, Clone)]
struct SseFrame {
    id: Option<String>,
    event: Option<String>,
    data: String,
}

struct SseReader {
    body: Body,
    buf: String,
    ready: VecDeque<SseFrame>,
}

impl SseReader {
    fn new(body: Body) -> Self {
        Self { body, buf: String::new(), ready: VecDeque::new() }
    }

    fn drain_buf(&mut self) {
        while let Some(pos) = self.buf.find("\n\n") {
            let raw = self.buf[..pos].to_string();
            self.buf.drain(..pos + 2);
            let mut id = None;
            let mut event = None;
            let mut data_lines = Vec::new();
            for line in raw.lines() {
                let line = line.strip_suffix('\r').unwrap_or(line);
                if line.is_empty() || line.starts_with(':') {
                    continue;
                }
                if let Some(v) = line.strip_prefix("id:") {
                    id = Some(v.trim_start().to_string());
                } else if let Some(v) = line.strip_prefix("event:") {
                    event = Some(v.trim_start().to_string());
                } else if let Some(v) = line.strip_prefix("data:") {
                    data_lines.push(v.trim_start().to_string());
                }
            }
            if id.is_some() || event.is_some() || !data_lines.is_empty() {
                self.ready.push_back(SseFrame { id, event, data: data_lines.join("\n") });
            }
        }
    }

    async fn next_frame(&mut self) -> Option<SseFrame> {
        loop {
            self.drain_buf();
            if let Some(frame) = self.ready.pop_front() {
                return Some(frame);
            }
            let frame = self.body.frame().await?;
            let data = frame.expect("body frame error").into_data().ok()?;
            self.buf.push_str(&String::from_utf8_lossy(&data).replace("\r\n", "\n"));
        }
    }
}

struct GatedProvider {
    started: Arc<Notify>,
    release: Arc<Notify>,
    calls: AtomicUsize,
}

impl GatedProvider {
    fn new() -> (Arc<Self>, Arc<Notify>, Arc<Notify>) {
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let p =
            Arc::new(Self { started: Arc::clone(&started), release: Arc::clone(&release), calls: AtomicUsize::new(0) });
        (p, started, release)
    }
}

#[async_trait]
impl Provider for GatedProvider {
    fn id(&self) -> &str {
        "gated"
    }

    fn models(&self) -> Vec<ModelInfo> {
        vec![ModelInfo {
            id: "mock-1".into(),
            context_window: 100_000,
            max_output: 4096,
            capabilities: Default::default(),
        }]
    }

    async fn stream(&self, _req: ChatRequest) -> Result<ProviderStream, ProviderError> {
        let call = self.calls.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel::<Result<ProviderEvent, ProviderError>>(8);
        if call == 0 {
            let started = Arc::clone(&self.started);
            let release = Arc::clone(&self.release);
            tokio::spawn(async move {
                let _ = tx.send(Ok(ProviderEvent::TextDelta("alpha ".into()))).await;
                started.notify_one();
                release.notified().await;
                let _ = tx.send(Ok(ProviderEvent::TextDelta("beta".into()))).await;
                let _ = tx.send(Ok(ProviderEvent::Done(ProviderStop::EndTurn))).await;
            });
        } else {
            tokio::spawn(async move {
                let _ = tx.send(Ok(ProviderEvent::TextDelta("live-turn-2".into()))).await;
                let _ = tx.send(Ok(ProviderEvent::Done(ProviderStop::EndTurn))).await;
            });
        }
        let s = stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|item| (item, rx)) });
        Ok(Box::pin(s))
    }
}

struct SseTestEnv {
    sessions: SessionManager,
    app: Router,
    _tmp: tempfile::TempDir,
}

impl SseTestEnv {
    fn new(provider: Arc<dyn Provider>, capacity: usize) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let handle = StoreHandle::spawn(store).unwrap();

        let mut cfg = SessionManagerConfig::new(provider).without_model_titles();
        cfg.default_cwd = tmp.path().to_path_buf();
        cfg.event_channel_capacity = capacity;
        let sessions = SessionManager::new(handle, cfg);
        let app = api_router_with_auth(AppState::new(sessions.clone()), AuthConfig::local("test-token"));
        Self { sessions, app, _tmp: tmp }
    }

    async fn create_session(&self) -> String {
        let req = Request::builder()
            .method(Method::POST)
            .uri("/v1/sessions")
            .header(header::AUTHORIZATION, "Bearer test-token")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{}"))
            .unwrap();
        let resp = self.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::CREATED);
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let created: CreateSessionResponse = serde_json::from_slice(&bytes).unwrap();
        created.id.as_str().to_string()
    }

    async fn post_message(&self, sid: &str, text: &str) {
        let req = Request::builder()
            .method(Method::POST)
            .uri(format!("/v1/sessions/{sid}/messages"))
            .header(header::AUTHORIZATION, "Bearer test-token")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(serde_json::to_vec(&json!({ "text": text })).unwrap()))
            .unwrap();
        let resp = self.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::ACCEPTED);
    }

    async fn open_sse(&self, uri: &str, last_event_id: Option<&str>, authorized: bool) -> axum::response::Response {
        let mut builder = Request::builder().method(Method::GET).uri(uri);
        if let Some(id) = last_event_id {
            builder = builder.header("last-event-id", id);
        }
        if authorized {
            builder = builder.header(header::AUTHORIZATION, "Bearer test-token");
        }
        let req = builder.body(Body::empty()).unwrap();
        self.app.clone().oneshot(req).await.unwrap()
    }
}

#[tokio::test]
async fn turn_file_result_is_persisted_before_ready_event() {
    use kith_core::turn_files::FileContents;
    use kith_protocol::ids::SessionId;
    use kith_store::turn_files_repo::TurnFilesRepository;

    let (provider, started, release) = GatedProvider::new();
    let env = SseTestEnv::new(provider, 64);
    std::fs::write(env._tmp.path().join("example.txt"), b"before").unwrap();
    let sid = env.create_session().await;
    env.post_message(&sid, "change file").await;
    tokio::time::timeout(Duration::from_secs(10), started.notified()).await.unwrap();
    std::fs::write(env._tmp.path().join("example.txt"), b"after").unwrap();
    release.notify_one();
    let session = SessionId::new(&sid);
    env.sessions.wait_idle(&session).await;
    let result = env
        .sessions
        .store()
        .call({
            let session = session.clone();
            move |store| TurnFilesRepository::new(&store.conn).latest(&session)
        })
        .await
        .unwrap()
        .unwrap();
    assert!(result.complete);
    assert!(result.prompt_entry.is_some());
    assert_eq!(result.output_tokens, None);
    assert_eq!(result.changes.len(), 1);
    assert_eq!(result.changes[0].path, std::path::Path::new("example.txt"));
    assert_eq!(result.changes[0].before, Some(FileContents::Bytes(b"before".to_vec())));
    assert_eq!(result.changes[0].after, Some(FileContents::Bytes(b"after".to_vec())));
    let events = env.sessions.store().call(move |store| store.list_events_after(&session, 0)).await.unwrap();
    let finished = events.iter().position(|event| matches!(event.event, AgentEvent::TurnFinished { .. })).unwrap();
    let ready = events.iter().position(|event| matches!(event.event, AgentEvent::TurnFilesReady { .. })).unwrap();
    assert!(ready > finished);
    let request = Request::builder()
        .uri(format!("/v1/sessions/{sid}/turn-files"))
        .header(header::AUTHORIZATION, "Bearer test-token")
        .body(Body::empty())
        .unwrap();
    let response = env.app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let turns: Vec<kith_protocol::files::TurnFileResult> = serde_json::from_slice(&body).unwrap();
    assert_eq!(turns[0].files[0].path, "example.txt");
    let request = Request::builder()
        .uri(format!("/v1/sessions/{sid}/turn-files/1?path=example.txt"))
        .header(header::AUTHORIZATION, "Bearer test-token")
        .body(Body::empty())
        .unwrap();
    let response = env.app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let content: kith_protocol::files::TurnFileContent = serde_json::from_slice(&body).unwrap();
    assert_eq!(content.before.as_deref(), Some("before"));
    assert_eq!(content.after.as_deref(), Some("after"));
}

#[tokio::test]
async fn compact_still_rejects_an_actively_running_turn() {
    let (provider, started, release) = GatedProvider::new();
    let env = SseTestEnv::new(provider, 64);
    let sid = env.create_session().await;
    env.post_message(&sid, "working").await;
    tokio::time::timeout(Duration::from_secs(10), started.notified()).await.unwrap();
    let session = kith_protocol::ids::SessionId::new(&sid);
    let error = env.sessions.compact_session(&session).await.unwrap_err();
    assert!(error.to_string().contains("cannot compact while a turn is running"));
    release.notify_one();
    env.sessions.wait_idle(&session).await;
}

#[tokio::test]
async fn sse_streams_live_events_with_matching_ids() {
    let env = SseTestEnv::new(
        Arc::new(FakeProvider::new(vec![FakeOutcome::Stream(vec![
            Ok(ProviderEvent::TextDelta("hi ".into())),
            Ok(ProviderEvent::TextDelta("there".into())),
            Ok(ProviderEvent::Done(ProviderStop::EndTurn)),
        ])])),
        64,
    );
    let sid = env.create_session().await;

    let resp = env.open_sse(&format!("/v1/sessions/{sid}/events"), None, true).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let content_type = resp.headers().get(header::CONTENT_TYPE).unwrap().to_str().unwrap();
    assert!(content_type.starts_with("text/event-stream"));
    let mut reader = SseReader::new(resp.into_body());

    env.post_message(&sid, "hello").await;

    let mut envelopes = Vec::new();
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(5), reader.next_frame())
            .await
            .expect("timed out waiting for SSE frame")
            .expect("SSE stream ended early");
        assert!(frame.event.is_none());
        let env: EventEnvelope = serde_json::from_str(&frame.data).unwrap();
        assert_eq!(frame.id.as_deref(), Some(env.seq.to_string().as_str()));
        let done = matches!(env.event, AgentEvent::TurnFinished { .. });
        envelopes.push(env);
        if done {
            break;
        }
    }

    let seqs: Vec<u64> = envelopes.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, (1..=envelopes.len() as u64).collect::<Vec<_>>());
    assert!(envelopes.iter().any(|e| matches!(
        &e.event,
        AgentEvent::ItemDelta { delta: ItemDelta::Text { text }, .. } if text == "hi "
    )));
    assert!(matches!(
        envelopes.last().map(|e| &e.event),
        Some(AgentEvent::TurnFinished { reason: StopReason::EndTurn })
    ));
}

#[tokio::test]
async fn sse_last_event_id_replays_durable_events_then_follows_live_stream() {
    let (provider, started, release) = GatedProvider::new();
    let env = SseTestEnv::new(provider, 64);
    let sid = env.create_session().await;

    // Client 1 subscribes, sees the first delta, then disconnects mid-turn.
    let resp1 = env.open_sse(&format!("/v1/sessions/{sid}/events"), None, true).await;
    assert_eq!(resp1.status(), StatusCode::OK);
    let mut reader1 = SseReader::new(resp1.into_body());

    env.post_message(&sid, "turn 1").await;

    let last_seen_id = loop {
        let frame = tokio::time::timeout(Duration::from_secs(5), reader1.next_frame()).await.unwrap().unwrap();
        let ev: EventEnvelope = serde_json::from_str(&frame.data).unwrap();
        if matches!(&ev.event, AgentEvent::ItemDelta { delta: ItemDelta::Text { text }, .. } if text == "alpha ") {
            break ev.seq;
        }
    };
    started.notified().await;
    drop(reader1);

    // Finish turn 1 with zero connected SSE clients.
    release.notify_one();
    env.sessions.wait_idle(&kith_protocol::ids::SessionId::new(&sid)).await;

    // Client 2 reconnects using Last-Event-ID.
    let resp2 = env.open_sse(&format!("/v1/sessions/{sid}/events"), Some(&last_seen_id.to_string()), true).await;
    assert_eq!(resp2.status(), StatusCode::OK);
    let mut reader2 = SseReader::new(resp2.into_body());

    let mut replayed = Vec::new();
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(5), reader2.next_frame()).await.unwrap().unwrap();
        let ev: EventEnvelope = serde_json::from_str(&frame.data).unwrap();
        let done = matches!(ev.event, AgentEvent::TurnFinished { .. });
        replayed.push(ev);
        if done {
            break;
        }
    }
    assert!(!replayed.is_empty());
    assert!(replayed.iter().all(|e| e.seq > last_seen_id && e.event.is_durable()));
    let turn1_end_seq = replayed.last().unwrap().seq;

    // Keep the same SSE connection open and start turn 2 to verify replay -> live handoff.
    env.post_message(&sid, "turn 2").await;
    let mut live_turn2 = Vec::new();
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(5), reader2.next_frame()).await.unwrap().unwrap();
        let ev: EventEnvelope = serde_json::from_str(&frame.data).unwrap();
        let done = matches!(ev.event, AgentEvent::TurnFinished { .. });
        live_turn2.push(ev);
        if done {
            break;
        }
    }
    assert!(live_turn2.first().unwrap().seq > turn1_end_seq);
    assert!(live_turn2.iter().any(|e| matches!(
        &e.event,
        AgentEvent::ItemDelta { delta: ItemDelta::Text { text }, .. } if text == "live-turn-2"
    )));
}

#[tokio::test]
async fn sse_slow_subscriber_receives_resync_event_and_closes() {
    let mut stream_events: Vec<Result<ProviderEvent, ProviderError>> =
        (0..20).map(|i| Ok(ProviderEvent::TextDelta(format!("delta-{i} ")))).collect();
    stream_events.push(Ok(ProviderEvent::Done(ProviderStop::EndTurn)));

    let env = SseTestEnv::new(Arc::new(FakeProvider::new(vec![FakeOutcome::Stream(stream_events)])), 2);
    let sid = env.create_session().await;

    let resp = env.open_sse(&format!("/v1/sessions/{sid}/events"), None, true).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let mut reader = SseReader::new(resp.into_body());

    // Overflow the tiny capacity=2 channel while the client isn't reading.
    env.post_message(&sid, "flood").await;
    env.sessions.wait_idle(&kith_protocol::ids::SessionId::new(&sid)).await;

    let frame = tokio::time::timeout(Duration::from_secs(5), reader.next_frame())
        .await
        .expect("timed out waiting for resync")
        .expect("expected resync event");
    assert_eq!(frame.event.as_deref(), Some("resync"));
    let payload: Value = serde_json::from_str(&frame.data).unwrap();
    assert_eq!(payload["session_id"], sid);
    assert!(payload["skipped"].as_u64().unwrap() > 0);

    // Stream closes cleanly after emitting resync so the client reconnects after snapshot.
    let next = tokio::time::timeout(Duration::from_secs(2), reader.next_frame()).await.unwrap();
    assert!(next.is_none());
}

#[tokio::test]
async fn sse_rejects_invalid_last_event_id_and_unauthorized_requests() {
    let env = SseTestEnv::new(Arc::new(FakeProvider::new(vec![])), 16);
    let sid = env.create_session().await;

    let bad = env.open_sse(&format!("/v1/sessions/{sid}/events"), Some("not-a-number"), true).await;
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);

    let unauthorized = env.open_sse(&format!("/v1/sessions/{sid}/events"), None, false).await;
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);

    let missing = env.open_sse("/v1/sessions/unknown/events", None, true).await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
}
