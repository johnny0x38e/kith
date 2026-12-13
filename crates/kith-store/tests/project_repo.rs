#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith_protocol::ids::ProjectId;
use kith_store::project_repo::ProjectRepository;
use rusqlite::Connection;

fn database() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    conn.execute_batch(include_str!("../migrations/0001_init.sql")).unwrap();
    conn
}

#[test]
fn projects_are_created_looked_up_and_ordered_by_last_use() {
    let conn = database();
    let repo = ProjectRepository::new(&conn);
    repo.create(&ProjectId::new("one"), "/projects/one", "One", 10).unwrap();
    repo.create(&ProjectId::new("two"), "/projects/two", "Two", 20).unwrap();
    let one = repo.get(&ProjectId::new("one")).unwrap().unwrap();
    assert_eq!(one.root_path, "/projects/one");
    assert_eq!(one.name, "One");
    assert_eq!(one.default_work_mode, kith_protocol::work_mode::WorkMode::Coding);
    assert_eq!((one.created_at, one.last_used_at), (10, 10));
    assert_eq!(repo.get_by_root("/projects/one").unwrap(), Some(one));
    assert!(repo.get(&ProjectId::new("missing")).unwrap().is_none());
    assert!(repo.get_by_root("/missing").unwrap().is_none());
    assert_eq!(repo.list().unwrap().iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["two", "one"]);
    assert!(repo.touch(&ProjectId::new("one"), 30).unwrap());
    assert!(!repo.touch(&ProjectId::new("missing"), 30).unwrap());
    assert_eq!(repo.list().unwrap().iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["one", "two"]);
}

#[test]
fn project_default_work_mode_can_be_changed() {
    use kith_protocol::work_mode::WorkMode;
    let conn = database();
    let repo = ProjectRepository::new(&conn);
    repo.create(&ProjectId::new("one"), "/projects/one", "One", 10).unwrap();
    assert!(repo.set_default_work_mode(&ProjectId::new("one"), WorkMode::Office).unwrap());
    assert_eq!(repo.get(&ProjectId::new("one")).unwrap().unwrap().default_work_mode, WorkMode::Office);
    assert!(!repo.set_default_work_mode(&ProjectId::new("missing"), WorkMode::Office).unwrap());
}

#[test]
fn project_ids_and_roots_cannot_collide_or_escape_layout() {
    let conn = database();
    let repo = ProjectRepository::new(&conn);
    repo.create(&ProjectId::new("one"), "/projects/one", "One", 10).unwrap();
    assert!(repo.create(&ProjectId::new("one"), "/projects/two", "Duplicate ID", 20).is_err());
    assert!(repo.create(&ProjectId::new("two"), "/projects/one", "Duplicate root", 20).is_err());
    assert!(repo.create(&ProjectId::new("../outside"), "/outside", "Invalid ID", 20).is_err());
    assert_eq!(repo.list().unwrap().len(), 1);
}

#[test]
fn registering_existing_root_keeps_identity_and_refreshes_last_use() {
    let conn = database();
    let repo = ProjectRepository::new(&conn);
    let first = repo.register(&ProjectId::new("one"), "/repo", "Repo", 10).unwrap();
    let again = repo.register(&ProjectId::new("two"), "/repo", "Renamed", 20).unwrap();
    assert_eq!(again.id, first.id);
    assert_eq!(again.created_at, 10);
    assert_eq!(again.last_used_at, 20);
    assert_eq!(again.name, "Repo");
    assert_eq!(repo.list().unwrap().len(), 1);
    assert!(repo.register(&ProjectId::new("one"), "/different", "Other", 30).is_err());
}

#[test]
fn project_sandbox_override_round_trips() {
    let conn = database();
    let repo = ProjectRepository::new(&conn);
    repo.create(&ProjectId::new("one"), "/projects/one", "One", 10).unwrap();
    assert_eq!(repo.get(&ProjectId::new("one")).unwrap().unwrap().sandbox, None);
    assert!(repo.set_sandbox_override(&ProjectId::new("one"), Some(false)).unwrap());
    assert_eq!(repo.get(&ProjectId::new("one")).unwrap().unwrap().sandbox, Some(false));
    assert!(repo.set_sandbox_override(&ProjectId::new("one"), Some(true)).unwrap());
    assert_eq!(repo.get(&ProjectId::new("one")).unwrap().unwrap().sandbox, Some(true));
    assert!(repo.set_sandbox_override(&ProjectId::new("one"), None).unwrap());
    assert_eq!(repo.get(&ProjectId::new("one")).unwrap().unwrap().sandbox, None);
    assert!(!repo.set_sandbox_override(&ProjectId::new("missing"), Some(true)).unwrap());
}

#[test]
fn project_memory_switches_round_trip() {
    let conn = database();
    let repo = ProjectRepository::new(&conn);
    repo.create(&ProjectId::new("one"), "/projects/one", "One", 10).unwrap();
    let created = repo.get(&ProjectId::new("one")).unwrap().unwrap();
    assert!(created.memory_enabled);
    assert_eq!(created.use_global_memory, None);
    assert!(repo.set_memory_enabled(&ProjectId::new("one"), false).unwrap());
    assert!(repo.set_use_global_memory(&ProjectId::new("one"), Some(false)).unwrap());
    let updated = repo.get(&ProjectId::new("one")).unwrap().unwrap();
    assert!(!updated.memory_enabled);
    assert_eq!(updated.use_global_memory, Some(false));
    assert!(repo.set_use_global_memory(&ProjectId::new("one"), None).unwrap());
    assert_eq!(repo.get(&ProjectId::new("one")).unwrap().unwrap().use_global_memory, None);
}
