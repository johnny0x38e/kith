#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith_protocol::event::Usage;
use kith_protocol::ids::{ProjectId, SessionId};
use kith_store::usage_repo::UsageRepository;
use rusqlite::Connection;

fn database() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    conn.execute_batch(include_str!("../migrations/0001_init.sql")).unwrap();
    conn
}

#[test]
fn totals_are_scoped_to_project_and_start_time() {
    let conn = database();
    let repo = UsageRepository::new(&conn);
    let p1 = ProjectId::new("p1");
    let p2 = ProjectId::new("p2");
    let s = SessionId::new("s");
    let usage = |n| Usage {
        input_tokens: n,
        output_tokens: n / 2,
        cache_read_tokens: n / 4,
        cache_write_tokens: n / 5,
        reasoning_tokens: 1,
    };
    repo.record(Some(&p1), &s, "model", &usage(100), 0.01, 10).unwrap();
    repo.record(Some(&p1), &s, "model", &usage(200), 0.02, 20).unwrap();
    repo.record(Some(&p2), &s, "model", &usage(40), 0.004, 20).unwrap();
    assert_eq!(
        repo.project_totals(&p1, 0).unwrap(),
        Usage {
            input_tokens: 300,
            output_tokens: 150,
            cache_read_tokens: 75,
            cache_write_tokens: 60,
            reasoning_tokens: 2
        }
    );
    assert_eq!(repo.project_totals(&p1, 20).unwrap(), usage(200));
    assert_eq!(repo.project_totals(&p2, 0).unwrap(), usage(40));
    assert_eq!(repo.project_totals(&p1, 21).unwrap(), Usage::default());
    assert!((repo.project_summary(&p1, 0).unwrap().cost_usd - 0.03).abs() < 1e-9);
}

#[test]
fn token_counts_outside_sqlite_range_are_rejected_without_inserting() {
    let conn = database();
    let repo = UsageRepository::new(&conn);
    let project = ProjectId::new("p");
    let session = SessionId::new("s");
    let usage = Usage { input_tokens: u64::MAX, ..Usage::default() };
    assert!(repo.record(Some(&project), &session, "model", &usage, 0.0, 0).is_err());
    assert_eq!(repo.project_totals(&project, 0).unwrap(), Usage::default());
}
