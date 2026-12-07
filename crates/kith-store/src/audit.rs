//! SQLite-backed [`ToolAudit`] implementation over [`StoreHandle`].
//!
//! Writes every allowed and denied tool call to the append-only `tool_calls` table on the
//! dedicated store worker thread, preserving FIFO ordering between `begin` and `finish`.

use crate::StoreHandle;
use kith_core::audit::{ToolAudit, now_ms};
use kith_protocol::audit::{ToolCallRecord, ToolCallStatus};
use kith_protocol::model::Principal;

/// Persists tool-call audit records for one authenticated [`Principal`] via [`StoreHandle`].
#[derive(Clone)]
pub struct StoreToolAudit {
    store: StoreHandle,
    principal: Principal,
}

impl StoreToolAudit {
    pub fn new(store: StoreHandle, principal: Principal) -> Self {
        Self { store, principal }
    }
}

impl ToolAudit for StoreToolAudit {
    fn begin(&self, record: ToolCallRecord) {
        let principal = self.principal.clone();
        if !self.store.send(move |store| {
            if let Err(err) = store.begin_tool_call(&principal, &record) {
                tracing::warn!(id = %record.id, %err, "failed to record tool_call begin");
            }
        }) {
            tracing::warn!("store worker closed before recording tool_call begin");
        }
    }

    fn finish(&self, id: &str, status: ToolCallStatus, output_summary: String) {
        let principal = self.principal.clone();
        let id = id.to_string();
        let now = now_ms();
        if !self.store.send(move |store| {
            if let Err(err) = store.finish_tool_call(&principal, &id, status, &output_summary, now) {
                tracing::warn!(%id, %err, "failed to record tool_call finish");
            }
        }) {
            tracing::warn!("store worker closed before recording tool_call finish");
        }
    }
}
