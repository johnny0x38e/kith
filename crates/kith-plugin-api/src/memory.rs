use crate::PluginError;
use async_trait::async_trait;
use kith_protocol::ids::{ProfileId, UserId, WorkspaceId};
use kith_protocol::memory::{MemoryItem, MemoryScope};

/// Identifies whose memory is being read/written. The host fills it from the authenticated principal;
/// plugins never choose it.
#[derive(Debug, Clone)]
pub struct MemoryContext {
    pub workspace: WorkspaceId,
    pub user: UserId,
    pub profile: ProfileId,
}

#[async_trait]
pub trait MemoryProvider: Send + Sync {
    /// Items to inject into the system prompt at session start (already merged Profile > User > Workspace).
    async fn recall(
        &self,
        ctx: &MemoryContext,
        query: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryItem>, PluginError>;

    /// Persist a memory. Workspace-scope writes may be queued for approval by policy.
    async fn remember(
        &self,
        ctx: &MemoryContext,
        scope: MemoryScope,
        content: String,
        tags: Vec<String>,
    ) -> Result<MemoryItem, PluginError>;

    async fn forget(&self, ctx: &MemoryContext, id: &str) -> Result<(), PluginError>;
}
