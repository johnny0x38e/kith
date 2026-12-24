//! Builtin global and project memory plugin (`builtin.memory`) backed by [`StoreHandle`].
//!
//! Implements [`Plugin`], [`MemoryProvider`], and the `memory.*` tools (`memory.search`,
//! `memory.list`, `memory.remember`, `memory.update`, `memory.forget`). Each tool binds the
//! session's [`MemoryContext`] to determine the project and owner preferences.

use crate::handle::StoreHandle;
use crate::layout::DataLayout;
use crate::memory_markdown::fnv1a_64;
use crate::memory_mirror;
use crate::memory_repo::MemoryRepository;
use async_trait::async_trait;
use kith_core::audit::now_ms;
use kith_core::compaction::{MAX_PRECOMPACT_CANDIDATES, MemoryExtractor};
use kith_plugin_api::hooks::{Hook, HookDecision, HookEvent};
use kith_plugin_api::manifest::{Capability, PLUGIN_API_VERSION, PluginManifest, PluginRuntime};
use kith_plugin_api::memory::{MemoryContext, MemoryProvider};
use kith_plugin_api::{Contributions, Plugin, PluginContext, PluginError};
use kith_protocol::ids::{PluginId, SessionId};
use kith_protocol::memory::{
    MemoryChange, MemoryChangeOp, MemoryItem, MemoryProposal, MemoryProposalReason, MemoryRecord, MemoryScope,
    MemorySource, MemoryStatus, MemoryWriteMode,
};
use kith_protocol::permission::Risk;
use kith_protocol::plugins;
use kith_tools::{ActionAssessment, Tool, ToolContext, ToolError, ToolOutput, ToolSpec};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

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

    async fn sync_files_if_changed(&self, ctx: &MemoryContext) -> Result<(), PluginError> {
        let Some(layout) = self.layout.clone() else {
            return Ok(());
        };
        let project = ctx.project.clone();
        let hashes = Arc::clone(&self.mirrored_hashes);
        self.store
            .call(move |store| {
                for scope in [MemoryScope::Global, MemoryScope::Project] {
                    if scope == MemoryScope::Project && project.is_none() {
                        continue;
                    }
                    let path = memory_mirror::path(&layout, project.as_ref(), scope)?;
                    let bytes = match std::fs::read(&path) {
                        Ok(bytes) => bytes,
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                        Err(err) => return Err(err.into()),
                    };
                    let hash = fnv1a_64(&bytes);
                    if hashes.lock().ok().and_then(|guard| guard.get(&path).copied()) == Some(hash) {
                        continue;
                    }
                    if let Some(updated) = memory_mirror::sync(store, &layout, project.as_ref(), scope, now_ms())?
                        && let Ok(mut guard) = hashes.lock()
                    {
                        guard.insert(path, updated);
                    }
                }
                Ok(())
            })
            .await
            .map_err(|err| PluginError::Other(err.to_string()))
    }

    async fn mirror_scope(&self, ctx: &MemoryContext, scope: MemoryScope) -> Result<(), PluginError> {
        let Some(layout) = self.layout.clone() else {
            return Ok(());
        };
        let project = ctx.project.clone();
        let hashes = Arc::clone(&self.mirrored_hashes);
        self.store
            .call(move |store| {
                let (path, hash) = memory_mirror::write(store, &layout, project.as_ref(), scope)?;
                if let Ok(mut guard) = hashes.lock() {
                    guard.insert(path, hash);
                }
                Ok(())
            })
            .await
            .map_err(|err| PluginError::Other(err.to_string()))
    }

    pub async fn remember_with_provenance(
        &self,
        ctx: &MemoryContext,
        scope: MemoryScope,
        content: String,
        tags: Vec<String>,
        session: Option<&SessionId>,
        note: Option<&str>,
    ) -> Result<MemoryItem, PluginError> {
        let content = content.trim().to_owned();
        if content.is_empty() {
            return Err(PluginError::Other("memory content must not be empty".into()));
        }
        ensure_layer(ctx, scope)?;
        self.sync_files_if_changed(ctx).await?;
        let now = now_ms();
        let record = MemoryRecord {
            id: format!("mem-{now}-{}", MEMORY_ID_SEQ.fetch_add(1, Ordering::Relaxed)),
            scope,
            project_id: ctx.project.clone().filter(|_| scope == MemoryScope::Project),
            content,
            tags,
            source: MemorySource::Agent,
            status: MemoryStatus::Active,
            source_session_id: session.cloned(),
            source_entry_id: None,
            source_note: note.map(str::to_owned),
            created_at: now,
            updated_at: now,
        };
        let to_insert = record.clone();
        self.store
            .call(move |store| MemoryRepository::new(&store.conn).insert(&to_insert))
            .await
            .map_err(|err| PluginError::Other(err.to_string()))?;
        self.mirror_scope(ctx, scope).await?;
        Ok(MemoryItem::from(&record))
    }
}

fn visible_record(
    store: &crate::Store,
    project: Option<&kith_protocol::ids::ProjectId>,
    id: &str,
) -> Result<MemoryRecord, crate::StoreError> {
    let record = MemoryRepository::new(&store.conn).get(id)?.ok_or(crate::StoreError::NotFound("memory"))?;
    if record.scope == MemoryScope::Project && record.project_id.as_ref() != project {
        return Err(crate::StoreError::NotFound("memory"));
    }
    Ok(record)
}

#[async_trait]
impl MemoryProvider for StoreMemoryProvider {
    async fn recall(
        &self,
        ctx: &MemoryContext,
        query: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryItem>, PluginError> {
        self.sync_files_if_changed(ctx).await?;
        let project = ctx.project.clone();
        let query = query.map(str::trim).filter(|q| !q.is_empty()).map(str::to_owned);
        let records = self
            .store
            .call(move |store| {
                let repo = MemoryRepository::new(&store.conn);
                match query {
                    Some(query) => repo.search(project.as_ref(), &query, limit),
                    None => repo.list_visible(project.as_ref(), None, limit),
                }
            })
            .await
            .map_err(|err| PluginError::Other(err.to_string()))?;
        Ok(visible_to_layers(records, ctx.layers).iter().map(MemoryItem::from).collect())
    }

    async fn remember(
        &self,
        ctx: &MemoryContext,
        scope: MemoryScope,
        content: String,
        tags: Vec<String>,
    ) -> Result<MemoryItem, PluginError> {
        self.remember_with_provenance(ctx, scope, content, tags, None, None).await
    }

    async fn update(
        &self,
        ctx: &MemoryContext,
        id: &str,
        content: String,
        tags: Option<Vec<String>>,
    ) -> Result<MemoryItem, PluginError> {
        let content = content.trim().to_owned();
        if content.is_empty() {
            return Err(PluginError::Other("memory content must not be empty".into()));
        }
        self.sync_files_if_changed(ctx).await?;
        let project = ctx.project.clone();
        let id = id.to_owned();
        let layers = ctx.layers;
        let record = self
            .store
            .call(move |store| {
                let old = visible_record(store, project.as_ref(), &id)?;
                if !layers.allows(old.scope) {
                    return Err(crate::StoreError::Invalid("memory layer is off".into()));
                }
                let repo = MemoryRepository::new(&store.conn);
                repo.update(&id, &content, tags.as_deref().unwrap_or(&old.tags), now_ms())?;
                repo.get(&id)?.ok_or(crate::StoreError::NotFound("memory"))
            })
            .await
            .map_err(|err| PluginError::Other(err.to_string()))?;
        self.mirror_scope(ctx, record.scope).await?;
        Ok(MemoryItem::from(&record))
    }

    async fn forget(&self, ctx: &MemoryContext, id: &str) -> Result<(), PluginError> {
        self.sync_files_if_changed(ctx).await?;
        let project = ctx.project.clone();
        let id = id.to_owned();
        let layers = ctx.layers;
        let scope = self
            .store
            .call(move |store| {
                let old = visible_record(store, project.as_ref(), &id)?;
                if !layers.allows(old.scope) {
                    return Err(crate::StoreError::Invalid("memory layer is off".into()));
                }
                MemoryRepository::new(&store.conn).archive(&id, now_ms())?;
                Ok(old.scope)
            })
            .await
            .map_err(|err| PluginError::Other(err.to_string()))?;
        self.mirror_scope(ctx, scope).await
    }

    async fn list(
        &self,
        ctx: &MemoryContext,
        scope: Option<MemoryScope>,
        limit: usize,
    ) -> Result<Vec<MemoryItem>, PluginError> {
        self.sync_files_if_changed(ctx).await?;
        let project = ctx.project.clone();
        let records = self
            .store
            .call(move |store| MemoryRepository::new(&store.conn).list_visible(project.as_ref(), scope, limit))
            .await
            .map_err(|err| PluginError::Other(err.to_string()))?;
        Ok(visible_to_layers(records, ctx.layers).iter().map(MemoryItem::from).collect())
    }
}

fn ensure_layer(ctx: &MemoryContext, scope: MemoryScope) -> Result<(), PluginError> {
    if ctx.layers.allows(scope) && (scope == MemoryScope::Global || ctx.project.is_some()) {
        Ok(())
    } else {
        Err(PluginError::Other("memory layer is off".into()))
    }
}

fn visible_to_layers(records: Vec<MemoryRecord>, layers: kith_protocol::memory::MemoryLayers) -> Vec<MemoryRecord> {
    records.into_iter().filter(|record| layers.allows(record.scope)).collect()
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
            description: "Global and project memory with FTS5 search and Markdown mirrors.".into(),
            runtime: PluginRuntime::Builtin,
            capabilities: vec![Capability::ProvideMemory, Capability::ProvideTools, Capability::Hooks],
            load: kith_plugin_api::manifest::PluginLoad::Eager,
            prompt: String::new(),
        };
        Self { manifest, provider }
    }

    pub fn provider(&self) -> Arc<StoreMemoryProvider> {
        Arc::clone(&self.provider)
    }

    /// Build session-scoped `memory.*` tools bound to the session's [`MemoryContext`].
    pub fn tools_for(&self, ctx: MemoryContext) -> Vec<Arc<dyn Tool>> {
        memory_tools(Arc::clone(&self.provider) as Arc<dyn MemoryProvider>, ctx, None)
    }

    /// Build session-scoped `memory.*` tools that follow the owner's write mode.
    pub fn tools_for_session(&self, ctx: MemoryContext, control: MemoryWriteControl) -> Vec<Arc<dyn Tool>> {
        memory_tools(Arc::clone(&self.provider) as Arc<dyn MemoryProvider>, ctx, Some(control))
    }

    /// Build a session-scoped `PreCompact` hook bound to the authenticated principal's
    /// [`MemoryContext`] that extracts durable candidate memories before compaction.
    pub fn pre_compact_hook(&self, ctx: MemoryContext, extractor: Arc<dyn MemoryExtractor>) -> Arc<dyn Hook> {
        self.pre_compact_hook_with(ctx, extractor, MemoryWriteControl::auto())
    }

    pub fn pre_compact_hook_with(
        &self,
        ctx: MemoryContext,
        extractor: Arc<dyn MemoryExtractor>,
        control: MemoryWriteControl,
    ) -> Arc<dyn Hook> {
        Arc::new(PreCompactMemoryHook::new(Arc::clone(&self.provider), ctx, extractor, control))
    }
}

/// Asks the owner to accept or decline a memory proposal.
#[async_trait]
pub trait MemoryProposalBroker: Send + Sync {
    async fn confirm(&self, proposal: MemoryProposal, cancel: &CancellationToken) -> Result<bool, String>;
}

/// Write mode and confirmation for one session.
#[derive(Clone)]
pub struct MemoryWriteControl {
    pub session: SessionId,
    mode: Arc<dyn Fn() -> MemoryWriteMode + Send + Sync>,
    broker: Option<Arc<dyn MemoryProposalBroker>>,
}

impl MemoryWriteControl {
    pub fn auto() -> Self {
        Self { session: SessionId::new("memory"), mode: Arc::new(|| MemoryWriteMode::Auto), broker: None }
    }

    pub fn new(
        session: SessionId,
        mode: Arc<dyn Fn() -> MemoryWriteMode + Send + Sync>,
        broker: Arc<dyn MemoryProposalBroker>,
    ) -> Self {
        Self { session, mode, broker: Some(broker) }
    }

    pub fn mode(&self) -> MemoryWriteMode {
        (self.mode)()
    }
}

/// `PreCompact` hook that extracts durable candidate memories from messages about to be compacted
/// and writes them directly as active memories via [`StoreMemoryProvider`].
pub struct PreCompactMemoryHook {
    provider: Arc<StoreMemoryProvider>,
    ctx: MemoryContext,
    extractor: Arc<dyn MemoryExtractor>,
    control: MemoryWriteControl,
}

impl PreCompactMemoryHook {
    pub fn new(
        provider: Arc<StoreMemoryProvider>,
        ctx: MemoryContext,
        extractor: Arc<dyn MemoryExtractor>,
        control: MemoryWriteControl,
    ) -> Self {
        Self { provider, ctx, extractor, control }
    }
}

fn normalize_memory_key(content: &str) -> String {
    content.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

#[async_trait]
impl Hook for PreCompactMemoryHook {
    async fn on_event(&self, event: &HookEvent) -> HookDecision {
        let HookEvent::PreCompact { session, messages } = event else {
            return HookDecision::Continue;
        };
        if messages.is_empty() || self.control.mode() == MemoryWriteMode::Off {
            return HookDecision::Continue;
        }
        let existing = match self.provider.list(&self.ctx, None, 100).await {
            Ok(items) => items,
            Err(err) => {
                tracing::warn!(error = %err, "pre-compact memory list failed");
                Vec::new()
            }
        };
        let candidates = match self.extractor.extract(messages, &existing).await {
            Ok(items) => items,
            Err(err) => {
                tracing::warn!(error = %err, "pre-compact memory extraction failed");
                return HookDecision::Continue;
            }
        };
        let changes = prepare_memory_changes(candidates, &existing);
        let mut control = self.control.clone();
        control.session = session.clone();
        if let Err(err) = settle_memory_changes(
            &self.provider,
            &self.ctx,
            &control,
            MemoryProposalReason::Compact,
            changes,
            Some("pre_compact"),
            &CancellationToken::new(),
        )
        .await
        {
            tracing::warn!(error = %err, "pre-compact memory changes failed");
        }
        HookDecision::Continue
    }
}

pub fn prepare_memory_changes(candidates: Vec<MemoryChange>, existing: &[MemoryItem]) -> Vec<MemoryChange> {
    let mut seen: HashSet<String> = existing.iter().map(|m| normalize_memory_key(&m.content)).collect();
    let mut out = Vec::new();
    for mut change in candidates.into_iter().take(MAX_PRECOMPACT_CANDIDATES) {
        match change.op {
            MemoryChangeOp::Add => {
                let key = normalize_memory_key(&change.content);
                if key.is_empty() || !seen.insert(key) {
                    continue;
                }
            }
            MemoryChangeOp::Update | MemoryChangeOp::Delete => {
                let Some(id) = change.id.as_deref() else { continue };
                let Some(item) = existing.iter().find(|item| item.id == id) else { continue };
                change.scope = item.scope;
                change.previous = Some(item.content.clone());
                if change.op == MemoryChangeOp::Update {
                    let key = normalize_memory_key(&change.content);
                    if key.is_empty() || key == normalize_memory_key(&item.content) {
                        continue;
                    }
                }
            }
        }
        out.push(change);
    }
    out
}

pub async fn settle_memory_changes(
    provider: &StoreMemoryProvider,
    ctx: &MemoryContext,
    control: &MemoryWriteControl,
    reason: MemoryProposalReason,
    changes: Vec<MemoryChange>,
    note: Option<&str>,
    cancel: &CancellationToken,
) -> Result<bool, String> {
    if changes.is_empty() || control.mode() == MemoryWriteMode::Off {
        return Ok(false);
    }
    if control.mode() == MemoryWriteMode::Ask {
        let Some(broker) = &control.broker else {
            return Err("memory confirmation is unavailable".into());
        };
        let proposal = MemoryProposal {
            id: format!("memprop-{}-{}", now_ms(), MEMORY_ID_SEQ.fetch_add(1, Ordering::Relaxed)),
            session_id: control.session.clone(),
            reason,
            after_entry: None,
            changes: changes.clone(),
        };
        if !broker.confirm(proposal, cancel).await? {
            return Ok(false);
        }
    }
    apply_memory_changes(provider, ctx, &control.session, &changes, note).await?;
    Ok(true)
}

async fn apply_memory_changes(
    provider: &StoreMemoryProvider,
    ctx: &MemoryContext,
    session: &SessionId,
    changes: &[MemoryChange],
    note: Option<&str>,
) -> Result<(), String> {
    for change in changes {
        let result = match change.op {
            MemoryChangeOp::Add => provider
                .remember_with_provenance(
                    ctx,
                    change.scope,
                    change.content.clone(),
                    change.tags.clone(),
                    Some(session),
                    note,
                )
                .await
                .map(|_| ()),
            MemoryChangeOp::Update => {
                let Some(id) = change.id.as_deref() else { continue };
                provider.update(ctx, id, change.content.clone(), Some(change.tags.clone())).await.map(|_| ())
            }
            MemoryChangeOp::Delete => {
                let Some(id) = change.id.as_deref() else { continue };
                provider.forget(ctx, id).await
            }
        };
        if let Err(err) = result {
            tracing::warn!(error = %err, "memory change failed");
        }
    }
    Ok(())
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
            prompt: None,
        })
    }

    async fn deactivate(&self) -> Result<(), PluginError> {
        Ok(())
    }
}

/// Construct the five `memory.*` tools bound to one session's [`MemoryContext`].
pub fn memory_tools(
    provider: Arc<dyn MemoryProvider>,
    ctx: MemoryContext,
    control: Option<MemoryWriteControl>,
) -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(MemorySearchTool { provider: Arc::clone(&provider), ctx: ctx.clone() }),
        Arc::new(MemoryListTool { provider: Arc::clone(&provider), ctx: ctx.clone() }),
        Arc::new(MemoryRememberTool { provider: Arc::clone(&provider), ctx: ctx.clone(), control: control.clone() }),
        Arc::new(MemoryUpdateTool { provider: Arc::clone(&provider), ctx: ctx.clone(), control: control.clone() }),
        Arc::new(MemoryForgetTool { provider, ctx, control }),
    ]
}

async fn confirm_tool_change(
    control: &Option<MemoryWriteControl>,
    provider: &dyn MemoryProvider,
    ctx: &MemoryContext,
    change: MemoryChange,
    cancel: &CancellationToken,
) -> Result<bool, String> {
    let Some(control) = control else {
        return Ok(true);
    };
    match control.mode() {
        MemoryWriteMode::Off => Err("memory writes are turned off".into()),
        MemoryWriteMode::Auto => Ok(true),
        MemoryWriteMode::Ask => {
            let Some(broker) = &control.broker else {
                return Err("memory confirmation is unavailable".into());
            };
            let mut change = change;
            if let Some(id) = change.id.as_deref()
                && let Ok(items) = provider.list(ctx, None, 100).await
                && let Some(item) = items.into_iter().find(|item| item.id == id)
            {
                change.previous = Some(item.content);
                change.scope = item.scope;
            }
            let proposal = MemoryProposal {
                id: format!("memprop-{}-{}", now_ms(), MEMORY_ID_SEQ.fetch_add(1, Ordering::Relaxed)),
                session_id: control.session.clone(),
                reason: MemoryProposalReason::Tool,
                after_entry: None,
                changes: vec![change],
            };
            broker.confirm(proposal, cancel).await
        }
    }
}

fn parse_scope(raw: Option<&str>) -> Result<MemoryScope, ToolError> {
    match raw.unwrap_or("project") {
        "project" => Ok(MemoryScope::Project),
        "global" => Ok(MemoryScope::Global),
        other => Err(ToolError::InvalidInput(format!("invalid scope `{other}`; expected project or global"))),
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
                MemoryScope::Project => "project",
                MemoryScope::Global => "global",
            };
            let tags = if item.tags.is_empty() { String::new() } else { format!(" [{}]", item.tags.join(", ")) };
            format!("- [{}] ({}) {}{tags}", item.id, scope, item.content)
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
            description: "Search active project and global memories, with project memories first.".into(),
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
                    "scope": { "type": "string", "enum": ["project", "global"] },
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
        let limit = input.get("limit").and_then(Value::as_u64).map(|n| (n as usize).clamp(1, 100)).unwrap_or(20);
        match self.provider.list(&self.ctx, scope, limit).await {
            Ok(items) => Ok(ToolOutput::ok(format_items(&items))),
            Err(e) => Ok(ToolOutput::err(e.to_string())),
        }
    }
}

struct MemoryRememberTool {
    provider: Arc<dyn MemoryProvider>,
    ctx: MemoryContext,
    control: Option<MemoryWriteControl>,
}

#[async_trait]
impl Tool for MemoryRememberTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "memory.remember".into(),
            description: "Save a durable memory. In ask mode the owner confirms before it is stored.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "content": { "type": "string" },
                    "scope": { "type": "string", "enum": ["project", "global"] },
                    "tags": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["content"]
            }),
            read_only: false,
        }
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let scope =
            parse_scope(input.get("scope").and_then(Value::as_str).or(self.ctx.project.is_none().then_some("global")))?;
        let risk = Risk::Exec;
        let scope_name = match scope {
            MemoryScope::Project => "project",
            MemoryScope::Global => "global",
        };
        Ok(ActionAssessment {
            action: "memory.write".into(),
            resource: scope_name.into(),
            risk,
            summary: format!("Save {scope_name} memory"),
        })
    }

    async fn call(&self, input: Value, tool_ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let content = input
            .get("content")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::InvalidInput("missing string field `content`".into()))?
            .to_owned();
        let scope =
            parse_scope(input.get("scope").and_then(Value::as_str).or(self.ctx.project.is_none().then_some("global")))?;
        let tags = parse_tags(&input);
        let change = MemoryChange {
            op: MemoryChangeOp::Add,
            id: None,
            scope,
            content: content.clone(),
            previous: None,
            tags: tags.clone(),
        };
        match confirm_tool_change(&self.control, self.provider.as_ref(), &self.ctx, change, &tool_ctx.cancel).await {
            Ok(true) => {}
            Ok(false) => return Ok(ToolOutput::ok("memory change declined")),
            Err(err) => return Ok(ToolOutput::err(err)),
        }
        match self.provider.remember(&self.ctx, scope, content, tags).await {
            Ok(item) => Ok(ToolOutput::ok(format!("saved memory {}", item.id))),
            Err(e) => Ok(ToolOutput::err(e.to_string())),
        }
    }
}

struct MemoryUpdateTool {
    provider: Arc<dyn MemoryProvider>,
    ctx: MemoryContext,
    control: Option<MemoryWriteControl>,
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

    async fn call(&self, input: Value, tool_ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let id = input
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::InvalidInput("missing string field `id`".into()))?
            .to_owned();
        let content = input
            .get("content")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::InvalidInput("missing string field `content`".into()))?
            .to_owned();
        let tags = input.get("tags").is_some().then(|| parse_tags(&input));
        let change = MemoryChange {
            op: MemoryChangeOp::Update,
            id: Some(id.clone()),
            scope: MemoryScope::Project,
            content: content.clone(),
            previous: None,
            tags: tags.clone().unwrap_or_default(),
        };
        match confirm_tool_change(&self.control, self.provider.as_ref(), &self.ctx, change, &tool_ctx.cancel).await {
            Ok(true) => {}
            Ok(false) => return Ok(ToolOutput::ok("memory change declined")),
            Err(err) => return Ok(ToolOutput::err(err)),
        }
        match self.provider.update(&self.ctx, &id, content, tags).await {
            Ok(item) => Ok(ToolOutput::ok(format!("updated memory {}", item.id))),
            Err(e) => Ok(ToolOutput::err(e.to_string())),
        }
    }
}

struct MemoryForgetTool {
    provider: Arc<dyn MemoryProvider>,
    ctx: MemoryContext,
    control: Option<MemoryWriteControl>,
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

    async fn call(&self, input: Value, tool_ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let id = input
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::InvalidInput("missing string field `id`".into()))?
            .to_owned();
        let change = MemoryChange {
            op: MemoryChangeOp::Delete,
            id: Some(id.clone()),
            scope: MemoryScope::Project,
            content: String::new(),
            previous: None,
            tags: Vec::new(),
        };
        match confirm_tool_change(&self.control, self.provider.as_ref(), &self.ctx, change, &tool_ctx.cancel).await {
            Ok(true) => {}
            Ok(false) => return Ok(ToolOutput::ok("memory change declined")),
            Err(err) => return Ok(ToolOutput::err(err)),
        }
        match self.provider.forget(&self.ctx, &id).await {
            Ok(()) => Ok(ToolOutput::ok(format!("archived memory {id}"))),
            Err(e) => Ok(ToolOutput::err(e.to_string())),
        }
    }
}
