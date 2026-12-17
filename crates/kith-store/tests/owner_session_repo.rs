#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith_protocol::ids::{ProjectId, SessionId};
use kith_protocol::permission::PermissionMode;
use kith_store::SessionStatus;
use kith_store::owner_session_repo::{NewOwnerSession, OwnerSessionRepository};
use kith_store::project_repo::ProjectRepository;
use rusqlite::Connection;

fn database() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    conn.execute_batch(include_str!("../migrations/0001_init.sql")).unwrap();
    conn
}

fn create(repo: &OwnerSessionRepository<'_>, id: &SessionId, project: &str, parent: Option<&SessionId>, now: i64) {
    repo.create(NewOwnerSession {
        id,
        project_id: Some(&ProjectId::new(project)),
        parent_session_id: parent,
        subagent: parent.map(|_| "worker"),
        cwd: Some("/work"),
        model: Some("example/model"),
        permission_mode: PermissionMode::Ask,
        work_mode: Default::default(),
        owner_config: kith_protocol::owner::OwnerConfig::default(),
        created_at: now,
    })
    .unwrap();
}

fn new_session<'a>(
    id: &'a SessionId,
    project_id: &'a ProjectId,
    parent_session_id: Option<&'a SessionId>,
) -> NewOwnerSession<'a> {
    NewOwnerSession {
        id,
        project_id: Some(project_id),
        parent_session_id,
        subagent: None,
        cwd: None,
        model: None,
        permission_mode: PermissionMode::Ask,
        work_mode: Default::default(),
        owner_config: kith_protocol::owner::OwnerConfig::default(),
        created_at: 0,
    }
}

#[test]
fn sessions_are_stored_and_listed_by_project_without_subagents() {
    let conn = database();
    let projects = ProjectRepository::new(&conn);
    projects.create(&ProjectId::new("p1"), "/p1", "One", 0).unwrap();
    projects.create(&ProjectId::new("p2"), "/p2", "Two", 0).unwrap();
    let repo = OwnerSessionRepository::new(&conn);
    let first = SessionId::new("first");
    let second = SessionId::new("second");
    let child = SessionId::new("child");
    let other = SessionId::new("other");
    create(&repo, &first, "p1", None, 10);
    create(&repo, &second, "p1", None, 20);
    create(&repo, &child, "p1", Some(&first), 30);
    create(&repo, &other, "p2", None, 40);
    conn.execute(
        "UPDATE sessions SET leaf_entry_id = 'leaf', last_event_seq = 7, status = 'running' WHERE id = 'child'",
        [],
    )
    .unwrap();
    let loaded = repo.get(&child).unwrap().unwrap();
    assert_eq!(loaded.project_id, Some(ProjectId::new("p1")));
    assert_eq!(loaded.parent_session_id, Some(first.clone()));
    assert_eq!(loaded.subagent.as_deref(), Some("worker"));
    assert_eq!(loaded.permission_mode, PermissionMode::Ask);
    assert_eq!(loaded.work_mode, kith_protocol::work_mode::WorkMode::Coding);
    assert_eq!(loaded.leaf_entry_id.unwrap().as_str(), "leaf");
    assert_eq!(loaded.last_event_seq, 7);
    assert_eq!(loaded.status, SessionStatus::Running);
    assert!(repo.get(&SessionId::new("missing")).unwrap().is_none());
    assert_eq!(
        repo.list(Some(&ProjectId::new("p1")), 20).unwrap().iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        ["second", "first"]
    );
    assert_eq!(repo.list(Some(&ProjectId::new("p2")), 20).unwrap().len(), 1);
    assert_eq!(
        repo.list(None, 20).unwrap().iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        ["other", "second", "first"]
    );
    assert_eq!(repo.list(Some(&ProjectId::new("p1")), 1).unwrap().len(), 1);
}

#[test]
fn sessions_require_valid_ids_and_existing_references() {
    let conn = database();
    ProjectRepository::new(&conn).create(&ProjectId::new("p"), "/p", "P", 0).unwrap();
    let repo = OwnerSessionRepository::new(&conn);
    let id = SessionId::new("s");
    let missing = SessionId::new("missing");
    assert!(repo.create(new_session(&id, &ProjectId::new("missing"), None)).is_err());
    assert!(repo.create(new_session(&id, &ProjectId::new("p"), Some(&missing))).is_err());
    ProjectRepository::new(&conn).create(&ProjectId::new("other"), "/other", "Other", 0).unwrap();
    create(&repo, &missing, "other", None, 0);
    assert!(repo.create(new_session(&id, &ProjectId::new("p"), Some(&missing))).is_err());
    assert!(repo.create(new_session(&id, &ProjectId::new("../outside"), None)).is_err());
    repo.create(new_session(&id, &ProjectId::new("p"), None)).unwrap();
    conn.execute("UPDATE sessions SET permission_mode = 'invalid' WHERE id = 's'", []).unwrap();
    assert!(repo.get(&id).is_err());
}
