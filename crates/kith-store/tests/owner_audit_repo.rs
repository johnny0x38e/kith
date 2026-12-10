#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith_protocol::audit::{AuditDecision, OwnerToolCallRecord, ToolCallStatus};
use kith_protocol::event::ResolvedBy;
use kith_protocol::ids::{ProjectId, SessionId, ToolCallId};
use kith_protocol::permission::Risk;
use kith_store::owner_audit_repo::OwnerAuditRepository;
use rusqlite::Connection;

fn database() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    conn.execute_batch(include_str!("../migrations/0001_single_owner.sql")).unwrap();
    conn.execute_batch("INSERT INTO projects(id,root_path,name,created_at,last_used_at) VALUES ('p','/p','P',0,0); INSERT INTO sessions(id,project_id,created_at,updated_at) VALUES ('s','p',0,0);").unwrap();
    conn
}

fn record(id: &str) -> OwnerToolCallRecord {
    OwnerToolCallRecord {
        id: id.into(),
        project_id: ProjectId::new("p"),
        session_id: SessionId::new("s"),
        subagent: None,
        tool_call_id: ToolCallId::new(format!("call-{id}")),
        tool: "read".into(),
        action: "fs.read".into(),
        resource: "/p/file".into(),
        risk: Risk::ReadOnly,
        summary: "read file".into(),
        decision: AuditDecision::Allow,
        decided_by: ResolvedBy::Mode,
        started_at: 10,
        status: ToolCallStatus::Started,
        finished_at: None,
        output_summary: None,
    }
}

#[test]
fn records_finish_once_and_survive_session_deletion() {
    let conn = database();
    let repo = OwnerAuditRepository::new(&conn);
    let first = record("one");
    repo.begin(&first).unwrap();
    assert!(repo.finish("one", ToolCallStatus::Started, "partial", 11).is_err());
    repo.finish("one", ToolCallStatus::Ok, &"文".repeat(600), 12).unwrap();
    assert!(repo.finish("one", ToolCallStatus::Error, "again", 13).is_err());
    repo.begin(&record("two")).unwrap();
    assert_eq!(repo.reconcile_abandoned(14).unwrap(), 1);
    conn.execute("DELETE FROM sessions WHERE id = 's'", []).unwrap();
    let records = repo.list_session(&first.session_id, 10).unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].status, ToolCallStatus::Abandoned);
    assert_eq!(records[0].finished_at, Some(14));
    assert_eq!(records[1].status, ToolCallStatus::Ok);
    assert_eq!(records[1].output_summary.as_ref().unwrap().chars().count(), 500);
    assert!(conn.execute("DELETE FROM tool_calls", []).is_err());
}

#[test]
fn existing_sessions_cannot_be_recorded_under_a_different_project() {
    let conn = database();
    let repo = OwnerAuditRepository::new(&conn);
    let mut call = record("one");
    call.project_id = ProjectId::new("other");
    assert!(repo.begin(&call).is_err());
    call.project_id = ProjectId::new("p");
    call.status = ToolCallStatus::Ok;
    assert!(repo.begin(&call).is_err());
    call.status = ToolCallStatus::Started;
    call.finished_at = Some(11);
    assert!(repo.begin(&call).is_err());
    assert!(repo.list_session(&call.session_id, 10).unwrap().is_empty());
}

#[test]
fn denied_calls_are_recorded_with_their_decision() {
    let conn = database();
    let repo = OwnerAuditRepository::new(&conn);
    let mut call = record("denied");
    call.decision = AuditDecision::Deny;
    call.decided_by = ResolvedBy::Human;
    repo.begin(&call).unwrap();
    repo.finish(&call.id, ToolCallStatus::Denied, "denied by user", 11).unwrap();
    let saved = repo.list_session(&call.session_id, 10).unwrap().pop().unwrap();
    assert_eq!(saved.decision, AuditDecision::Deny);
    assert_eq!(saved.decided_by, ResolvedBy::Human);
    assert_eq!(saved.status, ToolCallStatus::Denied);
    assert_eq!(saved.output_summary.as_deref(), Some("denied by user"));
}
