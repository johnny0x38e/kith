//! Tool-call audit hook. The agent loop reports every tool call (allowed *and* denied) to a
//! [`ToolAudit`] sink together with the identity of the session (`SessionState::identity`); hestd
//! implements it on top of `hestor_store::Store::{begin,finish}_tool_call` (docs/data-model.md §7).

use hestor_protocol::audit::{ToolCallRecord, ToolCallStatus};
use std::sync::Mutex;

pub trait ToolAudit: Send + Sync {
    /// Called once per call, after the permission decision and before the tool runs.
    fn begin(&self, record: ToolCallRecord);
    /// Called exactly once with the final status.
    fn finish(&self, id: &str, status: ToolCallStatus, output_summary: String);
}

/// Collects records in memory (tests, offline demos).
#[derive(Default)]
pub struct MemoryAudit(pub Mutex<Vec<ToolCallRecord>>);

impl ToolAudit for MemoryAudit {
    fn begin(&self, record: ToolCallRecord) {
        if let Ok(mut v) = self.0.lock() {
            v.push(record);
        }
    }

    fn finish(&self, id: &str, status: ToolCallStatus, output_summary: String) {
        if let Ok(mut v) = self.0.lock()
            && let Some(r) = v.iter_mut().find(|r| r.id == id && !r.status.is_final())
        {
            r.status = status;
            r.output_summary = Some(output_summary);
            r.finished_at = Some(now_ms());
        }
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}
