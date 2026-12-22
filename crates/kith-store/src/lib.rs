//! kith-store: SQLite persistence for kithd.
//!
//! Ordered migrations + `open`, project, session, memory, tool-call and usage repositories, the
//! session entry tree in [`session`], the
//! dedicated worker handle in [`handle`] (implementing [`kith_core::session::SessionStore`]), and
//! the on-disk layout in [`layout`] (docs/data-model.md).

pub mod artifact_repo;
pub mod audit;
pub mod audit_repo;
pub mod checkpoint_repo;
pub mod credential_repo;
pub mod handle;
pub mod layout;
pub mod memory_markdown;
pub mod memory_mirror;
pub mod memory_plugin;
pub mod memory_repo;
pub mod permission_repo;
pub mod plugin_prefs_repo;
pub mod project_repo;
pub mod session;
pub mod session_repo;
pub mod skill_prefs_repo;
pub mod turn_files_repo;
pub mod usage_repo;

pub use audit::StoreToolAudit;
pub use handle::StoreHandle;
pub use memory_plugin::{
    BuiltinMemoryPlugin, MemoryProposalBroker, MemoryWriteControl, PreCompactMemoryHook, StoreMemoryProvider,
    memory_tools, prepare_memory_changes, settle_memory_changes,
};
pub use session::{EventSequencer, SessionStatus};

use rusqlite::Connection;
use std::path::Path;

/// Ordered `(version, sql)` pairs. Append only; never edit an applied migration.
pub const MIGRATIONS: &[(&str, &str)] = &[("0001_init", include_str!("../migrations/0001_init.sql"))];

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    /// Also returned for rows that exist but belong to someone else (no existence leak).
    #[error("{0} not found")]
    NotFound(&'static str),
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error(transparent)]
    Layout(#[from] layout::LayoutError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("store worker closed")]
    Closed,
    #[error("{0}")]
    StaleSchema(String),
}

pub struct Store {
    pub conn: Connection,
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        Self::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self, StoreError> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self, StoreError> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let _ = conn.pragma_update(None, "journal_mode", "WAL"); // no-op for :memory:
        let store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    /// Compare the tables and columns of this database with a fresh database built from
    /// [`MIGRATIONS`]. Before the first release `0001_init.sql` is edited in place, so a database
    /// created by an older build can be missing tables or columns while still recording
    /// `0001_init` as applied. Returns a description of the first difference, if any.
    pub fn schema_mismatch(&self) -> Result<Option<String>, StoreError> {
        let expected = Self::open_in_memory()?;
        let tables = |conn: &Connection| -> Result<Vec<String>, rusqlite::Error> {
            let mut stmt = conn.prepare(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
            )?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            rows.collect()
        };
        let columns = |conn: &Connection, table: &str| -> Result<Vec<String>, rusqlite::Error> {
            let mut stmt = conn.prepare("SELECT name FROM pragma_table_info(?1)")?;
            let rows = stmt.query_map([table], |row| row.get::<_, String>(0))?;
            rows.collect()
        };
        let actual_tables = tables(&self.conn)?;
        for table in tables(&expected.conn)? {
            if !actual_tables.contains(&table) {
                return Ok(Some(format!("table `{table}` is missing")));
            }
            let actual_columns = columns(&self.conn, &table)?;
            let missing: Vec<String> =
                columns(&expected.conn, &table)?.into_iter().filter(|c| !actual_columns.contains(c)).collect();
            if !missing.is_empty() {
                return Ok(Some(format!("table `{table}` is missing column(s): {}", missing.join(", "))));
            }
        }
        Ok(None)
    }

    fn migrate(&self) -> Result<(), StoreError> {
        let have_table: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='schema_migrations')",
            [],
            |r| r.get(0),
        )?;
        for (version, sql) in MIGRATIONS {
            if have_table {
                let applied: bool = self.conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = ?1)",
                    [version],
                    |r| r.get(0),
                )?;
                if applied {
                    continue;
                }
            }
            self.conn.execute_batch(&format!(
                "BEGIN;\n{sql}\nINSERT INTO schema_migrations(version, applied_at) VALUES ('{version}', 0);\nCOMMIT;"
            ))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_mismatch_detects_databases_from_older_pre_release_schemas() {
        let fresh = Store::open_in_memory().unwrap();
        assert_eq!(fresh.schema_mismatch().unwrap(), None);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kith.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version TEXT PRIMARY KEY, applied_at INTEGER NOT NULL);
             INSERT INTO schema_migrations VALUES ('0001_init', 0);
             CREATE TABLE sessions (id TEXT PRIMARY KEY, profile_id TEXT, title TEXT, status TEXT);",
        )
        .unwrap();
        drop(conn);
        let old = Store::open(&path).unwrap();
        let mismatch = old.schema_mismatch().unwrap().expect("stale schema detected");
        assert!(mismatch.contains("is missing"), "{mismatch}");

        // Old multi-user sessions table without project_id, with every other table present.
        let path = dir.path().join("old-sessions.db");
        let old = Store::open(&path).unwrap();
        old.conn
            .execute_batch("DROP TABLE sessions; CREATE TABLE sessions (id TEXT PRIMARY KEY, profile_id TEXT);")
            .unwrap();
        let mismatch = old.schema_mismatch().unwrap().expect("stale schema detected");
        assert!(mismatch.contains("`sessions`") && mismatch.contains("project_id"), "{mismatch}");
    }

    #[test]
    fn migrations_apply_and_are_idempotent() {
        let s = Store::open_in_memory().unwrap();
        s.migrate().unwrap();
        let n: i64 = s.conn.query_row("SELECT count(*) FROM schema_migrations", [], |r| r.get(0)).unwrap();
        assert_eq!(n, MIGRATIONS.len() as i64);
    }

    #[test]
    fn memory_scope_constraint_enforced() {
        let s = Store::open_in_memory().unwrap();
        let bad = s.conn.execute(
            "INSERT INTO memories(id,scope,project_id,content,created_at,updated_at) VALUES ('m','global','p','x',0,0)",
            [],
        );
        assert!(bad.is_err());
        s.conn
            .execute("INSERT INTO memories(id,scope,content,created_at,updated_at) VALUES ('m','global','x',0,0)", [])
            .unwrap();
    }
}
