#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Integration tests for SQLite `SessionStore` (`StoreHandle` + `entries` tree):
//! linear history, branching, compaction, mode changes, error cases, and tenancy checks.

use async_trait::async_trait;
use kith_core::agent::{Agent, EventSink};
use kith_core::compaction::SUMMARY_PREFIX;
use kith_core::permission::{DenyAll, PermissionEngine};
use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_core::session::{Entry, EntryKind, INTERRUPTED_TOOL_RESULT, SessionState, SessionStore};
use kith_protocol::audit::{AuditDecision, ToolCallStatus};
use kith_protocol::event::{AgentEvent, ItemDelta, ItemDone, ItemStart, ResolvedBy};
use kith_protocol::ids::{EntryId, ItemId, ProjectId, SessionId, ToolCallId};
use kith_protocol::message::{ContentBlock, Message, Role};
use kith_protocol::permission::{PermissionMode, Risk};
use kith_store::project_repo::ProjectRepository;
use kith_store::session_repo::{NewSessionRecord, SessionRepository};
use kith_store::{EventSequencer, SessionStatus, Store, StoreError, StoreHandle, StoreToolAudit};
use kith_tools::{ActionAssessment, Tool, ToolContext, ToolError, ToolOutput, ToolRegistry, ToolSpec};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

const T: i64 = 1_000;

fn setup() -> (StoreHandle, SessionId) {
    let store = Store::open_in_memory().unwrap();
    let project = ProjectId::new("project");
    ProjectRepository::new(&store.conn).create(&project, "/tmp", "work", T).unwrap();
    let sid = SessionId::new("s1");
    SessionRepository::new(&store.conn)
        .create(NewSessionRecord {
            id: &sid,
            project_id: Some(&project),
            parent_session_id: None,
            subagent: None,
            cwd: Some("/tmp"),
            model: Some("mock-1"),
            permission_mode: PermissionMode::Ask,
            config: Default::default(),
            created_at: T,
        })
        .unwrap();
    (StoreHandle::spawn(store).unwrap(), sid)
}

fn msg_entry(id: &str, parent: Option<&str>, role: Role, text: &str) -> Entry {
    let message = match role {
        Role::User => Message::user_text(text),
        Role::Assistant => Message::assistant(vec![ContentBlock::Text { text: text.into() }]),
    };
    Entry { id: EntryId::new(id), parent: parent.map(EntryId::new), kind: EntryKind::Message(message) }
}

fn texts(msgs: &[Message]) -> Vec<String> {
    msgs.iter().map(Message::text).collect()
}

#[tokio::test]
async fn append_and_load_linear_branch_and_track_leaf() {
    let (handle, sid) = setup();
    let ss: Arc<dyn SessionStore> = Arc::new(handle.clone());

    ss.append(&sid, msg_entry("e1", None, Role::User, "hello")).await.unwrap();
    ss.append(
        &sid,
        Entry {
            id: EntryId::new("e2"),
            parent: Some(EntryId::new("e1")),
            kind: EntryKind::ModeChange(PermissionMode::Auto),
        },
    )
    .await
    .unwrap();
    ss.append(&sid, msg_entry("e3", Some("e2"), Role::Assistant, "hi there")).await.unwrap();

    let msgs = ss.load_branch(&sid, &EntryId::new("e3")).await.unwrap();
    assert_eq!(texts(&msgs), vec!["hello", "hi there"]);
    assert_eq!(msgs[0].role, Role::User);
    assert_eq!(msgs[1].role, Role::Assistant);

    let sid_c = sid.clone();
    let meta = handle
        .call(move |s| SessionRepository::new(&s.conn).get(&sid_c)?.ok_or(StoreError::NotFound("session")))
        .await
        .unwrap();
    assert_eq!(meta.leaf_entry_id, Some(EntryId::new("e3")));
}

#[tokio::test]
async fn branching_loads_only_the_active_path() {
    let (handle, sid) = setup();
    let ss: Arc<dyn SessionStore> = Arc::new(handle);

    ss.append(&sid, msg_entry("e1", None, Role::User, "root")).await.unwrap();
    ss.append(&sid, msg_entry("e2", Some("e1"), Role::Assistant, "shared reply")).await.unwrap();

    // Branch A
    ss.append(&sid, msg_entry("a1", Some("e2"), Role::User, "branch A")).await.unwrap();
    ss.append(&sid, msg_entry("a2", Some("a1"), Role::Assistant, "reply A")).await.unwrap();

    // Branch B forked from e2
    ss.append(&sid, msg_entry("b1", Some("e2"), Role::User, "branch B")).await.unwrap();
    ss.append(&sid, msg_entry("b2", Some("b1"), Role::Assistant, "reply B")).await.unwrap();

    assert_eq!(
        texts(&ss.load_branch(&sid, &EntryId::new("a2")).await.unwrap()),
        vec!["root", "shared reply", "branch A", "reply A"]
    );
    assert_eq!(
        texts(&ss.load_branch(&sid, &EntryId::new("b2")).await.unwrap()),
        vec!["root", "shared reply", "branch B", "reply B"]
    );
}

#[tokio::test]
async fn compaction_replaces_head_while_preserving_originals_and_sibling_branches() {
    let (handle, sid) = setup();
    let ss: Arc<dyn SessionStore> = Arc::new(handle);

    ss.append(&sid, msg_entry("e1", None, Role::User, "old user")).await.unwrap();
    ss.append(&sid, msg_entry("e2", Some("e1"), Role::Assistant, "old assistant")).await.unwrap();
    ss.append(&sid, msg_entry("e3", Some("e2"), Role::User, "kept user")).await.unwrap();
    ss.append(&sid, msg_entry("e4", Some("e3"), Role::Assistant, "kept assistant")).await.unwrap();

    // Compact branch A, keeping from e3 onwards.
    ss.append(
        &sid,
        Entry {
            id: EntryId::new("c1"),
            parent: Some(EntryId::new("e4")),
            kind: EntryKind::Compaction { summary: "summary 1".into(), first_kept: EntryId::new("e3") },
        },
    )
    .await
    .unwrap();
    ss.append(&sid, msg_entry("e5", Some("c1"), Role::User, "after compact")).await.unwrap();

    // Sibling branch B forked before compaction.
    ss.append(&sid, msg_entry("b1", Some("e4"), Role::User, "uncompacted branch")).await.unwrap();

    let compacted = ss.load_branch(&sid, &EntryId::new("e5")).await.unwrap();
    assert_eq!(
        texts(&compacted),
        vec![format!("{SUMMARY_PREFIX}summary 1"), "kept user".into(), "kept assistant".into(), "after compact".into()]
    );

    // Original entries before compaction stay intact if loaded from e4 or branch B.
    assert_eq!(
        texts(&ss.load_branch(&sid, &EntryId::new("e4")).await.unwrap()),
        vec!["old user", "old assistant", "kept user", "kept assistant"]
    );
    assert_eq!(
        texts(&ss.load_branch(&sid, &EntryId::new("b1")).await.unwrap()),
        vec!["old user", "old assistant", "kept user", "kept assistant", "uncompacted branch"]
    );

    // Second compaction supersedes the first.
    ss.append(
        &sid,
        Entry {
            id: EntryId::new("c2"),
            parent: Some(EntryId::new("e5")),
            kind: EntryKind::Compaction { summary: "summary 2".into(), first_kept: EntryId::new("e5") },
        },
    )
    .await
    .unwrap();
    ss.append(&sid, msg_entry("e6", Some("c2"), Role::Assistant, "latest")).await.unwrap();
    assert_eq!(
        texts(&ss.load_branch(&sid, &EntryId::new("e6")).await.unwrap()),
        vec![format!("{SUMMARY_PREFIX}summary 2"), "after compact".into(), "latest".into()]
    );

    // Compaction with empty kept tail (first_kept == compaction id).
    ss.append(
        &sid,
        Entry {
            id: EntryId::new("c3"),
            parent: Some(EntryId::new("e6")),
            kind: EntryKind::Compaction { summary: "summary 3".into(), first_kept: EntryId::new("c3") },
        },
    )
    .await
    .unwrap();
    ss.append(&sid, msg_entry("e7", Some("c3"), Role::User, "fresh start")).await.unwrap();
    assert_eq!(
        texts(&ss.load_branch(&sid, &EntryId::new("e7")).await.unwrap()),
        vec![format!("{SUMMARY_PREFIX}summary 3"), "fresh start".into()]
    );
}

#[tokio::test]
async fn rejects_cross_session_parent_entries() {
    let (handle, sid1) = setup();
    let sid2 = SessionId::new("s2");
    let sid2_c = sid2.clone();
    handle
        .call(move |s| {
            SessionRepository::new(&s.conn).create(NewSessionRecord {
                id: &sid2_c,
                project_id: Some(&ProjectId::new("project")),
                parent_session_id: None,
                subagent: None,
                cwd: None,
                model: None,
                permission_mode: PermissionMode::Ask,
                config: Default::default(),
                created_at: T,
            })
        })
        .await
        .unwrap();

    handle.append(&sid1, msg_entry("e1", None, Role::User, "in s1")).await.unwrap();
    let err = handle.append(&sid2, msg_entry("e2", Some("e1"), Role::User, "cross")).await.unwrap_err();
    assert!(err.contains("parent entry not found"), "{err}");

    // Loading a missing leaf returns an error.
    let err = handle.load_branch(&sid1, &EntryId::new("missing")).await.unwrap_err();
    assert!(err.contains("entry not found"), "{err}");
}

#[test]
fn load_branch_timed_returns_stored_entry_timestamps_in_order() {
    let store = Store::open_in_memory().unwrap();
    let project_id = ProjectId::new("p-timed");
    ProjectRepository::new(&store.conn).create(&project_id, "/tmp/timed", "timed", 100).unwrap();
    let sid = SessionId::new("s-timed");
    SessionRepository::new(&store.conn)
        .create(NewSessionRecord {
            id: &sid,
            project_id: Some(&project_id),
            parent_session_id: None,
            subagent: None,
            cwd: Some("/tmp/timed"),
            model: None,
            permission_mode: PermissionMode::Ask,
            config: Default::default(),
            created_at: 100,
        })
        .unwrap();

    let e1 = msg_entry("e1", None, Role::User, "first");
    let e2 = msg_entry("e2", Some("e1"), Role::Assistant, "second");
    store.append_entry(&sid, &e1, 1_000).unwrap();
    store.append_entry(&sid, &e2, 2_500).unwrap();

    let raw = store.load_branch_entries_timed(&sid, &EntryId::new("e2")).unwrap();
    assert_eq!(raw.len(), 2);
    assert_eq!(raw[0].1, 1_000);
    assert_eq!(raw[1].1, 2_500);

    let (messages, timestamps) = store.load_branch_timed(&sid, &EntryId::new("e2")).unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(timestamps, vec![1_000, 2_500]);
}

#[tokio::test]
async fn cloned_handles_serialize_concurrent_appends() {
    let (handle, sid) = setup();
    let mut tasks = Vec::new();
    for i in 0..10 {
        let h = handle.clone();
        let s = sid.clone();
        tasks.push(tokio::spawn(async move {
            h.append(&s, msg_entry(&format!("e{i}"), None, Role::User, &format!("msg {i}"))).await.unwrap();
        }));
    }
    for t in tasks {
        t.await.unwrap();
    }
    let sid_c = sid.clone();
    let count: i64 = handle
        .call(move |s| {
            Ok(s.conn
                .query_row("SELECT count(*) FROM entries WHERE session_id = ?1", [sid_c.as_str()], |r| r.get(0))?)
        })
        .await
        .unwrap();
    assert_eq!(count, 10);
}

struct ControlledReadTool {
    fast_done: Arc<Notify>,
    release_slow: Arc<Notify>,
}

#[async_trait]
impl Tool for ControlledReadTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "ctrl_read".into(),
            description: "controlled concurrent read".into(),
            input_schema: json!({"type": "object", "properties": {"mode": {"type": "string"}}}),
            read_only: true,
        }
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let mode = input.get("mode").and_then(Value::as_str).unwrap_or("x");
        Ok(ActionAssessment {
            action: "test.read".into(),
            resource: mode.into(),
            risk: Risk::ReadOnly,
            summary: format!("read {mode}"),
        })
    }

    async fn call(&self, input: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let mode = input.get("mode").and_then(Value::as_str).unwrap_or("x");
        match mode {
            "fast" => {
                self.fast_done.notify_one();
                Ok(ToolOutput::ok("fast-out"))
            }
            "slow" => {
                self.fast_done.notified().await;
                self.release_slow.notified().await;
                Ok(ToolOutput::ok("slow-out"))
            }
            "hang" => std::future::pending().await,
            other => Ok(ToolOutput::ok(other)),
        }
    }
}

struct CommitNotifySink {
    target_tool_id: String,
    committed: Arc<Notify>,
}

impl EventSink for CommitNotifySink {
    fn emit(&self, event: AgentEvent) {
        if let AgentEvent::ItemCompleted { item: kith_protocol::event::ItemDone::Message { message, .. }, .. } = event
            && message.content.iter().any(|b| {
                matches!(b, ContentBlock::ToolResult { tool_use_id, .. } if tool_use_id.as_str() == self.target_tool_id)
            })
        {
            self.committed.notify_one();
        }
    }
}

#[tokio::test]
async fn tool_results_persist_per_call_and_merge_in_tool_use_order() {
    let (handle, sid) = setup();
    let fast_done = Arc::new(Notify::new());
    let release_slow = Arc::new(Notify::new());
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(ControlledReadTool { fast_done: fast_done.clone(), release_slow: release_slow.clone() }));

    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tools(vec![
            ("c1".into(), "ctrl_read".into(), json!({"mode": "slow"})),
            ("c2".into(), "ctrl_read".into(), json!({"mode": "fast"})),
        ]),
        FakeOutcome::text("all done"),
    ]));
    let committed_c2 = Arc::new(Notify::new());
    let sink = Arc::new(CommitNotifySink { target_tool_id: "c2".into(), committed: committed_c2.clone() });
    let mut agent = Agent::new(provider.clone(), tools, Arc::new(DenyAll), sink);
    agent.store = Some(Arc::new(handle.clone()));

    let mut state = SessionState::new(sid.as_str(), std::env::temp_dir(), PermissionEngine::default());

    // Release slow only after c2's tool result entry has been committed to SQLite.
    let releaser = tokio::spawn(async move {
        committed_c2.notified().await;
        release_slow.notify_one();
    });

    tokio::time::timeout(Duration::from_secs(2), agent.run_turn(&mut state, "go".into(), CancellationToken::new()))
        .await
        .expect("turn timed out")
        .unwrap();
    releaser.await.unwrap();

    // Raw entries in SQLite: user, assistant(c1,c2), tool_result(c2), tool_result(c1), assistant("all done").
    let sid_c = sid.clone();
    let meta = handle
        .call(move |s| SessionRepository::new(&s.conn).get(&sid_c)?.ok_or(StoreError::NotFound("session")))
        .await
        .unwrap();
    let leaf = meta.leaf_entry_id.clone().expect("leaf set");
    let sid_c = sid.clone();
    let leaf_c = leaf.clone();
    let raw_entries = handle.call(move |s| s.load_branch_entries(&sid_c, &leaf_c)).await.unwrap();
    assert_eq!(raw_entries.len(), 5);
    let entry_tool_ids: Vec<Option<String>> = raw_entries
        .iter()
        .map(|e| match &e.kind {
            EntryKind::Message(m) if m.content.len() == 1 => match &m.content[0] {
                ContentBlock::ToolResult { tool_use_id, .. } => Some(tool_use_id.as_str().to_string()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(entry_tool_ids, vec![None, None, Some("c2".into()), Some("c1".into()), None]);

    // Both the request sent to the model and load_branch merge c1 & c2 into one user message in tool_use order.
    let sent_to_model = &provider.requests()[1].messages;
    let reloaded = handle.load_branch(&sid, &leaf).await.unwrap();
    assert_eq!(reloaded.len(), 4);
    for msgs in [sent_to_model, &reloaded[..3]] {
        assert_eq!(msgs[2].role, Role::User);
        assert_eq!(
            msgs[2].content,
            vec![
                ContentBlock::tool_result(
                    ToolCallId::new("c1"),
                    "slow-out",
                    kith_protocol::message::ToolResultStatus::Ok
                ),
                ContentBlock::tool_result(
                    ToolCallId::new("c2"),
                    "fast-out",
                    kith_protocol::message::ToolResultStatus::Ok
                ),
            ]
        );
    }
}

#[tokio::test]
async fn mid_batch_kill_preserves_already_completed_tool_results() {
    let (handle, sid) = setup();
    let fast_done = Arc::new(Notify::new());
    let release_slow = Arc::new(Notify::new());
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(ControlledReadTool { fast_done, release_slow }));

    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tools(vec![
            ("c1".into(), "ctrl_read".into(), json!({"mode": "hang"})),
            ("c2".into(), "ctrl_read".into(), json!({"mode": "fast"})),
        ]),
        FakeOutcome::text("never reached"),
    ]));
    let committed_c2 = Arc::new(Notify::new());
    let sink = Arc::new(CommitNotifySink { target_tool_id: "c2".into(), committed: committed_c2.clone() });
    let mut agent = Agent::new(provider, tools, Arc::new(DenyAll), sink);
    agent.store = Some(Arc::new(handle.clone()));

    let mut state = SessionState::new(sid.as_str(), std::env::temp_dir(), PermissionEngine::default());
    let task = tokio::spawn(async move {
        let _ = agent.run_turn(&mut state, "go".into(), CancellationToken::new()).await;
    });

    // Wait until c2 has been persisted to SQLite, then kill the running turn task while c1 hangs.
    tokio::time::timeout(Duration::from_secs(2), committed_c2.notified()).await.expect("c2 was not persisted");
    task.abort();
    let _ = task.await;

    // Reload from SQLite: raw entries only contain c2, while load_branch preserves c2 and
    // repairs dangling c1 with an "interrupted" error result in model tool_use order (L9).
    let sid_c = sid.clone();
    let meta = handle
        .call(move |s| SessionRepository::new(&s.conn).get(&sid_c)?.ok_or(StoreError::NotFound("session")))
        .await
        .unwrap();
    let leaf = meta.leaf_entry_id.expect("leaf persisted");
    let sid_c = sid.clone();
    let leaf_c = leaf.clone();
    let raw_entries = handle.call(move |s| s.load_branch_entries(&sid_c, &leaf_c)).await.unwrap();
    assert_eq!(raw_entries.len(), 3);

    let reloaded = handle.load_branch(&sid, &leaf).await.unwrap();
    assert_eq!(reloaded.len(), 3);
    assert_eq!(reloaded[0].text(), "go");
    assert_eq!(reloaded[1].role, Role::Assistant);
    assert_eq!(
        reloaded[2].content,
        vec![
            ContentBlock::tool_result(
                ToolCallId::new("c1"),
                INTERRUPTED_TOOL_RESULT,
                kith_protocol::message::ToolResultStatus::Interrupted
            ),
            ContentBlock::tool_result(ToolCallId::new("c2"), "fast-out", kith_protocol::message::ToolResultStatus::Ok),
        ]
    );
}

#[tokio::test]
async fn repaired_history_is_legal_for_provider_follow_up_and_reconciles_interrupted_status() {
    let (handle, sid) = setup();
    // Simulate a crash immediately after the assistant requested two tools, before any result persisted.
    handle.append(&sid, msg_entry("e1", None, Role::User, "run tools")).await.unwrap();
    handle
        .append(
            &sid,
            Entry {
                id: EntryId::new("e2"),
                parent: Some(EntryId::new("e1")),
                kind: EntryKind::Message(Message::assistant(vec![
                    ContentBlock::ToolUse {
                        id: ToolCallId::new("t1"),
                        name: "read".into(),
                        input: json!({"path": "a"}),
                    },
                    ContentBlock::ToolUse {
                        id: ToolCallId::new("t2"),
                        name: "read".into(),
                        input: json!({"path": "b"}),
                    },
                ])),
            },
        )
        .await
        .unwrap();
    let sid_c = sid.clone();
    handle.call(move |s| s.set_session_status(&sid_c, SessionStatus::Running, T + 1)).await.unwrap();

    // Startup reconciliation marks the in-flight session Interrupted.
    let n = handle.call(|s| s.reconcile_interrupted_sessions(T + 2)).await.unwrap();
    assert_eq!(n, 1);
    let sid_c = sid.clone();
    let meta = handle
        .call(move |s| SessionRepository::new(&s.conn).get(&sid_c)?.ok_or(StoreError::NotFound("session")))
        .await
        .unwrap();
    assert_eq!(meta.status, SessionStatus::Interrupted);

    // Reloading repairs both dangling tool_uses so a follow-up turn produces valid provider history.
    let leaf = meta.leaf_entry_id.unwrap();
    let repaired = handle.load_branch(&sid, &leaf).await.unwrap();
    assert_eq!(repaired.len(), 3);
    assert_eq!(
        repaired[2].content,
        vec![
            ContentBlock::tool_result(
                ToolCallId::new("t1"),
                INTERRUPTED_TOOL_RESULT,
                kith_protocol::message::ToolResultStatus::Interrupted
            ),
            ContentBlock::tool_result(
                ToolCallId::new("t2"),
                INTERRUPTED_TOOL_RESULT,
                kith_protocol::message::ToolResultStatus::Interrupted
            ),
        ]
    );

    // Resume the repaired session with Agent and assert the provider receives paired tool_use/tool_result.
    let provider = Arc::new(FakeProvider::new(vec![FakeOutcome::text("continuing cleanly")]));
    let mut agent = Agent::new(
        provider.clone(),
        ToolRegistry::new(),
        Arc::new(DenyAll),
        Arc::new(kith_core::agent::VecSink::default()),
    );
    agent.store = Some(Arc::new(handle.clone()));
    let mut resumed = SessionState::new(sid.as_str(), std::env::temp_dir(), PermissionEngine::default());
    resumed.messages = repaired;
    resumed.leaf = Some(leaf);

    agent.run_turn(&mut resumed, "try again".into(), CancellationToken::new()).await.unwrap();
    let req = &provider.requests()[0];
    // [user("run tools"), assistant(t1, t2), user(res(t1), res(t2)), user("try again")]
    assert_eq!(req.messages.len(), 4);
    assert_eq!(req.messages[2].content.len(), 2);
    assert!(req.messages[2].content.iter().all(|b| matches!(b, ContentBlock::ToolResult { is_error: true, .. })));
    assert_eq!(req.messages[3].text(), "try again");
}

#[tokio::test]
async fn store_tool_audit_persists_allowed_and_denied_calls_to_sqlite() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    conn.execute_batch(include_str!("../migrations/0001_init.sql")).unwrap();
    conn.execute_batch("INSERT INTO projects(id, root_path, name, created_at, last_used_at) VALUES ('project', '/repo', 'repo', 0, 0); INSERT INTO sessions(id, project_id, created_at, updated_at) VALUES ('session', 'project', 0, 0);").unwrap();
    let handle = StoreHandle::spawn(kith_store::Store { conn }).unwrap();
    let sid = SessionId::new("session");
    let project = kith_protocol::ids::ProjectId::new("project");
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("notes.txt"), "hello audit").unwrap();

    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tools(vec![
            ("c1".into(), "read".into(), json!({"path": "notes.txt"})),
            ("c2".into(), "write".into(), json!({"path": "blocked.txt", "content": "nope"})),
        ]),
        FakeOutcome::text("done"),
    ]));
    let mut agent = Agent::new(
        provider,
        ToolRegistry::with_builtin(),
        Arc::new(DenyAll),
        Arc::new(kith_core::agent::VecSink::default()),
    );
    agent.store = Some(Arc::new(handle.clone()));
    agent.audit = Some(Arc::new(StoreToolAudit::new(handle.clone())));

    let mut state = SessionState::new(sid.as_str(), dir.path(), PermissionEngine::new(PermissionMode::Ask, vec![]));
    state.project_id = Some(project.clone());

    agent.run_turn(&mut state, "read and write".into(), CancellationToken::new()).await.unwrap();

    let session_for_query = sid.clone();
    let recs = handle
        .call(move |s| kith_store::audit_repo::AuditRepository::new(&s.conn).list_session(&session_for_query, 10))
        .await
        .unwrap();
    assert_eq!(recs.len(), 2);

    // Newest first: c2 (write, denied), then c1 (read, allowed).
    let write_rec = &recs[0];
    assert_eq!(write_rec.tool, "write");
    assert_eq!(write_rec.project_id, Some(project));
    assert_eq!(write_rec.decision, AuditDecision::Deny);
    assert_eq!(write_rec.decided_by, ResolvedBy::Human);
    assert_eq!(write_rec.status, ToolCallStatus::Denied);
    assert!(write_rec.finished_at.is_some());
    assert!(write_rec.output_summary.as_deref().unwrap().contains("permission denied"));

    let read_rec = &recs[1];
    assert_eq!(read_rec.tool, "read");
    assert_eq!(read_rec.decision, AuditDecision::Allow);
    assert_eq!(read_rec.decided_by, ResolvedBy::Mode);
    assert_eq!(read_rec.status, ToolCallStatus::Ok);
    assert!(read_rec.finished_at.is_some());
    assert!(read_rec.output_summary.as_deref().unwrap().contains("hello audit"));
}

#[tokio::test]
async fn event_seq_is_separate_from_entries_seq_and_skips_ephemeral_deltas() {
    let (handle, sid) = setup();

    // Write two entries so entries.seq = 1, 2.
    let sid_c = sid.clone();
    let (seq1, seq2) = handle
        .call(move |s| {
            let s1 = s.append_entry(&sid_c, &msg_entry("e1", None, Role::User, "hi"), T)?;
            let s2 = s.append_entry(&sid_c, &msg_entry("e2", Some("e1"), Role::Assistant, "hello"), T + 1)?;
            Ok((s1, s2))
        })
        .await
        .unwrap();
    assert_eq!((seq1, seq2), (1, 2));

    // Sequence a mix of durable and ephemeral events:
    // 1: TurnStarted (durable)
    // 2: ItemStarted (durable)
    // 3: ItemDelta (ephemeral -> consumes seq 3, NOT persisted)
    // 4: ItemDelta (ephemeral -> consumes seq 4, NOT persisted)
    // 5: ItemCompleted (durable)
    let sid_c = sid.clone();
    let last = handle.call(move |s| s.last_event_seq(&sid_c)).await.unwrap();
    assert_eq!(last, 0);

    let seqr = EventSequencer::new(sid.clone(), last);
    let item = ItemId::new("item-1");
    let envs = vec![
        seqr.wrap(AgentEvent::TurnStarted { turn: 1 }, T),
        seqr.wrap(
            AgentEvent::ItemStarted { item_id: item.clone(), item: ItemStart::Message { role: Role::Assistant } },
            T + 1,
        ),
        seqr.wrap(
            AgentEvent::ItemDelta { item_id: item.clone(), delta: ItemDelta::Text { text: "hel".into() } },
            T + 2,
        ),
        seqr.wrap(AgentEvent::ItemDelta { item_id: item.clone(), delta: ItemDelta::Text { text: "lo".into() } }, T + 3),
        seqr.wrap(
            AgentEvent::ItemCompleted {
                item_id: item.clone(),
                item: ItemDone::Message {
                    entry: EntryId::new("e2"),
                    message: Message::assistant(vec![ContentBlock::Text { text: "hello".into() }]),
                },
            },
            T + 4,
        ),
    ];
    let assigned: Vec<u64> = envs.iter().map(|e| e.seq).collect();
    assert_eq!(assigned, vec![1, 2, 3, 4, 5]);

    let envs_c = envs.clone();
    let persisted_flags: Vec<bool> =
        handle.call(move |s| envs_c.iter().map(|e| s.record_event(e)).collect()).await.unwrap();
    assert_eq!(persisted_flags, vec![true, true, false, false, true]);

    // Replay from 0 returns only durable events [1, 2, 5]; deltas 3 and 4 are not stored.
    let sid_c = sid.clone();
    let all_durable = handle.call(move |s| s.list_events_after(&sid_c, 0)).await.unwrap();
    let all_seqs: Vec<u64> = all_durable.iter().map(|e| e.seq).collect();
    assert_eq!(all_seqs, vec![1, 2, 5]);

    // Reconnect with Last-Event-ID = 3 replays only seq 5 (ItemCompleted) for reconciliation.
    let sid_c = sid.clone();
    let resumed = handle.call(move |s| s.list_events_after(&sid_c, 3)).await.unwrap();
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0].seq, 5);
    assert!(matches!(resumed[0].event, AgentEvent::ItemCompleted { .. }));

    // Restarting the sequencer from stored last_event_seq continues monotonically at seq 6.
    let sid_c = sid.clone();
    let meta = handle
        .call(move |s| SessionRepository::new(&s.conn).get(&sid_c)?.ok_or(StoreError::NotFound("session")))
        .await
        .unwrap();
    assert_eq!(meta.last_event_seq, 5);
    let seqr_restarted = EventSequencer::new(sid.clone(), meta.last_event_seq);
    let next =
        seqr_restarted.wrap(AgentEvent::TurnFinished { reason: kith_protocol::event::StopReason::EndTurn }, T + 5);
    assert_eq!(next.seq, 6);

    // entries.seq remains gapless (next entry gets seq 3, unaffected by event seq 1..6).
    let sid_c = sid.clone();
    let seq3 = handle
        .call(move |s| s.append_entry(&sid_c, &msg_entry("e3", Some("e2"), Role::User, "more"), T + 6))
        .await
        .unwrap();
    assert_eq!(seq3, 3);
}

#[tokio::test]
async fn rewind_session_before_moves_leaf_preserves_old_branch_and_returns_images() {
    let (handle, sid) = setup();
    let sid_c = sid.clone();
    handle
        .call(move |s| {
            s.append_entry(&sid_c, &msg_entry("e1", None, Role::User, "first"), T + 1)?;
            s.append_entry(&sid_c, &msg_entry("e2", Some("e1"), Role::Assistant, "first reply"), T + 2)?;
            let with_image = Entry {
                id: EntryId::new("e3"),
                parent: Some(EntryId::new("e2")),
                kind: EntryKind::Message(Message::user_input(
                    "second with img",
                    vec![kith_protocol::message::ImageAttachment {
                        media_type: "image/png".into(),
                        data: "AAAA".into(),
                        name: Some("pic.png".into()),
                    }],
                )),
            };
            s.append_entry(&sid_c, &with_image, T + 3)?;
            s.append_entry(&sid_c, &msg_entry("e4", Some("e3"), Role::Assistant, "second reply"), T + 4)?;
            Ok(())
        })
        .await
        .unwrap();

    // Rewinding before e3 moves leaf to e2, preserves e3/e4 in SQLite, and returns the image.
    let sid_c = sid.clone();
    let (leaf, rebuilt, images) =
        handle.call(move |s| s.rewind_session_before(&sid_c, &EntryId::new("e3"), false, T + 5)).await.unwrap();
    assert_eq!(leaf, Some(EntryId::new("e2")));
    assert_eq!(rebuilt.len(), 2);
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].name.as_deref(), Some("pic.png"));

    let sid_c = sid.clone();
    let old_branch = handle.call(move |s| s.load_branch(&sid_c, &EntryId::new("e4"))).await.unwrap();
    assert_eq!(old_branch.len(), 4);

    // Assistant entry and missing entry are rejected.
    let sid_c = sid.clone();
    assert!(matches!(
        handle.call(move |s| s.rewind_session_before(&sid_c, &EntryId::new("e2"), false, T + 6)).await,
        Err(StoreError::Invalid(_))
    ));
    let sid_c = sid.clone();
    assert!(matches!(
        handle.call(move |s| s.rewind_session_before(&sid_c, &EntryId::new("missing"), false, T + 6)).await,
        Err(StoreError::NotFound("entry"))
    ));

    // Rewinding the very first prompt clears leaf_entry_id and rejects empty text without images.
    let sid_c = sid.clone();
    assert!(matches!(
        handle.call(move |s| s.rewind_session_before(&sid_c, &EntryId::new("e1"), true, T + 7)).await,
        Err(StoreError::Invalid(_))
    ));
    let sid_c = sid.clone();
    let (leaf, rebuilt, images) =
        handle.call(move |s| s.rewind_session_before(&sid_c, &EntryId::new("e1"), false, T + 8)).await.unwrap();
    assert_eq!(leaf, None);
    assert!(rebuilt.is_empty());
    assert!(images.is_empty());
}

#[test]
fn project_pinning_preserves_last_used_at_and_orders_pinned_first() {
    let store = Store::open_in_memory().unwrap();
    let repo = ProjectRepository::new(&store.conn);
    let p1 = ProjectId::new("p1");
    let p2 = ProjectId::new("p2");
    let p3 = ProjectId::new("p3");
    repo.create(&p1, "/p1", "one", 100).unwrap();
    repo.create(&p2, "/p2", "two", 200).unwrap();
    repo.create(&p3, "/p3", "three", 300).unwrap();

    assert!(repo.set_pinned(&p1, Some(1000)).unwrap());
    assert!(repo.set_pinned(&p2, Some(2000)).unwrap());
    assert!(!repo.set_pinned(&ProjectId::new("missing"), Some(3000)).unwrap());

    let fetched = repo.get(&p1).unwrap().unwrap();
    assert_eq!(fetched.pinned_at, Some(1000));
    assert_eq!(fetched.last_used_at, 100);

    let ordered: Vec<_> = repo.list().unwrap().into_iter().map(|p| p.id.as_str().to_owned()).collect();
    assert_eq!(ordered, vec!["p2", "p1", "p3"]);

    assert!(repo.set_pinned(&p2, None).unwrap());
    assert_eq!(repo.get(&p2).unwrap().unwrap().last_used_at, 200);
    let ordered: Vec<_> = repo.list().unwrap().into_iter().map(|p| p.id.as_str().to_owned()).collect();
    assert_eq!(ordered, vec!["p1", "p3", "p2"]);
}

#[test]
fn session_pinning_preserves_updated_at_orders_pinned_first_and_clears_on_archive() {
    let store = Store::open_in_memory().unwrap();
    let project = ProjectId::new("project");
    ProjectRepository::new(&store.conn).create(&project, "/repo", "repo", 100).unwrap();
    let repo = SessionRepository::new(&store.conn);
    let make = |id: &str, parent: Option<&SessionId>, created_at: i64| {
        let sid = SessionId::new(id);
        repo.create(NewSessionRecord {
            id: &sid,
            project_id: Some(&project),
            parent_session_id: parent,
            subagent: parent.map(|_| "explore"),
            cwd: Some("/repo"),
            model: Some("mock-1"),
            permission_mode: PermissionMode::Ask,
            config: Default::default(),
            created_at,
        })
        .unwrap();
        sid
    };
    let s1 = make("s1", None, 100);
    let s2 = make("s2", None, 200);
    let _s3 = make("s3", None, 300);
    let child = make("child", Some(&s1), 400);

    assert!(repo.set_pinned(&s1, Some(1000)).unwrap());
    assert!(repo.set_pinned(&s2, Some(2000)).unwrap());
    assert!(!repo.set_pinned(&SessionId::new("missing"), Some(3000)).unwrap());
    assert!(matches!(repo.set_pinned(&child, Some(3000)), Err(StoreError::Invalid(_))));

    let fetched = repo.get(&s1).unwrap().unwrap();
    assert_eq!(fetched.pinned_at, Some(1000));
    assert_eq!(fetched.updated_at, 100);

    let ordered: Vec<_> =
        repo.list_with_archived(None, false, 50).unwrap().into_iter().map(|s| s.id.as_str().to_owned()).collect();
    assert_eq!(ordered, vec!["s2", "s1", "s3"]);

    // Archiving clears pinned_at, and pinning an archived session returns Conflict.
    assert!(repo.set_archived(&s2, Some(5000), 5000).unwrap());
    let archived = repo.get(&s2).unwrap().unwrap();
    assert_eq!(archived.archived_at, Some(5000));
    assert_eq!(archived.pinned_at, None);
    assert!(matches!(repo.set_pinned(&s2, Some(6000)), Err(StoreError::Conflict(_))));

    // Unpinning keeps updated_at untouched.
    assert!(repo.set_pinned(&s1, None).unwrap());
    assert_eq!(repo.get(&s1).unwrap().unwrap().updated_at, 100);
    let ordered: Vec<_> =
        repo.list_with_archived(None, false, 50).unwrap().into_iter().map(|s| s.id.as_str().to_owned()).collect();
    assert_eq!(ordered, vec!["s3", "s1"]);
}
