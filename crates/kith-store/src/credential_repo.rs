//! Single-owner credential storage backed by the `credentials` table (K-079, K-145).

use crate::StoreError;
use rusqlite::{Connection, OptionalExtension, params};

/// Fixed row ID for the single owner password credential.
pub const OWNER_PASSWORD_ID: &str = "owner-password";

/// Type of credential stored in `credentials`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialKind {
    Password,
    Device,
}

impl CredentialKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Password => "password",
            Self::Device => "device",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, StoreError> {
        match raw {
            "password" => Ok(Self::Password),
            "device" => Ok(Self::Device),
            other => Err(StoreError::Invalid(format!("unknown credential kind: {other}"))),
        }
    }
}

/// One row from the `credentials` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialRecord {
    pub id: String,
    pub kind: CredentialKind,
    pub secret_hash: String,
    pub label: Option<String>,
    pub last_used_at: Option<i64>,
    pub expires_at: Option<i64>,
    pub revoked_at: Option<i64>,
    pub created_at: i64,
}

pub struct CredentialRepository<'a> {
    conn: &'a Connection,
}

impl<'a> CredentialRepository<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    /// Store or replace the owner's Argon2id password hash.
    pub fn set_owner_password(&self, secret_hash: &str, now: i64) -> Result<(), StoreError> {
        if secret_hash.trim().is_empty() {
            return Err(StoreError::Invalid("password hash must not be empty".into()));
        }
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM credentials WHERE kind = 'password'", [])?;
        tx.execute(
            "INSERT INTO credentials(id, kind, secret_hash, label, last_used_at, expires_at, revoked_at, created_at)
             VALUES (?1, 'password', ?2, 'owner', NULL, NULL, NULL, ?3)",
            params![OWNER_PASSWORD_ID, secret_hash, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Remove the owner password credential. Returns `true` if one existed.
    pub fn clear_owner_password(&self) -> Result<bool, StoreError> {
        let deleted = self.conn.execute("DELETE FROM credentials WHERE kind = 'password'", [])?;
        Ok(deleted > 0)
    }

    /// Return the active owner password hash, if configured and not revoked.
    pub fn get_owner_password_hash(&self) -> Result<Option<String>, StoreError> {
        self.conn
            .query_row(
                "SELECT secret_hash FROM credentials WHERE kind = 'password' AND revoked_at IS NULL LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(Into::into)
    }

    /// Record the most recent successful authentication timestamp for `id`.
    pub fn touch_last_used(&self, id: &str, now: i64) -> Result<(), StoreError> {
        self.conn.execute("UPDATE credentials SET last_used_at = ?2 WHERE id = ?1", params![id, now])?;
        Ok(())
    }

    /// Insert a newly issued device token credential (`secret_hash` is the SHA-256 hex digest).
    pub fn insert_device(
        &self,
        id: &str,
        secret_hash: &str,
        label: &str,
        expires_at: Option<i64>,
        now: i64,
    ) -> Result<CredentialRecord, StoreError> {
        let label = label.trim();
        if label.is_empty() {
            return Err(StoreError::Invalid("device label must not be empty".into()));
        }
        self.conn.execute(
            "INSERT INTO credentials(id, kind, secret_hash, label, last_used_at, expires_at, revoked_at, created_at)
             VALUES (?1, 'device', ?2, ?3, NULL, ?4, NULL, ?5)",
            params![id, secret_hash, label, expires_at, now],
        )?;
        self.get(id)?.ok_or(StoreError::NotFound("credential"))
    }

    /// Load a single credential row by ID.
    pub fn get(&self, id: &str) -> Result<Option<CredentialRecord>, StoreError> {
        self.conn
            .query_row(
                "SELECT id, kind, secret_hash, label, last_used_at, expires_at, revoked_at, created_at
                 FROM credentials WHERE id = ?1",
                [id],
                row_to_credential,
            )
            .optional()
            .map_err(Into::into)
    }

    /// List all device credentials, newest first.
    pub fn list_devices(&self) -> Result<Vec<CredentialRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, secret_hash, label, last_used_at, expires_at, revoked_at, created_at
             FROM credentials WHERE kind = 'device' ORDER BY created_at DESC, id DESC",
        )?;
        let rows = stmt.query_map([], row_to_credential)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Look up an active (non-revoked, non-expired) device credential by its SHA-256 hex digest.
    pub fn find_active_device_by_hash(
        &self,
        secret_hash: &str,
        now: i64,
    ) -> Result<Option<CredentialRecord>, StoreError> {
        self.conn
            .query_row(
                "SELECT id, kind, secret_hash, label, last_used_at, expires_at, revoked_at, created_at
                 FROM credentials
                 WHERE kind = 'device' AND secret_hash = ?1 AND revoked_at IS NULL
                   AND (expires_at IS NULL OR expires_at > ?2)
                 LIMIT 1",
                params![secret_hash, now],
                row_to_credential,
            )
            .optional()
            .map_err(Into::into)
    }

    /// Revoke a device credential by ID. Returns `true` if a matching device row existed.
    pub fn revoke_device(&self, id: &str, now: i64) -> Result<bool, StoreError> {
        let updated = self.conn.execute(
            "UPDATE credentials SET revoked_at = COALESCE(revoked_at, ?2) WHERE id = ?1 AND kind = 'device'",
            params![id, now],
        )?;
        Ok(updated > 0)
    }
}

fn row_to_credential(row: &rusqlite::Row<'_>) -> rusqlite::Result<CredentialRecord> {
    let kind_str: String = row.get(1)?;
    let kind = CredentialKind::parse(&kind_str)
        .map_err(|err| rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, Box::new(err)))?;
    Ok(CredentialRecord {
        id: row.get(0)?,
        kind,
        secret_hash: row.get(2)?,
        label: row.get(3)?,
        last_used_at: row.get(4)?,
        expires_at: row.get(5)?,
        revoked_at: row.get(6)?,
        created_at: row.get(7)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;

    #[test]
    fn owner_password_can_be_set_replaced_and_cleared() {
        let store = Store::open_in_memory().unwrap();
        let repo = CredentialRepository::new(&store.conn);
        assert!(repo.get_owner_password_hash().unwrap().is_none());

        repo.set_owner_password("$argon2id$v=19$first", 100).unwrap();
        assert_eq!(repo.get_owner_password_hash().unwrap().as_deref(), Some("$argon2id$v=19$first"));

        repo.set_owner_password("$argon2id$v=19$second", 200).unwrap();
        assert_eq!(repo.get_owner_password_hash().unwrap().as_deref(), Some("$argon2id$v=19$second"));

        repo.touch_last_used(OWNER_PASSWORD_ID, 250).unwrap();
        assert_eq!(repo.get(OWNER_PASSWORD_ID).unwrap().unwrap().last_used_at, Some(250));

        assert!(repo.clear_owner_password().unwrap());
        assert!(!repo.clear_owner_password().unwrap());
        assert!(repo.get_owner_password_hash().unwrap().is_none());
    }

    #[test]
    fn device_credentials_support_lookup_expiry_and_revocation() {
        let store = Store::open_in_memory().unwrap();
        let repo = CredentialRepository::new(&store.conn);

        let dev = repo.insert_device("dev-1", "hash-1", "MacBook Pro", Some(500), 100).unwrap();
        assert_eq!(dev.kind, CredentialKind::Device);
        assert_eq!(dev.label.as_deref(), Some("MacBook Pro"));

        assert!(repo.find_active_device_by_hash("hash-1", 400).unwrap().is_some());
        assert!(repo.find_active_device_by_hash("hash-1", 500).unwrap().is_none());

        assert!(repo.revoke_device("dev-1", 300).unwrap());
        assert!(repo.find_active_device_by_hash("hash-1", 200).unwrap().is_none());
        assert_eq!(repo.list_devices().unwrap().len(), 1);
        assert_eq!(repo.list_devices().unwrap()[0].revoked_at, Some(300));
    }
}
