#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Exercise existing session persistence against the staged single-owner schema.

use kith_core::session::{Entry, EntryKind};
use kith_protocol::command::QueuedKind;
use kith_protocol::event::{AgentEvent, EventEnvelope};
use kith_protocol::ids::{EntryId, ProjectId, SessionId};
use kith_protocol::message::Message;
use kith_protocol::permission::PermissionMode;
use kith_store::owner_session_repo::{NewOwnerSession, OwnerSessionRepository};
use kith_store::project_repo::ProjectRepository;
use kith_store::{SessionStatus, Store};
use rusqlite::Connection;

fn open(path: &std::path::Path) -> Store {
    let conn = Connection::open(path).unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    Store { conn }
}

#[test]
fn session_history_events_and_queue_survive_reopen_with_single_owner_schema() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("store.db");
    let session = SessionId::new("session-1");
    {
        let store = open(&path);
        store.conn.execute_batch(include_str!("../migrations/0001_init.sql")).unwrap();
        store.conn.execute("INSERT INTO schema_migrations(version, applied_at) VALUES ('0001_init', 0)", []).unwrap();
        ProjectRepository::new(&store.conn).create(&ProjectId::new("project-1"), "/repo", "repo", 10).unwrap();
        OwnerSessionRepository::new(&store.conn)
            .create(NewOwnerSession {
                id: &session,
                project_id: Some(&ProjectId::new("project-1")),
                parent_session_id: None,
                subagent: None,
                cwd: Some("/repo"),
                model: None,
                permission_mode: PermissionMode::Ask,
                work_mode: Default::default(),
                owner_config: kith_protocol::owner::OwnerConfig::default(),
                created_at: 10,
            })
            .unwrap();
        let entry =
            Entry { id: EntryId::new("entry-1"), parent: None, kind: EntryKind::Message(Message::user_text("hello")) };
        assert_eq!(store.append_entry(&session, &entry, 11).unwrap(), 1);
        let event =
            EventEnvelope { session_id: session.clone(), seq: 1, ts: 12, event: AgentEvent::TurnStarted { turn: 1 } };
        assert!(store.record_event(&event).unwrap());
        store.enqueue_message(&session, QueuedKind::Steer, "steer", &[], 13).unwrap();
        store.enqueue_message(&session, QueuedKind::FollowUp, "follow", &[], 14).unwrap();
        store.set_session_status(&session, SessionStatus::Running, 15).unwrap();
    }
    let store = Store::open(&path).unwrap();
    let meta = OwnerSessionRepository::new(&store.conn).get(&session).unwrap().unwrap();
    assert_eq!(meta.leaf_entry_id, Some(EntryId::new("entry-1")));
    assert_eq!(meta.last_event_seq, 1);
    assert_eq!(meta.status, SessionStatus::Running);
    assert_eq!(store.load_branch(&session, &EntryId::new("entry-1")).unwrap()[0].text(), "hello");
    assert_eq!(store.list_events_after(&session, 0).unwrap()[0].event, AgentEvent::TurnStarted { turn: 1 });
    assert_eq!(
        store.drain_steer(&session).unwrap().iter().map(|message| message.text.as_str()).collect::<Vec<_>>(),
        ["steer"]
    );
    assert_eq!(store.pop_follow_up(&session).unwrap().map(|message| message.text), Some("follow".to_string()));
    assert_eq!(store.reconcile_interrupted_sessions(16).unwrap(), 1);
    assert_eq!(
        OwnerSessionRepository::new(&store.conn).get(&session).unwrap().unwrap().status,
        SessionStatus::Interrupted
    );
}
