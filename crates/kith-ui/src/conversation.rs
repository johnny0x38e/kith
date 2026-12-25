use super::run_status::Phase;
use super::transcript::{PromptCard, Transcript, is_file_tool, prompt_anchors, prompt_indices, turn_action_indices};
use kith_protocol::event::PromptRecord;
use kith_protocol::files::TurnFileResult;
use kith_protocol::ids::ToolCallId;
use kith_protocol::message::{ContentBlock, Message, Role};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum RowKey {
    History,
    DateDivider(i32, u8, u8),
    User(usize),
    Reply(usize, usize),
    Work(String),
    Files(ToolCallId),
    Prompt(String),
    Turn(u32),
    Draft,
    Activity,
    Notice,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum WorkPart {
    Thinking { message: usize, block: usize, key: usize },
    Tools(Vec<usize>),
    LiveThinking,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct WorkRow {
    pub parts: Vec<WorkPart>,
    pub calls: Vec<usize>,
    pub key: String,
    pub live: bool,
    pub following_model: Option<usize>,
    pub live_model: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum RowBody {
    History,
    DateDivider(i64),
    User(usize),
    Reply { message: usize, block: usize, last: bool, result: Option<usize> },
    Work(WorkRow),
    Files(Vec<usize>),
    Prompt(usize),
    Turn(usize),
    Draft,
    Activity,
    Notice,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ConversationRow {
    pub key: RowKey,
    pub body: RowBody,
}

#[derive(Debug, Default)]
pub(super) struct ConversationLayout {
    pub rows: Vec<ConversationRow>,
    /// Message index and corresponding virtual-list row for each user prompt.
    pub history: Vec<(usize, usize)>,
    pub base: usize,
    pub assistant_entries: HashMap<usize, kith_protocol::ids::EntryId>,
    pub user_entries: HashMap<usize, kith_protocol::ids::EntryId>,
}

/// Only structural changes require rebuilding the row index. Streaming text and UI hover state
/// can reuse the same rows until a message, tool, prompt, or notice is added or removed.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct ConversationInputs {
    messages: usize,
    entries: usize,
    tools: usize,
    prompts: usize,
    pending: [usize; 3],
    before: Option<usize>,
    active_prompt: Option<kith_protocol::ids::EntryId>,
    turns: usize,
    draft: bool,
    thinking: bool,
    notice: bool,
    phase: Option<Phase>,
    /// Current local calendar day so midnight rollover refreshes date-divider labels.
    today: Option<(i32, u8, u8)>,
    /// Count and endpoints of non-zero message timestamps so late timestamp hydration rebuilds dividers.
    timestamps_sig: (usize, i64, i64),
    /// Tool calls that own an artifact. A block with artifacts gets a result
    /// card even when it changed no files.
    artifact_calls: Vec<ToolCallId>,
}

impl ConversationInputs {
    pub(super) fn new(
        transcript: &Transcript,
        turns: usize,
        notice: bool,
        phase: Option<&Phase>,
        artifact_calls: &[ToolCallId],
    ) -> Self {
        let mut artifact_calls = artifact_calls.to_vec();
        artifact_calls.sort();
        artifact_calls.dedup();
        let offset = super::time_fmt::local_offset();
        let today = super::time_fmt::local_day_key(super::time_fmt::now_ms(), offset);
        let timestamps_sig = (
            transcript.message_timestamps.iter().filter(|&&ts| ts > 0).count(),
            transcript.message_timestamps.first().copied().unwrap_or(0),
            transcript.message_timestamps.last().copied().unwrap_or(0),
        );
        Self {
            messages: transcript.messages.len(),
            entries: transcript.entries.len(),
            tools: transcript.tools.len(),
            prompts: transcript.prompts.len(),
            pending: [
                transcript.pending.len(),
                transcript.pending_questions.len(),
                transcript.pending_memory_proposals.len(),
            ],
            before: transcript.history_cursor.as_ref().map(|cursor| cursor.before),
            active_prompt: transcript.active_prompt.clone(),
            turns,
            draft: !transcript.draft.is_empty(),
            thinking: !transcript.thinking.trim().is_empty(),
            notice,
            phase: phase.cloned(),
            today,
            timestamps_sig,
            artifact_calls,
        }
    }
}

fn is_prompt(message: &Message) -> bool {
    message.role == Role::User
        && message.content.iter().any(|block| match block {
            ContentBlock::Text { text } => !text.is_empty(),
            ContentBlock::Image { .. } => true,
            _ => false,
        })
}

struct LayoutBuilder<'a> {
    transcript: &'a Transcript,
    layout: ConversationLayout,
    work: WorkRow,
    files: Vec<usize>,
    /// Tool calls of the most recently flushed work block. The file/artifact
    /// card that follows the block uses them to find the block's artifacts.
    block_calls: Vec<usize>,
    artifact_calls: &'a [ToolCallId],
}

impl LayoutBuilder<'_> {
    fn push(&mut self, key: RowKey, body: RowBody) {
        self.layout.rows.push(ConversationRow { key, body });
    }

    fn flush_work(&mut self, live: bool) {
        if self.work.parts.is_empty() {
            return;
        }
        let mut work = std::mem::take(&mut self.work);
        work.live = live;
        self.block_calls = work.calls.clone();
        self.push(RowKey::Work(work.key.clone()), RowBody::Work(work));
    }

    fn flush_files(&mut self) {
        let calls = std::mem::take(&mut self.block_calls);
        let has_artifacts = calls.iter().any(|&ix| self.artifact_calls.contains(&self.transcript.tools[ix].id));
        if self.files.is_empty() && !has_artifacts {
            return;
        }
        // The card covers the whole block that just ended: its file tools and
        // the other calls whose artifacts it lists.
        let first = self.files.first().copied().or_else(|| calls.first().copied()).unwrap_or(0);
        let key = RowKey::Files(self.transcript.tools[first].id.clone());
        self.files.clear();
        let calls = if calls.is_empty() { vec![first] } else { calls };
        self.push(key, RowBody::Files(calls));
    }

    fn boundary(&mut self) {
        self.flush_work(false);
        self.flush_files();
    }

    fn work_key(&mut self, key: impl FnOnce() -> String) {
        if self.work.key.is_empty() {
            self.work.key = key();
        }
    }

    fn tool(&mut self, index: usize, key: impl FnOnce() -> String) {
        let name = &self.transcript.tools[index].name;
        if is_file_tool(name) {
            self.files.push(index);
        }
        self.work_key(key);
        self.work.calls.push(index);
        if let Some(WorkPart::Tools(indices)) = self.work.parts.last_mut() {
            indices.push(index);
        } else {
            self.work.parts.push(WorkPart::Tools(vec![index]));
        }
    }

    fn prompt(&mut self, index: usize) {
        self.boundary();
        self.push(RowKey::Prompt(self.transcript.prompts[index].key()), RowBody::Prompt(index));
    }

    fn turn(&mut self, turns: &[TurnFileResult], index: Option<usize>) {
        if let Some(index) = index {
            let result = &turns[index];
            // An incomplete comparison with no files (capture failed or too
            // large) has nothing trustworthy to show in the conversation.
            if !result.files.is_empty() {
                self.push(RowKey::Turn(result.turn), RowBody::Turn(index));
            }
        }
    }
}

impl ConversationLayout {
    pub(super) fn build(
        transcript: &Transcript,
        turns: &[TurnFileResult],
        notice: bool,
        phase: Option<&Phase>,
        artifact_calls: &[ToolCallId],
    ) -> Self {
        let messages = &transcript.messages;
        let base = transcript.history_cursor.as_ref().map_or(0, |cursor| cursor.before);
        let mut builder = LayoutBuilder {
            transcript,
            layout: Self { base, ..Default::default() },
            work: WorkRow::default(),
            files: Vec::new(),
            block_calls: Vec::new(),
            artifact_calls,
        };
        builder.layout.assistant_entries = messages
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, message)| message.role == Role::Assistant)
            .zip(transcript.entries.iter().rev().filter(|entry| entry.kind == "assistant"))
            .map(|((index, _), entry)| (index, entry.id.clone()))
            .collect();
        if transcript.history_cursor.is_some() {
            builder.push(RowKey::History, RowBody::History);
        }

        let prompt_indices = prompt_indices(messages, &transcript.entries);
        builder.layout.user_entries = prompt_indices.iter().map(|(id, &index)| (index, id.clone())).collect();
        let mut turn_by_prompt = HashMap::new();
        let mut unmatched = Vec::new();
        for (index, turn) in turns.iter().enumerate() {
            if let Some(&message) = turn.prompt_entry.as_ref().and_then(|entry| prompt_indices.get(entry)) {
                turn_by_prompt.insert(message, index);
            } else if transcript.history_cursor.is_none() {
                unmatched.push(index);
            }
        }
        let used = turn_by_prompt.keys().copied().collect::<HashSet<_>>();
        let free = messages
            .iter()
            .enumerate()
            .filter_map(|(index, message)| (is_prompt(message) && !used.contains(&index)).then_some(index));
        turn_by_prompt.extend(free.zip(unmatched));
        let live_prompt = transcript.active_prompt.as_ref().and_then(|entry| prompt_indices.get(entry)).copied();
        let turn_starts: Vec<_> =
            turn_by_prompt.iter().map(|(&message, &index)| (message, turns[index].turn)).collect();
        let results_for_actions: HashMap<_, _> = turn_action_indices(messages, &turn_starts, live_prompt)
            .into_iter()
            .filter_map(|(turn, message)| {
                turns.iter().position(|result| result.turn == turn).map(|index| (message, index))
            })
            .collect();

        let skipped_questions = transcript.history_cursor.as_ref().map_or(0, |cursor| cursor.skipped_questions);
        let mut anchors = prompt_anchors(messages, &transcript.prompts, skipped_questions);
        let message_indices: HashMap<_, _> = builder
            .layout
            .assistant_entries
            .iter()
            .map(|(&index, entry)| (entry, index))
            .chain(prompt_indices.iter().map(|(entry, &index)| (entry, index)))
            .collect();
        for (card, anchor) in transcript.prompts.iter().zip(&mut anchors) {
            if let Some(entry) = card.memory_proposal().and_then(|proposal| proposal.after_entry.as_ref())
                && let Some(&index) = message_indices.get(entry)
                && let Some(block) = messages[index].content.len().checked_sub(1)
            {
                *anchor = Some((index, block));
            }
        }
        let mut cards_at = HashMap::<(usize, usize), Vec<usize>>::new();
        for (card, anchor) in anchors.iter().enumerate() {
            if let Some(anchor) = anchor {
                cards_at.entry(*anchor).or_default().push(card);
            }
        }
        let tool_indices: HashMap<_, _> =
            transcript.tools.iter().enumerate().map(|(index, line)| (&line.id, index)).collect();
        let offset = super::time_fmt::local_offset();
        let mut last_day: Option<(i32, u8, u8)> = None;
        let mut shown = HashSet::new();
        let mut active_result = None;
        let mut extra_thinking = 0;
        for (index, message) in messages.iter().enumerate() {
            let absolute = base + index;
            let msg_ts = transcript.message_timestamp(index);
            let msg_day = msg_ts.and_then(|ts| super::time_fmt::local_day_key(ts, offset));
            if is_prompt(message) {
                builder.boundary();
                builder.turn(turns, active_result.take());
                if let (Some(ts), Some(day)) = (msg_ts, msg_day)
                    && Some(day) != last_day
                {
                    builder.push(RowKey::DateDivider(day.0, day.1, day.2), RowBody::DateDivider(ts));
                    last_day = Some(day);
                }
                active_result = turn_by_prompt.get(&index).copied();
                builder.layout.history.push((index, builder.layout.rows.len()));
                builder.push(RowKey::User(absolute), RowBody::User(index));
            }
            let mut first_thinking = true;
            let last_text = message
                .content
                .iter()
                .rposition(|block| matches!(block, ContentBlock::Text { text } if !text.is_empty()));
            let mut assistant_emitted = false;
            for (block_index, block) in message.content.iter().enumerate() {
                if message.role == Role::Assistant {
                    match block {
                        ContentBlock::Thinking { text, .. } if !text.trim().is_empty() => {
                            if !assistant_emitted
                                && let (Some(ts), Some(day)) = (msg_ts, msg_day)
                                && Some(day) != last_day
                            {
                                builder.boundary();
                                builder.push(RowKey::DateDivider(day.0, day.1, day.2), RowBody::DateDivider(ts));
                                last_day = Some(day);
                            }
                            assistant_emitted = true;
                            let key = if first_thinking {
                                first_thinking = false;
                                index
                            } else {
                                extra_thinking += 1;
                                usize::MAX - extra_thinking
                            };
                            builder.work_key(|| format!("work:{absolute}:{block_index}"));
                            builder.work.parts.push(WorkPart::Thinking { message: index, block: block_index, key });
                        }
                        ContentBlock::Text { text } if !text.is_empty() => {
                            if !builder.work.parts.is_empty() {
                                builder.work.following_model = Some(index);
                            }
                            builder.boundary();
                            if !assistant_emitted
                                && let (Some(ts), Some(day)) = (msg_ts, msg_day)
                                && Some(day) != last_day
                            {
                                builder.push(RowKey::DateDivider(day.0, day.1, day.2), RowBody::DateDivider(ts));
                                last_day = Some(day);
                            }
                            assistant_emitted = true;
                            let last = last_text == Some(block_index);
                            let result = if last { results_for_actions.get(&index).copied() } else { None };
                            builder.push(
                                RowKey::Reply(absolute, block_index),
                                RowBody::Reply { message: index, block: block_index, last, result },
                            );
                        }
                        ContentBlock::ToolUse { id, .. } => {
                            if let Some(&tool) = tool_indices.get(id)
                                && shown.insert(tool)
                            {
                                if !assistant_emitted
                                    && let (Some(ts), Some(day)) = (msg_ts, msg_day)
                                    && Some(day) != last_day
                                {
                                    builder.boundary();
                                    builder.push(RowKey::DateDivider(day.0, day.1, day.2), RowBody::DateDivider(ts));
                                    last_day = Some(day);
                                }
                                assistant_emitted = true;
                                builder.tool(tool, || format!("work:{absolute}:{block_index}"));
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(cards) = cards_at.get(&(index, block_index)) {
                    for &card in cards {
                        builder.prompt(card);
                    }
                }
            }
        }
        for (index, line) in transcript.tools.iter().enumerate() {
            if !shown.contains(&index) {
                builder.tool(index, || format!("work:tool:{}", line.id));
            }
        }
        for (index, anchor) in anchors.iter().enumerate() {
            let prompt = &transcript.prompts[index];
            if anchor.is_none()
                && (prompt.is_pending()
                    || matches!(prompt, PromptCard::Resolved(PromptRecord::Memory { proposal, .. }) if proposal.after_entry.is_none()))
            {
                builder.prompt(index);
            }
        }
        if !transcript.thinking.trim().is_empty() {
            builder.work_key(|| format!("work:{}:0", base + messages.len()));
            builder.work.parts.push(WorkPart::LiveThinking);
        }
        let working = matches!(phase, Some(Phase::Working | Phase::Thinking | Phase::Tool(_) | Phase::Retrying))
            && transcript.pending.is_empty()
            && transcript.pending_questions.is_empty();
        let has_active_work = working
            && !builder.work.parts.is_empty()
            && (!transcript.thinking.trim().is_empty()
                || (!transcript.await_turn_prompt
                    && (transcript.active_prompt.is_some() || transcript.process_timings.model.is_some()))
                || builder.work.calls.iter().any(|&index| transcript.tools[index].output.is_none()));
        builder.work.live_model = !builder.work.parts.is_empty() && (has_active_work || !transcript.draft.is_empty());
        // File cards and artifact chips wait for the whole work block to end:
        // while the block is live they stay hidden, and once it finishes they
        // appear as a sibling row right after it.
        let live = has_active_work && transcript.draft.is_empty();
        builder.flush_work(live);
        if !live {
            builder.flush_files();
        }
        if (working && !has_active_work && transcript.draft.is_empty()) || phase == Some(&Phase::Compacting) {
            builder.push(RowKey::Activity, RowBody::Activity);
        }
        if !transcript.draft.is_empty() {
            builder.push(RowKey::Draft, RowBody::Draft);
        }
        builder.turn(turns, active_result);
        if notice {
            builder.push(RowKey::Notice, RowBody::Notice);
        }
        builder.layout
    }
}
