//! Builtin three-layer memory plugin (`builtin.memory`) backed by [`StoreHandle`].
//!
//! Implements [`Plugin`], [`MemoryProvider`], and the `memory.*` tools (`memory.search`,
//! `memory.list`, `memory.remember`, `memory.update`, `memory.forget`). Each tool binds the
//! authenticated session's [`MemoryContext`] so the model can never forge another user's identity.

use crate::handle::StoreHandle;
use crate::layout::DataLayout;
use crate::memory_markdown::{fnv1a_64, memory_markdown_path, sync_private_memory_markdown, write_scope_markdown};
use async_trait::async_trait;
use kith_core::audit::now_ms;
use kith_plugin_api::manifest::{Capability, PLUGIN_API_VERSION, PluginManifest, PluginRuntime};
use kith_plugin_api::memory::{MemoryContext, MemoryProvider};
use kith_plugin_api::{Contributions, Plugin, PluginContext, PluginError};
use kith_protocol::ids::PluginId;
use kith_protocol::memory::{MemoryItem, MemoryScope, MemorySource};
use kith_protocol::permission::Risk;
use kith_protocol::plugins;
use kith_tools::{ActionAssessment, Tool, ToolContext, ToolError, ToolOutput, ToolSpec};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static MEMORY_ID_SEQ: AtomicU64 = AtomicU64::new(0);

/// SQLite + FTS5 + Markdown-mirrored [`MemoryProvider`].
#[derive(Clone)]
pub struct StoreMemoryProvider {
    store: StoreHandle,
    layout: Option<DataLayout>,
    mirrored_hashes: Arc<Mutex<HashMap<PathBuf, u64>>>,
}

impl StoreMemoryProvider {
    pub fn new(store: StoreHandle) -> Self {
        Self { store, layout: None, mirrored_hashes: Arc::new(Mutex::new(HashMap::new())) }
    }

    pub fn with_layout(store: StoreHandle, layout: DataLayout) -> Self {
        Self { store, layout: Some(layout), mirrored_hashes: Arc::new(Mutex::new(HashMap::new())) }
    }

    async fn sync_private_files_if_changed(&self, ctx: &MemoryContext) -> Result<(), PluginError> {
        let Some(layout) = self.layout.clone() else {
            return Ok(());
        };
        let store = self.store.clone();
        let ws = ctx.workspace.clone();
        let uid = ctx.user.clone();
        let pid = ctx.profile.clone();
        let hashes = Arc::clone(&self.mirrored_hashes);

        store
            .call(move |s| {
                let principal = s.principal(&ws, &uid, &pid)?;
                let now = now_ms();
                for scope in [MemoryScope::Profile, MemoryScope::User] {
                    let path = memory_markdown_path(&layout, &principal, scope)?;
                    let Ok(bytes) = std::fs::read(&path) else {
                        continue;
                    };
                    let disk_hash = fnv1a_64(&bytes);
                    let cached = hashes.lock().ok().and_then(|g| g.get(&path).copied());
                    if cached == Some(disk_hash) {
                        continue;
                    }
                    let (_, updated_hash) = sync_private_memory_markdown(s, &layout, &principal, scope, now)?;
                    if let Some(h) = updated_hash
                        && let Ok(mut g) = hashes.lock()
                    {
                        g.insert(path, h);
                    }
                }
                Ok(())
            })
            .await
            .map_err(|e| PluginError::Other(e.to_string()))
    }

    async fn mirror_scope(&self, ctx: &MemoryContext, scope: MemoryScope) {
        let Some(layout) = self.layout.clone() else {
            return;
        };
        let ws = ctx.workspace.clone();
        let uid = ctx.user.clone();
        let pid = ctx.profile.clone();
        let hashes = Arc::clone(&self.mirrored_hashes);
        let _ = self
            .store
            .call(move |s| {
                let principal = s.principal(&ws, &uid, &pid)?;
                let (path, hash) = write_scope_markdown(s, &layout, &principal, scope)?;
                if let Ok(mut g) = hashes.lock() {
                    g.insert(path, hash);
                }
                Ok(())
            })
            .await;
    }
}

#[async_trait]
impl MemoryProvider for StoreMemoryProvider {
    async fn recall(
        &self,
        ctx: &MemoryContext,
        query: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryItem>, PluginError> {
        self.sync_private_files_if_changed(ctx).await?;
        let ws = ctx.workspace.clone();
        let uid = ctx.user.clone();
        let pid = ctx.profile.clone();
        let query = query.map(str::trim).filter(|q| !q.is_empty()).map(str::to_owned);
        let records = self
            .store
            .call(move |s| {
                let principal = s.principal(&ws, &uid, &pid)?;
                match query {
                    Some(q) => s.search_memories(&principal, &q, Some(limit)),
                    None => s.list_memories(&principal, None, false, limit),
                }
            })
            .await
            .map_err(|e| PluginError::Other(e.to_string()))?;
        Ok(records.iter().map(MemoryItem::from).collect())
    }

    async fn remember(
        &self,
        ctx: &MemoryContext,
        scope: MemoryScope,
        content: String,
        tags: Vec<String>,
    ) -> Result<MemoryItem, PluginError> {
        let trimmed = content.trim().to_owned();
        if trimmed.is_empty() {
            return Err(PluginError::Other("memory content must not be empty".into()));
        }
        let ws = ctx.workspace.clone();
        let uid = ctx.user.clone();
        let pid = ctx.profile.clone();
        let now = now_ms();
        let seq = MEMORY_ID_SEQ.fetch_add(1, Ordering::Relaxed);
        let id = format!("mem-{now}-{seq}");

        let rec = self
            .store
            .call(move |s| {
                let principal = s.principal(&ws, &uid, &pid)?;
                s.add_memory(&principal, &id, scope, &trimmed, &tags, MemorySource::Agent, None, None, None, now)
            })
            .await
            .map_err(|e| PluginError::Other(e.to_string()))?;
        self.mirror_scope(ctx, scope).await;
        Ok(MemoryItem::from(&rec))
    }

    async fn update(
        &self,
        ctx: &MemoryContext,
        id: &str,
        content: String,
        tags: Option<Vec<String>>,
    ) -> Result<MemoryItem, PluginError> {
        let trimmed = content.trim().to_owned();
        if trimmed.is_empty() {
            return Err(PluginError::Other("memory content must not be empty".into()));
        }
        let ws = ctx.workspace.clone();
        let uid = ctx.user.clone();
        let pid = ctx.profile.clone();
        let id = id.to_owned();
        let now = now_ms();

        let rec = self
            .store
            .call(move |s| {
                let principal = s.principal(&ws, &uid, &pid)?;
                s.update_memory(&principal, &id, &trimmed, tags.as_deref(), now)
            })
            .await
            .map_err(|e| PluginError::Other(e.to_string()))?;
        self.mirror_scope(ctx, rec.scope).await;
        Ok(MemoryItem::from(&rec))
    }

    async fn forget(&self, ctx: &MemoryContext, id: &str) -> Result<(), PluginError> {
        let ws = ctx.workspace.clone();
        let uid = ctx.user.clone();
        let pid = ctx.profile.clone();
        let id = id.to_owned();
        let now = now_ms();

        let rec = self
            .store
            .call(move |s| {
                let principal = s.principal(&ws, &uid, &pid)?;
                s.archive_memory(&principal, &id, now)
            })
            .await
            .map_err(|e| PluginError::Other(e.to_string()))?;
        self.mirror_scope(ctx, rec.scope).await;
        Ok(())
    }

    async fn list(
        &self,
        ctx: &MemoryContext,
        scope: Option<MemoryScope>,
        include_pending: bool,
        limit: usize,
    ) -> Result<Vec<MemoryItem>, PluginError> {
        self.sync_private_files_if_changed(ctx).await?;
        let ws = ctx.workspace.clone();
        let uid = ctx.user.clone();
        let pid = ctx.profile.clone();
        let records = self
            .store
            .call(move |s| {
                let principal = s.principal(&ws, &uid, &pid)?;
                s.list_memories(&principal, scope, include_pending, limit)
            })
            .await
            .map_err(|e| PluginError::Other(e.to_string()))?;
        Ok(records.iter().map(MemoryItem::from).collect())
    }
}

/// First-party builtin memory plugin (`builtin.memory`).
pub struct BuiltinMemoryPlugin {
    manifest: PluginManifest,
    provider: Arc<StoreMemoryProvider>,
}

impl BuiltinMemoryPlugin {
    pub fn new(store: StoreHandle, layout: Option<DataLayout>) -> Self {
        let provider = match layout {
            Some(l) => Arc::new(StoreMemoryProvider::with_layout(store, l)),
            None => Arc::new(StoreMemoryProvider::new(store)),
        };
        let manifest = PluginManifest {
            id: PluginId::new(plugins::MEMORY),
            name: "Memory".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            api_version: PLUGIN_API_VERSION,
            description: "Three-layer memory (Profile / User / Workspace) with FTS5 search and Markdown mirror.".into(),
            runtime: PluginRuntime::Builtin,
            capabilities: vec![Capability::ProvideMemory, Capability::ProvideTools],
        };
        Self { manifest, provider }
    }

    pub fn provider(&self) -> Arc<StoreMemoryProvider> {
        Arc::clone(&self.provider)
    }

    /// Build session-scoped `memory.*` tools bound to the authenticated principal's [`MemoryContext`].
    pub fn tools_for(&self, ctx: MemoryContext) -> Vec<Arc<dyn Tool>> {
        memory_tools(Arc::clone(&self.provider) as Arc<dyn MemoryProvider>, ctx)
    }
}

#[async_trait]
impl Plugin for BuiltinMemoryPlugin {
    fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }

    async fn activate(&self, _ctx: PluginContext) -> Result<Contributions, PluginError> {
        Ok(Contributions {
            tools: Vec::new(),
            hooks: Vec::new(),
            memory: Some(Arc::clone(&self.provider) as Arc<dyn MemoryProvider>),
        })
    }

    async fn deactivate(&self) -> Result<(), PluginError> {
        Ok(())
    }
}

/// Construct the five `memory.*` tools bound to one session's authenticated [`MemoryContext`].
pub fn memory_tools(provider: Arc<dyn MemoryProvider>, ctx: MemoryContext) -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(MemorySearchTool { provider: Arc::clone(&provider), ctx: ctx.clone() }),
        Arc::new(MemoryListTool { provider: Arc::clone(&provider), ctx: ctx.clone() }),
        Arc::new(MemoryRememberTool { provider: Arc::clone(&provider), ctx: ctx.clone() }),
        Arc::new(MemoryUpdateTool { provider: Arc::clone(&provider), ctx: ctx.clone() }),
        Arc::new(MemoryForgetTool { provider, ctx }),
    ]
}

fn parse_scope(raw: Option<&str>) -> Result<MemoryScope, ToolError> {
    match raw.unwrap_or("profile") {
        "profile" => Ok(MemoryScope::Profile),
        "user" => Ok(MemoryScope::User),
        "workspace" => Ok(MemoryScope::Workspace),
        other => Err(ToolError::InvalidInput(format!("invalid scope `{other}`; expected profile, user, or workspace"))),
    }
}

fn parse_tags(input: &Value) -> Vec<String> {
    input
        .get("tags")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter().filter_map(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
        })
        .unwrap_or_default()
}

fn format_items(items: &[MemoryItem]) -> String {
    if items.is_empty() {
        return "(no matching memories)".into();
    }
    items
        .iter()
        .map(|item| {
            let scope = match item.scope {
                MemoryScope::Profile => "profile",
                MemoryScope::User => "user",
                MemoryScope::Workspace => "workspace",
            };
            let tags = if item.tags.is_empty() { String::new() } else { format!(" [{}]", item.tags.join(", ")) };
            let status = if item.status == kith_protocol::memory::MemoryStatus::PendingReview {
                " (pending_review)"
            } else {
                ""
            };
            format!("- [{}]{status} ({}) {}{tags}", item.id, scope, item.content)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

struct MemorySearchTool {
    provider: Arc<dyn MemoryProvider>,
    ctx: MemoryContext,
}

#[async_trait]
impl Tool for MemorySearchTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "memory.search".into(),
            description:
                "Search active memories across Profile, User, and Workspace layers (Profile > User > Workspace).".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 50 }
                },
                "required": ["query"]
            }),
            read_only: true,
        }
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let query = input
            .get("query")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::InvalidInput("missing string field `query`".into()))?;
        Ok(ActionAssessment {
            action: "memory.read".into(),
            resource: query.to_owned(),
            risk: Risk::ReadOnly,
            summary: format!("Search memories for `{query}`"),
        })
    }

    async fn call(&self, input: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let query = input
            .get("query")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::InvalidInput("missing string field `query`".into()))?;
        let limit = input.get("limit").and_then(Value::as_u64).map(|n| (n as usize).clamp(1, 50)).unwrap_or(10);
        match self.provider.recall(&self.ctx, Some(query), limit).await {
            Ok(items) => Ok(ToolOutput::ok(format_items(&items))),
            Err(e) => Ok(ToolOutput::err(e.to_string())),
        }
    }
}

struct MemoryListTool {
    provider: Arc<dyn MemoryProvider>,
    ctx: MemoryContext,
}

#[async_trait]
impl Tool for MemoryListTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "memory.list".into(),
            description: "List memories visible to this session, optionally filtered by scope.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "scope": { "type": "string", "enum": ["profile", "user", "workspace"] },
                    "include_pending": { "type": "boolean" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100 }
                }
            }),
            read_only: true,
        }
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let scope = input.get("scope").and_then(Value::as_str).unwrap_or("all");
        Ok(ActionAssessment {
            action: "memory.read".into(),
            resource: scope.to_owned(),
            risk: Risk::ReadOnly,
            summary: format!("List memories ({scope})"),
        })
    }

    async fn call(&self, input: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let scope = match input.get("scope").and_then(Value::as_str) {
            Some(raw) => Some(parse_scope(Some(raw))?),
            None => None,
        };
        let include_pending = input.get("include_pending").and_then(Value::as_bool).unwrap_or(false);
        let limit = input.get("limit").and_then(Value::as_u64).map(|n| (n as usize).clamp(1, 100)).unwrap_or(20);
        match self.provider.list(&self.ctx, scope, include_pending, limit).await {
            Ok(items) => Ok(ToolOutput::ok(format_items(&items))),
            Err(e) => Ok(ToolOutput::err(e.to_string())),
        }
    }
}

struct MemoryRememberTool {
    provider: Arc<dyn MemoryProvider>,
    ctx: MemoryContext,
}

#[async_trait]
impl Tool for MemoryRememberTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "memory.remember".into(),
            description: "Save a durable memory. Writes default to pending_review (or active if the profile enables auto_adopt); workspace memories always require confirmation.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "content": { "type": "string" },
                    "scope": { "type": "string", "enum": ["profile", "user", "workspace"] },
                    "tags": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["content"]
            }),
            read_only: false,
        }
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let scope = parse_scope(input.get("scope").and_then(Value::as_str))?;
        let risk = match scope {
            MemoryScope::Workspace => Risk::Exec,
            MemoryScope::User | MemoryScope::Profile => Risk::LocalWrite,
        };
        let scope_name = match scope {
            MemoryScope::Profile => "profile",
            MemoryScope::User => "user",
            MemoryScope::Workspace => "workspace",
        };
        Ok(ActionAssessment {
            action: "memory.write".into(),
            resource: scope_name.into(),
            risk,
            summary: format!("Save {scope_name} memory"),
        })
    }

    async fn call(&self, input: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let content = input
            .get("content")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::InvalidInput("missing string field `content`".into()))?
            .to_owned();
        let scope = parse_scope(input.get("scope").and_then(Value::as_str))?;
        let tags = parse_tags(&input);
        match self.provider.remember(&self.ctx, scope, content, tags).await {
            Ok(item) => {
                let status = if item.status == kith_protocol::memory::MemoryStatus::PendingReview {
                    "pending_review"
                } else {
                    "active"
                };
                Ok(ToolOutput::ok(format!("saved memory {} (status: {status})", item.id)))
            }
            Err(e) => Ok(ToolOutput::err(e.to_string())),
        }
    }
}

struct MemoryUpdateTool {
    provider: Arc<dyn MemoryProvider>,
    ctx: MemoryContext,
}

#[async_trait]
impl Tool for MemoryUpdateTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "memory.update".into(),
            description: "Update the content (and optionally tags) of an existing memory.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "content": { "type": "string" },
                    "tags": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["id", "content"]
            }),
            read_only: false,
        }
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let id = input
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::InvalidInput("missing string field `id`".into()))?;
        Ok(ActionAssessment {
            action: "memory.write".into(),
            resource: id.to_owned(),
            risk: Risk::LocalWrite,
            summary: format!("Update memory {id}"),
        })
    }

    async fn call(&self, input: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let id = input
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::InvalidInput("missing string field `id`".into()))?;
        let content = input
            .get("content")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::InvalidInput("missing string field `content`".into()))?
            .to_owned();
        let tags = input.get("tags").is_some().then(|| parse_tags(&input));
        match self.provider.update(&self.ctx, id, content, tags).await {
            Ok(item) => Ok(ToolOutput::ok(format!("updated memory {}", item.id))),
            Err(e) => Ok(ToolOutput::err(e.to_string())),
        }
    }
}

struct MemoryForgetTool {
    provider: Arc<dyn MemoryProvider>,
    ctx: MemoryContext,
}

#[async_trait]
impl Tool for MemoryForgetTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "memory.forget".into(),
            description: "Archive (forget) a memory by id.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" }
                },
                "required": ["id"]
            }),
            read_only: false,
        }
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let id = input
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::InvalidInput("missing string field `id`".into()))?;
        Ok(ActionAssessment {
            action: "memory.write".into(),
            resource: id.to_owned(),
            risk: Risk::LocalWrite,
            summary: format!("Forget memory {id}"),
        })
    }

    async fn call(&self, input: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let id = input
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::InvalidInput("missing string field `id`".into()))?;
        match self.provider.forget(&self.ctx, id).await {
            Ok(()) => Ok(ToolOutput::ok(format!("archived memory {id}"))),
            Err(e) => Ok(ToolOutput::err(e.to_string())),
        }
    }
}
