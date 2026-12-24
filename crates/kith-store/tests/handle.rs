#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith_core::session::{Entry, EntryKind, SessionStore};
use kith_protocol::audit::{AuditDecision, ToolCallRecord, ToolCallStatus};
use kith_protocol::event::ResolvedBy;
use kith_protocol::ids::{EntryId, ProjectId, SessionId, ToolCallId};
use kith_protocol::memory::{MemoryRecord, MemoryScope, MemorySource, MemoryStatus};
use kith_protocol::message::Message;
use kith_protocol::permission::{PermissionMode, Risk};
use kith_store::audit_repo::AuditRepository;
use kith_store::memory_repo::MemoryRepository;
use kith_store::project_repo::ProjectRepository;
use kith_store::session_repo::{NewSessionRecord, SessionRepository};
use kith_store::{Store, StoreHandle};
use rusqlite::Connection;

#[tokio::test]
async fn repositories_and_session_store_share_a_worker() {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    conn.execute_batch(include_str!("../migrations/0001_init.sql")).unwrap();
    let handle = StoreHandle::spawn(Store { conn }).unwrap();
    let project = ProjectId::new("project");
    let session = SessionId::new("session");
    let project_for_create = project.clone();
    let session_for_create = session.clone();
    handle
        .call(move |store| {
            ProjectRepository::new(&store.conn).create(&project_for_create, "/repo", "repo", 1)?;
            SessionRepository::new(&store.conn).create(NewSessionRecord {
                id: &session_for_create,
                project_id: Some(&project_for_create),
                parent_session_id: None,
                subagent: None,
                cwd: Some("/repo"),
                model: None,
                permission_mode: PermissionMode::Ask,
                config: kith_protocol::config::Config::default(),
                created_at: 1,
            })?;
            Ok(())
        })
        .await
        .unwrap();
    let entry =
        Entry { id: EntryId::new("entry"), parent: None, kind: EntryKind::Message(Message::user_text("hello")) };
    handle.append(&session, entry).await.unwrap();
    let project_for_record = project.clone();
    let session_for_record = session.clone();
    handle
        .call(move |store| {
            MemoryRepository::new(&store.conn).insert(&MemoryRecord {
                id: "memory".into(),
                scope: MemoryScope::Project,
                project_id: Some(project_for_record.clone()),
                content: "project notes".into(),
                tags: vec![],
                source: MemorySource::User,
                status: MemoryStatus::Active,
                source_session_id: Some(session_for_record.clone()),
                source_entry_id: Some("entry".into()),
                source_note: None,
                created_at: 2,
                updated_at: 2,
            })?;
            let audit = AuditRepository::new(&store.conn);
            audit.begin(&ToolCallRecord {
                id: "audit".into(),
                project_id: Some(project_for_record.clone()),
                session_id: session_for_record.clone(),
                subagent: None,
                tool_call_id: ToolCallId::new("call"),
                tool: "read".into(),
                action: "fs.read".into(),
                resource: "/repo/file".into(),
                risk: Risk::ReadOnly,
                summary: "read".into(),
                decision: AuditDecision::Allow,
                decided_by: ResolvedBy::Mode,
                started_at: 2,
                status: ToolCallStatus::Started,
                finished_at: None,
                output_summary: None,
            })?;
            audit.finish("audit", ToolCallStatus::Ok, "done", 3)?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(handle.load_branch(&session, &EntryId::new("entry")).await.unwrap()[0].text(), "hello");
    let project_for_read = project.clone();
    let session_for_read = session.clone();
    let (memory, audit) = handle
        .call(move |store| {
            Ok((
                MemoryRepository::new(&store.conn).search(Some(&project_for_read), "project", 10)?,
                AuditRepository::new(&store.conn).list_session(&session_for_read, 10)?,
            ))
        })
        .await
        .unwrap();
    assert_eq!(memory.len(), 1);
    assert_eq!(audit[0].status, ToolCallStatus::Ok);

    // Child session rows round-trip with their branch so `task` can resume them (K-090).
    let child = SessionId::new("sub-child");
    let child_for_create = child.clone();
    let parent_for_create = session.clone();
    let project_for_child = project.clone();
    handle
        .call(move |store| {
            SessionRepository::new(&store.conn).create(NewSessionRecord {
                id: &child_for_create,
                project_id: Some(&project_for_child),
                parent_session_id: Some(&parent_for_create),
                subagent: Some("explore"),
                cwd: Some("/repo"),
                model: Some("provider/model"),
                permission_mode: PermissionMode::Ask,
                config: kith_protocol::config::Config::default(),
                created_at: 4,
            })?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(handle.load_child_session(&child).await.unwrap().unwrap().messages.is_empty());
    let prompt = Entry {
        id: EntryId::new("child-entry"),
        parent: None,
        kind: EntryKind::Message(Message::user_text("continue")),
    };
    handle.append(&child, prompt).await.unwrap();
    let stored = handle.load_child_session(&child).await.unwrap().unwrap();
    assert_eq!(stored.parent_id, session);
    assert_eq!(stored.subagent, "explore");
    assert_eq!(stored.model.as_deref(), Some("provider/model"));
    assert_eq!(stored.messages.len(), 1);
    assert_eq!(stored.messages[0].text(), "continue");
    assert_eq!(stored.leaf, Some(EntryId::new("child-entry")));
    // A top-level session is not a resumable child.
    assert!(handle.load_child_session(&session).await.unwrap().is_none());
    assert!(handle.load_child_session(&SessionId::new("missing")).await.unwrap().is_none());
}
