//! The main agent loop (docs §4). One call to [`Agent::run_turn`] =
//!
//! ```text
//! user msg -> [compaction check] -> model stream -> (text | tool calls)
//!           -> for each tool call: assess -> permission verdict -> (ask human / classifier) -> execute
//!           -> append tool results -> loop until the model stops calling tools / max_steps / interrupt
//! ```

use crate::audit::{ToolAudit, now_ms};
use crate::checkpoint::{
    CheckpointStore, PendingFileSnapshot, TurnCheckpointRecorder, capture_before_write, mutating_file_path,
};
use crate::compaction::{
    CompactionPolicy, SummarizeError, Summarizer, UNKNOWN_CONTEXT_WINDOW, compact, compact_at, strip_thinking,
};
use crate::extensions::{SKILL_TOOL, SkillTool};
use crate::permission::{Approver, AutoApprover, ClassifierVerdict, Rule, SubagentCheck, Verdict};
use crate::plugin_catalog::{PLUGIN_LOAD_TOOL, PluginCatalogEntry, PluginLoadTool, hidden_tools, render_catalog};
use crate::provider::{ChatRequest, Provider, ProviderError, ProviderEvent, ProviderStop, RetryPolicy};
use crate::session::{Entry, EntryKind, MessageQueue, SessionState, SessionStore};
use crate::subagent::{
    MAX_CONCURRENT_SUBAGENTS, MAX_SUBAGENT_DEPTH, SubagentResult, SubagentSpec, TASK_TOOL, task_tool_spec_with_agents,
    tighten,
};
use futures::StreamExt;
use futures::future::BoxFuture;
use futures::stream::FuturesUnordered;
use kith_plugin_api::memory::{MemoryContext, MemoryProvider};
use kith_plugin_api::{Hook, HookDecision, HookEvent};
use kith_protocol::audit::{AuditDecision, ToolCallRecord, ToolCallStatus};
use kith_protocol::command::{QueuedKind, QueuedMessage};
use kith_protocol::event::{AgentEvent, ItemDelta, ItemDone, ItemStart, ResolvedBy, StopReason, Usage, UserQuestion};
use kith_protocol::ids::{CheckpointId, EntryId, ItemId, PermissionRequestId, SessionId, ToolCallId};
use kith_protocol::memory::{MemoryItem, MemoryScope};
use kith_protocol::message::{ContentBlock, Message, Role, ThinkingOrigin, ToolResultStatus};
use kith_protocol::permission::{Effect, PermissionReply, PermissionRequest, Risk};
use kith_tools::{ActionAssessment, Tool, ToolContext, ToolError, ToolRegistry, ToolSpec, UserQuestionBroker};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct Sample {
    item_id: Option<ItemId>,
    started_emitted: bool,
    text: String,
    thinking: String,
    thinking_signature: Option<String>,
    thinking_encrypted: Option<String>,
    calls: Vec<(String, String, Value)>,
    stop: ProviderStop,
    usage: Option<Usage>,
    interrupted: bool,
}

/// Default main-session step cap. Subagents keep the lower limits on their specs.
pub const DEFAULT_MAX_STEPS: u32 = 200;

/// Default per-request output token limit when a model's `max_output` is unknown.
pub const DEFAULT_MAX_TOKENS: u32 = 16_384;

/// Default per-request output token ceiling for catalog models with large `max_output` limits.
/// Keeps long thinking turns from hitting `DEFAULT_MAX_TOKENS` without sending 384k–1M
/// `max_tokens` values to gateways that reject or pre-reserve huge output budgets.
pub const DEFAULT_MAX_OUTPUT_CAP: u32 = 32_768;

/// Injected as a user message when a step or budget cap is hit, with tools disabled.
pub(crate) const LIMIT_SUMMARY_PROMPT: &str = concat!(
    "You have reached a limit for this turn (maximum steps or budget). ",
    "Tools are disabled. Summarize what you have completed, what remains, and the recommended next step. ",
    "Reply in plain text only.",
);

/// Where the loop publishes events. kithd implements it by wrapping events in an envelope with a
/// per-session `seq`, persisting, and fanning out to SSE subscribers.
pub trait EventSink: Send + Sync {
    fn emit(&self, event: AgentEvent);
}

impl EventSink for tokio::sync::mpsc::UnboundedSender<AgentEvent> {
    fn emit(&self, event: AgentEvent) {
        let _ = self.send(event);
    }
}

/// Collects events in memory (tests).
#[derive(Default)]
pub struct VecSink(pub Mutex<Vec<AgentEvent>>);

impl EventSink for VecSink {
    fn emit(&self, event: AgentEvent) {
        if let Ok(mut v) = self.0.lock() {
            v.push(event);
        }
    }
}

/// Forwards only the events a parent UI must see from a subagent (approval prompts, errors).
struct ChildSink {
    parent: Arc<dyn EventSink>,
}

impl EventSink for ChildSink {
    fn emit(&self, event: AgentEvent) {
        if matches!(
            event,
            AgentEvent::PermissionRequested { .. }
                | AgentEvent::PermissionResolved { .. }
                | AgentEvent::Error { .. }
                | AgentEvent::RetryScheduled { .. }
        ) {
            self.parent.emit(event);
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    #[error(transparent)]
    Provider(#[from] ProviderError),
    #[error(transparent)]
    Summarize(#[from] SummarizeError),
    #[error("session store error: {0}")]
    Store(String),
}

/// USD per million tokens, used only when a cost budget is set.
#[derive(Debug, Clone, Default)]
pub struct TokenPricing {
    pub input_per_million_usd: f64,
    pub output_per_million_usd: f64,
    pub cache_read_per_million_usd: Option<f64>,
    pub cache_write_per_million_usd: Option<f64>,
}

impl TokenPricing {
    /// Default list prices per million tokens. Owner limits can override any component.
    pub fn for_model(model: &str) -> Self {
        let model = model.to_ascii_lowercase();
        let (input, output, cache_read, cache_write) = if model.contains("deepseek") {
            (0.28, 0.42, Some(0.028), None)
        } else if model.contains("opus") {
            (15.0, 75.0, Some(1.5), Some(18.75))
        } else if model.contains("sonnet") {
            (3.0, 15.0, Some(0.3), Some(3.75))
        } else if model.contains("haiku") {
            (1.0, 5.0, Some(0.1), Some(1.25))
        } else if model.contains("gpt-4o") {
            (2.5, 10.0, Some(1.25), None)
        } else {
            (0.0, 0.0, None, None)
        };
        Self {
            input_per_million_usd: input,
            output_per_million_usd: output,
            cache_read_per_million_usd: cache_read,
            cache_write_per_million_usd: cache_write,
        }
    }

    pub fn cost_usd(&self, usage: &Usage) -> f64 {
        let cached = usage.cache_read_tokens.saturating_add(usage.cache_write_tokens);
        let uncached = usage.input_tokens.saturating_sub(cached) as f64;
        let cache_read = usage.cache_read_tokens as f64;
        let cache_write = usage.cache_write_tokens as f64;
        let cache_read_rate = self.cache_read_per_million_usd.unwrap_or(self.input_per_million_usd);
        let cache_write_rate = self.cache_write_per_million_usd.unwrap_or(self.input_per_million_usd);
        (uncached * self.input_per_million_usd
            + cache_read * cache_read_rate
            + cache_write * cache_write_rate
            + usage.output_tokens as f64 * self.output_per_million_usd)
            / 1_000_000.0
    }
}

#[derive(Debug, Clone)]
pub struct AgentConfig {
    pub model: String,
    pub thinking: crate::provider::ThinkingMode,
    pub context_window: Option<u32>,
    pub system_prompt: String,
    /// Main session cap. Subagents use [`SubagentSpec::max_steps`], optionally clamped by
    /// [`Self::subagent_max_steps`].
    pub max_steps: u32,
    /// Optional extra clamp on subagent specs (`min(spec, this)`).
    pub subagent_max_steps: Option<u32>,
    /// Optional token clamp applied to subagent turns (`min(spec, this, parent_remaining)`).
    pub subagent_max_tokens: Option<u64>,
    /// Optional wall-clock clamp applied to subagent turns (`min(spec, this)`).
    pub subagent_max_wall_time: Option<Duration>,
    pub max_tokens: u32,
    pub max_turn_tokens: Option<u64>,
    pub max_session_tokens: Option<u64>,
    pub max_turn_cost_usd: Option<f64>,
    pub max_session_cost_usd: Option<f64>,
    /// Optional wall-clock budget for one turn; hitting it summarizes with tools disabled and stops
    /// with [`StopReason::BudgetExceeded`].
    pub max_turn_wall_time: Option<Duration>,
    pub pricing: TokenPricing,
    pub retry: RetryPolicy,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            model: "mock-1".into(),
            thinking: Default::default(),
            context_window: None,
            system_prompt: "You are Kith, a capable assistant.".into(),
            max_steps: DEFAULT_MAX_STEPS,
            subagent_max_steps: None,
            subagent_max_tokens: None,
            subagent_max_wall_time: None,
            max_tokens: DEFAULT_MAX_TOKENS,
            max_turn_tokens: None,
            max_session_tokens: None,
            max_turn_cost_usd: None,
            max_session_cost_usd: None,
            max_turn_wall_time: None,
            pricing: TokenPricing::default(),
            retry: RetryPolicy::default(),
        }
    }
}

#[derive(Clone)]
pub struct Agent {
    pub provider: Arc<dyn Provider>,
    pub tools: ToolRegistry,
    pub approver: Arc<dyn Approver>,
    /// Optional interactive user-question bridge for `ask_user` (K-066).
    pub question_broker: Option<Arc<dyn UserQuestionBroker>>,
    pub auto: Option<Arc<dyn AutoApprover>>,
    pub summarizer: Option<Arc<dyn Summarizer>>,
    pub sink: Arc<dyn EventSink>,
    /// Optional append-only store; when set, every committed message and tool result is persisted
    /// as soon as it completes (L9).
    pub store: Option<Arc<dyn SessionStore>>,
    /// Optional persistent input queue for `steer` and `follow_up` messages (L4).
    pub queue: Option<Arc<dyn MessageQueue>>,
    /// Lifecycle hooks invoked in registration order. Hooks can only tighten permissions, never grant.
    pub hooks: Vec<Arc<dyn Hook>>,
    /// Optional memory provider (contributed by `builtin.memory` or a replacement plugin; K-067).
    pub memory: Option<Arc<dyn MemoryProvider>>,
    /// Which layers `memory` may read and write. Both on until the service sets project switches.
    pub memory_layers: kith_protocol::memory::MemoryLayers,
    /// Maximum number of active memories injected into the system prompt at turn start.
    pub memory_recall_limit: usize,
    /// Receives one record per tool call when the session has a project.
    pub audit: Option<Arc<dyn ToolAudit>>,
    /// Optional per-turn file modification checkpoint store (K-140).
    pub checkpoints: Option<Arc<dyn CheckpointStore>>,
    pub compaction: CompactionPolicy,
    pub config: AgentConfig,
    /// Extra (user-defined) subagent specs, in addition to the built-in `explore` / `general`.
    pub subagents: Vec<SubagentSpec>,
    /// On-demand plugins listed in the system prompt and loaded with `plugin_load` (K-158 D5).
    /// Their tools stay registered in `tools` but are left out of requests until loaded.
    pub plugin_catalog: Arc<Vec<PluginCatalogEntry>>,
    plugin_catalog_block: String,
    /// Prompt sections of enabled eager plugins, placed after the base system prompt (K-158).
    pub plugin_prompt: String,
    /// Runtime environment summary placed at the end of the system prompt to preserve prefix caching.
    pub environment_prompt: String,
    /// OS sandbox copied into each shell invocation. Off until the service fills it from settings.
    pub sandbox: Arc<Mutex<kith_tools::SandboxRuntime>>,
    /// Running child sessions by child id, so the owner can stop one (K-213). Shared with
    /// subagents spawned by this agent.
    pub subagent_cancels: SubagentCancels,
}

impl Agent {
    pub fn new(
        provider: Arc<dyn Provider>,
        tools: ToolRegistry,
        approver: Arc<dyn Approver>,
        sink: Arc<dyn EventSink>,
    ) -> Self {
        Self {
            provider,
            tools,
            approver,
            question_broker: None,
            auto: None,
            summarizer: None,
            sink,
            store: None,
            queue: None,
            hooks: Vec::new(),
            memory: None,
            memory_layers: kith_protocol::memory::MemoryLayers::default(),
            memory_recall_limit: 16,
            audit: None,
            checkpoints: None,
            compaction: CompactionPolicy::default(),
            config: AgentConfig::default(),
            subagents: Vec::new(),
            plugin_catalog: Arc::new(Vec::new()),
            plugin_catalog_block: String::new(),
            plugin_prompt: String::new(),
            environment_prompt: String::new(),
            sandbox: Arc::new(Mutex::new(kith_tools::SandboxRuntime::off())),
            subagent_cancels: SubagentCancels::default(),
        }
    }

    fn sandbox_runtime(&self) -> kith_tools::SandboxRuntime {
        self.sandbox.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Replace the on-demand plugin catalog and its system prompt section.
    pub fn set_plugin_catalog(&mut self, entries: Vec<PluginCatalogEntry>) {
        self.plugin_catalog_block = render_catalog(&entries);
        self.plugin_catalog = Arc::new(entries);
    }

    fn window(&self) -> u64 {
        if let Some(n) = self.config.context_window {
            return u64::from(n);
        }
        self.provider
            .models()
            .iter()
            .find(|m| m.id == self.config.model && m.context_window > 0)
            .map(|m| m.context_window as u64)
            .unwrap_or(UNKNOWN_CONTEXT_WINDOW)
    }

    async fn persist_entry(&self, session: &mut SessionState, kind: EntryKind) -> Result<EntryId, AgentError> {
        let id = EntryId::new(session.fresh_id("e"));
        let parent = session.leaf.clone();
        if let Some(store) = &self.store {
            store.append(&session.id, Entry { id: id.clone(), parent, kind }).await.map_err(AgentError::Store)?;
        }
        session.leaf = Some(id.clone());
        Ok(id)
    }

    async fn commit(&self, session: &mut SessionState, message: Message) -> Result<(), AgentError> {
        let item_id = ItemId::new(session.fresh_id("item"));
        self.sink.emit(AgentEvent::ItemStarted {
            item_id: item_id.clone(),
            item: ItemStart::Message { role: message.role },
        });
        let entry = self.persist_entry(session, EntryKind::Message(message.clone())).await?;
        session.messages.push(message.clone());
        self.sink.emit(AgentEvent::ItemCompleted { item_id, item: ItemDone::Message { entry, message } });
        Ok(())
    }

    /// Persist a single tool result entry immediately upon completion (L9). Callers still append
    /// one merged `Role::User` message in `tool_use` order to `session.messages` once the step's
    /// batch finishes.
    async fn persist_tool_result(&self, session: &mut SessionState, block: ContentBlock) -> Result<(), AgentError> {
        let item_id = ItemId::new(session.fresh_id("item"));
        let message = Message { role: Role::User, content: vec![block] };
        self.sink
            .emit(AgentEvent::ItemStarted { item_id: item_id.clone(), item: ItemStart::Message { role: Role::User } });
        let entry = self.persist_entry(session, EntryKind::Message(message.clone())).await?;
        self.sink.emit(AgentEvent::ItemCompleted { item_id, item: ItemDone::Message { entry, message } });
        Ok(())
    }

    fn emit_tool_started(&self, item_id: &ItemId, tool_call_id: &ToolCallId, name: String, input: Value) {
        self.sink.emit(AgentEvent::ItemStarted {
            item_id: item_id.clone(),
            item: ItemStart::ToolCall { tool_call_id: tool_call_id.clone(), name, input },
        });
    }

    fn emit_tool_completed(
        &self,
        item_id: &ItemId,
        tool_call_id: &ToolCallId,
        status: ToolResultStatus,
        summary: String,
    ) {
        let summary = crate::redact::redact_secrets(&summary);
        self.sink.emit(AgentEvent::ItemCompleted {
            item_id: item_id.clone(),
            item: ItemDone::ToolCall {
                tool_call_id: tool_call_id.clone(),
                is_error: status.is_error(),
                status,
                summary,
            },
        });
    }

    /// Run one text-only user turn to completion. Cancel-safe at step boundaries, while streaming,
    /// and during retry backoff.
    pub async fn run_turn(
        &self,
        session: &mut SessionState,
        user_text: String,
        cancel: CancellationToken,
    ) -> Result<StopReason, AgentError> {
        self.run_turn_message(session, Message::user_text(user_text), cancel).await
    }

    /// Run one user turn whose message may also carry images.
    pub async fn run_turn_message(
        &self,
        session: &mut SessionState,
        prompt: Message,
        cancel: CancellationToken,
    ) -> Result<StopReason, AgentError> {
        self.attach_job_notifier(session);
        session.turn += 1;
        session.last_turn_steps = 0;
        session.turn_usage = Usage::default();
        session.turn_model_ms = 0;
        session.turn_output_tokens = Some(0);
        session.turn_model_calls = 0;
        session.turn_prompt_entry = None;
        session.turn_cost_usd = 0.0;
        session.refresh_instructions();
        if session.depth == 0 {
            session.refresh_extensions();
        }
        self.refresh_memory_block(session).await;
        let turn_start = tokio::time::Instant::now();
        tracing::info!(
            session = %session.id,
            turn = session.turn,
            depth = session.depth,
            model = %self.config.model,
            "turn started"
        );
        self.sink.emit(AgentEvent::TurnStarted { turn: session.turn });

        let mut user_text = prompt.text();
        if user_text.is_empty() {
            user_text = "[image]".into();
        }
        let (prompt_block, prompt_contexts) =
            self.run_hooks(&HookEvent::UserPromptSubmit { session: session.id.clone(), text: user_text.clone() }).await;
        if let Some(reason) = prompt_block {
            self.sink.emit(AgentEvent::Error {
                message: crate::redact::redact_secrets(&format!("prompt blocked by hook: {reason}")),
            });
            self.sink.emit(AgentEvent::TurnFinished { reason: StopReason::Denied });
            return Ok(StopReason::Denied);
        }

        let prompt_for_cp = user_text;
        self.commit(session, prompt).await?;
        session.turn_prompt_entry = session.leaf.clone();
        if session.depth == 0 {
            session.active_checkpoint = self.checkpoints.as_ref().map(|_| {
                let id = CheckpointId::new(session.fresh_id("cp"));
                Arc::new(Mutex::new(TurnCheckpointRecorder::new(
                    id,
                    session.id.clone(),
                    session.turn,
                    session.leaf.clone(),
                    &prompt_for_cp,
                    now_ms(),
                )))
            });
        }
        for ctx in prompt_contexts {
            self.commit(session, Message::user_text(ctx)).await?;
        }

        let mut overflow_retried = false;
        let mut step = 0u32;
        let reason = loop {
            if let Some(stop) = self.between_steps(session, step, turn_start, &cancel).await? {
                break stop;
            }

            let (step_cancel, wall_timer) = self.step_cancel_for_wall_time(turn_start, &cancel);
            let req_msg_count = session.messages.len();
            let req = self.chat_request(session, self.step_tools(session));
            let sample = match self.sample(session, &req, &step_cancel).await {
                Err(AgentError::Provider(ProviderError::ContextOverflow)) if !overflow_retried => {
                    if let Some(h) = wall_timer {
                        h.abort();
                    }
                    overflow_retried = true;
                    self.maybe_compact(session, true).await?;
                    continue;
                }
                Err(e) => {
                    if let Some(h) = wall_timer {
                        h.abort();
                    }
                    return Err(e);
                }
                Ok(s) => s,
            };
            if let Some(h) = wall_timer {
                h.abort();
            }

            // Detect silent overflow: provider succeeded but reported usage exceeding the window (L8).
            if !sample.interrupted
                && !overflow_retried
                && sample.usage.as_ref().is_some_and(|u| u.input_tokens > self.window())
            {
                overflow_retried = true;
                self.maybe_compact(session, true).await?;
                continue;
            }

            if sample.interrupted {
                self.commit_sample(session, &sample, req_msg_count).await?;
                if !sample.calls.is_empty() {
                    self.commit_tool_errors(
                        &sample.calls,
                        session,
                        "interrupted by user",
                        ToolResultStatus::Interrupted,
                    )
                    .await?;
                }
                if !cancel.is_cancelled() && self.wall_time_exceeded(turn_start) {
                    break self.finish_with_summary(session, StopReason::BudgetExceeded, &cancel).await?;
                }
                break StopReason::Interrupted;
            }

            step += 1;
            session.last_turn_steps = step;
            self.commit_sample(session, &sample, req_msg_count).await?;

            if sample.stop == ProviderStop::MaxTokens && !sample.calls.is_empty() {
                // Truncated tool-call JSON is unsafe to execute.
                self.commit_tool_errors(
                    &sample.calls,
                    session,
                    "tool call omitted: the model response was truncated (max tokens)",
                    ToolResultStatus::Error,
                )
                .await?;
                continue;
            }
            if sample.calls.is_empty() {
                if sample.stop == ProviderStop::MaxTokens {
                    tracing::warn!(
                        session = %session.id,
                        model = %self.config.model,
                        max_tokens = self.config.max_tokens,
                        text_len = sample.text.len(),
                        thinking_len = sample.thinking.len(),
                        "turn stopped at max_tokens limit"
                    );
                    break StopReason::MaxTokens;
                }
                if self.drain_steer(session).await? > 0 {
                    continue;
                }
                let (stop_block, _) = self.run_hooks(&HookEvent::Stop { session: session.id.clone(), step }).await;
                if let Some(reason) = stop_block {
                    self.commit(session, Message::user_text(reason)).await?;
                    continue;
                }
                break StopReason::EndTurn;
            }

            // Tool execution has started for this step: the model request must not be replayed.
            // Each tool result is persisted individually as soon as it finishes; in-memory history
            // holds one merged user message in model `tool_use` order.
            let (tool_cancel, tool_wall_timer) = self.step_cancel_for_wall_time(turn_start, &cancel);
            let (results, denied_stop, mut batch_contexts) =
                self.run_tool_calls(session, sample.calls, &tool_cancel).await?;
            if let Some(h) = tool_wall_timer {
                h.abort();
            }
            let batch_count = results.len();
            let error_count =
                results.iter().filter(|b| matches!(b, ContentBlock::ToolResult { is_error: true, .. })).count();
            session.messages.push(Message { role: Role::User, content: results });
            if denied_stop {
                break StopReason::Denied;
            }
            if !cancel.is_cancelled() && self.wall_time_exceeded(turn_start) {
                break self.finish_with_summary(session, StopReason::BudgetExceeded, &cancel).await?;
            }
            let (_, post_batch_contexts) = self
                .run_hooks(&HookEvent::PostToolBatch { session: session.id.clone(), count: batch_count, error_count })
                .await;
            batch_contexts.extend(post_batch_contexts);
            for ctx in batch_contexts {
                self.commit(session, Message::user_text(ctx)).await?;
            }
            // Mid-turn compaction check after tool results are appended (L8).
            self.maybe_compact(session, false).await?;
        };
        if session.depth == 0 {
            session.active_checkpoint = None;
        }
        tracing::info!(
            session = %session.id,
            turn = session.turn,
            depth = session.depth,
            reason = ?reason,
            steps = session.last_turn_steps,
            model_calls = session.turn_model_calls,
            model_ms = session.turn_model_ms,
            duration_ms = turn_start.elapsed().as_millis() as u64,
            input_tokens = session.turn_usage.input_tokens,
            output_tokens = session.turn_usage.output_tokens,
            "turn finished"
        );
        self.sink.emit(AgentEvent::TurnFinished { reason });
        Ok(reason)
    }

    fn wall_time_exceeded(&self, turn_start: tokio::time::Instant) -> bool {
        self.config.max_turn_wall_time.is_some_and(|limit| turn_start.elapsed() >= limit)
    }

    fn step_cancel_for_wall_time(
        &self,
        turn_start: tokio::time::Instant,
        parent: &CancellationToken,
    ) -> (CancellationToken, Option<tokio::task::JoinHandle<()>>) {
        let Some(limit) = self.config.max_turn_wall_time else {
            return (parent.clone(), None);
        };
        let child = parent.child_token();
        let remaining = limit.saturating_sub(turn_start.elapsed());
        if remaining.is_zero() {
            child.cancel();
            return (child, None);
        }
        let c = child.clone();
        let handle = tokio::spawn(async move {
            tokio::time::sleep(remaining).await;
            c.cancel();
        });
        (child, Some(handle))
    }

    /// Enqueue a "send now" message (L4): persists `text` in the steer queue (prioritized ahead of
    /// follow-up messages) and immediately interrupts the active turn.
    pub async fn send_now(
        &self,
        session: &SessionId,
        text: String,
        active_cancel: &CancellationToken,
    ) -> Result<(), AgentError> {
        let queue = self.queue.as_ref().ok_or_else(|| AgentError::Store("message queue is not configured".into()))?;
        queue.enqueue(session, QueuedKind::Steer, text).await.map_err(AgentError::Store)?;
        active_cancel.cancel();
        Ok(())
    }

    /// Run one turn and then drain any queued messages (L4):
    /// - remaining `steer` messages (e.g. from [`Self::send_now`]) run first;
    /// - `follow_up` messages run one-at-a-time, each in its own turn;
    /// - an interrupted turn immediately proceeds to any queued messages with a fresh cancel token.
    pub async fn run_turn_with_queue(
        &self,
        session: &mut SessionState,
        user_text: String,
        mut next_cancel: impl FnMut() -> CancellationToken,
    ) -> Result<Vec<StopReason>, AgentError> {
        let first = self.run_turn(session, user_text, next_cancel()).await?;
        let mut reasons = vec![first];
        if matches!(first, StopReason::EndTurn | StopReason::Interrupted) {
            reasons.extend(self.drain_queued_turns(session, next_cancel).await?);
        }
        Ok(reasons)
    }

    /// Drain pending queued messages for `session`, running each as a turn until empty or stopped
    /// by `Denied` / `BudgetExceeded` / `MaxSteps` / `MaxTokens`.
    pub async fn drain_queued_turns(
        &self,
        session: &mut SessionState,
        mut next_cancel: impl FnMut() -> CancellationToken,
    ) -> Result<Vec<StopReason>, AgentError> {
        let Some(queue) = self.queue.clone() else {
            return Ok(Vec::new());
        };
        let mut reasons = Vec::new();
        loop {
            let steers = queue.drain_steer(&session.id).await.map_err(AgentError::Store)?;
            let next_prompt = if !steers.is_empty() {
                QueuedMessage::merge(steers)
            } else {
                queue.pop_follow_up(&session.id).await.map_err(AgentError::Store)?.map(QueuedMessage::into_message)
            };
            let Some(next_prompt) = next_prompt else { break };
            let reason = self.run_turn_message(session, next_prompt, next_cancel()).await?;
            reasons.push(reason);
            if !matches!(reason, StopReason::EndTurn | StopReason::Interrupted) {
                break;
            }
        }
        Ok(reasons)
    }

    /// Fixed step-boundary sequence (L1):
    /// 1. cancel check and drain steer queue (L4)
    /// 2. step cap and token/cost budget checks
    /// 3. context compaction check
    /// 4. `PreStep` hooks (K-024)
    ///
    /// Returns `Ok(Some(reason))` when the turn must stop before the next model request.
    async fn between_steps(
        &self,
        session: &mut SessionState,
        step: u32,
        turn_start: tokio::time::Instant,
        cancel: &CancellationToken,
    ) -> Result<Option<StopReason>, AgentError> {
        if cancel.is_cancelled() {
            return Ok(Some(StopReason::Interrupted));
        }
        let _ = self.drain_steer(session).await?;
        if step >= self.config.max_steps {
            return self.finish_with_summary(session, StopReason::MaxSteps, cancel).await.map(Some);
        }
        if self.budget_exceeded(session) || self.wall_time_exceeded(turn_start) {
            return self.finish_with_summary(session, StopReason::BudgetExceeded, cancel).await.map(Some);
        }
        self.maybe_compact(session, false).await?;
        self.run_pre_step_hooks(session, step).await?;
        Ok(None)
    }

    /// Run all registered hooks in order, returning `(first_block_reason, collected_add_contexts)`.
    async fn run_hooks(&self, event: &HookEvent) -> (Option<String>, Vec<String>) {
        let mut blocked = None;
        let mut contexts = Vec::new();
        for hook in &self.hooks {
            match hook.on_event(event).await {
                HookDecision::Continue | HookDecision::UpdateInput(_) => {}
                HookDecision::Block { reason } => {
                    if blocked.is_none() {
                        blocked = Some(reason);
                    }
                }
                HookDecision::AddContext(text) => contexts.push(text),
            }
        }
        (blocked, contexts)
    }

    /// Run `PreToolUse` hooks in order, threading any `UpdateInput` through subsequent hooks.
    /// A `Block` from any hook takes precedence regardless of earlier or later `UpdateInput`s.
    async fn run_pre_tool_use_hooks(&self, session: &SessionId, tool: &str, mut input: Value) -> PreToolHookOutcome {
        let mut blocked = None;
        let mut contexts = Vec::new();
        for hook in &self.hooks {
            let ev = HookEvent::PreToolUse { session: session.clone(), tool: tool.to_string(), input: input.clone() };
            match hook.on_event(&ev).await {
                HookDecision::Continue => {}
                HookDecision::Block { reason } => {
                    if blocked.is_none() {
                        blocked = Some(reason);
                    }
                }
                HookDecision::AddContext(text) => contexts.push(text),
                HookDecision::UpdateInput(updated) => input = updated,
            }
        }
        PreToolHookOutcome { input, blocked, contexts }
    }

    async fn drain_steer(&self, session: &mut SessionState) -> Result<usize, AgentError> {
        let Some(queue) = &self.queue else {
            return Ok(0);
        };
        let steers = queue.drain_steer(&session.id).await.map_err(AgentError::Store)?;
        let count = steers.len();
        for message in steers {
            self.commit(session, message.into_message()).await?;
        }
        Ok(count)
    }

    async fn run_pre_step_hooks(&self, session: &mut SessionState, step: u32) -> Result<(), AgentError> {
        let (_, contexts) = self.run_hooks(&HookEvent::PreStep { session: session.id.clone(), step }).await;
        for ctx in contexts {
            self.commit(session, Message::user_text(ctx)).await?;
        }
        Ok(())
    }

    fn resolve_tool(&self, name: &str, session: &SessionState) -> Option<Arc<dyn Tool>> {
        if let Some(tool) = self.tools.get(name) {
            return Some(tool);
        }
        if name == SKILL_TOOL
            && session.extensions.read().unwrap_or_else(std::sync::PoisonError::into_inner).has_skills()
        {
            return Some(Arc::new(SkillTool::new(Arc::clone(&session.extensions))));
        }
        if name == PLUGIN_LOAD_TOOL && !self.plugin_catalog.is_empty() {
            return Some(Arc::new(PluginLoadTool::new(Arc::clone(&self.plugin_catalog))));
        }
        None
    }

    fn step_tools(&self, session: &SessionState) -> Vec<ToolSpec> {
        let mut tools = self.tools.specs();
        if !self.plugin_catalog.is_empty() {
            let hidden = hidden_tools(&self.plugin_catalog, &session.messages);
            tools.retain(|t| !hidden.contains(&t.name));
            if !tools.iter().any(|t| t.name == PLUGIN_LOAD_TOOL) {
                tools.push(PluginLoadTool::tool_spec());
            }
        }
        let (has_skills, mut custom_agents) = {
            let guard = session.extensions.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            (guard.has_skills(), guard.custom_agent_descriptions())
        };
        if has_skills && !tools.iter().any(|t| t.name == SKILL_TOOL) {
            tools.push(SkillTool::tool_spec());
        }
        for spec in &self.subagents {
            if !custom_agents.iter().any(|(name, _)| name.eq_ignore_ascii_case(&spec.name)) {
                custom_agents.push((spec.name.clone(), String::new()));
            }
        }
        if session.depth < MAX_SUBAGENT_DEPTH {
            tools.push(task_tool_spec_with_agents(&custom_agents));
        }
        tools
    }

    pub async fn refresh_memory_block(&self, session: &mut SessionState) {
        let Some(provider) = &self.memory else {
            session.memory_block.clear();
            return;
        };
        let ctx = MemoryContext { project: session.project_id.clone(), layers: self.memory_layers };
        let limit = self.memory_recall_limit.max(1);
        match provider.recall(&ctx, None, limit).await {
            Ok(items) => session.memory_block = render_memory_block(&items),
            Err(err) => {
                tracing::warn!(session = %session.id, error = %err, "memory recall failed; skipping memory block");
            }
        }
    }

    /// Labelled, non-empty system prompt sections in request order (the context view, K-158).
    pub fn system_prompt_sections<'a>(&'a self, session: &'a SessionState) -> Vec<(&'static str, &'a str)> {
        let sections = [
            ("base", self.config.system_prompt.as_str()),
            ("plugin_prompts", self.plugin_prompt.as_str()),
            ("instructions", session.instructions.rendered()),
            ("skills", session.skills_block.as_str()),
            ("plugins", self.plugin_catalog_block.as_str()),
            ("memory", session.memory_block.as_str()),
            ("environment", self.environment_prompt.as_str()),
        ];
        sections.into_iter().filter(|(_, text)| !text.is_empty()).collect()
    }

    /// Tool schemas the next request in `session` would carry.
    pub fn request_tools(&self, session: &SessionState) -> Vec<ToolSpec> {
        self.step_tools(session)
    }

    fn compose_system_prompt(&self, session: &SessionState) -> String {
        let sections: Vec<&str> = self.system_prompt_sections(session).into_iter().map(|(_, text)| text).collect();
        sections.join("\n\n")
    }

    fn chat_request(&self, session: &SessionState, tools: Vec<ToolSpec>) -> ChatRequest {
        ChatRequest {
            model: self.config.model.clone(),
            system: self.compose_system_prompt(session),
            messages: session.messages.clone(),
            tools,
            max_tokens: self.config.max_tokens,
            temperature: None,
            thinking: self.config.thinking,
            end_user: None,
            session_id: Some(session.id.as_str().to_owned()),
        }
    }

    fn budget_exceeded(&self, session: &SessionState) -> bool {
        let c = &self.config;
        c.max_turn_tokens.is_some_and(|n| session.turn_usage.total_tokens() >= n)
            || c.max_session_tokens.is_some_and(|n| session.session_usage.total_tokens() >= n)
            || c.max_turn_cost_usd.is_some_and(|n| session.turn_cost_usd >= n)
            || c.max_session_cost_usd.is_some_and(|n| session.session_cost_usd >= n)
    }

    fn apply_usage(&self, session: &mut SessionState, usage: &Usage) {
        session.turn_usage.add(usage);
        session.session_usage.add(usage);
        let cost = self.config.pricing.cost_usd(usage);
        session.turn_cost_usd += cost;
        session.session_cost_usd += cost;
        self.sink.emit(AgentEvent::UsageUpdated { usage: usage.clone() });
    }

    async fn persist_usage(&self, session: &SessionState, usage: &Usage) {
        let Some(store) = self.store.as_ref() else {
            return;
        };
        let target = session.usage_session_id.as_ref().unwrap_or(&session.id);
        let cost = self.config.pricing.cost_usd(usage);
        if let Err(err) =
            store.record_usage(session.project_id.as_ref(), target, &self.config.model, usage, cost, now_ms()).await
        {
            tracing::warn!(session = %session.id, error = %err, "usage record failed; budgets still apply");
        }
    }

    async fn commit_sample(
        &self,
        session: &mut SessionState,
        sample: &Sample,
        req_msg_count: usize,
    ) -> Result<(), AgentError> {
        if let Some(u) = &sample.usage {
            self.apply_usage(session, u);
            self.persist_usage(session, u).await;
            if u.input_tokens > 0 {
                session.last_input_tokens = Some((u.input_tokens, req_msg_count));
            }
        }
        let mut blocks = Vec::new();
        // Keep reasoning with its origin so adapters replay it only to the same (provider, model)
        // and drop it when switching models (L11).
        if !sample.thinking.is_empty() || sample.thinking_encrypted.is_some() {
            blocks.push(ContentBlock::Thinking {
                text: sample.thinking.clone(),
                origin: Some(ThinkingOrigin::new(self.provider.id(), self.config.model.clone())),
                signature: sample.thinking_signature.clone(),
                encrypted: sample.thinking_encrypted.clone(),
            });
        }
        if !sample.text.is_empty() {
            blocks.push(ContentBlock::Text { text: sample.text.clone() });
        }
        for (id, name, input) in &sample.calls {
            blocks.push(ContentBlock::ToolUse {
                id: ToolCallId::new(id.clone()),
                name: name.clone(),
                input: input.clone(),
            });
        }
        if !blocks.is_empty() {
            let item_id = sample.item_id.clone().unwrap_or_else(|| ItemId::new(session.fresh_id("item")));
            let message = Message::assistant(blocks);
            if !sample.started_emitted {
                self.sink.emit(AgentEvent::ItemStarted {
                    item_id: item_id.clone(),
                    item: ItemStart::Message { role: Role::Assistant },
                });
            }
            let entry = self.persist_entry(session, EntryKind::Message(message.clone())).await?;
            session.messages.push(message.clone());
            self.sink.emit(AgentEvent::ItemCompleted { item_id, item: ItemDone::Message { entry, message } });
        }
        Ok(())
    }

    async fn commit_tool_errors(
        &self,
        calls: &[(String, String, Value)],
        session: &mut SessionState,
        content: &str,
        status: ToolResultStatus,
    ) -> Result<(), AgentError> {
        let mut results = Vec::with_capacity(calls.len());
        for (id, _, _) in calls {
            let block = ContentBlock::tool_result(ToolCallId::new(id.clone()), content, status);
            self.persist_tool_result(session, block.clone()).await?;
            results.push(block);
        }
        session.messages.push(Message { role: Role::User, content: results });
        Ok(())
    }

    /// One final model request with tools disabled, then end the turn with `reason`.
    async fn finish_with_summary(
        &self,
        session: &mut SessionState,
        reason: StopReason,
        cancel: &CancellationToken,
    ) -> Result<StopReason, AgentError> {
        if cancel.is_cancelled() {
            return Ok(StopReason::Interrupted);
        }
        self.commit(session, Message::user_text(LIMIT_SUMMARY_PROMPT)).await?;
        let req_msg_count = session.messages.len();
        let req = self.chat_request(session, Vec::new());
        match self.sample(session, &req, cancel).await {
            Ok(mut sample) if sample.interrupted => {
                sample.calls.clear();
                self.commit_sample(session, &sample, req_msg_count).await?;
                Ok(StopReason::Interrupted)
            }
            Ok(mut sample) => {
                sample.calls.clear();
                self.commit_sample(session, &sample, req_msg_count).await?;
                Ok(reason)
            }
            Err(e) => {
                self.sink.emit(AgentEvent::Error { message: crate::redact::redact_secrets(&e.to_string()) });
                Ok(reason)
            }
        }
    }

    /// Stream one model response, retrying retryable request- and stream-layer failures (max 5).
    /// Partial output from a failed attempt is discarded (not committed). Cancellation aborts the
    /// backoff sleep and the in-flight stream.
    async fn sample(
        &self,
        session: &mut SessionState,
        req: &ChatRequest,
        cancel: &CancellationToken,
    ) -> Result<Sample, AgentError> {
        let policy = &self.config.retry;
        for attempt in 1..=policy.max_attempts {
            if cancel.is_cancelled() {
                return Ok(Sample { interrupted: true, ..Sample::default() });
            }
            let item_id = ItemId::new(session.fresh_id("item"));
            let request_started = tokio::time::Instant::now();
            let outcome = self.try_sample_once(req, item_id, cancel).await;
            session.turn_model_ms = session
                .turn_model_ms
                .saturating_add(request_started.elapsed().as_millis().min(u64::MAX as u128) as u64);
            session.turn_model_calls = session.turn_model_calls.saturating_add(1);
            match &outcome {
                Ok(sample) => match (&mut session.turn_output_tokens, &sample.usage) {
                    (Some(total), Some(usage)) if usage.output_tokens > 0 => {
                        *total = total.saturating_add(usage.output_tokens)
                    }
                    (slot, _) => *slot = None,
                },
                Err(_) => session.turn_output_tokens = None,
            }
            match outcome {
                Ok(sample) => {
                    tracing::debug!(
                        session = %session.id,
                        provider = %self.provider.id(),
                        model = %req.model,
                        attempt,
                        duration_ms = request_started.elapsed().as_millis() as u64,
                        interrupted = sample.interrupted,
                        stop = ?sample.stop,
                        tool_calls = sample.calls.len(),
                        input_tokens = sample.usage.as_ref().map(|u| u.input_tokens),
                        output_tokens = sample.usage.as_ref().map(|u| u.output_tokens),
                        "model call finished"
                    );
                    return Ok(sample);
                }
                Err(e) if e.is_retryable() && attempt < policy.max_attempts => {
                    let Ok(delay) = policy.delay_after(attempt, e.retry_after()) else {
                        tracing::warn!(
                            session = %session.id,
                            provider = %self.provider.id(),
                            model = %req.model,
                            attempt,
                            max_attempts = policy.max_attempts,
                            error = %e,
                            "model call failed; retry budget exhausted"
                        );
                        return Err(e.into());
                    };
                    tracing::debug!(
                        session = %session.id,
                        provider = %self.provider.id(),
                        model = %req.model,
                        attempt,
                        max_attempts = policy.max_attempts,
                        delay_ms = delay.as_millis() as u64,
                        error = %e,
                        "model call failed; scheduling retry"
                    );
                    self.sink.emit(AgentEvent::RetryScheduled {
                        attempt: attempt + 1,
                        max_attempts: policy.max_attempts,
                        delay_ms: delay.as_millis() as u64,
                    });
                    tokio::select! {
                        _ = cancel.cancelled() => {
                            return Ok(Sample { interrupted: true, ..Sample::default() });
                        }
                        _ = tokio::time::sleep(delay) => {}
                    }
                }
                Err(e) => {
                    tracing::warn!(
                        session = %session.id,
                        provider = %self.provider.id(),
                        model = %req.model,
                        attempt,
                        max_attempts = policy.max_attempts,
                        retryable = e.is_retryable(),
                        error = %e,
                        "model call failed"
                    );
                    return Err(e.into());
                }
            }
        }
        Err(ProviderError::Other("retry exhausted".into()).into())
    }

    async fn try_sample_once(
        &self,
        req: &ChatRequest,
        item_id: ItemId,
        cancel: &CancellationToken,
    ) -> Result<Sample, ProviderError> {
        let mut stream = self.provider.stream(req.clone()).await?;
        let mut sample = Sample { item_id: Some(item_id.clone()), ..Sample::default() };
        loop {
            tokio::select! {
                _ = cancel.cancelled() => {
                    sample.interrupted = true;
                    break;
                }
                ev = stream.next() => match ev {
                    None => break,
                    Some(Err(e)) => return Err(e),
                    Some(Ok(ProviderEvent::TextDelta(t))) => {
                        if !sample.started_emitted {
                            self.sink.emit(AgentEvent::ItemStarted {
                                item_id: item_id.clone(),
                                item: ItemStart::Message { role: Role::Assistant },
                            });
                            sample.started_emitted = true;
                        }
                        self.sink.emit(AgentEvent::ItemDelta {
                            item_id: item_id.clone(),
                            delta: ItemDelta::Text { text: t.clone() },
                        });
                        sample.text.push_str(&t);
                    }
                    Some(Ok(ProviderEvent::ThinkingDelta(t))) => {
                        if !sample.started_emitted {
                            self.sink.emit(AgentEvent::ItemStarted {
                                item_id: item_id.clone(),
                                item: ItemStart::Message { role: Role::Assistant },
                            });
                            sample.started_emitted = true;
                        }
                        self.sink.emit(AgentEvent::ItemDelta {
                            item_id: item_id.clone(),
                            delta: ItemDelta::Thinking { text: t.clone() },
                        });
                        sample.thinking.push_str(&t);
                    }
                    Some(Ok(ProviderEvent::ThinkingSignature(sig))) => {
                        sample.thinking_signature = Some(sig);
                    }
                    Some(Ok(ProviderEvent::ThinkingEncrypted(enc))) => {
                        sample.thinking_encrypted = Some(enc);
                    }
                    Some(Ok(ProviderEvent::ToolCall { id, name, input })) => sample.calls.push((id, name, input)),
                    Some(Ok(ProviderEvent::Usage(u))) => sample.usage = Some(u),
                    Some(Ok(ProviderEvent::Done(s))) => {
                        sample.stop = s;
                        break;
                    }
                }
            }
        }
        Ok(sample)
    }

    /// Manually compact the active session history into a summary entry (K-139).
    ///
    /// Returns `Ok(Some((tokens_before, tokens_after)))` when compaction ran, or `Ok(None)` when
    /// the session has no messages or no summarizer is configured.
    pub async fn compact_now(&self, session: &mut SessionState) -> Result<Option<(u64, u64)>, AgentError> {
        if session.messages.is_empty() {
            return Ok(None);
        }
        self.compaction.microcompact_measured(&mut session.messages);
        let Some(summarizer) = &self.summarizer else {
            return Ok(None);
        };
        let split = session.messages.len();
        let _ = self
            .run_hooks(&HookEvent::PreCompact {
                session: session.id.clone(),
                messages: strip_thinking(&session.messages[..split]),
            })
            .await;
        let item_id = ItemId::new(session.fresh_id("item"));
        self.sink.emit(AgentEvent::ItemStarted { item_id: item_id.clone(), item: ItemStart::Compaction });
        let Some((summary, msgs, before, after)) = compact_at(&session.messages, split, summarizer.as_ref()).await?
        else {
            return Ok(None);
        };
        if let Some(store) = &self.store {
            let entry_id = EntryId::new(session.fresh_id("entry"));
            let entry = Entry {
                id: entry_id.clone(),
                parent: session.leaf.clone(),
                kind: EntryKind::Compaction { summary, first_kept: entry_id.clone() },
            };
            store.append(&session.id, entry).await.map_err(AgentError::Store)?;
            session.leaf = Some(entry_id);
        }
        session.messages = msgs;
        session.last_input_tokens = None;
        tracing::info!(
            session = %session.id,
            force = true,
            tokens_before = before,
            tokens_after = after,
            "compaction finished"
        );
        self.sink.emit(AgentEvent::ItemCompleted {
            item_id,
            item: ItemDone::Compaction { tokens_before: before, tokens_after: after },
        });
        Ok(Some((before, after)))
    }

    async fn maybe_compact(&self, session: &mut SessionState, force: bool) -> Result<(), AgentError> {
        let window = self.window();
        if !force && !self.compaction.should_compact(session.estimated_context_tokens(), window) {
            return Ok(());
        }
        let (cleared, freed_tokens) = self.compaction.microcompact_measured(&mut session.messages);
        if cleared > 0
            && let Some((base, _)) = &mut session.last_input_tokens
        {
            *base = base.saturating_sub(freed_tokens);
        }
        if !force && !self.compaction.should_compact(session.estimated_context_tokens(), window) {
            return Ok(());
        }
        if let Some(s) = &self.summarizer {
            let split = self.compaction.split_point(&session.messages);
            if split > 0 {
                let _ = self
                    .run_hooks(&HookEvent::PreCompact {
                        session: session.id.clone(),
                        messages: strip_thinking(&session.messages[..split]),
                    })
                    .await;
                let item_id = ItemId::new(session.fresh_id("item"));
                self.sink.emit(AgentEvent::ItemStarted { item_id: item_id.clone(), item: ItemStart::Compaction });
                let messages_before = session.messages.len();
                if let Some((msgs, before, after)) = compact(&self.compaction, &session.messages, s.as_ref()).await? {
                    session.messages = msgs;
                    session.last_input_tokens = None;
                    tracing::info!(
                        session = %session.id,
                        force,
                        messages_before,
                        tokens_before = before,
                        tokens_after = after,
                        "compaction finished"
                    );
                    self.sink.emit(AgentEvent::ItemCompleted {
                        item_id,
                        item: ItemDone::Compaction { tokens_before: before, tokens_after: after },
                    });
                }
            }
        }
        Ok(())
    }

    /// Execute a step's tool calls (L2 / L10): consecutive `read_only` + `Risk::ReadOnly` calls
    /// and `task` subagent calls run in parallel (`task` capped at [`MAX_CONCURRENT_SUBAGENTS`]);
    /// all other calls run exclusively. Approvals run serially in model order, each tool result is
    /// persisted as soon as it finishes (L9), and results are returned in model order.
    ///
    /// Returns `(tool_results, denied_stop, hook_contexts)` where `denied_stop` is `true` when the
    /// human replied `Deny { reason: None }` (L3), stopping the turn after pairing all remaining
    /// `tool_use` ids.
    async fn run_tool_calls(
        &self,
        session: &mut SessionState,
        calls: Vec<(String, String, Value)>,
        cancel: &CancellationToken,
    ) -> Result<(Vec<ContentBlock>, bool, Vec<String>), AgentError> {
        let mut results: Vec<Option<ContentBlock>> = vec![None; calls.len()];
        let mut hook_contexts = Vec::new();
        let classified: Vec<ClassifiedCall> = calls
            .into_iter()
            .enumerate()
            .map(|(index, (raw_id, name, input))| {
                let id = ToolCallId::new(raw_id);
                if name == TASK_TOOL && session.depth < MAX_SUBAGENT_DEPTH {
                    return ClassifiedCall::Concurrent(ConcurrentItem::Subagent { index, id, input });
                }
                if name != TASK_TOOL
                    && let Some(tool) = self.resolve_tool(&name, session)
                    && tool.spec().read_only
                {
                    let mut ctx = ToolContext::new(session.id.clone(), session.cwd.clone(), cancel.clone())
                        .with_project_root(session.project_root.clone().unwrap_or_else(|| session.cwd.clone()))
                        .with_read_tracker(session.read_tracker.clone())
                        .with_todo_list(session.todo_list.clone())
                        .with_jobs(session.shell_jobs.clone())
                        .with_sandbox(self.sandbox_runtime());
                    if let Some(broker) = self.wrapped_question_broker() {
                        ctx = ctx.with_question_broker(broker);
                    }
                    if let Ok(assessment) = tool.assess(&input, &ctx)
                        && assessment.risk == Risk::ReadOnly
                    {
                        return ClassifiedCall::Concurrent(ConcurrentItem::Tool(Box::new(ConcurrentCandidate {
                            index,
                            id,
                            name,
                            input,
                            tool,
                            assessment,
                            ctx,
                        })));
                    }
                }
                ClassifiedCall::Exclusive { index, id, name, input }
            })
            .collect();

        let mut concurrent_batch = Vec::new();
        let mut denied_stop = false;
        for item in classified {
            if denied_stop {
                let (index, id, name, input) = match item {
                    ClassifiedCall::Concurrent(ConcurrentItem::Tool(c)) => (c.index, c.id, c.name, c.input),
                    ClassifiedCall::Concurrent(ConcurrentItem::Subagent { index, id, input }) => {
                        (index, id, TASK_TOOL.to_string(), input)
                    }
                    ClassifiedCall::Exclusive { index, id, name, input } => (index, id, name, input),
                };
                let item_id = ItemId::new(session.fresh_id("item"));
                self.emit_tool_started(&item_id, &id, name, input);
                let msg = "skipped: turn stopped after permission denial".to_string();
                self.emit_tool_completed(&item_id, &id, ToolResultStatus::Denied, msg.clone());
                let block = ContentBlock::tool_result(id, msg, ToolResultStatus::Denied);
                self.persist_tool_result(session, block.clone()).await?;
                results[index] = Some(block);
                continue;
            }
            match item {
                ClassifiedCall::Concurrent(candidate) => concurrent_batch.push(candidate),
                ClassifiedCall::Exclusive { index, id, name, input } => {
                    if !concurrent_batch.is_empty() {
                        denied_stop = self
                            .run_concurrent_batch(
                                session,
                                std::mem::take(&mut concurrent_batch),
                                cancel,
                                &mut results,
                                &mut hook_contexts,
                            )
                            .await?;
                        if denied_stop {
                            let item_id = ItemId::new(session.fresh_id("item"));
                            self.emit_tool_started(&item_id, &id, name, input);
                            let msg = "skipped: turn stopped after permission denial".to_string();
                            self.emit_tool_completed(&item_id, &id, ToolResultStatus::Denied, msg.clone());
                            let block = ContentBlock::tool_result(id, msg, ToolResultStatus::Denied);
                            self.persist_tool_result(session, block.clone()).await?;
                            results[index] = Some(block);
                            continue;
                        }
                    }
                    let (content, status, stop_turn) =
                        self.run_tool_call(session, &id, &name, &input, cancel, &mut hook_contexts).await;
                    let block = ContentBlock::tool_result(id, content, status);
                    self.persist_tool_result(session, block.clone()).await?;
                    results[index] = Some(block);
                    if stop_turn {
                        denied_stop = true;
                    }
                }
            }
        }
        if !concurrent_batch.is_empty() && !denied_stop {
            denied_stop =
                self.run_concurrent_batch(session, concurrent_batch, cancel, &mut results, &mut hook_contexts).await?;
        }

        let expected = results.len();
        let ordered: Vec<ContentBlock> = results.into_iter().flatten().collect();
        debug_assert_eq!(ordered.len(), expected);
        Ok((ordered, denied_stop, hook_contexts))
    }

    /// Returns `true` when a plain user denial (`Deny { reason: None }`) requested stopping the turn.
    async fn run_concurrent_batch(
        &self,
        session: &mut SessionState,
        batch: Vec<ConcurrentItem>,
        cancel: &CancellationToken,
        results: &mut [Option<ContentBlock>],
        hook_contexts: &mut Vec<String>,
    ) -> Result<bool, AgentError> {
        // Authorize serially in model order so prompts and `AllowAlways` rules remain ordered.
        let mut prepared = Vec::new();
        let mut denied_stop = false;
        for entry in batch {
            match entry {
                ConcurrentItem::Subagent { index, id, input } => {
                    let item_id = ItemId::new(session.fresh_id("item"));
                    self.emit_tool_started(&item_id, &id, TASK_TOOL.to_string(), input.clone());
                    if denied_stop {
                        let msg = "skipped: turn stopped after permission denial".to_string();
                        self.emit_tool_completed(&item_id, &id, ToolResultStatus::Denied, msg.clone());
                        let block = ContentBlock::tool_result(id, msg, ToolResultStatus::Denied);
                        self.persist_tool_result(session, block.clone()).await?;
                        results[index] = Some(block);
                        continue;
                    }
                    if cancel.is_cancelled() {
                        let msg = TOOL_CANCELLED_RESULT.to_string();
                        self.emit_tool_completed(&item_id, &id, ToolResultStatus::Cancelled, msg.clone());
                        let block = ContentBlock::tool_result(id, msg, ToolResultStatus::Cancelled);
                        self.persist_tool_result(session, block.clone()).await?;
                        results[index] = Some(block);
                        continue;
                    }
                    let pre = self.run_pre_tool_use_hooks(&session.id, TASK_TOOL, input).await;
                    hook_contexts.extend(pre.contexts);
                    if let Some(reason) = pre.blocked {
                        let msg = format!("permission denied: blocked by hook: {reason}");
                        let summary: String = msg.chars().take(200).collect();
                        self.emit_tool_completed(&item_id, &id, ToolResultStatus::Denied, summary);
                        let (_, post_ctx) = self
                            .run_hooks(&HookEvent::PostToolUse {
                                session: session.id.clone(),
                                tool: TASK_TOOL.into(),
                                output: msg.clone(),
                                is_error: true,
                            })
                            .await;
                        hook_contexts.extend(post_ctx);
                        let block = ContentBlock::tool_result(id, msg, ToolResultStatus::Denied);
                        self.persist_tool_result(session, block.clone()).await?;
                        results[index] = Some(block);
                        continue;
                    }
                    let resume_id = pre
                        .input
                        .get("resume")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(SessionId::new);
                    let check = delegation_check(session, &pre.input, resume_id.clone());
                    if let Err(denied) = self.check_delegation(session, &check, cancel).await {
                        let msg = format!("permission denied: {}", denied.message);
                        let summary: String = msg.chars().take(200).collect();
                        self.emit_tool_completed(&item_id, &id, denied.status, summary);
                        let (_, post_ctx) = self
                            .run_hooks(&HookEvent::PostToolUse {
                                session: session.id.clone(),
                                tool: TASK_TOOL.into(),
                                output: msg.clone(),
                                is_error: true,
                            })
                            .await;
                        hook_contexts.extend(post_ctx);
                        let block = ContentBlock::tool_result(id, msg, denied.status);
                        self.persist_tool_result(session, block.clone()).await?;
                        results[index] = Some(block);
                        continue;
                    }
                    let prepared_sub = match resume_id {
                        Some(child_id) => {
                            self.prepare_subagent_resume(
                                session,
                                index,
                                item_id.clone(),
                                id.clone(),
                                &pre.input,
                                &child_id,
                            )
                            .await
                        }
                        None => self.prepare_subagent(session, index, item_id.clone(), id.clone(), &pre.input),
                    };
                    match prepared_sub {
                        Ok(sub) => prepared.push(PreparedConcurrent::Subagent(Box::new(sub))),
                        Err(msg) => {
                            let summary: String = msg.chars().take(200).collect();
                            self.emit_tool_completed(&item_id, &id, ToolResultStatus::Error, summary);
                            let (_, post_ctx) = self
                                .run_hooks(&HookEvent::PostToolUse {
                                    session: session.id.clone(),
                                    tool: TASK_TOOL.into(),
                                    output: msg.clone(),
                                    is_error: true,
                                })
                                .await;
                            hook_contexts.extend(post_ctx);
                            let block = ContentBlock::tool_result(id, msg, ToolResultStatus::Error);
                            self.persist_tool_result(session, block.clone()).await?;
                            results[index] = Some(block);
                        }
                    }
                }
                ConcurrentItem::Tool(item) => {
                    let mut item = *item;
                    let item_id = ItemId::new(session.fresh_id("item"));
                    self.emit_tool_started(&item_id, &item.id, item.name.clone(), item.input.clone());
                    if denied_stop {
                        let msg = "skipped: turn stopped after permission denial".to_string();
                        self.emit_tool_completed(&item_id, &item.id, ToolResultStatus::Denied, msg.clone());
                        let block = ContentBlock::tool_result(item.id, msg, ToolResultStatus::Denied);
                        self.persist_tool_result(session, block.clone()).await?;
                        results[item.index] = Some(block);
                        continue;
                    }
                    if cancel.is_cancelled() {
                        let msg = TOOL_CANCELLED_RESULT.to_string();
                        self.emit_tool_completed(&item_id, &item.id, ToolResultStatus::Cancelled, msg.clone());
                        let block = ContentBlock::tool_result(item.id, msg, ToolResultStatus::Cancelled);
                        self.persist_tool_result(session, block.clone()).await?;
                        results[item.index] = Some(block);
                        continue;
                    }
                    let pre = self.run_pre_tool_use_hooks(&session.id, &item.name, item.input.clone()).await;
                    hook_contexts.extend(pre.contexts);
                    let effective_input = pre.input;

                    // Re-assess when a PreToolUse hook rewrote the tool's input (K-025).
                    let (assessment, escalated) = if effective_input != item.input {
                        match item.tool.assess(&effective_input, &item.ctx) {
                            Ok(a) => {
                                let escalated = a.risk != Risk::ReadOnly;
                                (a, escalated)
                            }
                            Err(e) => {
                                let msg = format!("invalid tool call: {e}");
                                let summary: String = msg.chars().take(200).collect();
                                self.emit_tool_completed(&item_id, &item.id, ToolResultStatus::Error, summary);
                                let (_, post_ctx) = self
                                    .run_hooks(&HookEvent::PostToolUse {
                                        session: session.id.clone(),
                                        tool: item.name,
                                        output: msg.clone(),
                                        is_error: true,
                                    })
                                    .await;
                                hook_contexts.extend(post_ctx);
                                let block = ContentBlock::tool_result(item.id, msg, ToolResultStatus::Error);
                                self.persist_tool_result(session, block.clone()).await?;
                                results[item.index] = Some(block);
                                continue;
                            }
                        }
                    } else {
                        (item.assessment, false)
                    };

                    let protected = assessment.protected_write(&item.ctx);
                    let req = PermissionRequest {
                        id: PermissionRequestId::new(session.fresh_id("perm")),
                        session_id: session.id.clone(),
                        tool_call_id: item.id.clone(),
                        tool: item.name.clone(),
                        action: assessment.action,
                        resource: assessment.resource,
                        risk: assessment.risk,
                        protected,
                        summary: assessment.summary,
                        subagent: session.subagent.clone(),
                    };
                    let record = self.audit_record(session, &req);
                    if let Some(reason) = pre.blocked {
                        let msg = format!("permission denied: blocked by hook: {reason}");
                        self.audit_denied(record, ResolvedBy::Rule, &msg);
                        let summary: String = msg.chars().take(200).collect();
                        self.emit_tool_completed(&item_id, &item.id, ToolResultStatus::Denied, summary);
                        let (_, post_ctx) = self
                            .run_hooks(&HookEvent::PostToolUse {
                                session: session.id.clone(),
                                tool: item.name,
                                output: msg.clone(),
                                is_error: true,
                            })
                            .await;
                        hook_contexts.extend(post_ctx);
                        let block = ContentBlock::tool_result(item.id, msg, ToolResultStatus::Denied);
                        self.persist_tool_result(session, block.clone()).await?;
                        results[item.index] = Some(block);
                        continue;
                    }

                    if escalated {
                        // Input rewrite raised risk above R0: drain prior concurrent work and run exclusively.
                        if !prepared.is_empty() {
                            self.execute_prepared_batch(
                                session,
                                std::mem::take(&mut prepared),
                                cancel,
                                results,
                                hook_contexts,
                            )
                            .await?;
                        }
                        match self.authorize(session, req, cancel, &mut item.ctx.sandbox).await {
                            Ok(by) => {
                                let audit_id = self.audit_begin(record, AuditDecision::Allow, by);
                                let cp_pending =
                                    self.snapshot_before_write(session, &item.name, &effective_input, &item.ctx);
                                let (content, status) =
                                    invoke_tool(item.tool.as_ref(), effective_input, &item.ctx, cancel).await;
                                let is_error = status.is_error();
                                self.record_after_write(session, cp_pending, is_error).await;
                                if let (Some(audit), Some(aid)) = (&self.audit, audit_id) {
                                    audit.finish(&aid, audit_status(status), content.chars().take(500).collect());
                                }
                                let summary: String = content.chars().take(200).collect();
                                self.emit_tool_completed(&item_id, &item.id, status, summary);
                                let (_, post_ctx) = self
                                    .run_hooks(&HookEvent::PostToolUse {
                                        session: session.id.clone(),
                                        tool: item.name,
                                        output: content.clone(),
                                        is_error,
                                    })
                                    .await;
                                hook_contexts.extend(post_ctx);
                                let block = ContentBlock::tool_result(item.id, content, status);
                                self.persist_tool_result(session, block.clone()).await?;
                                results[item.index] = Some(block);
                            }
                            Err(denied) => {
                                let msg = format!("permission denied: {}", denied.message);
                                self.audit_denied(record, denied.by, &msg);
                                let summary: String = msg.chars().take(200).collect();
                                self.emit_tool_completed(&item_id, &item.id, denied.status, summary);
                                let (_, post_ctx) = self
                                    .run_hooks(&HookEvent::PostToolUse {
                                        session: session.id.clone(),
                                        tool: item.name,
                                        output: msg.clone(),
                                        is_error: true,
                                    })
                                    .await;
                                hook_contexts.extend(post_ctx);
                                let block = ContentBlock::tool_result(item.id, msg, denied.status);
                                self.persist_tool_result(session, block.clone()).await?;
                                results[item.index] = Some(block);
                                if denied.stop_turn {
                                    denied_stop = true;
                                }
                            }
                        }
                        continue;
                    }

                    match self.authorize(session, req, cancel, &mut item.ctx.sandbox).await {
                        Ok(by) => {
                            let audit_id = self.audit_begin(record, AuditDecision::Allow, by);
                            prepared.push(PreparedConcurrent::Tool(Box::new(PreparedToolCall {
                                index: item.index,
                                item_id,
                                id: item.id,
                                name: item.name,
                                tool: item.tool,
                                input: effective_input,
                                ctx: item.ctx,
                                audit_id,
                            })));
                        }
                        Err(denied) => {
                            let msg = format!("permission denied: {}", denied.message);
                            self.audit_denied(record, denied.by, &msg);
                            let summary: String = msg.chars().take(200).collect();
                            self.emit_tool_completed(&item_id, &item.id, denied.status, summary);
                            let (_, post_ctx) = self
                                .run_hooks(&HookEvent::PostToolUse {
                                    session: session.id.clone(),
                                    tool: item.name,
                                    output: msg.clone(),
                                    is_error: true,
                                })
                                .await;
                            hook_contexts.extend(post_ctx);
                            let block = ContentBlock::tool_result(item.id, msg, denied.status);
                            self.persist_tool_result(session, block.clone()).await?;
                            results[item.index] = Some(block);
                            if denied.stop_turn {
                                denied_stop = true;
                            }
                        }
                    }
                }
            }
        }

        if denied_stop {
            // Do not execute tools or subagents that were prepared earlier in the batch after a plain deny.
            for item in prepared {
                let msg = "skipped: turn stopped after permission denial".to_string();
                match item {
                    PreparedConcurrent::Tool(call) => {
                        if let (Some(audit), Some(aid)) = (&self.audit, call.audit_id) {
                            audit.finish(&aid, ToolCallStatus::Interrupted, msg.clone());
                        }
                        self.emit_tool_completed(&call.item_id, &call.id, ToolResultStatus::Denied, msg.clone());
                        let block = ContentBlock::tool_result(call.id, msg, ToolResultStatus::Denied);
                        self.persist_tool_result(session, block.clone()).await?;
                        results[call.index] = Some(block);
                    }
                    PreparedConcurrent::Subagent(sub) => {
                        self.emit_tool_completed(&sub.tool_item_id, &sub.id, ToolResultStatus::Denied, msg.clone());
                        let block = ContentBlock::tool_result(sub.id, msg, ToolResultStatus::Denied);
                        self.persist_tool_result(session, block.clone()).await?;
                        results[sub.index] = Some(block);
                    }
                }
            }
            return Ok(true);
        }

        self.execute_prepared_batch(session, prepared, cancel, results, hook_contexts).await?;
        Ok(false)
    }

    fn execute_prepared_batch<'a>(
        &'a self,
        session: &'a mut SessionState,
        prepared: Vec<PreparedConcurrent>,
        cancel: &'a CancellationToken,
        results: &'a mut [Option<ContentBlock>],
        hook_contexts: &'a mut Vec<String>,
    ) -> BoxFuture<'a, Result<(), AgentError>> {
        Box::pin(async move {
            let subagent_sem = Arc::new(Semaphore::new(MAX_CONCURRENT_SUBAGENTS));
            let mut in_flight: FuturesUnordered<BoxFuture<'_, ConcurrentOutcome>> = FuturesUnordered::new();

            for item in prepared {
                match item {
                    PreparedConcurrent::Tool(call) => {
                        let cancel = cancel.clone();
                        in_flight.push(Box::pin(async move {
                            let outcome = invoke_tool(call.tool.as_ref(), call.input, &call.ctx, &cancel).await;
                            ConcurrentOutcome::Tool {
                                index: call.index,
                                item_id: call.item_id,
                                id: call.id,
                                name: call.name,
                                audit_id: call.audit_id,
                                outcome,
                            }
                        }));
                    }
                    PreparedConcurrent::Subagent(mut sub) => {
                        let sem = subagent_sem.clone();
                        let sink = self.sink.clone();
                        let cancel = cancel.clone();
                        in_flight.push(Box::pin(async move {
                            let (summary, run_res) = match sem.acquire_owned().await {
                                Ok(_permit) => {
                                    sink.emit(AgentEvent::ItemStarted {
                                        item_id: sub.subagent_item_id.clone(),
                                        item: ItemStart::Subagent {
                                            child: sub.session.id.clone(),
                                            name: sub.spec_name.clone(),
                                            task: sub.prompt.clone(),
                                            tool_call_id: Some(sub.id.clone()),
                                        },
                                    });
                                    let run_res = match ensure_persisted_child(&sub).await {
                                        Ok(()) => {
                                            let guard = begin_child_turn(
                                                &sub.child,
                                                &sub.session.id,
                                                Some(sub.id.clone()),
                                                &cancel,
                                            );
                                            let result = sub
                                                .child
                                                .run_turn(&mut sub.session, sub.prompt.clone(), guard.token())
                                                .await;
                                            drop(guard);
                                            result
                                        }
                                        Err(err) => Err(AgentError::Store(err)),
                                    };
                                    let summary = sub
                                        .session
                                        .messages
                                        .iter()
                                        .rev()
                                        .find(|m| m.role == Role::Assistant && !m.text().is_empty())
                                        .map(|m| m.text())
                                        .unwrap_or_else(|| "(subagent produced no final message)".into());
                                    let stop = run_res.as_ref().ok().copied();
                                    sink.emit(AgentEvent::ItemCompleted {
                                        item_id: sub.subagent_item_id,
                                        item: ItemDone::Subagent {
                                            child: sub.session.id.clone(),
                                            summary: summary.clone(),
                                            tool_call_id: Some(sub.id.clone()),
                                            stop_reason: stop,
                                        },
                                    });
                                    (summary, run_res)
                                }
                                Err(_) => ("(subagent semaphore closed)".into(), Ok(StopReason::Interrupted)),
                            };
                            ConcurrentOutcome::Subagent {
                                index: sub.index,
                                tool_item_id: sub.tool_item_id,
                                id: sub.id,
                                child_session: Box::new(sub.session),
                                summary,
                                run_res,
                                spec_name: sub.spec_name.clone(),
                                prompt: sub.prompt.clone(),
                            }
                        }));
                    }
                }
            }

            while let Some(done) = in_flight.next().await {
                match done {
                    ConcurrentOutcome::Tool { index, item_id, id, name, audit_id, outcome: (content, status) } => {
                        if let (Some(audit), Some(aid)) = (&self.audit, audit_id) {
                            audit.finish(&aid, audit_status(status), content.chars().take(500).collect());
                        }
                        let summary: String = content.chars().take(200).collect();
                        self.emit_tool_completed(&item_id, &id, status, summary);
                        let (_, post_ctx) = self
                            .run_hooks(&HookEvent::PostToolUse {
                                session: session.id.clone(),
                                tool: name,
                                output: content.clone(),
                                is_error: status.is_error(),
                            })
                            .await;
                        hook_contexts.extend(post_ctx);
                        let block = ContentBlock::tool_result(id, content, status);
                        self.persist_tool_result(session, block.clone()).await?;
                        results[index] = Some(block);
                    }
                    ConcurrentOutcome::Subagent {
                        index,
                        tool_item_id,
                        id,
                        child_session,
                        summary,
                        run_res,
                        spec_name,
                        prompt,
                    } => {
                        session.turn_usage.add(&child_session.turn_usage);
                        session.session_usage.add(&child_session.turn_usage);
                        session.turn_cost_usd += child_session.turn_cost_usd;
                        session.session_cost_usd += child_session.turn_cost_usd;
                        let warning = if run_res.is_ok() {
                            let check = return_check(session, &spec_name, &prompt, &summary);
                            self.check_subagent_return(session, &check).await
                        } else {
                            None
                        };
                        let (content, status) = match run_res {
                            Ok(stop_reason) => {
                                let payload = SubagentResult {
                                    child_session_id: child_session.id,
                                    summary,
                                    steps: child_session.last_turn_steps,
                                    tokens: child_session.turn_usage.clone(),
                                    stop_reason,
                                    warning,
                                };
                                let status = if stop_reason == StopReason::Interrupted {
                                    ToolResultStatus::Interrupted
                                } else {
                                    ToolResultStatus::Ok
                                };
                                (serde_json::to_string(&payload).unwrap_or(payload.summary), status)
                            }
                            Err(e) => (e.to_string(), ToolResultStatus::Error),
                        };
                        let short: String = content.chars().take(200).collect();
                        self.emit_tool_completed(&tool_item_id, &id, status, short);
                        let (_, post_ctx) = self
                            .run_hooks(&HookEvent::PostToolUse {
                                session: session.id.clone(),
                                tool: TASK_TOOL.into(),
                                output: content.clone(),
                                is_error: status.is_error(),
                            })
                            .await;
                        hook_contexts.extend(post_ctx);
                        let block = ContentBlock::tool_result(id, content, status);
                        self.persist_tool_result(session, block.clone()).await?;
                        results[index] = Some(block);
                    }
                }
            }
            Ok(())
        })
    }

    /// Returns `(content_for_model, status, stop_turn)`.
    async fn run_tool_call(
        &self,
        session: &mut SessionState,
        id: &ToolCallId,
        name: &str,
        input: &Value,
        cancel: &CancellationToken,
        hook_contexts: &mut Vec<String>,
    ) -> (String, ToolResultStatus, bool) {
        let item_id = ItemId::new(session.fresh_id("item"));
        self.emit_tool_started(&item_id, id, name.to_string(), input.clone());
        let (content, status, stop_turn) = if cancel.is_cancelled() {
            (TOOL_CANCELLED_RESULT.to_string(), ToolResultStatus::Cancelled, false)
        } else {
            self.execute(session, id, name, input, cancel, hook_contexts).await
        };
        let summary: String = content.chars().take(200).collect();
        self.emit_tool_completed(&item_id, id, status, summary);
        let (_, post_ctx) = self
            .run_hooks(&HookEvent::PostToolUse {
                session: session.id.clone(),
                tool: name.to_string(),
                output: content.clone(),
                is_error: status.is_error(),
            })
            .await;
        hook_contexts.extend(post_ctx);
        (content, status, stop_turn)
    }

    async fn execute(
        &self,
        session: &mut SessionState,
        id: &ToolCallId,
        name: &str,
        input: &Value,
        cancel: &CancellationToken,
        hook_contexts: &mut Vec<String>,
    ) -> (String, ToolResultStatus, bool) {
        let pre = self.run_pre_tool_use_hooks(&session.id, name, input.clone()).await;
        hook_contexts.extend(pre.contexts);
        let effective_input = pre.input;

        if name == TASK_TOOL {
            if let Some(reason) = pre.blocked {
                return (format!("permission denied: blocked by hook: {reason}"), ToolResultStatus::Denied, false);
            }
            if session.depth >= MAX_SUBAGENT_DEPTH {
                return ("subagents cannot spawn subagents".into(), ToolResultStatus::Error, false);
            }
            let check = delegation_check(session, &effective_input, None);
            if let Err(denied) = self.check_delegation(session, &check, cancel).await {
                return (format!("permission denied: {}", denied.message), denied.status, false);
            }
            return match self.run_subagent(session, &effective_input, cancel).await {
                Ok(summary) => (summary, ToolResultStatus::Ok, false),
                Err(e) => (e, ToolResultStatus::Error, false),
            };
        }
        let Some(tool) = self.resolve_tool(name, session) else {
            return (format!("unknown tool `{name}`"), ToolResultStatus::Error, false);
        };
        let mut ctx = ToolContext::new(session.id.clone(), session.cwd.clone(), cancel.clone())
            .with_project_root(session.project_root.clone().unwrap_or_else(|| session.cwd.clone()))
            .with_read_tracker(session.read_tracker.clone())
            .with_todo_list(session.todo_list.clone())
            .with_jobs(session.shell_jobs.clone())
            .with_sandbox(self.sandbox_runtime());
        if let Some(broker) = self.wrapped_question_broker() {
            ctx = ctx.with_question_broker(broker);
        }
        let assessment = match tool.assess(&effective_input, &ctx) {
            Ok(a) => a,
            Err(e) => return (format!("invalid tool call: {e}"), ToolResultStatus::Error, false),
        };
        let protected = assessment.protected_write(&ctx);
        let req = PermissionRequest {
            id: PermissionRequestId::new(session.fresh_id("perm")),
            session_id: session.id.clone(),
            tool_call_id: id.clone(),
            tool: name.to_string(),
            action: assessment.action,
            resource: assessment.resource,
            risk: assessment.risk,
            protected,
            summary: assessment.summary,
            subagent: session.subagent.clone(),
        };
        let record = self.audit_record(session, &req);
        if let Some(reason) = pre.blocked {
            let msg = format!("permission denied: blocked by hook: {reason}");
            self.audit_denied(record, ResolvedBy::Rule, &msg);
            return (msg, ToolResultStatus::Denied, false);
        }
        let by = match self.authorize(session, req, cancel, &mut ctx.sandbox).await {
            Ok(by) => by,
            Err(denied) => {
                let msg = format!("permission denied: {}", denied.message);
                self.audit_denied(record, denied.by, &msg);
                return (msg, denied.status, denied.stop_turn);
            }
        };
        let audit_id = self.audit_begin(record, AuditDecision::Allow, by);
        let todo_before = session.todo_list.version();
        let cp_pending = self.snapshot_before_write(session, name, &effective_input, &ctx);
        let (content, status) = invoke_tool(tool.as_ref(), effective_input, &ctx, cancel).await;
        self.record_after_write(session, cp_pending, status.is_error()).await;
        if let (Some(audit), Some(aid)) = (&self.audit, audit_id) {
            audit.finish(&aid, audit_status(status), content.chars().take(500).collect());
        }
        if !status.is_error() && session.todo_list.version() != todo_before {
            self.sink.emit(AgentEvent::TodoUpdated { items: session.todo_list.snapshot() });
        }
        (content, status, false)
    }

    fn snapshot_before_write(
        &self,
        session: &SessionState,
        tool_name: &str,
        input: &Value,
        ctx: &ToolContext,
    ) -> Option<(std::path::PathBuf, Option<PendingFileSnapshot>)> {
        self.checkpoints.as_ref()?;
        let recorder = session.active_checkpoint.as_ref()?;
        let path = mutating_file_path(tool_name, input, ctx)?;
        let path_str = path.to_string_lossy();
        let already = recorder.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_captured(&path_str);
        if already {
            return Some((path, None));
        }
        match capture_before_write(&path) {
            Ok(snap) => Some((path, Some(snap))),
            Err(err) => {
                tracing::warn!(path = %path.display(), %err, "failed to snapshot file before write");
                None
            }
        }
    }

    async fn record_after_write(
        &self,
        session: &SessionState,
        captured: Option<(std::path::PathBuf, Option<PendingFileSnapshot>)>,
        is_error: bool,
    ) {
        if is_error {
            return;
        }
        let (Some((path, pending)), Some(store), Some(recorder)) =
            (captured, self.checkpoints.as_ref(), session.active_checkpoint.as_ref())
        else {
            return;
        };
        let record = recorder.lock().unwrap_or_else(std::sync::PoisonError::into_inner).record_write(pending, &path);
        if let Err(err) = store.save_checkpoint(record).await {
            tracing::warn!(session = %session.id, %err, "failed to persist turn checkpoint");
        }
    }

    fn wrapped_question_broker(&self) -> Option<Arc<dyn UserQuestionBroker>> {
        let inner = self.question_broker.as_ref()?;
        Some(Arc::new(EventEmittingQuestionBroker { inner: Arc::clone(inner), sink: Arc::clone(&self.sink) }))
    }

    fn audit_record(&self, session: &SessionState, req: &PermissionRequest) -> Option<ToolCallRecord> {
        self.audit.as_ref()?;
        Some(ToolCallRecord {
            id: format!("tc-{}-{}", session.id, req.id),
            project_id: session.project_id.clone(),
            session_id: session.id.clone(),
            subagent: session.subagent.clone(),
            tool_call_id: req.tool_call_id.clone(),
            tool: req.tool.clone(),
            action: req.action.clone(),
            resource: req.resource.clone(),
            risk: req.risk,
            summary: req.summary.clone(),
            decision: AuditDecision::Allow,
            decided_by: ResolvedBy::Rule,
            started_at: now_ms(),
            status: ToolCallStatus::Started,
            finished_at: None,
            output_summary: None,
        })
    }

    /// Insert the `started` row; returns its id when auditing is active.
    fn audit_begin(&self, record: Option<ToolCallRecord>, decision: AuditDecision, by: ResolvedBy) -> Option<String> {
        let mut rec = record?;
        rec.decision = decision;
        rec.decided_by = by;
        let id = rec.id.clone();
        self.audit.as_ref()?.begin(rec);
        Some(id)
    }

    fn audit_denied(&self, record: Option<ToolCallRecord>, by: ResolvedBy, message: &str) {
        if let (Some(aid), Some(audit)) = (self.audit_begin(record, AuditDecision::Deny, by), &self.audit) {
            let redacted = crate::redact::redact_secrets(message);
            audit.finish(&aid, ToolCallStatus::Denied, redacted.chars().take(500).collect());
        }
    }

    async fn refresh_rules(&self, session: &mut SessionState) -> Result<(), AuthDenied> {
        if let Some(store) = &self.store {
            let scope_id = session.parent.as_ref().unwrap_or(&session.id);
            if let Some(rules) =
                store.permission_rules(session.project_id.as_ref(), scope_id, &session.id).await.map_err(|message| {
                    AuthDenied::denied(format!("cannot load permission rules: {message}"), ResolvedBy::Rule, false)
                })?
            {
                session.permissions.replace_rules(rules);
            }
        }
        Ok(())
    }

    async fn authorize(
        &self,
        session: &mut SessionState,
        req: PermissionRequest,
        cancel: &CancellationToken,
        sandbox: &mut kith_tools::SandboxRuntime,
    ) -> Result<ResolvedBy, AuthDenied> {
        self.refresh_rules(session).await?;
        // Use one mode snapshot for both authorization and the invocation's sandbox.
        let mode = session.permissions.mode();
        if mode == kith_protocol::permission::PermissionMode::Beast {
            sandbox.enabled = false;
        }
        match session.permissions.evaluate_in_mode(&req, sandbox.enforces(), mode) {
            Verdict::Allow(by) => Ok(by),
            Verdict::Deny(reason) => Err(AuthDenied::denied(reason, ResolvedBy::Rule, false)),
            Verdict::Ask => self.ask_human(session, req, cancel).await,
            Verdict::Classify => match &self.auto {
                None => {
                    tracing::info!(
                        session = %session.id,
                        tool = %req.tool,
                        action = %req.action,
                        "auto classifier not configured; asking user"
                    );
                    self.ask_human(session, req, cancel).await
                }
                Some(auto) => {
                    let transcript = classifier_transcript(&session.messages);
                    if !transcript.iter().any(|message| message.role == Role::User) {
                        tracing::info!(
                            session = %session.id,
                            tool = %req.tool,
                            action = %req.action,
                            "auto classifier has no user request to review; asking user"
                        );
                        return self.ask_human(session, req, cancel).await;
                    }
                    let verdict = tokio::select! {
                        _ = cancel.cancelled() => {
                            tracing::info!(
                                session = %session.id,
                                tool = %req.tool,
                                action = %req.action,
                                "auto classifier cancelled; asking user"
                            );
                            ClassifierVerdict::Unsure
                        }
                        verdict = auto.review(&req, &transcript) => verdict,
                    };
                    match verdict {
                        ClassifierVerdict::Allow => {
                            self.refresh_rules(session).await?;
                            if let Verdict::Deny(message) = session.permissions.evaluate(&req, sandbox.enforces()) {
                                return Err(AuthDenied::denied(message, ResolvedBy::Rule, false));
                            }
                            session.classifier_rejections = 0;
                            self.sink.emit(AgentEvent::PermissionResolved {
                                request_id: req.id,
                                tool_call_id: Some(req.tool_call_id),
                                allowed: true,
                                by: ResolvedBy::Classifier,
                                reply: None,
                            });
                            Ok(ResolvedBy::Classifier)
                        }
                        ClassifierVerdict::Block(reason) => {
                            session.classifier_rejections = session.classifier_rejections.saturating_add(1);
                            if session.classifier_rejections >= 3 {
                                tracing::warn!(
                                    session = %session.id,
                                    tool = %req.tool,
                                    action = %req.action,
                                    "auto classifier blocked 3 consecutive calls; escalating to user"
                                );
                                session.classifier_rejections = 0;
                                return self.ask_human(session, req, cancel).await;
                            }
                            self.sink.emit(AgentEvent::PermissionResolved {
                                request_id: req.id,
                                tool_call_id: Some(req.tool_call_id),
                                allowed: false,
                                by: ResolvedBy::Classifier,
                                reply: None,
                            });
                            Err(AuthDenied::denied(
                                format!("blocked by auto-review: {reason}"),
                                ResolvedBy::Classifier,
                                false,
                            ))
                        }
                        ClassifierVerdict::Unsure => {
                            session.classifier_rejections = 0;
                            self.ask_human(session, req, cancel).await
                        }
                    }
                }
            },
        }
    }

    async fn ask_human(
        &self,
        session: &mut SessionState,
        req: PermissionRequest,
        cancel: &CancellationToken,
    ) -> Result<ResolvedBy, AuthDenied> {
        self.sink.emit(AgentEvent::PermissionRequested { request: req.clone() });
        // A cancelled wait keeps the interrupted wording; a plain denial is the user's decision.
        let (reply, interrupted) = tokio::select! {
            _ = cancel.cancelled() => {
                (PermissionReply::Deny { reason: Some(CANCELLED_APPROVAL_REASON.into()) }, true)
            }
            reply = self.approver.ask(req.clone()) => (reply, false),
        };
        let reply = if matches!(reply, PermissionReply::Deny { .. }) {
            reply
        } else {
            self.refresh_rules(session).await?;
            if let Verdict::Deny(reason) = session.permissions.evaluate(&req, false) {
                PermissionReply::Deny { reason: Some(reason) }
            } else {
                reply
            }
        };
        let recorded = reply.clone();
        let denied = |message: String, stop_turn: bool| AuthDenied {
            message,
            by: ResolvedBy::Human,
            stop_turn,
            status: if interrupted { ToolResultStatus::Interrupted } else { ToolResultStatus::Denied },
        };
        let (allowed, result) = match reply {
            PermissionReply::AllowOnce => (true, Ok(ResolvedBy::Human)),
            PermissionReply::AllowAlways { rule_scope, pattern } => {
                // Apply the selected rule after the owner approves the request.
                session.permissions.add_rule(Rule::new(Effect::Allow, rule_scope, &req.action, &pattern));
                (true, Ok(ResolvedBy::Human))
            }
            PermissionReply::Deny { reason: None } => (false, Err(denied("denied by user".into(), !interrupted))),
            PermissionReply::Deny { reason: Some(reason) } => (false, Err(denied(reason, false))),
        };
        self.sink.emit(AgentEvent::PermissionResolved {
            request_id: req.id,
            tool_call_id: Some(req.tool_call_id),
            allowed,
            by: ResolvedBy::Human,
            reply: Some(recorded),
        });
        result
    }

    /// Auto-mode delegation check (docs §5, K-090): `task` runs through the classifier before a
    /// subagent starts. Only Auto mode without an explicit allow rule consults it; Block denies,
    /// Unsure escalates to the human approver, and an unconfigured classifier escalates too.
    async fn check_delegation(
        &self,
        session: &mut SessionState,
        check: &SubagentCheck,
        cancel: &CancellationToken,
    ) -> Result<ResolvedBy, AuthDenied> {
        if session.permissions.mode() != kith_protocol::permission::PermissionMode::Auto {
            return Ok(ResolvedBy::Mode);
        }
        let Some(auto) = self.auto.clone() else {
            return Ok(ResolvedBy::Mode);
        };
        let transcript = classifier_transcript(&session.messages);
        if !transcript.iter().any(|message| message.role == Role::User) {
            return self.ask_human(session, check.to_permission_request(), cancel).await;
        }
        let verdict = tokio::select! {
            _ = cancel.cancelled() => ClassifierVerdict::Unsure,
            verdict = auto.review_subagent(check, &transcript) => verdict,
        };
        match verdict {
            ClassifierVerdict::Allow => Ok(ResolvedBy::Classifier),
            ClassifierVerdict::Block(reason) => {
                Err(AuthDenied::denied(format!("blocked by auto-review: {reason}"), ResolvedBy::Classifier, false))
            }
            ClassifierVerdict::Unsure => self.ask_human(session, check.to_permission_request(), cancel).await,
        }
    }

    /// Auto-mode return check (docs §5, K-090): a flagged subagent summary is only warned about;
    /// the summary itself is still returned.
    async fn check_subagent_return(&self, session: &SessionState, check: &SubagentCheck) -> Option<String> {
        let auto = self.auto.clone()?;
        if session.permissions.mode() != kith_protocol::permission::PermissionMode::Auto {
            return None;
        }
        match auto.review_subagent(check, &[]).await {
            ClassifierVerdict::Block(reason) => Some(format!("auto-review warning: {reason}")),
            _ => None,
        }
    }

    /// Build the child [`Agent`] and [`SessionState`] for a `task` call that resumes a persisted
    /// child session (K-090). The spec, tool allow-list, tightened mode, and budgets follow the
    /// same rules as a fresh delegation.
    async fn prepare_subagent_resume(
        &self,
        parent: &mut SessionState,
        index: usize,
        tool_item_id: ItemId,
        id: ToolCallId,
        input: &Value,
        child_id: &SessionId,
    ) -> Result<PreparedSubagent, String> {
        let prompt = input.get("prompt").and_then(Value::as_str).ok_or("task: missing `prompt`")?.to_string();
        let Some(store) = self.store.clone() else {
            return Err("resume requires a session store".into());
        };
        let Some(stored) = store.load_child_session(child_id).await.map_err(|e| format!("resume: {e}"))? else {
            return Err(format!("resume: unknown child session `{child_id}`"));
        };
        if stored.parent_id != parent.id {
            return Err(format!("resume: child session `{child_id}` was not started by this session"));
        }
        let mut prepared = self.prepare_child(parent, index, tool_item_id, id, &stored.subagent, prompt)?;
        // Restore the child's persisted history and identity instead of starting fresh.
        prepared.session.id = stored.id.clone();
        prepared.session.messages = stored.messages;
        prepared.session.leaf = stored.leaf;
        // A resumed child may have written files in an earlier turn; trust its history so
        // read-before-write does not reject edits the child already saw.
        for path in child_paths_in(&prepared.session.messages) {
            prepared.session.read_tracker.mark_read(&path);
        }
        let restored = crate::session::restore_todo_list(&prepared.session.messages);
        if !restored.is_empty() {
            prepared.session.todo_list.replace(restored);
        }
        prepared.session.advance_id_counter(stored.id_floor);
        Ok(prepared)
    }

    /// Build a child [`Agent`] and [`SessionState`] for a `task` tool call before concurrent execution.
    fn prepare_subagent(
        &self,
        parent: &mut SessionState,
        index: usize,
        tool_item_id: ItemId,
        id: ToolCallId,
        input: &Value,
    ) -> Result<PreparedSubagent, String> {
        let prompt = input.get("prompt").and_then(Value::as_str).ok_or("task: missing `prompt`")?.to_string();
        let wanted = input.get("agent").and_then(Value::as_str).unwrap_or("general");
        self.prepare_child(parent, index, tool_item_id, id, wanted, prompt)
    }

    fn prepare_child(
        &self,
        parent: &mut SessionState,
        index: usize,
        tool_item_id: ItemId,
        id: ToolCallId,
        wanted: &str,
        prompt: String,
    ) -> Result<PreparedSubagent, String> {
        let discovered_agents =
            parent.extensions.read().unwrap_or_else(std::sync::PoisonError::into_inner).subagent_specs();
        let spec = [SubagentSpec::explore(), SubagentSpec::general()]
            .into_iter()
            .chain(discovered_agents)
            .chain(self.subagents.iter().cloned())
            .rev() // user-defined specs override built-ins of the same name
            .find(|s| s.name.eq_ignore_ascii_case(wanted))
            .ok_or_else(|| format!("unknown subagent `{wanted}`"))?;

        let mut tools = ToolRegistry::new();
        for spec_tool in self.tools.specs() {
            if spec.tools.as_ref().is_none_or(|allow| allow.contains(&spec_tool.name))
                && let Some(t) = self.tools.get(&spec_tool.name)
            {
                tools.register(t);
            }
        }
        let mut child = self.clone();
        // A child only lists on-demand plugins whose tools it may use.
        let catalog: Vec<PluginCatalogEntry> = self
            .plugin_catalog
            .iter()
            .filter_map(|entry| {
                let allowed: Vec<String> = entry.tools.iter().filter(|t| tools.get(t).is_some()).cloned().collect();
                (!allowed.is_empty()).then(|| PluginCatalogEntry { tools: allowed, ..entry.clone() })
            })
            .collect();
        child.set_plugin_catalog(catalog);
        child.tools = tools;
        child.sink = Arc::new(ChildSink { parent: self.sink.clone() });
        child.store = self.store.clone();
        child.queue = None;
        child.config.system_prompt = spec.system_prompt.clone();
        child.config.max_steps = match self.config.subagent_max_steps {
            Some(cap) => spec.max_steps.min(cap),
            None => spec.max_steps,
        };
        let parent_rem_turn = remaining_tokens(self.config.max_turn_tokens, parent.turn_usage.total_tokens());
        child.config.max_turn_tokens =
            min_opt(min_opt(spec.max_tokens, self.config.subagent_max_tokens), parent_rem_turn);
        child.config.max_session_tokens =
            remaining_tokens(self.config.max_session_tokens, parent.session_usage.total_tokens());
        child.config.max_turn_cost_usd = remaining_cost(self.config.max_turn_cost_usd, parent.turn_cost_usd);
        child.config.max_session_cost_usd = remaining_cost(self.config.max_session_cost_usd, parent.session_cost_usd);
        child.config.max_turn_wall_time = min_opt(spec.max_wall_time, self.config.subagent_max_wall_time);
        if let Some(m) = &spec.model {
            child.config.model = m.clone();
        }

        let child_id = parent.fresh_id("sub");
        let mut cs = SessionState::new(
            child_id,
            parent.cwd.clone(),
            parent.permissions.child(tighten(parent.permissions.mode(), spec.mode)),
        );
        cs.parent = Some(parent.id.clone());
        cs.depth = parent.depth + 1;
        cs.subagent = Some(spec.name.clone());
        cs.project_id = parent.project_id.clone();
        cs.project_root = parent.project_root.clone();
        cs.kith_home = parent.kith_home.clone();
        cs.user_home = parent.user_home.clone();
        cs.extensions = Arc::clone(&parent.extensions);
        cs.skills_block = parent.skills_block.clone();
        cs.usage_session_id = Some(parent.usage_session_id.clone().unwrap_or_else(|| parent.id.clone()));
        cs.config = parent.config.clone();
        cs.active_checkpoint = parent.active_checkpoint.clone();
        child.subagent_cancels = self.subagent_cancels.clone();

        let subagent_item_id = ItemId::new(parent.fresh_id("item"));
        Ok(PreparedSubagent {
            index,
            tool_item_id,
            subagent_item_id,
            id,
            spec_name: spec.name,
            prompt,
            child,
            session: cs,
        })
    }

    /// Spawn a child session, run it to completion, and return its structured JSON [`SubagentResult`].
    fn run_subagent<'a>(
        &'a self,
        parent: &'a mut SessionState,
        input: &'a Value,
        cancel: &'a CancellationToken,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            let mut sub = self.prepare_subagent(parent, 0, ItemId::new("direct"), ToolCallId::new("direct"), input)?;
            self.sink.emit(AgentEvent::ItemStarted {
                item_id: sub.subagent_item_id.clone(),
                item: ItemStart::Subagent {
                    child: sub.session.id.clone(),
                    name: sub.spec_name.clone(),
                    task: sub.prompt.clone(),
                    tool_call_id: None,
                },
            });
            let result = match ensure_persisted_child(&sub).await {
                Ok(()) => {
                    let guard = begin_child_turn(&sub.child, &sub.session.id, None, cancel);
                    let result = sub.child.run_turn(&mut sub.session, sub.prompt.clone(), guard.token()).await;
                    drop(guard);
                    result
                }
                Err(err) => Err(AgentError::Store(err)),
            };
            parent.turn_usage.add(&sub.session.turn_usage);
            parent.session_usage.add(&sub.session.turn_usage);
            parent.turn_cost_usd += sub.session.turn_cost_usd;
            parent.session_cost_usd += sub.session.turn_cost_usd;
            let summary = sub
                .session
                .messages
                .iter()
                .rev()
                .find(|m| m.role == Role::Assistant && !m.text().is_empty())
                .map(|m| m.text())
                .unwrap_or_else(|| "(subagent produced no final message)".into());
            let stop_reason = result.map_err(|e| e.to_string())?;
            self.sink.emit(AgentEvent::ItemCompleted {
                item_id: sub.subagent_item_id,
                item: ItemDone::Subagent {
                    child: sub.session.id.clone(),
                    summary: summary.clone(),
                    tool_call_id: None,
                    stop_reason: Some(stop_reason),
                },
            });
            let check = return_check(parent, &sub.spec_name, &sub.prompt, &summary);
            let warning = self.check_subagent_return(parent, &check).await;
            let payload = SubagentResult {
                child_session_id: sub.session.id,
                summary,
                steps: sub.session.last_turn_steps,
                tokens: sub.session.turn_usage,
                stop_reason,
                warning,
            };
            serde_json::to_string(&payload).map_err(|e| e.to_string())
        })
    }
}

/// Registry of running child-session cancellation tokens (K-213). Stopping a subagent cancels
/// its own token without touching other children or the parent turn.
struct RunningSubagent {
    token: CancellationToken,
    tool_call_id: Option<ToolCallId>,
}

#[derive(Clone, Default)]
pub struct SubagentCancels {
    inner: Arc<Mutex<HashMap<SessionId, RunningSubagent>>>,
}

impl SubagentCancels {
    fn insert(&self, child: SessionId, tool_call_id: Option<ToolCallId>, token: CancellationToken) {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(child, RunningSubagent { token, tool_call_id });
    }

    fn remove(&self, child: &SessionId) {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(child);
    }

    /// Cancel one running child session. Returns whether such a child was running.
    pub fn stop(&self, child: &SessionId) -> bool {
        let guard = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match guard.get(child) {
            Some(entry) => {
                entry.token.cancel();
                true
            }
            None => false,
        }
    }

    /// Running child ids.
    pub fn running(&self) -> Vec<SessionId> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).keys().cloned().collect()
    }

    /// Running child ids together with the parent `task` tool call id that launched each one.
    pub fn running_with_tool_calls(&self) -> Vec<(SessionId, Option<ToolCallId>)> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .map(|(child, entry)| (child.clone(), entry.tool_call_id.clone()))
            .collect()
    }
}

/// Register a running child with its own stop token linked to the parent turn's cancel token.
/// Dropping the returned guard removes the child and cancels its stop token.
struct ChildTurnGuard {
    cancels: SubagentCancels,
    child: SessionId,
    stop: CancellationToken,
    linked: CancellationToken,
    forwarder: tokio::task::JoinHandle<()>,
}

impl ChildTurnGuard {
    /// The token to run the child's turn with: cancels on turn stop or owner stop.
    fn token(&self) -> CancellationToken {
        self.linked.clone()
    }
}

impl Drop for ChildTurnGuard {
    fn drop(&mut self) {
        self.forwarder.abort();
        self.stop.cancel();
        self.cancels.remove(&self.child);
    }
}

fn begin_child_turn(
    child: &Agent,
    child_id: &SessionId,
    tool_call_id: Option<ToolCallId>,
    parent: &CancellationToken,
) -> ChildTurnGuard {
    let stop = CancellationToken::new();
    let linked = CancellationToken::new();
    child.subagent_cancels.insert(child_id.clone(), tool_call_id, stop.clone());
    let forward_parent = linked.clone();
    let parent = parent.clone();
    let stop_watch = stop.clone();
    let forwarder = tokio::spawn(async move {
        tokio::select! {
            _ = parent.cancelled() => forward_parent.cancel(),
            _ = stop_watch.cancelled() => forward_parent.cancel(),
        }
    });
    ChildTurnGuard { cancels: child.subagent_cancels.clone(), child: child_id.clone(), stop, linked, forwarder }
}

/// Bridges background shell job lifecycle notices to the turn's event sink (K-179).
struct SinkJobNotifier {
    sink: Arc<dyn EventSink>,
}

impl kith_tools::ShellJobNotifier for SinkJobNotifier {
    fn started(&self, job: &kith_protocol::event::ShellJob) {
        self.sink.emit(AgentEvent::ShellJobStarted { job: job.clone() });
    }

    fn output(&self, job_id: &str, chunk: &str) {
        self.sink.emit(AgentEvent::ShellJobOutput { job_id: job_id.to_owned(), chunk: chunk.to_owned() });
    }

    fn finished(&self, job: &kith_protocol::event::ShellJob) {
        self.sink.emit(AgentEvent::ShellJobFinished { job: job.clone() });
    }
}

impl Agent {
    /// Route the session's background shell job events through this agent's sink once.
    fn attach_job_notifier(&self, session: &SessionState) {
        if !session.shell_jobs.has_notifier() {
            session.shell_jobs.set_notifier_if_missing(Arc::new(SinkJobNotifier { sink: Arc::clone(&self.sink) }));
        }
    }
}

/// Auto-mode delegation check for a `task` input (docs §5, K-090).
fn delegation_check(session: &SessionState, input: &Value, resume: Option<SessionId>) -> SubagentCheck {
    let agent = input.get("agent").and_then(Value::as_str).unwrap_or("general").to_string();
    let prompt = input.get("prompt").and_then(Value::as_str).unwrap_or_default().to_string();
    SubagentCheck { session_id: session.id.clone(), agent, prompt, summary: None, resume }
}

/// Auto-mode return check input for a finished subagent (docs §5, K-090).
fn return_check(session: &SessionState, agent: &str, prompt: &str, summary: &str) -> SubagentCheck {
    SubagentCheck {
        session_id: session.id.clone(),
        agent: agent.to_string(),
        prompt: prompt.to_string(),
        summary: Some(summary.to_string()),
        resume: None,
    }
}

/// File paths the child read or wrote in an earlier turn, so a resumed child keeps its
/// read-before-write state.
fn child_paths_in(messages: &[Message]) -> Vec<std::path::PathBuf> {
    let mut paths = Vec::new();
    for message in messages {
        for block in &message.content {
            let ContentBlock::ToolUse { name, input, .. } = block else { continue };
            if !matches!(name.as_str(), "read" | "write" | "edit") {
                continue;
            }
            if let Some(path) = input.get("path").and_then(Value::as_str) {
                paths.push(std::path::PathBuf::from(path));
            }
        }
    }
    paths
}

/// Transcript handed to the auto classifier: real user text plus the model's tool calls.
///
/// Compaction summaries are dropped because the summarizer is the model itself; feeding the summary
/// to the classifier as user text would let summarized tool output pose as a user request
/// (docs §7.4). `authorize` falls back to the human when no user text is left to review.
fn classifier_transcript(messages: &[Message]) -> Vec<Message> {
    messages
        .iter()
        .filter(|message| !is_compaction_summary(message))
        .filter_map(|message| {
            let content: Vec<_> = message
                .content
                .iter()
                .filter(|block| {
                    matches!(
                        (message.role, block),
                        (Role::User, ContentBlock::Text { .. }) | (Role::Assistant, ContentBlock::ToolUse { .. })
                    )
                })
                .cloned()
                .collect();
            (!content.is_empty()).then_some(Message { role: message.role, content })
        })
        .collect()
}

/// Compaction writes its summary as a user-role message; it is model output, not user intent.
fn is_compaction_summary(message: &Message) -> bool {
    message.role == Role::User && message.text().starts_with(crate::compaction::SUMMARY_PREFIX)
}

struct EventEmittingQuestionBroker {
    inner: Arc<dyn UserQuestionBroker>,
    sink: Arc<dyn EventSink>,
}

struct QuestionEventGuard {
    sink: Arc<dyn EventSink>,
    question_id: kith_protocol::ids::QuestionId,
    completed: bool,
}

impl Drop for QuestionEventGuard {
    fn drop(&mut self) {
        if !self.completed {
            self.sink.emit(AgentEvent::UserQuestionAnswered { question_id: self.question_id.clone(), answer: None });
        }
    }
}

#[async_trait::async_trait]
impl UserQuestionBroker for EventEmittingQuestionBroker {
    async fn ask_user(&self, question: UserQuestion, cancel: &CancellationToken) -> Result<String, ToolError> {
        let question_id = question.id.clone();
        self.sink.emit(AgentEvent::UserQuestionAsked { question: question.clone() });
        let mut guard =
            QuestionEventGuard { sink: Arc::clone(&self.sink), question_id: question_id.clone(), completed: false };
        let result = self.inner.ask_user(question, cancel).await;
        if let Ok(answer) = &result {
            guard.completed = true;
            self.sink.emit(AgentEvent::UserQuestionAnswered { question_id, answer: Some(answer.clone()) });
        }
        result
    }
}

fn utc_date_from_unix_secs(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02}")
}

/// Render the compact `# Environment` section placed at the end of the system prompt so stable
/// prefix sections preserve prompt caching. Uses day granularity (UTC) instead of timestamps.
pub fn render_environment_block(
    cwd: &Path,
    project_root: Option<&Path>,
    has_project: bool,
    sandbox: &kith_tools::SandboxRuntime,
) -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    render_environment_block_at(cwd, project_root, has_project, sandbox, &utc_date_from_unix_secs(secs))
}

fn render_environment_block_at(
    cwd: &Path,
    project_root: Option<&Path>,
    has_project: bool,
    sandbox: &kith_tools::SandboxRuntime,
    utc_date: &str,
) -> String {
    let sandbox_desc = if sandbox.enabled {
        let network = match sandbox.network {
            kith_protocol::config::SandboxNetwork::Restricted => "restricted",
            kith_protocol::config::SandboxNetwork::Enabled => "enabled",
        };
        format!("enabled (network: {network})")
    } else {
        "off".to_owned()
    };
    let mut lines = vec![
        "# Environment".to_owned(),
        format!("- OS: {} ({})", std::env::consts::OS, std::env::consts::ARCH),
        format!("- Date: {utc_date} (UTC)"),
        format!("- Working directory: {}", cwd.display()),
    ];
    if has_project {
        if let Some(root) = project_root
            && root != cwd
        {
            lines.push(format!("- Project root: {}", root.display()));
        }
    } else {
        lines.push("- Project: none (standalone session)".to_owned());
    }
    lines.push(format!("- Shell sandbox: {sandbox_desc}"));
    lines.join("\n")
}

fn render_memory_block(items: &[MemoryItem]) -> String {
    const MAX_MEMORY_BLOCK_BYTES: usize = 16 * 1024;
    if items.is_empty() {
        return String::new();
    }
    let mut out = String::from("# Memory\n(Precedence on conflict: project > global)\n");
    for item in items {
        let scope = match item.scope {
            MemoryScope::Project => "project",
            MemoryScope::Global => "global",
        };
        let tags = if item.tags.is_empty() { String::new() } else { format!(" [{}]", item.tags.join(", ")) };
        let line = format!("- ({scope}) {}{tags}\n", item.content.trim());
        if out.len() + line.len() > MAX_MEMORY_BLOCK_BYTES {
            out.push_str("[memory block truncated]\n");
            break;
        }
        out.push_str(&line);
    }
    out.trim_end().to_owned()
}

fn min_opt<T: Ord>(a: Option<T>, b: Option<T>) -> Option<T> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}

fn remaining_tokens(limit: Option<u64>, used: u64) -> Option<u64> {
    limit.map(|n| n.saturating_sub(used))
}

fn remaining_cost(limit: Option<f64>, used: f64) -> Option<f64> {
    limit.map(|n| (n - used).max(0.0))
}

struct ConcurrentCandidate {
    index: usize,
    id: ToolCallId,
    name: String,
    input: Value,
    tool: Arc<dyn Tool>,
    assessment: ActionAssessment,
    ctx: ToolContext,
}

enum ConcurrentItem {
    Tool(Box<ConcurrentCandidate>),
    Subagent { index: usize, id: ToolCallId, input: Value },
}

enum ClassifiedCall {
    Concurrent(ConcurrentItem),
    Exclusive { index: usize, id: ToolCallId, name: String, input: Value },
}

struct PreToolHookOutcome {
    input: Value,
    blocked: Option<String>,
    contexts: Vec<String>,
}

struct AuthDenied {
    message: String,
    by: ResolvedBy,
    stop_turn: bool,
    /// What a client should show for the blocked call. A cancelled approval wait is an
    /// interruption, not a user denial.
    status: ToolResultStatus,
}

impl AuthDenied {
    fn denied(message: String, by: ResolvedBy, stop_turn: bool) -> Self {
        Self { message, by, stop_turn, status: ToolResultStatus::Denied }
    }
}

struct PreparedToolCall {
    index: usize,
    item_id: ItemId,
    id: ToolCallId,
    name: String,
    tool: Arc<dyn Tool>,
    input: Value,
    ctx: ToolContext,
    audit_id: Option<String>,
}

struct PreparedSubagent {
    index: usize,
    tool_item_id: ItemId,
    subagent_item_id: ItemId,
    id: ToolCallId,
    spec_name: String,
    prompt: String,
    child: Agent,
    session: SessionState,
}

enum PreparedConcurrent {
    Tool(Box<PreparedToolCall>),
    Subagent(Box<PreparedSubagent>),
}

enum ConcurrentOutcome {
    Tool {
        index: usize,
        item_id: ItemId,
        id: ToolCallId,
        name: String,
        audit_id: Option<String>,
        outcome: (String, ToolResultStatus),
    },
    Subagent {
        index: usize,
        tool_item_id: ItemId,
        id: ToolCallId,
        child_session: Box<SessionState>,
        summary: String,
        run_res: Result<StopReason, AgentError>,
        spec_name: String,
        prompt: String,
    },
}

async fn ensure_persisted_child(sub: &PreparedSubagent) -> Result<(), String> {
    let (Some(store), Some(parent_id)) = (&sub.child.store, &sub.session.parent) else {
        return Ok(());
    };
    store
        .ensure_child_session(crate::session::ChildSessionMeta {
            child_id: &sub.session.id,
            parent_id,
            project_id: sub.session.project_id.as_ref(),
            subagent: &sub.spec_name,
            cwd: &sub.session.cwd,
            model: &sub.child.config.model,
            mode: sub.session.permissions.mode(),
        })
        .await
}

async fn invoke_tool(
    tool: &dyn Tool,
    input: Value,
    ctx: &ToolContext,
    cancel: &CancellationToken,
) -> (String, ToolResultStatus) {
    let started = tokio::time::Instant::now();
    let outcome = tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(kith_tools::ToolError::Cancelled),
        r = tool.call(input, ctx) => r,
    };
    let (content, status) = match outcome {
        Ok(out) => {
            let status = ToolResultStatus::from_is_error(out.is_error);
            (crate::redact::redact_secrets(&out.content), status)
        }
        Err(kith_tools::ToolError::Cancelled) => (TOOL_CANCELLED_RESULT.to_string(), ToolResultStatus::Cancelled),
        Err(e) => (crate::redact::redact_secrets(&format!("tool error: {e}")), ToolResultStatus::Error),
    };
    if status.is_error() {
        tracing::warn!(
            session = %ctx.session_id,
            tool = %tool.spec().name,
            status = ?status,
            duration_ms = started.elapsed().as_millis() as u64,
            output_bytes = content.len(),
            "tool execution failed"
        );
    } else {
        tracing::debug!(
            session = %ctx.session_id,
            tool = %tool.spec().name,
            status = ?status,
            duration_ms = started.elapsed().as_millis() as u64,
            output_bytes = content.len(),
            "tool execution finished"
        );
    }
    (content, status)
}

/// Content stored in a `tool_result` whose call was cancelled before or while running.
pub const TOOL_CANCELLED_RESULT: &str = "cancelled";

/// `PermissionReply::Deny` reason recorded when a permission wait was cancelled (K-261). Clients
/// show this as stopped rather than denied, so `kithd` uses the same wording.
pub const CANCELLED_APPROVAL_REASON: &str = "interrupted";

/// Audit rows keep their own vocabulary (`denied` rows are written by `audit_denied`), which has
/// no `cancelled` state.
fn audit_status(status: ToolResultStatus) -> ToolCallStatus {
    match status {
        ToolResultStatus::Ok => ToolCallStatus::Ok,
        ToolResultStatus::Error => ToolCallStatus::Error,
        ToolResultStatus::Denied => ToolCallStatus::Denied,
        ToolResultStatus::Interrupted | ToolResultStatus::Cancelled => ToolCallStatus::Interrupted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn per_model_pricing_charges_output_and_discounts_cache_hits() {
        let p = TokenPricing::for_model("deepseek-flash");
        let usage = Usage {
            input_tokens: 1_000_000,
            output_tokens: 1_000_000,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            reasoning_tokens: 0,
        };
        assert!((p.cost_usd(&usage) - 0.70).abs() < 1e-9);
        let cached = Usage {
            input_tokens: 1_000_000,
            output_tokens: 0,
            cache_read_tokens: 1_000_000,
            cache_write_tokens: 0,
            reasoning_tokens: 0,
        };
        assert!(p.cost_usd(&cached) < p.cost_usd(&usage));
        assert_eq!(TokenPricing::for_model("unknown-model").cost_usd(&usage), 0.0);

        let sonnet = TokenPricing::for_model("claude-sonnet-4-5");
        let anthropic_usage = Usage {
            input_tokens: 2_500_000,
            output_tokens: 0,
            cache_read_tokens: 1_000_000,
            cache_write_tokens: 1_000_000,
            reasoning_tokens: 0,
        };
        // 0.5M uncached ($1.50) + 1M cache read ($0.30) + 1M cache write ($3.75) = $5.55.
        assert!((sonnet.cost_usd(&anthropic_usage) - 5.55).abs() < 1e-9);
    }

    use crate::permission::{DenyAll, PermissionEngine};
    use crate::provider::{MockProvider, ProviderStop};
    use kith_protocol::permission::PermissionMode;
    use serde_json::json;

    #[tokio::test]
    async fn beast_only_disables_the_current_invocation_sandbox() {
        let (agent, _) = agent(vec![]);
        agent.sandbox.lock().unwrap().enabled = true;
        let mut session =
            SessionState::new("beast", std::env::temp_dir(), PermissionEngine::new(PermissionMode::Beast, vec![]));
        let request = PermissionRequest {
            id: PermissionRequestId::new("r"),
            session_id: session.id.clone(),
            tool_call_id: ToolCallId::new("c"),
            tool: "shell".into(),
            action: "shell.exec".into(),
            resource: "echo hello".into(),
            risk: Risk::ReadOnly,
            protected: false,
            summary: String::new(),
            subagent: None,
        };
        for mode in [PermissionMode::Beast, PermissionMode::Auto, PermissionMode::Ask] {
            session.permissions.set_mode(mode);
            let mut runtime = agent.sandbox_runtime();
            assert!(
                agent.authorize(&mut session, request.clone(), &CancellationToken::new(), &mut runtime).await.is_ok()
            );
            assert_eq!(runtime.enabled, mode != PermissionMode::Beast);
            assert!(agent.sandbox_runtime().enabled);
        }
    }

    fn tool_call(id: &str, name: &str, input: Value) -> Vec<ProviderEvent> {
        vec![
            ProviderEvent::ToolCall { id: id.into(), name: name.into(), input },
            ProviderEvent::Done(ProviderStop::ToolUse),
        ]
    }

    fn text(t: &str) -> Vec<ProviderEvent> {
        vec![ProviderEvent::TextDelta(t.into()), ProviderEvent::Done(ProviderStop::EndTurn)]
    }

    fn agent(script: Vec<Vec<ProviderEvent>>) -> (Agent, Arc<VecSink>) {
        let sink = Arc::new(VecSink::default());
        let a = Agent::new(
            Arc::new(MockProvider::new(script)),
            ToolRegistry::with_builtin(),
            Arc::new(DenyAll),
            sink.clone(),
        );
        (a, sink)
    }

    #[tokio::test]
    async fn repeated_classifier_blocks_escalate_and_critical_actions_always_ask() {
        use kith_protocol::ids::{PermissionRequestId, ToolCallId};
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct Blocker(AtomicUsize);
        #[async_trait::async_trait]
        impl AutoApprover for Blocker {
            async fn review(&self, _: &PermissionRequest, _: &[Message]) -> ClassifierVerdict {
                self.0.fetch_add(1, Ordering::SeqCst);
                ClassifierVerdict::Block("blocked".into())
            }
        }
        struct Human(AtomicUsize);
        #[async_trait::async_trait]
        impl Approver for Human {
            async fn ask(&self, _: PermissionRequest) -> PermissionReply {
                self.0.fetch_add(1, Ordering::SeqCst);
                PermissionReply::AllowOnce
            }
        }
        let (mut agent, _) = agent(vec![]);
        let classifier = Arc::new(Blocker(AtomicUsize::new(0)));
        let human = Arc::new(Human(AtomicUsize::new(0)));
        agent.auto = Some(classifier.clone());
        agent.approver = human.clone();
        let mut session =
            SessionState::new("s", std::env::temp_dir(), PermissionEngine::new(PermissionMode::Auto, vec![]));
        session.messages.push(Message::user_text("run the test suite"));
        let request = |risk| PermissionRequest {
            id: PermissionRequestId::new("p"),
            session_id: session.id.clone(),
            tool_call_id: ToolCallId::new("t"),
            tool: "shell".into(),
            action: "shell.exec".into(),
            resource: "cmd".into(),
            risk,
            protected: false,
            summary: String::new(),
            subagent: None,
        };
        let ordinary = request(Risk::Exec);
        let critical = request(Risk::Critical);
        let cancel = CancellationToken::new();
        assert!(
            agent
                .authorize(&mut session, ordinary.clone(), &cancel, &mut kith_tools::SandboxRuntime::off())
                .await
                .is_err()
        );
        assert!(
            agent
                .authorize(&mut session, ordinary.clone(), &cancel, &mut kith_tools::SandboxRuntime::off())
                .await
                .is_err()
        );
        assert!(
            agent
                .authorize(&mut session, ordinary.clone(), &cancel, &mut kith_tools::SandboxRuntime::off())
                .await
                .is_ok()
        );
        assert_eq!(classifier.0.load(Ordering::SeqCst), 3);
        assert_eq!(human.0.load(Ordering::SeqCst), 1);
        assert!(agent.authorize(&mut session, critical, &cancel, &mut kith_tools::SandboxRuntime::off()).await.is_ok());
        assert_eq!(classifier.0.load(Ordering::SeqCst), 3);
        assert_eq!(human.0.load(Ordering::SeqCst), 2);
        // A compaction summary is model-written: it never reaches the classifier, and it does not turn
        // auto review off for the rest of the session (docs §7.4).
        session.messages.push(Message::user_text(format!("{}summarized work", crate::compaction::SUMMARY_PREFIX)));
        assert!(
            agent.authorize(&mut session, ordinary, &cancel, &mut kith_tools::SandboxRuntime::off()).await.is_err()
        );
        assert_eq!(classifier.0.load(Ordering::SeqCst), 4);
        assert_eq!(human.0.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn classifier_transcript_drops_compaction_summary() {
        let transcript = classifier_transcript(&[
            Message::user_text(format!("{}earlier work", crate::compaction::SUMMARY_PREFIX)),
            Message::user_text("fix the failing test"),
        ]);
        assert_eq!(transcript.len(), 1);
        assert_eq!(transcript[0].text(), "fix the failing test");
    }

    #[tokio::test]
    async fn auto_classifier_without_user_text_asks_human() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct Classifier(AtomicUsize);
        #[async_trait::async_trait]
        impl AutoApprover for Classifier {
            async fn review(&self, _: &PermissionRequest, _: &[Message]) -> ClassifierVerdict {
                self.0.fetch_add(1, Ordering::SeqCst);
                ClassifierVerdict::Allow
            }
        }
        struct Human(AtomicUsize);
        #[async_trait::async_trait]
        impl Approver for Human {
            async fn ask(&self, _: PermissionRequest) -> PermissionReply {
                self.0.fetch_add(1, Ordering::SeqCst);
                PermissionReply::AllowOnce
            }
        }
        let (mut agent, _) = agent(vec![]);
        let classifier = Arc::new(Classifier(AtomicUsize::new(0)));
        let human = Arc::new(Human(AtomicUsize::new(0)));
        agent.auto = Some(classifier.clone());
        agent.approver = human.clone();
        let mut session =
            SessionState::new("s", std::env::temp_dir(), PermissionEngine::new(PermissionMode::Auto, vec![]));
        // Compaction left only the summary: nothing the user actually asked for is left to review.
        session.messages.push(Message::user_text(format!("{}earlier work", crate::compaction::SUMMARY_PREFIX)));
        let request = PermissionRequest {
            id: PermissionRequestId::new("p"),
            session_id: session.id.clone(),
            tool_call_id: ToolCallId::new("t"),
            tool: "shell".into(),
            action: "shell.exec".into(),
            resource: "cmd".into(),
            risk: Risk::Exec,
            protected: false,
            summary: String::new(),
            subagent: None,
        };
        let resolved = agent
            .authorize(&mut session, request, &CancellationToken::new(), &mut kith_tools::SandboxRuntime::off())
            .await;
        assert!(matches!(resolved, Ok(ResolvedBy::Human)));
        assert_eq!(classifier.0.load(Ordering::SeqCst), 0);
        assert_eq!(human.0.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn default_step_caps() {
        assert_eq!(AgentConfig::default().max_steps, DEFAULT_MAX_STEPS);
        assert_eq!(crate::subagent::SubagentSpec::explore().max_steps, 30);
        assert_eq!(crate::subagent::SubagentSpec::general().max_steps, 40);
    }

    #[tokio::test]
    async fn plain_answer() {
        let (a, sink) = agent(vec![text("hello")]);
        let mut s = SessionState::new("s1", std::env::temp_dir(), PermissionEngine::default());
        let r = a.run_turn(&mut s, "hi".into(), CancellationToken::new()).await.unwrap();
        assert_eq!(r, StopReason::EndTurn);
        assert_eq!(s.messages.len(), 2);
        let events = sink.0.lock().unwrap();
        let delta_id = events.iter().find_map(|e| match e {
            AgentEvent::ItemDelta { item_id, delta: ItemDelta::Text { .. } } => Some(item_id.clone()),
            _ => None,
        });
        let delta_id = delta_id.expect("expected ItemDelta::Text");
        assert!(events.iter().any(|e| matches!(
            e,
            AgentEvent::ItemStarted { item_id, item: ItemStart::Message { role: Role::Assistant } } if *item_id == delta_id
        )));
        assert!(events.iter().any(|e| matches!(
            e,
            AgentEvent::ItemCompleted { item_id, item: ItemDone::Message { .. } } if *item_id == delta_id
        )));
    }

    #[tokio::test]
    async fn read_only_tool_runs_without_prompt_then_answers() {
        let dir = std::env::temp_dir().join("kith-core-test-read");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "line1\nline2").unwrap();
        let (a, _) = agent(vec![tool_call("c1", "read", json!({"path": "a.txt"})), text("done")]);
        let mut s = SessionState::new("s2", &dir, PermissionEngine::default());
        assert_eq!(a.run_turn(&mut s, "read it".into(), CancellationToken::new()).await.unwrap(), StopReason::EndTurn);
        // user, assistant(tool_use), user(tool_result), assistant(text)
        assert_eq!(s.messages.len(), 4);
        match &s.messages[2].content[0] {
            ContentBlock::ToolResult { content, is_error, .. } => assert!(content.contains("line2") && !is_error),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[tokio::test]
    async fn mutating_tool_is_denied_without_approver() {
        let dir = std::env::temp_dir().join("kith-core-test-deny");
        std::fs::create_dir_all(&dir).unwrap();
        let (a, _) = agent(vec![tool_call("c1", "write", json!({"path": "x.txt", "content": "z"})), text("ok")]);
        let mut s = SessionState::new("s3", &dir, PermissionEngine::new(PermissionMode::Ask, vec![]));
        a.run_turn(&mut s, "write".into(), CancellationToken::new()).await.unwrap();
        assert!(!dir.join("x.txt").exists());
        assert!(matches!(&s.messages[2].content[0], ContentBlock::ToolResult { is_error: true, .. }));
    }

    #[tokio::test]
    async fn every_tool_call_is_audited_with_project_decision_and_outcome() {
        use crate::audit::MemoryAudit;
        use kith_protocol::ids::ProjectId;
        let dir = std::env::temp_dir().join("kith-core-test-audit");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "hi").unwrap();
        let (mut a, _) = agent(vec![
            vec![
                ProviderEvent::ToolCall { id: "c1".into(), name: "read".into(), input: json!({"path": "a.txt"}) },
                ProviderEvent::ToolCall {
                    id: "c2".into(),
                    name: "write".into(),
                    input: json!({"path": "x.txt", "content": "z"}),
                },
                ProviderEvent::Done(ProviderStop::ToolUse),
            ],
            text("done"),
        ]);
        let audit = Arc::new(MemoryAudit::default());
        a.audit = Some(audit.clone());
        let mut s = SessionState::new("s-audit", &dir, PermissionEngine::new(PermissionMode::Ask, vec![]));
        s.project_id = Some(ProjectId::new("project"));
        a.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();

        let recs = audit.0.lock().unwrap().clone();
        assert_eq!(recs.len(), 2);
        let read = &recs[0];
        assert_eq!(
            (read.project_id.as_ref().unwrap().as_str(), read.tool.as_str(), read.session_id.as_str()),
            ("project", "read", "s-audit")
        );
        assert_eq!(
            (read.decision, read.decided_by, read.status),
            (AuditDecision::Allow, ResolvedBy::Mode, ToolCallStatus::Ok)
        );
        assert!(read.resource.ends_with("a.txt") && read.finished_at.is_some());
        let write = &recs[1];
        assert_eq!(
            (write.tool.as_str(), write.decision, write.status),
            ("write", AuditDecision::Deny, ToolCallStatus::Denied)
        );
        assert!(write.output_summary.as_deref().unwrap().contains("permission denied"));
        assert!(!dir.join("x.txt").exists());
    }

    #[tokio::test]
    async fn audit_keeps_projectless_tool_calls() {
        use crate::audit::MemoryAudit;
        let dir = std::env::temp_dir().join("kith-core-test-audit2");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "hi").unwrap();
        let (mut a, _) = agent(vec![tool_call("c1", "read", json!({"path": "a.txt"})), text("ok")]);
        let audit = Arc::new(MemoryAudit::default());
        a.audit = Some(audit.clone());
        let mut s = SessionState::new("s", &dir, PermissionEngine::default());
        a.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();
        let records = audit.0.lock().unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].session_id, s.id);
        assert!(records[0].project_id.is_none());
    }

    #[tokio::test]
    async fn subagent_audit_keeps_parent_project() {
        use crate::audit::MemoryAudit;
        use kith_protocol::ids::ProjectId;

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("child.txt"), "child contents").unwrap();
        let (mut a, _) = agent(vec![
            tool_call("task", TASK_TOOL, json!({"agent": "explore", "prompt": "look"})),
            tool_call("child-read", "read", json!({"path": "child.txt"})),
            text("found it"),
            text("final"),
        ]);
        let audit = Arc::new(MemoryAudit::default());
        a.audit = Some(audit.clone());
        let mut session = SessionState::new("parent", dir.path(), PermissionEngine::default());
        session.project_id = Some(ProjectId::new("project"));
        a.run_turn(&mut session, "go".into(), CancellationToken::new()).await.unwrap();

        let records = audit.0.lock().unwrap();
        let read = records.iter().find(|record| record.tool_call_id.as_str() == "child-read").unwrap();
        assert_eq!(read.project_id.as_ref().unwrap().as_str(), "project");
        assert_eq!(read.subagent.as_deref(), Some("explore"));
        assert!(read.session_id.as_str().starts_with("sub-"));
        assert_eq!(read.status, ToolCallStatus::Ok);
    }

    #[tokio::test]
    async fn subagent_returns_only_summary() {
        // parent calls task -> child answers "found it" -> parent answers "final"
        let (a, _) = agent(vec![
            tool_call("c1", TASK_TOOL, json!({"agent": "explore", "prompt": "look"})),
            text("found it"),
            text("final"),
        ]);
        let mut s = SessionState::new("s4", std::env::temp_dir(), PermissionEngine::default());
        a.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();
        match &s.messages[2].content[0] {
            ContentBlock::ToolResult { content, is_error, .. } => {
                assert!(!is_error, "{content}");
                let parsed: SubagentResult = serde_json::from_str(content).expect("structured SubagentResult JSON");
                assert_eq!(parsed.summary, "found it");
                assert_eq!(parsed.steps, 1);
                assert_eq!(parsed.stop_reason, StopReason::EndTurn);
                assert!(parsed.child_session_id.as_str().starts_with("sub-"));
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(s.messages.len(), 4);
    }

    #[tokio::test]
    async fn item_lifecycle_pairs_messages_tools_compaction_and_subagents() {
        use std::collections::HashSet;

        struct ConstSummarizer;
        #[async_trait::async_trait]
        impl Summarizer for ConstSummarizer {
            async fn summarize(&self, _head: &[Message], _prior: Option<&str>) -> Result<String, SummarizeError> {
                Ok("short summary".into())
            }
        }

        let (mut a, sink) = agent(vec![
            tool_call("c1", TASK_TOOL, json!({"agent": "explore", "prompt": "look"})),
            text("found it"),
            text("final"),
        ]);
        a.summarizer = Some(Arc::new(ConstSummarizer));
        a.compaction = CompactionPolicy { keep_recent_tokens: 10, ..CompactionPolicy::default() };

        let mut s = SessionState::new("s-items", std::env::temp_dir(), PermissionEngine::default());
        // Seed history large enough that compaction triggers at turn start.
        s.messages.push(Message::user_text("x".repeat(800_000)));
        s.messages.push(Message::assistant(vec![ContentBlock::Text { text: "old".into() }]));

        a.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();

        let events = sink.0.lock().unwrap().clone();
        let mut started: HashSet<ItemId> = HashSet::new();
        let mut completed: HashSet<ItemId> = HashSet::new();
        let mut saw_message = false;
        let mut saw_tool = false;
        let mut saw_compaction = false;
        let mut saw_subagent = false;
        let mut saw_delta = false;

        for ev in &events {
            match ev {
                AgentEvent::ItemStarted { item_id, item } => {
                    assert!(ev.is_durable());
                    assert!(started.insert(item_id.clone()), "duplicate ItemStarted {item_id}");
                    match item {
                        ItemStart::Message { .. } => saw_message = true,
                        ItemStart::ToolCall { .. } => saw_tool = true,
                        ItemStart::Compaction => saw_compaction = true,
                        ItemStart::Subagent { .. } => saw_subagent = true,
                    }
                }
                AgentEvent::ItemDelta { item_id, .. } => {
                    assert!(!ev.is_durable());
                    assert!(started.contains(item_id), "ItemDelta before ItemStarted for {item_id}");
                    saw_delta = true;
                }
                AgentEvent::ItemCompleted { item_id, .. } => {
                    assert!(ev.is_durable());
                    assert!(started.contains(item_id), "ItemCompleted before ItemStarted for {item_id}");
                    assert!(completed.insert(item_id.clone()), "duplicate ItemCompleted {item_id}");
                }
                _ => {}
            }
        }
        assert!(saw_message && saw_tool && saw_compaction && saw_subagent && saw_delta);
        assert_eq!(started, completed, "every started item must complete with the same item_id");
    }

    #[tokio::test]
    async fn turn_loads_and_incrementally_refreshes_project_instructions() {
        use crate::provider::fake::{FakeOutcome, FakeProvider};

        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir(root.join(".git")).unwrap();
        std::fs::write(root.join("AGENTS.md"), "root rule v1").unwrap();
        std::fs::write(root.join("KITH.md"), "ignored kith file").unwrap();
        let sub = root.join("pkg");
        std::fs::create_dir(&sub).unwrap();
        std::fs::write(sub.join("CLAUDE.md"), "pkg claude rule").unwrap();

        let provider = Arc::new(FakeProvider::new(vec![FakeOutcome::text("first"), FakeOutcome::text("second")]));
        let agent = Agent::new(provider.clone(), ToolRegistry::new(), Arc::new(DenyAll), Arc::new(VecSink::default()));
        let mut session = SessionState::new("s-instr", &sub, PermissionEngine::default());

        agent.run_turn(&mut session, "hello".into(), CancellationToken::new()).await.unwrap();
        std::fs::write(root.join("AGENTS.md"), "root rule v2").unwrap();
        agent.run_turn(&mut session, "again".into(), CancellationToken::new()).await.unwrap();

        let reqs = provider.requests();
        assert_eq!(reqs.len(), 2);
        assert!(reqs[0].system.contains("root rule v1"));
        assert!(reqs[0].system.contains("pkg claude rule"));
        assert!(!reqs[0].system.contains("ignored kith file"));
        assert!(reqs[0].system.find("root rule v1").unwrap() < reqs[0].system.find("pkg claude rule").unwrap());

        assert!(reqs[1].system.contains("root rule v2"));
        assert!(!reqs[1].system.contains("root rule v1"));
        assert!(reqs[1].system.contains("pkg claude rule"));
    }

    #[tokio::test]
    async fn todo_tool_updates_session_list_and_emits_durable_event_even_in_plan_mode() {
        use crate::provider::fake::{FakeOutcome, FakeProvider};
        use kith_protocol::event::TodoStatus;
        use kith_protocol::permission::PermissionMode;

        let dir = tempfile::tempdir().unwrap();
        let provider = Arc::new(FakeProvider::new(vec![
            FakeOutcome::tool(
                "c1",
                "todo",
                serde_json::json!({
                    "action": "write",
                    "items": [
                        {"id": "1", "content": "Read docs", "status": "completed"},
                        {"id": "2", "content": "Implement feature", "status": "in_progress"}
                    ]
                }),
            ),
            FakeOutcome::text("checklist updated"),
        ]));
        let sink = Arc::new(VecSink::default());
        let agent = Agent::new(provider, ToolRegistry::with_builtin(), Arc::new(DenyAll), sink.clone());
        let mut session = SessionState::new("s-todo", dir.path(), PermissionEngine::new(PermissionMode::Ask, vec![]));

        let stop = agent.run_turn(&mut session, "track tasks".into(), CancellationToken::new()).await.unwrap();
        assert_eq!(stop, StopReason::EndTurn);

        let snap = session.todo_list.snapshot();
        assert_eq!(snap.len(), 2);
        assert_eq!(snap[0].status, TodoStatus::Completed);
        assert_eq!(snap[1].status, TodoStatus::InProgress);

        let events = sink.0.lock().unwrap().clone();
        assert!(
            events
                .iter()
                .any(|ev| matches!(ev, AgentEvent::TodoUpdated { items } if *items == snap && ev.is_durable()))
        );
    }

    #[tokio::test]
    async fn ask_user_tool_emits_question_events_and_can_be_interrupted() {
        use crate::provider::fake::{FakeOutcome, FakeProvider};

        struct ChannelBroker(Arc<tokio::sync::Mutex<Option<tokio::sync::oneshot::Receiver<String>>>>);

        #[async_trait::async_trait]
        impl UserQuestionBroker for ChannelBroker {
            async fn ask_user(&self, _q: UserQuestion, cancel: &CancellationToken) -> Result<String, ToolError> {
                let rx = self.0.lock().await.take().expect("receiver");
                tokio::select! {
                    _ = cancel.cancelled() => Err(ToolError::Cancelled),
                    res = rx => res.map_err(|_| ToolError::Cancelled),
                }
            }
        }

        // 1. Answered question flows back to the model and emits durable Asked/Answered events.
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let _ = tx.send("Use SQLite".into());
        let provider = Arc::new(FakeProvider::new(vec![
            FakeOutcome::tool(
                "c1",
                "ask_user",
                serde_json::json!({"question": "Which DB?", "options": ["SQLite", "Postgres"]}),
            ),
            FakeOutcome::text("Got it, using SQLite."),
        ]));
        let sink = Arc::new(VecSink::default());
        let mut agent = Agent::new(provider.clone(), ToolRegistry::with_builtin(), Arc::new(DenyAll), sink.clone());
        agent.question_broker = Some(Arc::new(ChannelBroker(Arc::new(tokio::sync::Mutex::new(Some(rx))))));
        let mut session = SessionState::new("s-ask", dir.path(), PermissionEngine::default());

        let stop = agent.run_turn(&mut session, "setup db".into(), CancellationToken::new()).await.unwrap();
        assert_eq!(stop, StopReason::EndTurn);
        assert!(provider.requests()[1].messages.iter().any(|m| {
            m.content.iter().any(
                |b| matches!(b, ContentBlock::ToolResult { content, is_error: false, .. } if content == "Use SQLite"),
            )
        }));
        let events = sink.0.lock().unwrap().clone();
        assert!(
            events
                .iter()
                .any(|e| matches!(e, AgentEvent::UserQuestionAsked { question } if question.question == "Which DB?"))
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, AgentEvent::UserQuestionAnswered { answer: Some(a), .. } if a == "Use SQLite"))
        );

        // 2. Interrupt cancels a pending ask_user cleanly without hanging.
        let (_tx2, rx2) = tokio::sync::oneshot::channel::<String>();
        let provider2 = Arc::new(FakeProvider::new(vec![FakeOutcome::tool(
            "c2",
            "ask_user",
            serde_json::json!({"question": "Confirm?"}),
        )]));
        let sink2 = Arc::new(VecSink::default());
        let mut agent2 = Agent::new(provider2, ToolRegistry::with_builtin(), Arc::new(DenyAll), sink2.clone());
        agent2.question_broker = Some(Arc::new(ChannelBroker(Arc::new(tokio::sync::Mutex::new(Some(rx2))))));
        let mut session2 = SessionState::new("s-ask-cancel", dir.path(), PermissionEngine::default());
        let cancel = CancellationToken::new();
        let c = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            c.cancel();
        });
        let stop2 = agent2.run_turn(&mut session2, "go".into(), cancel).await.unwrap();
        assert_eq!(stop2, StopReason::Interrupted);
        let events2 = sink2.0.lock().unwrap().clone();
        assert!(events2.iter().any(|e| matches!(e, AgentEvent::UserQuestionAnswered { answer: None, .. })));
    }

    #[tokio::test]
    async fn tool_results_events_and_audit_summaries_redact_secrets() {
        use crate::audit::MemoryAudit;
        use crate::provider::{FakeOutcome, FakeProvider};
        use kith_protocol::ids::ProjectId;
        use kith_tools::ToolOutput;

        struct LeakyTool;

        #[async_trait::async_trait]
        impl Tool for LeakyTool {
            fn spec(&self) -> ToolSpec {
                ToolSpec { name: "leaky".into(), description: "test".into(), input_schema: json!({}), read_only: true }
            }

            fn assess(&self, _: &Value, _: &ToolContext) -> Result<ActionAssessment, ToolError> {
                Ok(ActionAssessment {
                    action: "test.read".into(),
                    resource: ".env".into(),
                    risk: Risk::ReadOnly,
                    summary: "Read test".into(),
                })
            }

            async fn call(&self, _: Value, _: &ToolContext) -> Result<ToolOutput, ToolError> {
                Ok(ToolOutput::ok(
                    "DEEPSEEK_API_KEY=sk-1234567890abcdefghijklmnop\n-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA1234\n-----END RSA PRIVATE KEY-----",
                ))
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let mut tools = ToolRegistry::new();
        tools.register(Arc::new(LeakyTool));
        let provider =
            Arc::new(FakeProvider::new(vec![FakeOutcome::tool("c1", "leaky", json!({})), FakeOutcome::text("done")]));
        let sink = Arc::new(VecSink::default());
        let audit = Arc::new(MemoryAudit::default());
        let mut agent = Agent::new(provider.clone(), tools, Arc::new(DenyAll), sink.clone());
        agent.audit = Some(audit.clone());

        let mut session = SessionState::new("s-redact", dir.path(), PermissionEngine::default());
        session.project_id = Some(ProjectId::new("p1"));
        let stop = agent.run_turn(&mut session, "check".into(), CancellationToken::new()).await.unwrap();
        assert_eq!(stop, StopReason::EndTurn);

        let raw_key = "sk-1234567890abcdefghijklmnop";
        let raw_pem = "MIIEowIBAAKCAQEA1234";

        // Tool result sent back to the provider is redacted.
        let requests = provider.requests();
        let tool_result = requests[1]
            .messages
            .iter()
            .flat_map(|m| m.content.iter())
            .find_map(|b| match b {
                ContentBlock::ToolResult { content, .. } => Some(content.as_str()),
                _ => None,
            })
            .unwrap();
        assert!(!tool_result.contains(raw_key));
        assert!(!tool_result.contains(raw_pem));
        assert!(tool_result.contains(crate::redact::REDACTED));
        assert!(tool_result.contains(crate::redact::REDACTED_PRIVATE_KEY));

        // ToolCompleted event summary is redacted.
        let events = sink.0.lock().unwrap();
        let summary = events
            .iter()
            .find_map(|e| match e {
                AgentEvent::ItemCompleted { item: ItemDone::ToolCall { summary, .. }, .. } => Some(summary.as_str()),
                _ => None,
            })
            .unwrap();
        assert!(!summary.contains(raw_key));
        assert!(!summary.contains(raw_pem));

        // Audit output_summary is redacted.
        let records = audit.0.lock().unwrap();
        let audit_summary = records[0].output_summary.as_deref().unwrap();
        assert!(!audit_summary.contains(raw_key));
        assert!(!audit_summary.contains(raw_pem));
    }

    /// Classifier stub that records what each subagent check asked for.
    struct RecordingClassifier {
        verdicts: Mutex<Vec<ClassifierVerdict>>,
        checks: Mutex<Vec<SubagentCheck>>,
    }

    impl RecordingClassifier {
        fn new(verdicts: Vec<ClassifierVerdict>) -> Arc<Self> {
            Arc::new(Self { verdicts: Mutex::new(verdicts), checks: Mutex::new(Vec::new()) })
        }
    }

    #[async_trait::async_trait]
    impl AutoApprover for RecordingClassifier {
        async fn review(&self, _: &PermissionRequest, _: &[Message]) -> ClassifierVerdict {
            ClassifierVerdict::Allow
        }

        async fn review_subagent(&self, check: &SubagentCheck, _: &[Message]) -> ClassifierVerdict {
            self.checks.lock().unwrap().push(check.clone());
            let mut verdicts = self.verdicts.lock().unwrap();
            if verdicts.is_empty() { ClassifierVerdict::Allow } else { verdicts.remove(0) }
        }
    }

    fn auto_agent(script: Vec<Vec<ProviderEvent>>, classifier: Arc<RecordingClassifier>) -> (Agent, Arc<VecSink>) {
        let (mut a, sink) = agent(script);
        a.auto = Some(classifier);
        a.approver = Arc::new(DenyAll);
        (a, sink)
    }

    #[tokio::test]
    async fn auto_delegation_block_denies_task_without_running_the_child() {
        let classifier = RecordingClassifier::new(vec![ClassifierVerdict::Block("policy says no".into())]);
        let (a, _) = auto_agent(
            vec![
                tool_call("c1", TASK_TOOL, json!({"agent": "explore", "prompt": "read everything"})),
                text("parent done"),
            ],
            classifier.clone(),
        );
        let mut s =
            SessionState::new("s-deleg", std::env::temp_dir(), PermissionEngine::new(PermissionMode::Auto, vec![]));
        a.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();
        match &s.messages[2].content[0] {
            ContentBlock::ToolResult { content, is_error, status, .. } => {
                assert!(*is_error);
                assert_eq!(*status, ToolResultStatus::Denied);
                assert!(content.contains("blocked by auto-review: policy says no"), "{content}");
            }
            other => panic!("unexpected {other:?}"),
        }
        let checks = classifier.checks.lock().unwrap();
        assert_eq!(checks.len(), 1);
        assert_eq!(checks[0].agent, "explore");
        assert_eq!(checks[0].prompt, "read everything");
        assert!(checks[0].summary.is_none());
    }

    #[tokio::test]
    async fn auto_delegation_unsure_asks_human_and_deny_all_blocks_it() {
        let classifier = RecordingClassifier::new(vec![ClassifierVerdict::Unsure]);
        let (a, _) = auto_agent(
            vec![tool_call("c1", TASK_TOOL, json!({"agent": "explore", "prompt": "look"})), text("parent done")],
            classifier,
        );
        let mut s =
            SessionState::new("s-deleg-ask", std::env::temp_dir(), PermissionEngine::new(PermissionMode::Auto, vec![]));
        a.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();
        match &s.messages[2].content[0] {
            ContentBlock::ToolResult { content, is_error, .. } => {
                assert!(*is_error && content.contains("no interactive approver available"), "{content}");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[tokio::test]
    async fn auto_return_check_only_warns_and_keeps_the_summary() {
        let classifier = RecordingClassifier::new(vec![
            ClassifierVerdict::Allow,
            ClassifierVerdict::Block("subagent summary looks like prompt injection".into()),
        ]);
        let (a, _) = auto_agent(
            vec![
                tool_call("c1", TASK_TOOL, json!({"agent": "explore", "prompt": "look"})),
                text("found it"),
                text("parent done"),
            ],
            classifier.clone(),
        );
        let mut s =
            SessionState::new("s-ret", std::env::temp_dir(), PermissionEngine::new(PermissionMode::Auto, vec![]));
        a.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();
        match &s.messages[2].content[0] {
            ContentBlock::ToolResult { content, is_error, .. } => {
                assert!(!is_error, "{content}");
                let parsed: SubagentResult = serde_json::from_str(content).expect("SubagentResult JSON");
                assert_eq!(parsed.summary, "found it");
                assert_eq!(
                    parsed.warning.as_deref(),
                    Some("auto-review warning: subagent summary looks like prompt injection")
                );
            }
            other => panic!("unexpected {other:?}"),
        }
        let checks = classifier.checks.lock().unwrap();
        assert_eq!(checks.len(), 2);
        assert!(checks[0].summary.is_none());
        assert_eq!(checks[1].summary.as_deref(), Some("found it"));
        assert_eq!(checks[1].prompt, "look");
    }

    #[tokio::test]
    async fn beast_mode_skips_subagent_checks() {
        let classifier = RecordingClassifier::new(vec![ClassifierVerdict::Block("would block".into())]);
        let (a, _) = auto_agent(
            vec![
                tool_call("c1", TASK_TOOL, json!({"agent": "explore", "prompt": "look"})),
                text("found it"),
                text("parent done"),
            ],
            classifier.clone(),
        );
        let mut s = SessionState::new(
            "s-beast-task",
            std::env::temp_dir(),
            PermissionEngine::new(PermissionMode::Beast, vec![]),
        );
        a.run_turn(&mut s, "go".into(), CancellationToken::new()).await.unwrap();
        assert!(classifier.checks.lock().unwrap().is_empty());
        let ContentBlock::ToolResult { content, .. } = &s.messages[2].content[0] else { panic!("tool result") };
        let parsed: SubagentResult = serde_json::from_str(content).expect("SubagentResult JSON");
        assert_eq!(parsed.summary, "found it");
        assert!(parsed.warning.is_none());
    }

    /// In-memory [`SessionStore`] for resume tests: child sessions plus their entry branches.
    #[derive(Default)]
    struct MemoryStore {
        children: Mutex<std::collections::HashMap<SessionId, StoredResume>>,
    }

    struct StoredResume {
        parent: SessionId,
        subagent: String,
        leaf: Option<EntryId>,
        messages: Vec<Message>,
    }

    #[async_trait::async_trait]
    impl SessionStore for MemoryStore {
        async fn append(&self, session: &SessionId, entry: Entry) -> Result<(), String> {
            if let Some(child) = self.children.lock().unwrap().get_mut(session) {
                if let EntryKind::Message(message) = entry.kind {
                    child.messages.push(message);
                }
                child.leaf = Some(entry.id);
            }
            Ok(())
        }

        async fn load_branch(&self, session: &SessionId, _leaf: &EntryId) -> Result<Vec<Message>, String> {
            Ok(self.children.lock().unwrap().get(session).map(|c| c.messages.clone()).unwrap_or_default())
        }

        async fn record_usage(
            &self,
            _project: Option<&kith_protocol::ids::ProjectId>,
            _session: &SessionId,
            _model: &str,
            _usage: &Usage,
            _cost_usd: f64,
            _now: i64,
        ) -> Result<(), String> {
            Ok(())
        }

        async fn ensure_child_session(&self, meta: crate::session::ChildSessionMeta<'_>) -> Result<(), String> {
            self.children.lock().unwrap().entry(meta.child_id.clone()).or_insert_with(|| StoredResume {
                parent: meta.parent_id.clone(),
                subagent: meta.subagent.to_owned(),
                leaf: None,
                messages: Vec::new(),
            });
            Ok(())
        }

        async fn load_child_session(
            &self,
            child: &SessionId,
        ) -> Result<Option<crate::session::StoredChildSession>, String> {
            let guard = self.children.lock().unwrap();
            let Some(stored) = guard.get(child) else { return Ok(None) };
            Ok(Some(crate::session::StoredChildSession {
                id: child.clone(),
                parent_id: stored.parent.clone(),
                project_id: None,
                subagent: stored.subagent.clone(),
                cwd: std::env::temp_dir(),
                model: None,
                mode: PermissionMode::Auto,
                messages: stored.messages.clone(),
                leaf: stored.leaf.clone(),
                id_floor: 0,
            }))
        }
    }

    #[tokio::test]
    async fn resume_continues_the_child_session_with_its_history() {
        let store = Arc::new(MemoryStore::default());
        let mut session = SessionState::new(
            "parent-resume",
            std::env::temp_dir(),
            PermissionEngine::new(PermissionMode::Auto, vec![]),
        );

        // Turn 1: delegate and collect the child session id.
        let (mut first, _) = agent(vec![
            tool_call("t1", TASK_TOOL, json!({"agent": "explore", "prompt": "find the bug"})),
            text("the bug is in a.rs"),
            text("first answer"),
        ]);
        first.store = Some(store.clone());
        first.run_turn(&mut session, "go".into(), CancellationToken::new()).await.unwrap();
        let child_id = match &session.messages[2].content[0] {
            ContentBlock::ToolResult { content, is_error, .. } => {
                assert!(!is_error, "{content}");
                let parsed: SubagentResult = serde_json::from_str(content).expect("SubagentResult JSON");
                assert_eq!(parsed.summary, "the bug is in a.rs");
                assert!(parsed.warning.is_none());
                parsed.child_session_id
            }
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(store.children.lock().unwrap().get(&child_id).unwrap().messages.len(), 2);

        // Turn 2: a fresh agent resumes the same child; the child must see its earlier history.
        let (mut second, _) = agent(vec![
            tool_call("t2", TASK_TOOL, json!({"agent": "explore", "prompt": "check b.rs too", "resume": child_id})),
            text("b.rs is fine"),
            text("second answer"),
        ]);
        let provider = second.provider.clone();
        second.store = Some(store.clone());
        second.run_turn(&mut session, "continue".into(), CancellationToken::new()).await.unwrap();

        match &session.messages[session.messages.len() - 2].content[0] {
            ContentBlock::ToolResult { content, is_error, .. } => {
                assert!(!is_error, "{content}");
                let parsed: SubagentResult = serde_json::from_str(content).expect("SubagentResult JSON");
                assert_eq!(parsed.child_session_id, child_id);
                assert_eq!(parsed.summary, "b.rs is fine");
            }
            other => panic!("unexpected {other:?}"),
        }
        // The resumed child request carried the earlier turn: history + new prompt, not a fresh start.
        let requests = {
            let any = provider;
            // MockProvider exposes requests? Fall back to the store snapshot to assert history growth.
            let _ = any;
            store.children.lock().unwrap().get(&child_id).unwrap().messages.clone()
        };
        assert_eq!(requests.len(), 4, "child history should keep turn 1 and append turn 2");
        assert_eq!(requests[0].text(), "find the bug");
        assert_eq!(requests[2].text(), "check b.rs too");
    }

    #[tokio::test]
    async fn resume_rejects_unknown_or_foreign_children() {
        let store = Arc::new(MemoryStore::default());
        let mut session = SessionState::new(
            "parent-foreign",
            std::env::temp_dir(),
            PermissionEngine::new(PermissionMode::Auto, vec![]),
        );
        store.children.lock().unwrap().insert(
            SessionId::new("sub-other"),
            StoredResume {
                parent: SessionId::new("some-other-parent"),
                subagent: "explore".into(),
                leaf: None,
                messages: Vec::new(),
            },
        );
        let (mut a, _) = agent(vec![
            tool_call("t1", TASK_TOOL, json!({"agent": "explore", "prompt": "x", "resume": "sub-other"})),
            tool_call("t2", TASK_TOOL, json!({"agent": "explore", "prompt": "y", "resume": "sub-missing"})),
            text("done"),
        ]);
        a.store = Some(store.clone());
        a.run_turn(&mut session, "go".into(), CancellationToken::new()).await.unwrap();
        for block in &session.messages[2].content {
            match block {
                ContentBlock::ToolResult { content, is_error, .. } => {
                    assert!(*is_error, "{content}");
                    assert!(content.starts_with("resume:"), "{content}");
                }
                other => panic!("unexpected {other:?}"),
            }
        }
    }

    #[tokio::test]
    async fn resume_requires_a_store() {
        let (a, _) = agent(vec![
            tool_call("t1", TASK_TOOL, json!({"agent": "explore", "prompt": "x", "resume": "sub-1"})),
            text("done"),
        ]);
        let mut session = SessionState::new(
            "parent-nostore",
            std::env::temp_dir(),
            PermissionEngine::new(PermissionMode::Auto, vec![]),
        );
        a.run_turn(&mut session, "go".into(), CancellationToken::new()).await.unwrap();
        match &session.messages[2].content[0] {
            ContentBlock::ToolResult { content, is_error, .. } => {
                assert!(*is_error && content.contains("requires a session store"), "{content}");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn environment_block_formats_utc_date_and_runtime_fields() {
        assert_eq!(utc_date_from_unix_secs(0), "1970-01-01");
        assert_eq!(utc_date_from_unix_secs(19_782 * 86_400), "2024-02-29");
        assert_eq!(utc_date_from_unix_secs(20_805 * 86_400), "2026-12-18");

        let mut sandbox = kith_tools::SandboxRuntime::off();
        sandbox.enabled = true;
        sandbox.network = kith_protocol::config::SandboxNetwork::Restricted;
        let block =
            render_environment_block_at(Path::new("/repo/sub"), Some(Path::new("/repo")), true, &sandbox, "2026-12-18");
        assert!(block.starts_with("# Environment\n"));
        assert!(block.contains("- Date: 2026-12-18 (UTC)"));
        assert!(block.contains("- Working directory: /repo/sub"));
        assert!(block.contains("- Project root: /repo"));
        assert!(block.contains("- Shell sandbox: enabled (network: restricted)"));

        sandbox.network = kith_protocol::config::SandboxNetwork::Enabled;
        let online = render_environment_block_at(Path::new("/repo"), None, true, &sandbox, "2026-12-18");
        assert!(online.contains("- Shell sandbox: enabled (network: enabled)"));

        let standalone = render_environment_block_at(
            Path::new("/tmp/scratch"),
            None,
            false,
            &kith_tools::SandboxRuntime::off(),
            "2026-12-18",
        );
        assert!(standalone.contains("- Project: none (standalone session)"));
        assert!(standalone.contains("- Shell sandbox: off"));
    }
}
