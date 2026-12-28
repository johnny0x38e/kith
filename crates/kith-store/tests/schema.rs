#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Tests for the schema in the current migration.

use rusqlite::Connection;

fn database() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    conn.execute_batch(include_str!("../migrations/0001_init.sql")).unwrap();
    conn
}

#[test]
fn schema_has_no_legacy_identity_tables_or_columns() {
    let conn = database();
    let mut tables =
        conn.prepare("SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%'").unwrap();
    let names: Vec<String> = tables.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
    for old in ["workspaces", "users", "profiles", "audit_log", "scheduled_tasks", "plugin_enablement"] {
        assert!(!names.iter().any(|name| name == old), "unexpected table: {old}");
    }
    for name in &names {
        let mut columns = conn.prepare("SELECT name FROM pragma_table_info(?1)").unwrap();
        let columns: Vec<String> = columns.query_map([name], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
        for column in columns {
            assert!(!["workspace_id", "user_id", "profile_id"].contains(&column.as_str()), "{name}.{column}");
        }
    }
    let violations: i64 =
        conn.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |row| row.get(0)).unwrap();
    assert_eq!(violations, 0);
}

#[test]
fn scope_constraints_and_project_references_are_enforced() {
    let conn = database();
    conn.execute_batch(
        "INSERT INTO projects(id,root_path,name,created_at,last_used_at) VALUES ('p','/repo','repo',0,0);
        INSERT INTO sessions(id,project_id,created_at,updated_at) VALUES ('s','p',0,0);",
    )
    .unwrap();
    for (id, scope, project, valid) in [
        ("g", "global", None, true),
        ("p", "project", Some("p"), true),
        ("bad1", "global", Some("p"), false),
        ("bad2", "project", None, false),
        ("bad3", "project", Some("missing"), false),
        ("bad4", "user", None, false),
    ] {
        let result = conn.execute(
            "INSERT INTO memories(id,scope,project_id,content,created_at,updated_at) VALUES (?1,?2,?3,'abc',0,0)",
            (id, scope, project),
        );
        assert_eq!(result.is_ok(), valid, "memory {id}: {result:?}");
    }
    for (scope, scope_id, valid) in [
        ("global", None, true),
        ("project", Some("p"), true),
        ("session", Some("s"), true),
        ("global", Some("p"), false),
        ("project", None, false),
        ("user", Some("u"), false),
    ] {
        let result = conn.execute("INSERT INTO permission_rules(id,scope,scope_id,effect,action,resource,created_at) VALUES (?1,?2,?3,'allow','read','*',0)", (format!("{scope}{scope_id:?}"), scope, scope_id));
        assert_eq!(result.is_ok(), valid, "rule {scope}/{scope_id:?}: {result:?}");
    }
    assert!(
        conn.execute("INSERT INTO sessions(id,project_id,created_at,updated_at) VALUES ('bad','missing',0,0)", [])
            .is_err()
    );
}

#[test]
fn memory_index_tracks_insert_update_and_delete() {
    let conn = database();
    conn.execute_batch(
        "INSERT INTO memories(id,scope,content,created_at,updated_at) VALUES ('m','global','hello world',0,0)",
    )
    .unwrap();
    let count = |term: &str| -> i64 {
        conn.query_row("SELECT count(*) FROM memories_fts WHERE memories_fts MATCH ?1", [term], |row| row.get(0))
            .unwrap()
    };
    assert_eq!(count("hello"), 1);
    conn.execute("UPDATE memories SET content='goodbye world' WHERE id='m'", []).unwrap();
    assert_eq!(count("hello"), 0);
    assert_eq!(count("goodbye"), 1);
    conn.execute("DELETE FROM memories WHERE id='m'", []).unwrap();
    assert_eq!(count("goodbye"), 0);
}

#[test]
fn tool_call_records_are_completed_once_and_cannot_be_deleted() {
    let conn = database();
    conn.execute_batch("INSERT INTO tool_calls(id,project_id,session_id,tool_call_id,tool,action,resource,risk,summary,decision,decided_by,started_at) VALUES ('id','p','s','call','read','read','x','read_only','x','allow','rule',0)").unwrap();
    assert!(conn.execute("UPDATE tool_calls SET project_id='other' WHERE id='id'", []).is_err());
    assert!(conn.execute("UPDATE tool_calls SET output_summary='partial' WHERE id='id'", []).is_err());
    conn.execute("UPDATE tool_calls SET status='ok',finished_at=1 WHERE id='id'", []).unwrap();
    assert!(conn.execute("UPDATE tool_calls SET status='error' WHERE id='id'", []).is_err());
    assert!(conn.execute("DELETE FROM tool_calls WHERE id='id'", []).is_err());
}

#[test]
fn plugin_overrides_and_credentials_enforce_constraints() {
    let conn = database();
    conn.execute_batch(
        "INSERT INTO projects(id,root_path,name,created_at,last_used_at) VALUES ('p','/repo','repo',0,0);
        INSERT INTO plugins(id,version,manifest_json,installed_at) VALUES ('plugin','1','{}',0);
        INSERT INTO project_plugin_overrides VALUES ('p','plugin',0);",
    )
    .unwrap();
    assert!(conn.execute("INSERT INTO project_plugin_overrides VALUES ('missing','plugin',1)", []).is_err());
    assert!(conn.execute("INSERT INTO project_plugin_overrides VALUES ('p','missing',1)", []).is_err());
    assert!(
        conn.execute("INSERT INTO credentials(id,kind,secret_hash,created_at) VALUES ('c','api_token','hash',0)", [])
            .is_err()
    );
    conn.execute("DELETE FROM plugins WHERE id='plugin'", []).unwrap();
    let remaining: i64 = conn.query_row("SELECT count(*) FROM project_plugin_overrides", [], |row| row.get(0)).unwrap();
    assert_eq!(remaining, 0);
}
