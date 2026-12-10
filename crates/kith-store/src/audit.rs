//! SQLite-backed [`ToolAudit`] implementation over [`StoreHandle`].
//!
//! Writes every allowed and denied tool call to the append-only `tool_calls` table on the
//! dedicated store worker thread, preserving FIFO ordering between `begin` and `finish`.

use crate::{StoreHandle, owner_audit_repo::OwnerAuditRepository};
use kith_core::audit::{ToolAudit, now_ms};
use kith_protocol::audit::{ToolCallRecord, ToolCallStatus};

/// Persists tool-call audit records via [`StoreHandle`].
#[derive(Clone)]
pub struct StoreToolAudit {
    store: StoreHandle,
}

impl StoreToolAudit {
    pub fn new(store: StoreHandle) -> Self {
        Self { store }
    }
}

impl ToolAudit for StoreToolAudit {
    fn begin(&self, record: ToolCallRecord) {
        if !self.store.send(move |store| {
            if let Err(err) = OwnerAuditRepository::new(&store.conn).begin(&record) {
                tracing::warn!(id = %record.id, %err, "failed to record tool_call begin");
            }
        }) {
            tracing::warn!("store worker closed before recording tool_call begin");
        }
    }

    fn finish(&self, id: &str, status: ToolCallStatus, output_summary: String) {
        let id = id.to_string();
        let now = now_ms();
        if !self.store.send(move |store| {
            if let Err(err) = OwnerAuditRepository::new(&store.conn).finish(&id, status, &output_summary, now) {
                tracing::warn!(%id, %err, "failed to record tool_call finish");
            }
        }) {
            tracing::warn!("store worker closed before recording tool_call finish");
        }
    }
}
