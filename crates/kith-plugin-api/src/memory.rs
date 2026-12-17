use crate::PluginError;
use async_trait::async_trait;
use kith_protocol::ids::ProjectId;
use kith_protocol::memory::{MemoryItem, MemoryScope};

/// The project and owner preference used for memory operations.
#[derive(Debug, Clone)]
pub struct MemoryContext {
    pub project: Option<ProjectId>,
    pub auto_adopt: bool,
    pub layers: kith_protocol::memory::MemoryLayers,
}

impl MemoryContext {
    /// Both layers on. A session with project switches replaces `layers`.
    pub fn new(project: ProjectId, auto_adopt: bool) -> Self {
        Self { project: Some(project), auto_adopt, layers: kith_protocol::memory::MemoryLayers::default() }
    }
}

#[async_trait]
pub trait MemoryProvider: Send + Sync {
    /// Items to inject into the system prompt at session start (project before global).
    async fn recall(
        &self,
        ctx: &MemoryContext,
        query: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryItem>, PluginError>;

    /// Persist a memory using the owner preference for approval.
    async fn remember(
        &self,
        ctx: &MemoryContext,
        scope: MemoryScope,
        content: String,
        tags: Vec<String>,
    ) -> Result<MemoryItem, PluginError>;

    async fn forget(&self, ctx: &MemoryContext, id: &str) -> Result<(), PluginError>;

    /// Edit an existing memory's content and optionally replace its tags.
    async fn update(
        &self,
        _ctx: &MemoryContext,
        _id: &str,
        _content: String,
        _tags: Option<Vec<String>>,
    ) -> Result<MemoryItem, PluginError> {
        Err(PluginError::Other("memory update not supported by this provider".into()))
    }

    /// List memories visible to `ctx`, optionally filtered to one scope and optionally including pending items.
    async fn list(
        &self,
        ctx: &MemoryContext,
        _scope: Option<MemoryScope>,
        _include_pending: bool,
        limit: usize,
    ) -> Result<Vec<MemoryItem>, PluginError> {
        self.recall(ctx, None, limit).await
    }
}
