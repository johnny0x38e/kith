#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith_core::checkpoint::{CheckpointRecord, FileSnapshotRecord};
use kith_protocol::ids::{CheckpointId, EntryId, ProjectId, SessionId};
use kith_store::Store;
use kith_store::checkpoint_repo::CheckpointRepository;
use kith_store::owner_session_repo::{NewOwnerSession, OwnerSessionRepository};
use kith_store::project_repo::ProjectRepository;

#[test]
fn checkpoint_repo_upserts_lists_loads_range_and_marks_restored() {
    let store = Store::open_in_memory().unwrap();
    let project = ProjectId::new("proj-1");
    ProjectRepository::new(&store.conn).create(&project, "/repo", "repo", 10).unwrap();
    let session = SessionId::new("s-cp");
    OwnerSessionRepository::new(&store.conn)
        .create(NewOwnerSession {
            id: &session,
            project_id: Some(&project),
            parent_session_id: None,
            subagent: None,
            cwd: Some("/repo"),
            model: None,
            permission_mode: kith_protocol::permission::PermissionMode::Ask,
            work_mode: Default::default(),
            owner_config: Default::default(),
            created_at: 20,
        })
        .unwrap();

    let repo = CheckpointRepository::new(&store.conn);
    let cp1 = CheckpointRecord {
        id: CheckpointId::new("cp-1"),
        session_id: session.clone(),
        turn: 1,
        entry_id: Some(EntryId::new("e1")),
        prompt_preview: "first edit".into(),
        created_at: 100,
        files: vec![FileSnapshotRecord {
            path: "/repo/a.rs".into(),
            existed: true,
            too_large: false,
            before_content: Some(b"v0".to_vec()),
            after_hash: Some("h1".into()),
        }],
    };
    repo.upsert(&cp1).unwrap();

    // Upserting the same checkpoint updates after_hash while keeping initial before_content.
    let mut cp1_updated = cp1.clone();
    cp1_updated.files[0].before_content = Some(b"should-not-overwrite".to_vec());
    cp1_updated.files[0].after_hash = Some("h1b".into());
    repo.upsert(&cp1_updated).unwrap();

    let cp2 = CheckpointRecord {
        id: CheckpointId::new("cp-2"),
        session_id: session.clone(),
        turn: 2,
        entry_id: Some(EntryId::new("e2")),
        prompt_preview: "second edit".into(),
        created_at: 200,
        files: vec![FileSnapshotRecord {
            path: "/repo/b.rs".into(),
            existed: false,
            too_large: false,
            before_content: None,
            after_hash: Some("h2".into()),
        }],
    };
    repo.upsert(&cp2).unwrap();

    let active = repo.list_active(&session).unwrap();
    assert_eq!(active.len(), 2);
    assert_eq!(active[0].id, CheckpointId::new("cp-2"));
    assert_eq!(active[1].id, CheckpointId::new("cp-1"));
    assert_eq!(repo.max_turn(&session).unwrap(), 2);

    let range = repo.load_active_from(&session, &CheckpointId::new("cp-1")).unwrap().unwrap();
    assert_eq!(range.len(), 2);
    assert_eq!(range[0].files[0].before_content.as_deref(), Some(b"v0".as_slice()));
    assert_eq!(range[0].files[0].after_hash.as_deref(), Some("h1b"));

    // Restoring cp-2 marks only cp-2 restored, leaving cp-1 active.
    assert_eq!(repo.mark_restored_from(&session, &CheckpointId::new("cp-2"), 300).unwrap(), 1);
    let remaining = repo.list_active(&session).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, CheckpointId::new("cp-1"));
    assert!(repo.load_active_from(&session, &CheckpointId::new("cp-2")).unwrap().is_none());

    // Deleting the session cascades to checkpoints.
    assert!(OwnerSessionRepository::new(&store.conn).delete(&session).unwrap());
    assert!(repo.list_active(&session).unwrap().is_empty());
}
