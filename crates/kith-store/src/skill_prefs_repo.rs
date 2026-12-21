use crate::StoreError;
use kith_protocol::ids::ProjectId;
use rusqlite::{Connection, params};
use std::collections::BTreeMap;

pub struct SkillPrefsRepository<'a> {
    conn: &'a Connection,
}

impl<'a> SkillPrefsRepository<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn global_overrides(&self) -> Result<BTreeMap<String, bool>, StoreError> {
        let mut stmt = self.conn.prepare("SELECT name, enabled FROM skill_overrides WHERE project_id IS NULL")?;
        let rows = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? != 0)))?;
        Ok(rows.collect::<Result<BTreeMap<_, _>, _>>()?)
    }

    pub fn project_overrides(&self, project: &ProjectId) -> Result<BTreeMap<String, bool>, StoreError> {
        let mut stmt = self.conn.prepare("SELECT name, enabled FROM skill_overrides WHERE project_id = ?1")?;
        let rows =
            stmt.query_map([project.as_str()], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? != 0)))?;
        Ok(rows.collect::<Result<BTreeMap<_, _>, _>>()?)
    }

    pub fn set_global(&self, name: &str, enabled: Option<bool>) -> Result<(), StoreError> {
        match enabled {
            Some(enabled) => {
                self.conn.execute("DELETE FROM skill_overrides WHERE project_id IS NULL AND name = ?1", [name])?;
                self.conn.execute(
                    "INSERT INTO skill_overrides (project_id, name, enabled) VALUES (NULL, ?1, ?2)",
                    params![name, enabled],
                )?;
            }
            None => {
                self.conn.execute("DELETE FROM skill_overrides WHERE project_id IS NULL AND name = ?1", [name])?;
            }
        }
        Ok(())
    }

    pub fn set_project(&self, project: &ProjectId, name: &str, enabled: Option<bool>) -> Result<(), StoreError> {
        match enabled {
            Some(enabled) => {
                self.conn.execute(
                    "INSERT INTO skill_overrides (project_id, name, enabled) VALUES (?1, ?2, ?3) \
                     ON CONFLICT(project_id, name) DO UPDATE SET enabled = excluded.enabled",
                    params![project.as_str(), name, enabled],
                )?;
            }
            None => {
                self.conn.execute(
                    "DELETE FROM skill_overrides WHERE project_id = ?1 AND name = ?2",
                    params![project.as_str(), name],
                )?;
            }
        }
        Ok(())
    }
}
