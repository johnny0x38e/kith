//! Context compaction (docs §6). Staged, cheapest first:
//!  0. cap tool output at ingestion (done by tools)
//!  1. [`CompactionPolicy::microcompact`]: blank out old tool results, keep the calls
//!  2. [`compact`]: LLM summary of the head, keep a recent tail verbatim
//!  3. overflow recovery: if the provider still rejects, compact once more and retry

use crate::provider::{ChatRequest, Provider, ProviderError, ProviderEvent, ProviderStop};
use async_trait::async_trait;
use futures::StreamExt;
use kith_protocol::memory::{MemoryChange, MemoryChangeOp, MemoryItem, MemoryScope};
use kith_protocol::message::{ContentBlock, Message, Role};
use serde::Deserialize;
use std::fmt::Write as _;
use std::sync::Arc;

/// Conservative fallback context window when the active model is not listed by the provider (L8).
pub const UNKNOWN_CONTEXT_WINDOW: u64 = 64_000;

#[derive(Debug, Clone)]
pub struct CompactionPolicy {
    /// Fraction of the window kept free for the next answer + tool results.
    pub reserve_ratio: f32,
    /// Absolute floor for that reserve (applies to windows >= 32k).
    pub min_reserve_tokens: u64,
    /// Recent tail kept verbatim after summarising.
    pub keep_recent_tokens: u64,
    /// Keep the N most recent tool results intact when microcompacting.
    pub keep_tool_results: usize,
    /// Optional absolute compaction threshold cap (L8). `None` = use window reserve only.
    pub compact_cap_tokens: Option<u64>,
}

impl Default for CompactionPolicy {
    fn default() -> Self {
        Self {
            reserve_ratio: 0.15,
            min_reserve_tokens: 16_000,
            keep_recent_tokens: 20_000,
            keep_tool_results: 6,
            compact_cap_tokens: None,
        }
    }
}

/// Cheap token estimate (~4 chars/token). Replaced by provider-reported usage when available.
pub fn estimate_tokens(messages: &[Message]) -> u64 {
    let chars: usize = messages
        .iter()
        .flat_map(|m| m.content.iter())
        .map(|b| match b {
            ContentBlock::Text { text } | ContentBlock::Thinking { text, .. } => text.len(),
            ContentBlock::ToolUse { name, input, .. } => name.len() + input.to_string().len(),
            ContentBlock::ToolResult { content, .. } => content.len(),
            // Image token cost depends on dimensions, not payload size; use a conservative fixed
            // estimate so one screenshot does not look like a whole context window.
            ContentBlock::Image { .. } => 4_000,
        })
        .sum();
    (chars as u64).div_ceil(4)
}

impl CompactionPolicy {
    /// Token count at/above which compaction is due.
    pub fn threshold(&self, window: u64) -> u64 {
        let reserve = (window as f64 * self.reserve_ratio as f64) as u64;
        let reserve = if window >= 32_000 { reserve.max(self.min_reserve_tokens) } else { reserve };
        let t = window.saturating_sub(reserve);
        match self.compact_cap_tokens {
            Some(cap) => t.min(cap),
            None => t,
        }
    }

    pub fn should_compact(&self, used_tokens: u64, window: u64) -> bool {
        used_tokens >= self.threshold(window)
    }

    /// Stage 1. Replaces the content of all but the newest `keep_tool_results` tool results with a
    /// placeholder. Returns how many results were cleared.
    pub fn microcompact(&self, messages: &mut [Message]) -> usize {
        self.microcompact_measured(messages).0
    }

    /// Same as [`Self::microcompact`], returning `(cleared_count, estimated_tokens_freed)`.
    pub fn microcompact_measured(&self, messages: &mut [Message]) -> (usize, u64) {
        let total: usize = messages
            .iter()
            .flat_map(|m| m.content.iter())
            .filter(|b| matches!(b, ContentBlock::ToolResult { .. }))
            .count();
        let mut to_clear = total.saturating_sub(self.keep_tool_results);
        let mut cleared = 0;
        let mut freed_chars = 0usize;
        for m in messages {
            for b in &mut m.content {
                if to_clear == 0 {
                    return (cleared, (freed_chars as u64).div_ceil(4));
                }
                if let ContentBlock::ToolResult { content, .. } = b {
                    if !content.starts_with("[cleared") {
                        let old_len = content.len();
                        let replacement = format!("[cleared old tool result: {old_len} chars]");
                        freed_chars = freed_chars.saturating_add(old_len.saturating_sub(replacement.len()));
                        *content = replacement;
                        cleared += 1;
                    }
                    to_clear -= 1;
                }
            }
        }
        (cleared, (freed_chars as u64).div_ceil(4))
    }

    /// Index where the verbatim tail starts: the earliest *plain user message* such that the tail is
    /// at most `keep_recent_tokens`... but never splits a tool_use/tool_result pair. Returns 0 when
    /// there is nothing worth summarising.
    pub fn split_point(&self, messages: &[Message]) -> usize {
        let is_plain_user = |m: &Message| {
            m.role == Role::User && !m.content.iter().any(|b| matches!(b, ContentBlock::ToolResult { .. }))
        };
        let mut tail = 0u64;
        let mut idx = messages.len();
        while idx > 0 {
            let t = estimate_tokens(&messages[idx - 1..idx]);
            if tail + t > self.keep_recent_tokens {
                break;
            }
            tail += t;
            idx -= 1;
        }
        // move forward (towards the end) to the nearest plain-user boundary at or after idx
        while idx < messages.len() && !is_plain_user(&messages[idx]) {
            idx += 1;
        }
        if idx >= messages.len() { 0 } else { idx }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SummarizeError {
    /// The compaction summarization request itself exceeded the model context window (L8).
    #[error("summarizer context overflow")]
    ContextOverflow,
    #[error("summarizer failed: {0}")]
    Other(String),
}

/// Produces the structured summary text (goal / decisions / files touched / open TODOs / next step).
#[async_trait]
pub trait Summarizer: Send + Sync {
    async fn summarize(&self, head: &[Message], prior_summary: Option<&str>) -> Result<String, SummarizeError>;
}

pub use kith_protocol::context::SUMMARY_PREFIX;

fn drop_oldest_unit(head: &[Message]) -> &[Message] {
    if head.is_empty() {
        return head;
    }
    let mut skip = 1usize;
    while skip < head.len()
        && head[skip].role == Role::User
        && !head[skip].content.is_empty()
        && head[skip].content.iter().all(|b| matches!(b, ContentBlock::ToolResult { .. }))
    {
        skip += 1;
    }
    &head[skip..]
}

/// Strip model-specific [`ContentBlock::Thinking`] blocks from `messages`.
pub fn strip_thinking(messages: &[Message]) -> Vec<Message> {
    messages
        .iter()
        .filter_map(|m| {
            let content: Vec<ContentBlock> =
                m.content.iter().filter(|b| !matches!(b, ContentBlock::Thinking { .. })).cloned().collect();
            if content.is_empty() { None } else { Some(Message { role: m.role, content }) }
        })
        .collect()
}

/// Format messages into a plain-text transcript for compaction summaries and memory extraction.
/// Thinking blocks are omitted.
pub fn format_transcript(messages: &[Message]) -> String {
    let mut out = String::new();
    for msg in messages {
        let role = match msg.role {
            Role::User => "User",
            Role::Assistant => "Assistant",
        };
        let mut parts = Vec::new();
        for block in &msg.content {
            match block {
                ContentBlock::Text { text } => {
                    let trimmed = text.trim();
                    if !trimmed.is_empty() {
                        parts.push(trimmed.to_owned());
                    }
                }
                ContentBlock::ToolUse { name, input, .. } => {
                    parts.push(format!("[tool_use {name}: {input}]"));
                }
                ContentBlock::ToolResult { content, is_error, .. } => {
                    let label = if *is_error { "tool_error" } else { "tool_result" };
                    parts.push(format!("[{label}: {content}]"));
                }
                ContentBlock::Thinking { .. } => {}
                ContentBlock::Image { .. } => parts.push("[image]".into()),
            }
        }
        if !parts.is_empty() {
            if !out.is_empty() {
                out.push_str("\n\n");
            }
            let _ = write!(out, "{role}: {}", parts.join("\n"));
        }
    }
    out
}

async fn collect_provider_text(
    provider: &dyn Provider,
    req: ChatRequest,
) -> Result<(String, ProviderStop), ProviderError> {
    let mut stream = provider.stream(req).await?;
    let mut text = String::new();
    let mut stop = ProviderStop::EndTurn;
    while let Some(item) = stream.next().await {
        match item? {
            ProviderEvent::TextDelta(delta) => text.push_str(&delta),
            ProviderEvent::Done(reason) => {
                stop = reason;
                break;
            }
            _ => {}
        }
    }
    Ok((text, stop))
}

const COMPACTION_SYSTEM_PROMPT: &str = "\
You summarize an earlier portion of a conversation so the assistant can continue seamlessly.\n\
Output concise Markdown using these exact headings:\n\
## Goal\n\
## Constraints & preferences\n\
## Progress & decisions\n\
## Files & artifacts touched\n\
## Open TODOs\n\
## Next step\n\n\
Preserve concrete file paths, identifiers, decisions, and unresolved items. Omit filler and chatter. \
If a prior summary is provided, update it in place into a single rolling summary.";

/// Default output token limit for compaction summaries.
pub const DEFAULT_SUMMARY_MAX_TOKENS: u32 = 2048;

/// [`Summarizer`] backed by a configured [`Provider`] and model (typically the owner compaction model).
///
/// Calls [`Provider::stream`] directly with no tools and thinking at the cheapest level the model
/// supports so summary requests never invoke tools or recursively trigger compaction.
pub struct ProviderSummarizer {
    provider: Arc<dyn Provider>,
    model: String,
    pub max_tokens: u32,
}

impl ProviderSummarizer {
    pub fn new(provider: Arc<dyn Provider>, model: impl Into<String>) -> Self {
        Self { provider, model: model.into(), max_tokens: DEFAULT_SUMMARY_MAX_TOKENS }
    }

    pub fn model(&self) -> &str {
        &self.model
    }
}

#[async_trait]
impl Summarizer for ProviderSummarizer {
    async fn summarize(&self, head: &[Message], prior_summary: Option<&str>) -> Result<String, SummarizeError> {
        let mut prompt = String::new();
        let mut transcript_slice = head;
        if let Some(prior) = prior_summary {
            let body = prior.strip_prefix(SUMMARY_PREFIX).unwrap_or(prior).trim();
            if !body.is_empty() {
                let _ = write!(prompt, "<prior_summary>\n{body}\n</prior_summary>\n\n");
            }
            if head.first().is_some_and(|m| m.text().starts_with(SUMMARY_PREFIX)) {
                transcript_slice = &head[1..];
            }
        }
        let transcript = format_transcript(transcript_slice);
        if !transcript.is_empty() {
            let _ = write!(prompt, "<conversation>\n{transcript}\n</conversation>\n\n");
        }
        prompt.push_str("Write the updated structured summary.");

        let req = ChatRequest {
            model: self.model.clone(),
            system: COMPACTION_SYSTEM_PROMPT.into(),
            messages: vec![Message::user_text(prompt)],
            tools: Vec::new(),
            max_tokens: self.max_tokens,
            temperature: Some(0.0),
            thinking: crate::provider::cheapest_thinking_for(self.provider.as_ref(), &self.model),
            end_user: None,
            session_id: None,
        };
        let (raw, _) = collect_provider_text(self.provider.as_ref(), req).await.map_err(|e| match e {
            ProviderError::ContextOverflow => SummarizeError::ContextOverflow,
            other => SummarizeError::Other(other.to_string()),
        })?;
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(SummarizeError::Other("summarizer returned empty summary".into()));
        }
        Ok(trimmed.to_owned())
    }
}

/// Maximum number of candidate memories extracted from one `PreCompact` pass.
pub const MAX_PRECOMPACT_CANDIDATES: usize = 5;

/// Default output token limit for pre-compaction memory extraction.
pub const DEFAULT_EXTRACTION_MAX_TOKENS: u32 = 1024;

/// Extracts durable memory changes from a conversation.
#[async_trait]
pub trait MemoryExtractor: Send + Sync {
    async fn extract(&self, messages: &[Message], existing: &[MemoryItem]) -> Result<Vec<MemoryChange>, String>;
}

/// System prompt used by [`ProviderMemoryExtractor`]. Tests can key off this to recognise extraction calls.
pub const MEMORY_EXTRACTION_SYSTEM_PROMPT: &str = "\
You extract durable facts, preferences, and decisions worth remembering from a conversation.\n\
Return ONLY valid JSON matching this schema:\n\
{\"changes\":[{\"op\":\"add\"|\"update\"|\"delete\",\"id\":\"existing-id or omit\",\"scope\":\"project\"|\"global\",\"content\":\"...\",\"tags\":[\"...\"]}]}\n\n\
Rules:\n\
- Include only durable, reusable facts (preferences, environment details, team conventions, decisions). \
Skip transient debugging noise or one-off task output.\n\
- Use add for a new fact. Use update with the existing id when a stored memory is outdated. \
Use delete with the existing id when a stored memory is contradicted or no longer true.\n\
- Do not add a fact that is already present in <existing_memories>.\n\
- Use \"project\" for project-specific facts and \"global\" for facts across projects.\n\
- Return {\"changes\":[]} when nothing should change.\n\
- At most 5 items.";

/// [`MemoryExtractor`] backed by a configured [`Provider`] and model (typically `compaction_model`).
pub struct ProviderMemoryExtractor {
    provider: Arc<dyn Provider>,
    model: String,
    pub max_tokens: u32,
}

impl ProviderMemoryExtractor {
    pub fn new(provider: Arc<dyn Provider>, model: impl Into<String>) -> Self {
        Self { provider, model: model.into(), max_tokens: DEFAULT_EXTRACTION_MAX_TOKENS }
    }

    pub fn model(&self) -> &str {
        &self.model
    }
}

#[async_trait]
impl MemoryExtractor for ProviderMemoryExtractor {
    async fn extract(&self, messages: &[Message], existing: &[MemoryItem]) -> Result<Vec<MemoryChange>, String> {
        let sanitized = strip_thinking(messages);
        if sanitized.is_empty() {
            return Ok(Vec::new());
        }

        let mut existing_block = String::new();
        if !existing.is_empty() {
            existing_block.push_str("<existing_memories>\n");
            for item in existing {
                let scope = match item.scope {
                    MemoryScope::Global => "global",
                    MemoryScope::Project => "project",
                };
                let _ = writeln!(existing_block, "- [{}] ({scope}) {}", item.id, item.content);
            }
            existing_block.push_str("</existing_memories>\n\n");
        }

        let thinking = crate::provider::cheapest_thinking_for(self.provider.as_ref(), &self.model);
        let mut current = sanitized.as_slice();
        loop {
            let transcript = format_transcript(current);
            if transcript.is_empty() {
                return Ok(Vec::new());
            }
            let prompt = format!(
                "{existing_block}<conversation>\n{transcript}\n</conversation>\n\n\
                 Extract durable memory changes as JSON."
            );
            let req = ChatRequest {
                model: self.model.clone(),
                system: MEMORY_EXTRACTION_SYSTEM_PROMPT.into(),
                messages: vec![Message::user_text(prompt)],
                tools: Vec::new(),
                max_tokens: self.max_tokens,
                temperature: Some(0.0),
                thinking,
                end_user: None,
                session_id: None,
            };
            match collect_provider_text(self.provider.as_ref(), req).await {
                Ok((raw, stop)) => {
                    if stop == ProviderStop::MaxTokens {
                        tracing::warn!(
                            model = %self.model,
                            bytes = raw.len(),
                            ?thinking,
                            "memory extraction response was truncated at max_tokens"
                        );
                    }
                    return parse_memory_changes(&raw);
                }
                Err(ProviderError::ContextOverflow) => {
                    current = drop_oldest_unit(current);
                    if current.is_empty() {
                        return Ok(Vec::new());
                    }
                }
                Err(e) => return Err(e.to_string()),
            }
        }
    }
}

#[derive(Deserialize)]
struct RawCandidateEnvelope {
    #[serde(default)]
    changes: Vec<RawCandidate>,
    #[serde(default)]
    memories: Vec<RawCandidate>,
}

#[derive(Deserialize)]
struct RawCandidate {
    #[serde(default)]
    op: Option<String>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    content: String,
    #[serde(default)]
    tags: Vec<String>,
}

fn strip_code_fences(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let after_lang = rest.split_once('\n').map_or(rest, |(_, body)| body);
        if let Some(inner) = after_lang.strip_suffix("```") {
            return inner.trim();
        }
    }
    trimmed
}

/// Parse JSON returned by a memory extractor (`{"changes":[...]}`, `{"memories":[...]}`, or `[...]`,
/// optionally wrapped in Markdown code fences). A `memories` item is treated as an add.
pub fn parse_memory_changes(raw: &str) -> Result<Vec<MemoryChange>, String> {
    let cleaned = strip_code_fences(raw);
    if cleaned.is_empty() {
        return Ok(Vec::new());
    }
    let items: Vec<RawCandidate> = if cleaned.starts_with('[') {
        serde_json::from_str(cleaned).map_err(|e| format!("invalid memory changes JSON: {e}"))?
    } else {
        let envelope: RawCandidateEnvelope =
            serde_json::from_str(cleaned).map_err(|e| format!("invalid memory changes JSON: {e}"))?;
        if envelope.changes.is_empty() { envelope.memories } else { envelope.changes }
    };

    let mut out = Vec::new();
    for item in items {
        let op = match item.op.as_deref().map(str::trim) {
            Some("update") => MemoryChangeOp::Update,
            Some("delete") => MemoryChangeOp::Delete,
            _ => MemoryChangeOp::Add,
        };
        let id = item.id.map(|id| id.trim().to_owned()).filter(|id| !id.is_empty());
        let content = item.content.trim().to_owned();
        if matches!(op, MemoryChangeOp::Add | MemoryChangeOp::Update) && content.is_empty() {
            continue;
        }
        if matches!(op, MemoryChangeOp::Update | MemoryChangeOp::Delete) && id.is_none() {
            continue;
        }
        let scope = match item.scope.as_deref().map(str::trim) {
            Some("global") => MemoryScope::Global,
            _ => MemoryScope::Project,
        };
        let mut tags = Vec::new();
        for tag in item.tags {
            let t = tag.trim();
            if !t.is_empty() && !tags.iter().any(|existing: &String| existing.eq_ignore_ascii_case(t)) {
                tags.push(t.to_owned());
            }
        }
        out.push(MemoryChange { op, id, scope, content, previous: None, tags });
        if out.len() >= MAX_PRECOMPACT_CANDIDATES {
            break;
        }
    }
    Ok(out)
}

/// Kept for callers that still parse the older add-only payload.
pub fn parse_candidate_memories(raw: &str) -> Result<Vec<MemoryChange>, String> {
    parse_memory_changes(raw)
}

/// Stage 2. Replaces `messages[..split]` with one summary user message. Returns
/// `(summary_text, new_messages, tokens_before, tokens_after)`.
///
/// Thinking blocks are stripped before summarization so summaries never retain model-specific
/// chains of thought (L11). If the summarization request itself returns
/// [`SummarizeError::ContextOverflow`], drops the oldest entries from `head` (without stranding a
/// `ToolResult`) and retries (L8).
pub async fn compact_at(
    messages: &[Message],
    split: usize,
    summarizer: &dyn Summarizer,
) -> Result<Option<(String, Vec<Message>, u64, u64)>, SummarizeError> {
    if split == 0 || split > messages.len() {
        return Ok(None);
    }
    let before = estimate_tokens(messages);
    let (head, tail) = messages.split_at(split);
    let sanitized_head = strip_thinking(head);
    let prior = sanitized_head.first().filter(|m| m.text().starts_with(SUMMARY_PREFIX)).map(|m| m.text());
    let mut current = sanitized_head.as_slice();
    let summary = loop {
        match summarizer.summarize(current, prior.as_deref()).await {
            Ok(s) => break s,
            Err(SummarizeError::ContextOverflow) => {
                current = drop_oldest_unit(current);
                if current.is_empty() {
                    return Err(SummarizeError::ContextOverflow);
                }
            }
            Err(e) => return Err(e),
        }
    };
    let mut out = Vec::with_capacity(tail.len() + 1);
    out.push(Message::user_text(format!("{SUMMARY_PREFIX}{summary}")));
    out.extend_from_slice(tail);
    let after = estimate_tokens(&out);
    Ok(Some((summary, out, before, after)))
}

/// Stage 2 using `policy.split_point(messages)`. Returns `(new_messages, tokens_before, tokens_after)`.
pub async fn compact(
    policy: &CompactionPolicy,
    messages: &[Message],
    summarizer: &dyn Summarizer,
) -> Result<Option<(Vec<Message>, u64, u64)>, SummarizeError> {
    let split = policy.split_point(messages);
    Ok(compact_at(messages, split, summarizer).await?.map(|(_, out, before, after)| (out, before, after)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::ThinkingMode;
    use kith_protocol::ids::ToolCallId;

    fn tool_pair(i: usize, size: usize) -> [Message; 2] {
        let id = ToolCallId::new(format!("c{i}"));
        [
            Message::assistant(vec![ContentBlock::ToolUse {
                id: id.clone(),
                name: "read".into(),
                input: serde_json::json!({}),
            }]),
            Message {
                role: Role::User,
                content: vec![ContentBlock::tool_result(
                    id,
                    "x".repeat(size),
                    kith_protocol::message::ToolResultStatus::Ok,
                )],
            },
        ]
    }

    #[test]
    fn threshold_math() {
        let p = CompactionPolicy::default();
        assert_eq!(p.threshold(200_000), 170_000); // 15% = 30k > 16k floor
        assert_eq!(p.threshold(40_000), 24_000); // 15% = 6k < 16k floor
        assert!(p.should_compact(170_000, 200_000));
        assert!(!p.should_compact(100_000, 200_000));
    }

    #[test]
    fn microcompact_keeps_newest() {
        let p = CompactionPolicy { keep_tool_results: 1, ..Default::default() };
        let mut msgs: Vec<Message> = (0..3).flat_map(|i| tool_pair(i, 100)).collect();
        assert_eq!(p.microcompact(&mut msgs), 2);
        let last = msgs.last().unwrap();
        assert!(matches!(&last.content[0], ContentBlock::ToolResult { content, .. } if content.len() == 100));
    }

    struct Fake;
    #[async_trait]
    impl Summarizer for Fake {
        async fn summarize(&self, _h: &[Message], _p: Option<&str>) -> Result<String, SummarizeError> {
            Ok("did stuff".into())
        }
    }

    #[tokio::test]
    async fn compact_keeps_tool_pairs_and_tail() {
        let p = CompactionPolicy { keep_recent_tokens: 50, ..Default::default() };
        let mut msgs = vec![Message::user_text("a".repeat(400))];
        msgs.extend(tool_pair(0, 400));
        msgs.push(Message::user_text("second task"));
        msgs.extend(tool_pair(1, 100));
        let (out, before, after) = compact(&p, &msgs, &Fake).await.unwrap().unwrap();
        assert!(after < before);
        assert!(out[0].text().starts_with(SUMMARY_PREFIX));
        // tail starts at a plain user message, so no orphaned tool_result
        assert_eq!(out[1].text(), "second task");
    }

    #[tokio::test]
    async fn provider_summarizer_uses_configured_model_without_tools_and_retries_overflow() {
        use crate::provider::fake::{FakeOutcome, FakeProvider};
        use kith_protocol::message::ThinkingOrigin;

        let fake = Arc::new(FakeProvider::new(vec![
            FakeOutcome::Fail(ProviderError::ContextOverflow),
            FakeOutcome::text("## Goal\nKeep shipping\n## Next step\nRun tests"),
        ]));
        let summarizer = ProviderSummarizer::new(fake.clone(), "cheap-mini");
        let policy = CompactionPolicy { keep_recent_tokens: 10, ..Default::default() };

        let msgs = vec![
            Message::user_text("old-1 ".repeat(30)),
            Message::assistant(vec![
                ContentBlock::Thinking {
                    text: "secret thought".into(),
                    origin: Some(ThinkingOrigin { provider: "mock".into(), model: "m".into() }),
                    signature: None,
                    encrypted: None,
                },
                ContentBlock::Text { text: "old-reply".into() },
            ]),
            Message::user_text("old-2 ".repeat(30)),
            Message::user_text("tail"),
        ];

        let (out, _, _) = compact(&policy, &msgs, &summarizer).await.unwrap().unwrap();
        assert!(out[0].text().contains("Keep shipping"));
        assert_eq!(out[1].text(), "tail");

        let reqs = fake.requests();
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[0].model, "cheap-mini");
        assert!(reqs[0].tools.is_empty());
        assert_eq!(reqs[0].thinking, ThinkingMode::Off);
        assert!(!reqs[0].messages[0].text().contains("secret thought"));
        // After ContextOverflow, oldest message was dropped before retrying.
        assert!(!reqs[1].messages[0].text().contains("old-1"));
        assert!(reqs[1].messages[0].text().contains("old-2"));
    }

    #[test]
    fn parse_candidate_memories_handles_fences_scopes_tags_and_caps() {
        let raw = r#"```json
{
  "memories": [
    {"scope": "project", "content": "  Use just ci before commit  ", "tags": ["dev", "DEV", "  "]},
    {"scope": "global", "content": "Prefers concise Chinese answers", "tags": ["style"]},
    {"scope": "global", "content": "Wi-Fi is Home5G", "tags": []},
    {"scope": "unknown", "content": "Fallback to project scope", "tags": ["misc"]},
    {"scope": "project", "content": "   ", "tags": []},
    {"scope": "project", "content": "Fifth item", "tags": []},
    {"scope": "project", "content": "Sixth item gets dropped", "tags": []}
  ]
}
```"#;
        let items = parse_memory_changes(raw).unwrap();
        assert_eq!(items.len(), MAX_PRECOMPACT_CANDIDATES);
        assert_eq!(items[0].op, MemoryChangeOp::Add);
        assert_eq!(items[0].scope, MemoryScope::Project);
        assert_eq!(items[0].content, "Use just ci before commit");
        assert_eq!(items[0].tags, vec!["dev"]);
        assert_eq!(items[1].scope, MemoryScope::Global);
        assert_eq!(items[2].scope, MemoryScope::Global);
        assert_eq!(items[3].scope, MemoryScope::Project);
        assert_eq!(items[4].content, "Fifth item");
    }

    #[tokio::test]
    async fn provider_memory_extractor_retries_overflow_and_strips_thinking() {
        use crate::provider::fake::{FakeOutcome, FakeProvider};
        use kith_protocol::message::ThinkingOrigin;

        let fake = Arc::new(
            FakeProvider::new(vec![
                FakeOutcome::Fail(ProviderError::ContextOverflow),
                FakeOutcome::text(
                    r#"{"memories":[{"scope":"global","content":"Drinks black coffee","tags":["pref"]}]}"#,
                ),
            ])
            .consume_memory_extraction(),
        );
        let extractor = ProviderMemoryExtractor::new(fake.clone(), "cheap-mini");
        let msgs = vec![
            Message::user_text("oldest message"),
            Message::assistant(vec![
                ContentBlock::Thinking {
                    text: "private chain".into(),
                    origin: Some(ThinkingOrigin { provider: "mock".into(), model: "m".into() }),
                    signature: None,
                    encrypted: None,
                },
                ContentBlock::Text { text: "Noted: you prefer black coffee.".into() },
            ]),
        ];

        let items = extractor.extract(&msgs, &[]).await.unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].scope, MemoryScope::Global);
        assert_eq!(items[0].op, MemoryChangeOp::Add);
        assert_eq!(items[0].content, "Drinks black coffee");

        let reqs = fake.requests();
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[0].model, "cheap-mini");
        assert!(reqs[0].tools.is_empty());
        assert_eq!(reqs[0].thinking, ThinkingMode::Off);
        assert!(!reqs[0].messages[0].text().contains("private chain"));
        assert!(!reqs[1].messages[0].text().contains("oldest message"));
    }
}
