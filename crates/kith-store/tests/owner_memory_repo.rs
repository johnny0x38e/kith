#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith_protocol::ids::{ProjectId, SessionId};
use kith_protocol::memory::{MemoryRecord, MemoryScope, MemorySource, MemoryStatus};
use kith_store::owner_memory_repo::OwnerMemoryRepository;
use rusqlite::Connection;

fn database() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    conn.execute_batch(include_str!("../migrations/0001_init.sql")).unwrap();
    conn.execute_batch("INSERT INTO projects(id,root_path,name,created_at,last_used_at) VALUES ('p1','/p1','One',0,0), ('p2','/p2','Two',0,0)").unwrap();
    conn
}

fn memory(id: &str, scope: MemoryScope, project: Option<&str>, content: &str, status: MemoryStatus) -> MemoryRecord {
    MemoryRecord {
        id: id.into(),
        scope,
        project_id: project.map(ProjectId::new),
        content: content.into(),
        tags: vec!["notes".into()],
        source: MemorySource::Agent,
        status,
        source_session_id: Some(SessionId::new("session")),
        source_entry_id: Some("entry".into()),
        source_note: Some("pre_compact".into()),
        confirmed_at: None,
        created_at: 1,
        updated_at: 1,
    }
}

#[test]
fn search_limits_after_project_priority_and_hides_other_projects_and_pending() {
    let conn = database();
    let repo = OwnerMemoryRepository::new(&conn);
    for record in [
        memory("global", MemoryScope::Global, None, "周五晚饭 global", MemoryStatus::Active),
        memory("project", MemoryScope::Project, Some("p1"), "周五晚饭 project", MemoryStatus::Active),
        memory("other", MemoryScope::Project, Some("p2"), "周五晚饭 other", MemoryStatus::Active),
        memory("pending", MemoryScope::Project, Some("p1"), "周五晚饭 pending", MemoryStatus::PendingReview),
    ] {
        repo.insert(&record).unwrap();
    }
    let project = ProjectId::new("p1");
    let found = repo.search(Some(&project), "周五晚饭", 10).unwrap();
    assert_eq!(found.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["project", "global"]);
    assert_eq!(repo.search(Some(&project), "周五晚饭", 1).unwrap()[0].id, "project");
    assert_eq!(repo.search(Some(&project), "晚饭", 1).unwrap()[0].id, "project");
    assert!(repo.search(Some(&project), "%", 10).unwrap().is_empty());
    assert!(repo.search(Some(&project), "\" OR *", 10).unwrap().is_empty());
}

#[test]
fn confirmation_update_and_archival_preserve_scope_and_source() {
    let conn = database();
    let repo = OwnerMemoryRepository::new(&conn);
    let project = ProjectId::new("p1");
    let original = memory("m", MemoryScope::Project, Some("p1"), "original text", MemoryStatus::PendingReview);
    repo.insert(&original).unwrap();
    assert!(repo.search(Some(&project), "original", 10).unwrap().is_empty());
    assert_eq!(
        repo.list_scope(MemoryScope::Project, Some(&project)).unwrap().as_slice(),
        std::slice::from_ref(&original)
    );
    assert!(repo.list_scope(MemoryScope::Global, Some(&project)).is_err());
    assert!(repo.list_scope(MemoryScope::Project, None).is_err());
    repo.confirm("m", 10).unwrap();
    assert!(repo.confirm("m", 11).is_err());
    repo.update("m", "updated text", &["new-tag".into()], 12).unwrap();
    let saved = repo.get("m").unwrap().unwrap();
    assert_eq!(saved.source_session_id, original.source_session_id);
    assert_eq!(saved.source_note, original.source_note);
    assert_eq!(saved.confirmed_at, Some(10));
    assert_eq!(repo.search(Some(&project), "updated", 10).unwrap()[0].id, "m");
    assert!(repo.search(Some(&project), "original", 10).unwrap().is_empty());
    repo.archive("m", 13).unwrap();
    assert!(repo.update("m", "x", &[], 14).is_err());
    assert!(repo.search(Some(&project), "updated", 10).unwrap().is_empty());
    assert!(repo.list_scope(MemoryScope::Project, Some(&project)).unwrap().is_empty());
}

#[test]
fn schema_rejects_mismatched_scope_and_project() {
    let conn = database();
    let repo = OwnerMemoryRepository::new(&conn);
    assert!(repo.insert(&memory("bad1", MemoryScope::Global, Some("p1"), "x", MemoryStatus::Active)).is_err());
    assert!(repo.insert(&memory("bad2", MemoryScope::Project, None, "x", MemoryStatus::Active)).is_err());
    assert!(repo.insert(&memory("bad3", MemoryScope::Project, Some("missing"), "x", MemoryStatus::Active)).is_err());
}

#[test]
fn visible_list_applies_scope_status_and_project_before_limit() {
    let conn = database();
    let repo = OwnerMemoryRepository::new(&conn);
    for record in [
        memory("global", MemoryScope::Global, None, "global", MemoryStatus::Active),
        memory("project", MemoryScope::Project, Some("p1"), "project", MemoryStatus::Active),
        memory("pending", MemoryScope::Project, Some("p1"), "pending", MemoryStatus::PendingReview),
        memory("archived", MemoryScope::Project, Some("p1"), "archived", MemoryStatus::Archived),
        memory("other", MemoryScope::Project, Some("p2"), "other", MemoryStatus::Active),
    ] {
        repo.insert(&record).unwrap();
    }
    let project = ProjectId::new("p1");
    let ids = |records: Vec<MemoryRecord>| records.into_iter().map(|m| m.id).collect::<Vec<_>>();
    assert_eq!(ids(repo.list_visible(Some(&project), None, false, 10).unwrap()), ["project", "global"]);
    assert_eq!(ids(repo.list_visible(Some(&project), None, true, 10).unwrap()), ["pending", "project", "global"]);
    assert_eq!(ids(repo.list_visible(Some(&project), Some(MemoryScope::Global), true, 10).unwrap()), ["global"]);
    assert_eq!(ids(repo.list_visible(Some(&project), Some(MemoryScope::Project), true, 1).unwrap()), ["pending"]);
}
