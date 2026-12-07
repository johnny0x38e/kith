//! Integration tests for SQLite `SessionStore` (`StoreHandle` + `entries` tree):
//! linear history, branching, compaction, mode changes, error cases, and tenancy checks.

use kith_core::compaction::SUMMARY_PREFIX;
use kith_core::session::{Entry, EntryKind, SessionStore};
use kith_protocol::ids::{EntryId, ProfileId, SessionId, UserId, WorkspaceId};
use kith_protocol::message::{ContentBlock, Message, Role};
use kith_protocol::model::{Principal, Role as UserRole, WorkspaceKind};
use kith_protocol::permission::PermissionMode;
use kith_protocol::profile::{TEMPLATE_CODING, TEMPLATE_DAILY, template_by_id};
use kith_store::{Store, StoreError, StoreHandle};
use std::sync::Arc;

const T: i64 = 1_000;

fn setup() -> (StoreHandle, Principal, Principal, SessionId) {
    let store = Store::open_in_memory().unwrap();
    let ws = WorkspaceId::new("ws1");
    let dad_id = UserId::new("dad");
    let mom_id = UserId::new("mom");
    let dad_prof = ProfileId::new("dad-coding");
    let mom_prof = ProfileId::new("mom-daily");

    store.create_workspace_with_admin(&ws, WorkspaceKind::Household, "Home", "en", &dad_id, "Dad", T).unwrap();
    let boot = Principal {
        workspace_id: ws.clone(),
        user_id: dad_id.clone(),
        profile_id: ProfileId::new("boot"),
        role: UserRole::Admin,
    };
    store.create_profile(&boot, &dad_id, &dad_prof, "coding", &template_by_id(TEMPLATE_CODING).unwrap(), T).unwrap();
    let dad = store.principal(&ws, &dad_id, &dad_prof).unwrap();
    store.create_user(&dad, &mom_id, "Mom", UserRole::Member, T).unwrap();
    store.create_profile(&dad, &mom_id, &mom_prof, "daily", &template_by_id(TEMPLATE_DAILY).unwrap(), T).unwrap();
    let mom = store.principal(&ws, &mom_id, &mom_prof).unwrap();

    let sid = SessionId::new("s1");
    store.create_session(&mom, &sid, Some("/tmp"), Some("mock-1"), PermissionMode::Manual, None, None, T).unwrap();

    (StoreHandle::spawn(store), dad, mom, sid)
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
    let (handle, _dad, mom, sid) = setup();
    let ss: Arc<dyn SessionStore> = Arc::new(handle.clone());

    ss.append(&sid, msg_entry("e1", None, Role::User, "hello")).await.unwrap();
    ss.append(
        &sid,
        Entry {
            id: EntryId::new("e2"),
            parent: Some(EntryId::new("e1")),
            kind: EntryKind::ModeChange(PermissionMode::AcceptEdits),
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
    let meta = handle.call(move |s| s.get_session(&mom, &sid_c)).await.unwrap();
    assert_eq!(meta.leaf_entry_id, Some(EntryId::new("e3")));
}

#[tokio::test]
async fn branching_loads_only_the_active_path() {
    let (handle, _dad, _mom, sid) = setup();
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
    let (handle, _dad, _mom, sid) = setup();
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
async fn rejects_cross_session_parent_and_enforces_session_privacy() {
    let (handle, dad, mom, sid1) = setup();
    let sid2 = SessionId::new("s2");

    // Admin (dad) cannot read mom's private session.
    let sid1_c = sid1.clone();
    let dad_c = dad.clone();
    let res = handle.call(move |s| s.get_session(&dad_c, &sid1_c)).await;
    assert!(matches!(res, Err(StoreError::NotFound("session"))));

    // Dad cannot attach a subagent child session to mom's session.
    let sid1_c = sid1.clone();
    let sid2_c = sid2.clone();
    let dad_c = dad.clone();
    let res = handle
        .call(move |s| {
            s.create_session(&dad_c, &sid2_c, None, None, PermissionMode::Plan, Some(&sid1_c), Some("explore"), T)
        })
        .await;
    assert!(matches!(res, Err(StoreError::NotFound("parent session"))));

    // Create a second session for mom and verify cross-session parent entry is rejected.
    let sid2_c = sid2.clone();
    let mom_c = mom.clone();
    handle
        .call(move |s| s.create_session(&mom_c, &sid2_c, None, None, PermissionMode::Manual, None, None, T))
        .await
        .unwrap();

    handle.append(&sid1, msg_entry("e1", None, Role::User, "in s1")).await.unwrap();
    let err = handle.append(&sid2, msg_entry("e2", Some("e1"), Role::User, "cross")).await.unwrap_err();
    assert!(err.contains("parent entry not found"), "{err}");

    // Loading a missing leaf returns an error.
    let err = handle.load_branch(&sid1, &EntryId::new("missing")).await.unwrap_err();
    assert!(err.contains("entry not found"), "{err}");
}

#[tokio::test]
async fn cloned_handles_serialize_concurrent_appends() {
    let (handle, _dad, _mom, sid) = setup();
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
