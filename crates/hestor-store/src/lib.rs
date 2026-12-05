//! hestor-store: SQLite persistence for hestd.
//!
//! Skeleton scope: ordered migrations + `open`. Repositories implementing
//! `hestor_core::session::SessionStore`, rule loading and memory CRUD land in M0/M1.

use rusqlite::Connection;
use std::path::Path;

/// Ordered `(version, sql)` pairs. Append only; never edit an applied migration.
pub const MIGRATIONS: &[(&str, &str)] = &[("0001_init", include_str!("../migrations/0001_init.sql"))];

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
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
        let have_table: bool =
            self.conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='schema_migrations')", [], |r| {
                r.get(0)
            })?;
        for (version, sql) in MIGRATIONS {
            if have_table {
                let applied: bool =
                    self.conn.query_row("SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = ?1)", [version], |r| r.get(0))?;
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
        s.conn.execute_batch("INSERT INTO workspaces VALUES ('w','household','Home','{}',0);").unwrap();
        // workspace-scope memory must not carry a user_id
        let bad = s.conn.execute(
            "INSERT INTO memories(id,workspace_id,scope,user_id,content,created_at,updated_at) VALUES ('m','w','workspace','u','x',0,0)",
            [],
        );
        assert!(bad.is_err());
        s.conn
            .execute("INSERT INTO memories(id,workspace_id,scope,content,created_at,updated_at) VALUES ('m','w','workspace','x',0,0)", [])
            .unwrap();
    }
}
