//! kith-store: SQLite persistence for kithd.
//!
//! Ordered migrations + `open`, project, session, memory, tool-call and usage repositories, the
//! session entry tree in [`session`], the
//! dedicated worker handle in [`handle`] (implementing [`kith_core::session::SessionStore`]), and
//! the on-disk layout in [`layout`] (docs/data-model.md).

pub mod audit;
pub mod checkpoint_repo;
pub mod credential_repo;
pub mod handle;
pub mod layout;
pub mod memory_markdown;
pub mod memory_plugin;
pub mod owner_audit_repo;
pub mod owner_memory_markdown;
pub mod owner_memory_repo;
pub mod owner_session_repo;
pub mod permission_repo;
pub mod plugin_prefs_repo;
pub mod project_repo;
pub mod session;
pub mod usage_repo;

pub use audit::StoreToolAudit;
pub use handle::StoreHandle;
pub use memory_plugin::{BuiltinMemoryPlugin, PreCompactMemoryHook, StoreMemoryProvider, memory_tools};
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
