#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith::chat::{ChatOptions, execute_chat, execute_chat_with_interrupt};
use kith_client::{Endpoint, HttpSseTransport};
use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_protocol::permission::PermissionMode;
use kithd::auth::{AuthConfig, load_or_create_token};
use kithd::open_and_reconcile_store;
use kithd::routes::{AppState, api_router_with_auth};
use kithd::session::{SessionManager, SessionManagerConfig};
use serde_json::json;
use std::io::Cursor;
use std::sync::Arc;
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

struct TestDaemon {
    client: HttpSseTransport,
    provider: Arc<FakeProvider>,
    work_dir: std::path::PathBuf,
    _tmp: tempfile::TempDir,
    handle: tokio::task::JoinHandle<()>,
}

impl Drop for TestDaemon {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl TestDaemon {
    async fn start(outcomes: Vec<FakeOutcome>) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let work_dir = tmp.path().join("work");
        std::fs::create_dir_all(&work_dir).unwrap();

        let store = open_and_reconcile_store(tmp.path()).unwrap();
        let token = load_or_create_token(tmp.path()).unwrap();

        let provider = Arc::new(FakeProvider::new(outcomes));
        let mut cfg = SessionManagerConfig::new(provider.clone());
        cfg.default_cwd = work_dir.clone();
        let sessions = SessionManager::new(store, cfg);
        let app = api_router_with_auth(AppState::new(sessions), AuthConfig::local(token.clone()));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = HttpSseTransport::new(Endpoint { base_url: format!("http://{addr}"), token: Some(token) });
        Self { client, provider, work_dir, _tmp: tmp, handle }
    }
}

#[tokio::test]
async fn kith_chat_runs_multi_turn_with_approval_ask_user_and_slash_commands() {
    let daemon = TestDaemon::start(vec![
        // Turn 1: write tool requires approval, then replies.
        FakeOutcome::tool("tc-1", "write", json!({ "path": "notes.txt", "content": "multi-turn" })),
        FakeOutcome::text("Wrote notes.txt."),
        // Turn 2: ask_user with options, then replies.
        FakeOutcome::tool("tc-2", "ask_user", json!({ "question": "Which language?", "options": ["Rust", "Go"] })),
        FakeOutcome::text("Using Rust."),
    ])
    .await;

    let script = concat!(
        "create notes\n",
        "a\n",
        "/mode accept-edits\n",
        "/help\n",
        "/session\n",
        "pick a language\n",
        "1\n",
        "/exit\n",
    );
    let mut input = BufReader::new(Cursor::new(script.as_bytes().to_vec()));
    let mut out = Vec::new();
    let mut err = Vec::new();

    execute_chat(
        &daemon.client,
        ChatOptions {
            cwd: Some(daemon.work_dir.to_string_lossy().into_owned()),
            mode: Some(PermissionMode::Manual),
            ..ChatOptions::default()
        },
        "en",
        &mut input,
        &mut out,
        &mut err,
    )
    .await
    .unwrap();

    let stdout_text = String::from_utf8(out).unwrap();
    let stderr_text = String::from_utf8(err).unwrap();
    assert!(stdout_text.contains("Wrote notes.txt."));
    assert!(stdout_text.contains("Using Rust."));
    assert!(stderr_text.contains("Permission needed"));
    assert!(stderr_text.contains("Permission mode: accept-edits"));
    assert!(stderr_text.contains("Question from Kith"));
    assert!(stderr_text.contains("1. Rust"));
    assert!(stderr_text.contains("Bye."));
    assert_eq!(std::fs::read_to_string(daemon.work_dir.join("notes.txt")).unwrap(), "multi-turn");

    // Verify model received "Rust" as the ask_user tool result in request 4.
    let reqs = daemon.provider.requests();
    assert_eq!(reqs.len(), 4);
    let last_msg = reqs[3].messages.last().unwrap();
    assert!(
        last_msg.content.iter().any(|b| matches!(b, kith_protocol::message::ContentBlock::ToolResult { content, is_error: false, .. } if content == "Rust")),
        "expected ask_user tool_result = Rust, got {:?}",
        last_msg.content
    );
}

#[tokio::test]
async fn kith_chat_interrupts_pending_approval_and_continues_session() {
    let daemon = TestDaemon::start(vec![
        // Turn 1 triggers a write approval that will be interrupted.
        FakeOutcome::tool("tc-1", "write", json!({ "path": "aborted.txt", "content": "nope" })),
        // Turn 2 completes normally after the interrupt.
        FakeOutcome::text("Back on track."),
    ])
    .await;

    let (mut writer, reader) = tokio::io::duplex(4096);
    let (interrupt_tx, interrupt_rx) = mpsc::unbounded_channel();

    let client = daemon.client.clone();
    let cwd = daemon.work_dir.to_string_lossy().into_owned();
    let chat_task = tokio::spawn(async move {
        let mut buf_reader = BufReader::new(reader);
        let mut out = Vec::new();
        let mut err = Vec::new();
        execute_chat_with_interrupt(
            &client,
            ChatOptions { cwd: Some(cwd), mode: Some(PermissionMode::Manual), ..ChatOptions::default() },
            "zh-CN",
            &mut buf_reader,
            &mut out,
            &mut err,
            Some(interrupt_rx),
        )
        .await
        .unwrap();
        (String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    });

    // Send turn 1 prompt; wait until kithd has a pending permission request, then send interrupt.
    writer.write_all(b"write aborted file\n").await.unwrap();
    let mut sid = None;
    for _ in 0..100 {
        let sessions = daemon.client.list_sessions(None, Some(10)).await.unwrap();
        if let Some(first) = sessions.first() {
            let snap = daemon.client.get_session(&first.id).await.unwrap();
            if !snap.pending_permissions.is_empty() {
                sid = Some(first.id.clone());
                break;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let sid = sid.expect("expected pending permission before interrupt");

    interrupt_tx.send(()).unwrap();
    // Wait until kithd marks the turn interrupted before sending turn 2.
    let mut saw_interrupted = false;
    for _ in 0..100 {
        let snap = daemon.client.get_session(&sid).await.unwrap();
        if snap.pending_permissions.is_empty() && snap.status == "interrupted" {
            saw_interrupted = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(saw_interrupted, "expected session to reach interrupted status");

    writer.write_all(b"continue please\n/exit\n").await.unwrap();
    drop(writer);

    let (stdout_text, stderr_text) = chat_task.await.unwrap();
    assert!(!daemon.work_dir.join("aborted.txt").exists());
    assert!(stderr_text.contains("正在中断当前回复"));
    assert!(stderr_text.contains("已停止：interrupted"));
    assert!(stdout_text.contains("Back on track."));
    assert!(stderr_text.contains("再见。"));
}

#[tokio::test]
async fn kith_chat_can_resume_existing_session() {
    let daemon = TestDaemon::start(vec![FakeOutcome::text("First reply."), FakeOutcome::text("Second reply.")]).await;

    let created = daemon
        .client
        .create_session(kith_client::CreateSessionOpts {
            cwd: Some(daemon.work_dir.to_string_lossy().into_owned()),
            ..Default::default()
        })
        .await
        .unwrap();

    // Run turn 1 in first chat invocation.
    let mut in1 = BufReader::new(Cursor::new(b"hello\n/exit\n".to_vec()));
    let mut out1 = Vec::new();
    let mut err1 = Vec::new();
    execute_chat(
        &daemon.client,
        ChatOptions { session: Some(created.id.clone()), ..ChatOptions::default() },
        "en",
        &mut in1,
        &mut out1,
        &mut err1,
    )
    .await
    .unwrap();
    assert!(String::from_utf8(out1).unwrap().contains("First reply."));

    // Resume the same session in a second chat invocation.
    let mut in2 = BufReader::new(Cursor::new(b"follow up\n/exit\n".to_vec()));
    let mut out2 = Vec::new();
    let mut err2 = Vec::new();
    execute_chat(
        &daemon.client,
        ChatOptions { session: Some(created.id.clone()), ..ChatOptions::default() },
        "en",
        &mut in2,
        &mut out2,
        &mut err2,
    )
    .await
    .unwrap();
    assert!(String::from_utf8(out2).unwrap().contains("Second reply."));
    let err2_text = String::from_utf8(err2).unwrap();
    assert!(err2_text.contains("Resumed chat session"));
    assert!(err2_text.contains("(2 messages)"));
}

#[tokio::test]
async fn kith_chat_supports_compact_entries_and_fork_commands() {
    let daemon = TestDaemon::start(vec![
        FakeOutcome::text("Reply one."),
        FakeOutcome::text("[]"),
        FakeOutcome::text("Compacted summary."),
        FakeOutcome::text("Reply on forked session."),
    ])
    .await;

    let script = concat!("hello first\n", "/entries\n", "/compact\n", "/fork\n", "hello forked\n", "/exit\n",);
    let mut input = BufReader::new(Cursor::new(script.as_bytes().to_vec()));
    let mut out = Vec::new();
    let mut err = Vec::new();

    execute_chat(
        &daemon.client,
        ChatOptions { cwd: Some(daemon.work_dir.to_string_lossy().into_owned()), ..ChatOptions::default() },
        "en",
        &mut input,
        &mut out,
        &mut err,
    )
    .await
    .unwrap();

    let stdout_text = String::from_utf8(out).unwrap();
    let stderr_text = String::from_utf8(err).unwrap();
    assert!(stdout_text.contains("Reply one."));
    assert!(stdout_text.contains("Reply on forked session."));
    assert!(stderr_text.contains("[user] hello first"));
    assert!(stderr_text.contains("Compacted history ("));
    assert!(stderr_text.contains("Forked to session "));

    let sessions = daemon.client.list_sessions(None, Some(10)).await.unwrap();
    assert_eq!(sessions.len(), 2);
}

#[tokio::test]
async fn kith_chat_lists_checkpoints_rewinds_and_aborts_on_external_conflict() {
    let daemon = TestDaemon::start(vec![
        FakeOutcome::tool("r1", "read", json!({"path": "note.txt"})),
        FakeOutcome::tool("e1", "edit", json!({"path": "note.txt", "old_string": "before", "new_string": "after"})),
        FakeOutcome::text("Edited note.txt."),
    ])
    .await;

    let note = daemon.work_dir.join("note.txt");
    std::fs::write(&note, "before").unwrap();

    // Turn 1 edits note.txt, /checkpoints lists it, and /undo + y restores it to "before".
    let script = concat!("edit the note\n", "/checkpoints\n", "/undo\n", "y\n", "/exit\n");
    let mut input = BufReader::new(Cursor::new(script.as_bytes().to_vec()));
    let mut out = Vec::new();
    let mut err = Vec::new();

    execute_chat(
        &daemon.client,
        ChatOptions {
            cwd: Some(daemon.work_dir.to_string_lossy().into_owned()),
            mode: Some(PermissionMode::AcceptEdits),
            ..ChatOptions::default()
        },
        "en",
        &mut input,
        &mut out,
        &mut err,
    )
    .await
    .unwrap();

    let stderr_text = String::from_utf8(err).unwrap();
    assert!(stderr_text.contains("[turn 1]"), "{stderr_text}");
    assert!(stderr_text.contains("note.txt"), "{stderr_text}");
    assert!(stderr_text.contains("Reverted 1 file(s) to before turn 1."), "{stderr_text}");
    assert_eq!(std::fs::read_to_string(&note).unwrap(), "before");

    // Second daemon: edit note.txt, then modify it externally before resuming with /rewind -> aborts safely.
    let daemon2 = TestDaemon::start(vec![
        FakeOutcome::tool("r2", "read", json!({"path": "note.txt"})),
        FakeOutcome::tool("e2", "edit", json!({"path": "note.txt", "old_string": "before", "new_string": "agent"})),
        FakeOutcome::text("Updated note."),
    ])
    .await;
    let note2 = daemon2.work_dir.join("note.txt");
    std::fs::write(&note2, "before").unwrap();

    let created = daemon2
        .client
        .create_session(kith_client::CreateSessionOpts {
            cwd: Some(daemon2.work_dir.to_string_lossy().into_owned()),
            permission_mode: Some(PermissionMode::AcceptEdits),
            ..Default::default()
        })
        .await
        .unwrap();
    let mut in1 = BufReader::new(Cursor::new(b"update note\n/exit\n".to_vec()));
    let mut out1 = Vec::new();
    let mut err1 = Vec::new();
    execute_chat(
        &daemon2.client,
        ChatOptions { session: Some(created.id.clone()), ..ChatOptions::default() },
        "en",
        &mut in1,
        &mut out1,
        &mut err1,
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read_to_string(&note2).unwrap(), "agent");

    // External user edit before /rewind.
    std::fs::write(&note2, "agent + manual edit").unwrap();
    let mut in2 = BufReader::new(Cursor::new(b"/rewind\n/exit\n".to_vec()));
    let mut out2 = Vec::new();
    let mut err2 = Vec::new();
    execute_chat(
        &daemon2.client,
        ChatOptions { session: Some(created.id.clone()), ..ChatOptions::default() },
        "en",
        &mut in2,
        &mut out2,
        &mut err2,
    )
    .await
    .unwrap();

    let err2_text = String::from_utf8(err2).unwrap();
    assert!(err2_text.contains("Rewind aborted"), "{err2_text}");
    assert_eq!(std::fs::read_to_string(&note2).unwrap(), "agent + manual edit");
}

#[tokio::test]
async fn kith_chat_lists_and_invokes_custom_extensions() {
    let daemon = TestDaemon::start(vec![FakeOutcome::text("Greeted Johnny.")]).await;
    std::fs::create_dir_all(daemon.work_dir.join(".kith/skills/ship")).unwrap();
    std::fs::write(
        daemon.work_dir.join(".kith/skills/ship/SKILL.md"),
        "---\ndescription: Shipping checklist\n---\nCheck CI before shipping.\n",
    )
    .unwrap();
    std::fs::create_dir_all(daemon.work_dir.join(".kith/agents")).unwrap();
    std::fs::write(
        daemon.work_dir.join(".kith/agents/qa.md"),
        "---\ndescription: QA checker\nmode: plan\n---\nVerify test coverage.\n",
    )
    .unwrap();
    std::fs::create_dir_all(daemon.work_dir.join(".kith/commands")).unwrap();
    std::fs::write(
        daemon.work_dir.join(".kith/commands/greet.md"),
        "---\ndescription: Warm greeting\n---\nSay hello warmly to $ARGUMENTS.\n",
    )
    .unwrap();

    let script = concat!("/skills\n", "/agents\n", "/commands\n", "/greet Johnny\n", "/exit\n");
    let mut input = BufReader::new(Cursor::new(script.as_bytes().to_vec()));
    let mut out = Vec::new();
    let mut err = Vec::new();

    execute_chat(
        &daemon.client,
        ChatOptions { cwd: Some(daemon.work_dir.to_string_lossy().into_owned()), ..ChatOptions::default() },
        "en",
        &mut input,
        &mut out,
        &mut err,
    )
    .await
    .unwrap();

    let stdout_text = String::from_utf8(out).unwrap();
    let stderr_text = String::from_utf8(err).unwrap();
    assert!(stderr_text.contains("ship"), "{stderr_text}");
    assert!(stderr_text.contains("Shipping checklist"), "{stderr_text}");
    assert!(stderr_text.contains("qa"), "{stderr_text}");
    assert!(stderr_text.contains("QA checker"), "{stderr_text}");
    assert!(stderr_text.contains("/greet"), "{stderr_text}");
    assert!(stderr_text.contains("Warm greeting"), "{stderr_text}");
    assert!(stdout_text.contains("Greeted Johnny."), "{stdout_text}");
}
