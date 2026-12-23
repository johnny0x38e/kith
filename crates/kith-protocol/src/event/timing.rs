//! Timing information for conversation process rows, reconstructed from session events.

use super::{AgentEvent, EventEnvelope, ItemDelta, ItemDone, ItemStart};
use crate::ids::{EntryId, ToolCallId};
use crate::message::{ContentBlock, Role};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessSpan {
    pub start_ms: i64,
    pub end_ms: Option<i64>,
}

impl ProcessSpan {
    fn started(ts: i64) -> Self {
        Self { start_ms: ts, end_ms: None }
    }

    pub fn bounds(self, now_ms: i64) -> (i64, i64) {
        (self.start_ms, self.end_ms.unwrap_or(now_ms).max(self.start_ms))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProcessTimings {
    pub messages: BTreeMap<EntryId, ProcessSpan>,
    pub tools: BTreeMap<ToolCallId, ProcessSpan>,
    pub trailing_waits: BTreeMap<ToolCallId, ProcessSpan>,
    pub model: Option<ProcessSpan>,
    pub now_ms: i64,
    first_output_ms: Option<i64>,
    model_after_tool: Option<ToolCallId>,
    open_tools: BTreeSet<ToolCallId>,
}

impl ProcessTimings {
    pub fn tick(&mut self, delta_ms: i64) {
        self.now_ms = self.now_ms.saturating_add(delta_ms);
    }

    fn start_model(&mut self, ts: i64) {
        self.model = Some(ProcessSpan::started(ts));
        self.first_output_ms = None;
        self.model_after_tool = None;
    }

    fn finish_turn(&mut self, ts: i64) {
        for id in std::mem::take(&mut self.open_tools) {
            if let Some(span) = self.tools.get_mut(&id) {
                span.end_ms = Some(ts);
            }
        }
        if let Some(mut span) = self.model.take()
            && let Some(tool) = self.model_after_tool.take()
        {
            span.end_ms.get_or_insert(ts);
            self.trailing_waits.insert(tool, span);
        }
        self.model_after_tool = None;
        self.first_output_ms = None;
    }

    pub fn apply(&mut self, env: &EventEnvelope) {
        let ts = env.ts;
        self.now_ms = self.now_ms.max(ts);
        match &env.event {
            AgentEvent::TurnStarted { .. } => {
                // A previous turn may have been interrupted by a daemon restart without an end event.
                for id in std::mem::take(&mut self.open_tools) {
                    self.tools.remove(&id);
                }
                self.start_model(ts);
            }
            AgentEvent::ItemStarted { item: ItemStart::Message { role: Role::Assistant }, .. } => {
                self.model.get_or_insert_with(|| ProcessSpan::started(ts));
                self.first_output_ms.get_or_insert(ts);
            }
            AgentEvent::ItemDelta { delta: ItemDelta::Thinking { .. }, .. } => {
                self.model.get_or_insert_with(|| ProcessSpan::started(ts));
            }
            AgentEvent::ItemDelta { delta: ItemDelta::Text { .. }, .. } => {
                let span = self.model.get_or_insert_with(|| ProcessSpan::started(ts));
                span.end_ms.get_or_insert(ts);
            }
            AgentEvent::ItemCompleted { item: ItemDone::Message { entry, message }, .. }
                if message.role == Role::Assistant =>
            {
                let model = self.model.take();
                let first_output = self.first_output_ms.take();
                self.model_after_tool = None;
                let has_thinking = message
                    .content
                    .iter()
                    .any(|block| matches!(block, ContentBlock::Thinking { text, .. } if !text.trim().is_empty()));
                let has_text = message
                    .content
                    .iter()
                    .any(|block| matches!(block, ContentBlock::Text { text } if !text.is_empty()));
                if let Some(mut span) = model {
                    if !has_text {
                        span.end_ms = Some(ts);
                    } else if !has_thinking {
                        span.end_ms = span.end_ms.or(first_output);
                    }
                    if has_thinking || has_text {
                        // Reasoning and text deltas are ephemeral. After a reconnect, the exact
                        // boundary between them may be unknown, so omit that duration.
                        if span.end_ms.is_some() {
                            self.messages.insert(entry.clone(), span);
                        }
                    } else if let Some(id) = message.content.iter().find_map(|block| match block {
                        ContentBlock::ToolUse { id, .. } => Some(id),
                        _ => None,
                    }) {
                        self.tools.insert(id.clone(), ProcessSpan::started(span.start_ms));
                        self.open_tools.insert(id.clone());
                    }
                }
            }
            AgentEvent::ItemStarted { item: ItemStart::ToolCall { tool_call_id, .. }, .. } => {
                self.model = None;
                self.first_output_ms = None;
                self.model_after_tool = None;
                let span = self.tools.entry(tool_call_id.clone()).or_insert_with(|| ProcessSpan::started(ts));
                if span.end_ms.is_some() {
                    *span = ProcessSpan::started(ts);
                }
                self.open_tools.insert(tool_call_id.clone());
            }
            AgentEvent::ItemCompleted { item: ItemDone::ToolCall { tool_call_id, .. }, .. } => {
                if let Some(span) = self.tools.get_mut(tool_call_id) {
                    span.end_ms = Some(ts);
                }
                self.open_tools.remove(tool_call_id);
                if self.open_tools.is_empty() {
                    self.start_model(ts);
                    self.model_after_tool = Some(tool_call_id.clone());
                }
            }
            AgentEvent::ItemCompleted { item: ItemDone::Compaction { .. }, .. } => self.start_model(ts),
            AgentEvent::TurnFinished { .. } | AgentEvent::Error { .. } => self.finish_turn(ts),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::StopReason;
    use crate::ids::{ItemId, SessionId};
    use crate::message::{Message, ToolResultStatus};

    fn apply(timings: &mut ProcessTimings, ts: i64, event: AgentEvent) {
        timings.apply(&EventEnvelope { session_id: SessionId::new("session"), seq: ts as u64, ts, event });
    }

    #[test]
    fn tool_process_timings_accumulate_across_calls_and_stop_at_turn_end() {
        let mut timings = ProcessTimings::default();
        apply(&mut timings, 1000, AgentEvent::TurnStarted { turn: 1 });
        let first = ToolCallId::new("first");
        let second = ToolCallId::new("second");
        for (id, start, end) in [(&first, 2000, 4000), (&second, 5000, 7000)] {
            let item_id = ItemId::new(id.as_str());
            apply(
                &mut timings,
                start,
                AgentEvent::ItemStarted {
                    item_id: item_id.clone(),
                    item: ItemStart::ToolCall {
                        tool_call_id: id.clone(),
                        name: "shell".into(),
                        input: serde_json::json!({}),
                    },
                },
            );
            apply(
                &mut timings,
                end,
                AgentEvent::ItemCompleted {
                    item_id,
                    item: ItemDone::ToolCall {
                        tool_call_id: id.clone(),
                        is_error: false,
                        status: ToolResultStatus::Ok,
                        summary: "done".into(),
                    },
                },
            );
        }
        apply(
            &mut timings,
            8000,
            AgentEvent::ItemDelta { item_id: ItemId::new("reply"), delta: ItemDelta::Text { text: "Done".into() } },
        );
        apply(&mut timings, 9000, AgentEvent::TurnFinished { reason: StopReason::EndTurn });
        timings.tick(5000);
        assert_eq!(timings.tools[&first].bounds(timings.now_ms), (2000, 4000));
        assert_eq!(timings.tools[&second].bounds(timings.now_ms), (5000, 7000));
        assert_eq!(timings.trailing_waits[&second].bounds(timings.now_ms), (7000, 8000));
        assert!(timings.model.is_none());
    }

    #[test]
    fn thinking_timer_freezes_at_first_reply_text_without_guessing_on_replay() {
        let mut live = ProcessTimings::default();
        let item = ItemId::new("assistant");
        let entry = EntryId::new("assistant-entry");
        apply(&mut live, 1000, AgentEvent::TurnStarted { turn: 1 });
        apply(
            &mut live,
            2000,
            AgentEvent::ItemStarted { item_id: item.clone(), item: ItemStart::Message { role: Role::Assistant } },
        );
        let mut replay = live.clone();
        apply(
            &mut live,
            4000,
            AgentEvent::ItemDelta { item_id: item.clone(), delta: ItemDelta::Text { text: "reply".into() } },
        );
        let done = AgentEvent::ItemCompleted {
            item_id: item,
            item: ItemDone::Message {
                entry: entry.clone(),
                message: Message::assistant(vec![
                    ContentBlock::Thinking { text: "thought".into(), origin: None, signature: None, encrypted: None },
                    ContentBlock::Text { text: "reply".into() },
                ]),
            },
        };
        apply(&mut live, 8000, done.clone());
        apply(&mut replay, 8000, done);
        assert_eq!(live.messages[&entry].bounds(live.now_ms), (1000, 4000));
        assert!(!replay.messages.contains_key(&entry));
    }
}
