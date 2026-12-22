#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith_core::turn_files::{FileChange, FileContents};
use kith_protocol::ids::SessionId;
use kith_protocol::permission::PermissionMode;
use kith_store::Store;
use kith_store::session_repo::{NewSessionRecord, SessionRepository};
use kith_store::turn_files_repo::{TurnFiles, TurnFilesRepository};

#[test]
fn stores_latest_result_per_session_including_empty_and_incomplete_turns() {
    let store = Store::open_in_memory().unwrap();
    let session = SessionId::new("session");
    SessionRepository::new(&store.conn)
        .create(NewSessionRecord {
            id: &session,
            project_id: None,
            parent_session_id: None,
            subagent: None,
            cwd: Some("/repo"),
            model: None,
            permission_mode: PermissionMode::Ask,
            config: Default::default(),
            created_at: 1,
        })
        .unwrap();
    let repo = TurnFilesRepository::new(&store.conn);
    assert_eq!(repo.latest(&session).unwrap(), None);
    assert_eq!(repo.max_turn(&session).unwrap(), 0);
    let first = TurnFiles {
        turn: 1,
        complete: true,
        duration_ms: 5000,
        model_ms: 1000,
        output_tokens: Some(42),
        prompt_entry: None,
        changes: vec![FileChange {
            path: "src/main.rs".into(),
            before: Some(FileContents::Bytes(b"old".to_vec())),
            after: Some(FileContents::Bytes(b"new".to_vec())),
        }],
    };
    repo.save(&session, &first).unwrap();
    let list = repo.list(&session).unwrap();
    assert_eq!(list[0].turn, 1);
    assert_eq!(list[0].duration_ms, 5000);
    assert_eq!(list[0].model_ms, 1000);
    assert_eq!(list[0].output_tokens, Some(42));
    assert_eq!(list[0].files[0].path, "src/main.rs");
    assert_eq!(list[0].files[0].additions, Some(1));
    assert_eq!(list[0].files[0].deletions, Some(1));
    let file = repo.file(&session, 1, "src/main.rs").unwrap().unwrap();
    assert_eq!(file.before.as_deref(), Some("old"));
    assert_eq!(file.after.as_deref(), Some("new"));
    assert!(!file.binary);
    assert!(repo.file(&session, 1, "missing").unwrap().is_none());
    assert_eq!(repo.latest(&session).unwrap(), Some(first));
    let empty = TurnFiles {
        turn: 2,
        complete: true,
        duration_ms: 0,
        model_ms: 0,
        output_tokens: None,
        prompt_entry: None,
        changes: vec![],
    };
    repo.save(&session, &empty).unwrap();
    assert_eq!(repo.latest(&session).unwrap(), Some(empty));
    let incomplete = TurnFiles {
        turn: 3,
        complete: false,
        duration_ms: 0,
        model_ms: 0,
        output_tokens: None,
        prompt_entry: None,
        changes: vec![],
    };
    repo.save(&session, &incomplete).unwrap();
    assert_eq!(repo.latest(&session).unwrap(), Some(incomplete));
    assert_eq!(repo.max_turn(&session).unwrap(), 3);
    SessionRepository::new(&store.conn).delete(&session).unwrap();
    assert_eq!(repo.latest(&session).unwrap(), None);
}
