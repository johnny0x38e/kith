//! Context compaction (docs §6). Staged, cheapest first:
//!  0. cap tool output at ingestion (done by tools)
//!  1. [`CompactionPolicy::microcompact`]: blank out old tool results, keep the calls
//!  2. [`compact`]: LLM summary of the head, keep a recent tail verbatim
//!  3. overflow recovery: if the provider still rejects, compact once more and retry

use async_trait::async_trait;
use kith_protocol::message::{ContentBlock, Message, Role};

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
        for m in messages.iter_mut() {
            for b in m.content.iter_mut() {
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

pub const SUMMARY_PREFIX: &str = "[Summary of earlier conversation]\n";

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

fn strip_thinking(messages: &[Message]) -> Vec<Message> {
    messages
        .iter()
        .filter_map(|m| {
            let content: Vec<ContentBlock> =
                m.content.iter().filter(|b| !matches!(b, ContentBlock::Thinking { .. })).cloned().collect();
            if content.is_empty() { None } else { Some(Message { role: m.role, content }) }
        })
        .collect()
}

/// Stage 2. Replaces `messages[..split]` with one summary user message. Returns the new list and
/// `(tokens_before, tokens_after)`.
///
/// Thinking blocks are stripped before summarization so summaries never retain model-specific
/// chains of thought (L11). If the summarization request itself returns
/// [`SummarizeError::ContextOverflow`], drops the oldest entries from `head` (without stranding a
/// `ToolResult`) and retries (L8).
pub async fn compact(
    policy: &CompactionPolicy,
    messages: &[Message],
    summarizer: &dyn Summarizer,
) -> Result<Option<(Vec<Message>, u64, u64)>, SummarizeError> {
    let split = policy.split_point(messages);
    if split == 0 {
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
    Ok(Some((out, before, after)))
}

#[cfg(test)]
mod tests {
    use super::*;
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
                content: vec![ContentBlock::ToolResult { tool_use_id: id, content: "x".repeat(size), is_error: false }],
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
}
