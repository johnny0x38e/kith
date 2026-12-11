//! Plugin toggle persistence (K-158): global three-state overrides and per-project overrides.
//!
//! `plugins.enabled` is nullable: `NULL` means "follow the work-mode default". Project rows exist
//! only while an override is set; removing the override deletes the row.

use crate::StoreError;
use kith_protocol::ids::{PluginId, ProjectId};
use rusqlite::{Connection, params};
use std::collections::BTreeMap;

pub struct PluginPrefsRepository<'a> {
    conn: &'a Connection,
}

impl<'a> PluginPrefsRepository<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    /// Insert or refresh the registry row for a discovered plugin, keeping its toggle.
    pub fn register(&self, id: &PluginId, version: &str, manifest_json: &str, now: i64) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO plugins (id, version, manifest_json, enabled, installed_at) VALUES (?1, ?2, ?3, NULL, ?4) \
             ON CONFLICT(id) DO UPDATE SET version = excluded.version, manifest_json = excluded.manifest_json",
            params![id.as_str(), version, manifest_json, now],
        )?;
        Ok(())
    }

    fn ensure_row(&self, id: &PluginId, now: i64) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT OR IGNORE INTO plugins (id, version, manifest_json, enabled, installed_at) VALUES (?1, '', '{}', NULL, ?2)",
            params![id.as_str(), now],
        )?;
        Ok(())
    }

    /// Plugins with an explicit global override.
    pub fn global_overrides(&self) -> Result<BTreeMap<PluginId, bool>, StoreError> {
        let mut stmt = self.conn.prepare("SELECT id, enabled FROM plugins WHERE enabled IS NOT NULL")?;
        let rows = stmt
            .query_map([], |row| Ok((PluginId::new(row.get::<_, String>(0)?), row.get::<_, i64>(1)? != 0)))?
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        Ok(rows)
    }

    /// Set (`Some`) or clear (`None`) the global override.
    pub fn set_global(&self, id: &PluginId, enabled: Option<bool>, now: i64) -> Result<(), StoreError> {
        self.ensure_row(id, now)?;
        self.conn.execute("UPDATE plugins SET enabled = ?1 WHERE id = ?2", params![enabled, id.as_str()])?;
        Ok(())
    }

    /// Overrides recorded for one project.
    pub fn project_overrides(&self, project: &ProjectId) -> Result<BTreeMap<PluginId, bool>, StoreError> {
        let mut stmt =
            self.conn.prepare("SELECT plugin_id, enabled FROM project_plugin_overrides WHERE project_id = ?1")?;
        let rows = stmt
            .query_map([project.as_str()], |row| {
                Ok((PluginId::new(row.get::<_, String>(0)?), row.get::<_, i64>(1)? != 0))
            })?
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        Ok(rows)
    }

    /// Set (`Some`) or clear (`None`) a project override. The project must exist.
    pub fn set_project_override(
        &self,
        project: &ProjectId,
        id: &PluginId,
        enabled: Option<bool>,
        now: i64,
    ) -> Result<(), StoreError> {
        match enabled {
            Some(value) => {
                self.ensure_row(id, now)?;
                self.conn.execute(
                    "INSERT INTO project_plugin_overrides (project_id, plugin_id, enabled) VALUES (?1, ?2, ?3) \
                     ON CONFLICT(project_id, plugin_id) DO UPDATE SET enabled = excluded.enabled",
                    params![project.as_str(), id.as_str(), value],
                )?;
            }
            None => {
                self.conn.execute(
                    "DELETE FROM project_plugin_overrides WHERE project_id = ?1 AND plugin_id = ?2",
                    params![project.as_str(), id.as_str()],
                )?;
            }
        }
        Ok(())
    }
}
