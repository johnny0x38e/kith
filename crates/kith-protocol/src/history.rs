use crate::ids::EntryId;
use crate::message::{ContentBlock, Message, Role};
use serde::{Deserialize, Serialize};

/// Brief summary of one user prompt in unloaded history for the conversation rail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryPrompt {
    pub message_index: usize,
    pub question: String,
    #[serde(default)]
    pub answer: String,
    /// Unix timestamp in milliseconds when the user prompt entry was recorded.
    #[serde(default)]
    pub created_at: i64,
}

/// A position in the rebuilt history at a fixed branch leaf. New messages do not move this cursor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryCursor {
    pub leaf: EntryId,
    pub before: usize,
    pub skipped_questions: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryPage {
    pub messages: Vec<Message>,
    /// Unix millisecond timestamps aligned with `messages`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub message_timestamps: Vec<i64>,
    pub truncated: bool,
    pub history_cursor: Option<HistoryCursor>,
}

/// Return whether a message starts a visible user turn in the conversation rail.
pub fn is_user_prompt(message: &Message) -> bool {
    message.role == Role::User
        && (message.content.iter().any(|block| matches!(block, ContentBlock::Text { text } if !text.is_empty()))
            || message.has_images())
}

/// Collapse whitespace, skip code-fence lines, and truncate to `max_chars`.
pub fn summary_excerpt(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    for word in text.lines().filter(|line| !line.trim_start().starts_with("```")).flat_map(str::split_whitespace) {
        if count >= max_chars {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
            count += 1;
            if count >= max_chars {
                break;
            }
        }
        let remaining = max_chars - count;
        for ch in word.chars().take(remaining) {
            out.push(ch);
            count += 1;
        }
    }
    out
}

/// Collect a short preview of assistant text before the next user prompt.
pub fn reply_preview(messages: &[Message], draft: &str) -> String {
    let mut reply = String::new();
    for message in messages {
        if message.role == Role::User {
            if is_user_prompt(message) {
                return reply;
            }
            continue;
        }
        for block in &message.content {
            if let ContentBlock::Text { text } = block {
                append_excerpt(&mut reply, text);
            }
        }
        if reply.len() >= 600 {
            return reply;
        }
    }
    append_excerpt(&mut reply, draft);
    reply
}

fn append_excerpt(output: &mut String, text: &str) {
    if !text.is_empty() && output.len() < 600 {
        if !output.is_empty() {
            output.push(' ');
        }
        output.extend(text.chars().take(300));
    }
}

/// Build lightweight rail summaries for every user prompt in `messages`.
pub fn outline(messages: &[Message]) -> Vec<HistoryPrompt> {
    outline_with_timestamps(messages, &[])
}

/// Build lightweight rail summaries with optional entry timestamps aligned with `messages`.
pub fn outline_with_timestamps(messages: &[Message], timestamps: &[i64]) -> Vec<HistoryPrompt> {
    messages
        .iter()
        .enumerate()
        .filter(|(_, message)| is_user_prompt(message))
        .map(|(message_index, message)| HistoryPrompt {
            message_index,
            question: summary_excerpt(&message.text(), 240),
            answer: summary_excerpt(&reply_preview(&messages[message_index + 1..], ""), 360),
            created_at: timestamps.get(message_index).copied().unwrap_or(0),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{is_user_prompt, outline_with_timestamps, reply_preview, summary_excerpt};
    use crate::ids::ToolCallId;
    use crate::message::{ContentBlock, Message, Role, ToolResultStatus};

    #[test]
    fn summary_excerpt_strips_fences_and_truncates_on_char_boundaries() {
        let input = "第一行   第二行\n```rust\nfn main() {}\n```\n第三行";
        assert_eq!(summary_excerpt(input, 50), "第一行 第二行 fn main() {} 第三行");
        assert_eq!(summary_excerpt(input, 5), "第一行 第");
    }

    #[test]
    fn reply_preview_skips_tool_results_and_stops_at_next_prompt() {
        let messages = [
            Message {
                role: Role::User,
                content: vec![ContentBlock::tool_result(ToolCallId::new("t"), "hidden", ToolResultStatus::Ok)],
            },
            Message::assistant(vec![ContentBlock::Text { text: "answer".into() }]),
            Message::user_text("another question"),
        ];
        assert!(!is_user_prompt(&messages[0]));
        assert!(is_user_prompt(&messages[2]));
        assert_eq!(reply_preview(&messages, "later"), "answer");
        assert_eq!(reply_preview(&messages[..2], "streaming"), "answer streaming");
        assert_eq!(reply_preview(&messages[2..], "later"), "");
    }

    #[test]
    fn outline_collects_user_prompts_with_absolute_indices() {
        let messages = [
            Message::user_text("first question"),
            Message::assistant(vec![ContentBlock::Text { text: "first answer".into() }]),
            Message {
                role: Role::User,
                content: vec![ContentBlock::tool_result(ToolCallId::new("t"), "ignored", ToolResultStatus::Ok)],
            },
            Message::user_text("second question"),
            Message::assistant(vec![ContentBlock::Text { text: "second answer".into() }]),
        ];
        let items = outline_with_timestamps(&messages, &[100, 200, 300, 400, 500]);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].message_index, 0);
        assert_eq!(items[0].question, "first question");
        assert_eq!(items[0].answer, "first answer");
        assert_eq!(items[0].created_at, 100);
        assert_eq!(items[1].message_index, 3);
        assert_eq!(items[1].question, "second question");
        assert_eq!(items[1].answer, "second answer");
        assert_eq!(items[1].created_at, 400);
    }
}
