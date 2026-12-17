//! Client -> server commands. Over HTTP each variant maps to a REST call (see docs §2); the enum
//! exists so a WebSocket transport / in-process transport can carry the same payloads.

use crate::ids::{PermissionRequestId, SessionId};
use crate::message::{ImageAttachment, Message};
use crate::permission::{PermissionMode, PermissionReply};
use serde::{Deserialize, Serialize};

/// Which per-session input queue a pending message belongs to (L4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueuedKind {
    /// Delivered all-at-once at the next step boundary within the running turn.
    Steer,
    /// Delivered one-at-a-time, each starting a new turn after the current turn ends.
    FollowUp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedMessage {
    pub id: i64,
    pub kind: QueuedKind,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageAttachment>,
}

impl QueuedMessage {
    pub fn into_message(self) -> Message {
        Message::user_input(self.text, self.images)
    }

    /// Fold several queued messages into one user message, joining non-empty text and images.
    pub fn merge(messages: Vec<Self>) -> Option<Message> {
        if messages.is_empty() {
            return None;
        }
        let mut text = Vec::new();
        let mut images = Vec::new();
        for message in messages {
            if !message.text.is_empty() {
                text.push(message.text);
            }
            images.extend(message.images);
        }
        Some(Message::user_input(text.join("\n\n"), images))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BusyMode {
    #[default]
    Steer,
    FollowUp,
    SendNow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum QueueAction {
    Edit { text: String },
    SetKind { kind: QueuedKind },
    Withdraw,
    SendNow,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientCommand {
    CreateSession {
        cwd: Option<String>,
        #[serde(with = "crate::provider::identity")]
        model: Option<String>,
    },
    SendMessage {
        session_id: SessionId,
        text: String,
    },
    /// Steer: delivered at the next safe point between steps of the running turn (all queued at once).
    Steer {
        session_id: SessionId,
        text: String,
    },
    /// Interrupt the running turn and deliver `text` immediately ("send now", L4).
    SendNow {
        session_id: SessionId,
        text: String,
    },
    Interrupt {
        session_id: SessionId,
    },
    SetMode {
        session_id: SessionId,
        mode: PermissionMode,
    },
    ResolvePermission {
        session_id: SessionId,
        request_id: PermissionRequestId,
        reply: PermissionReply,
    },
    Compact {
        session_id: SessionId,
    },
    /// Fork the entry tree at an earlier entry.
    Fork {
        session_id: SessionId,
        from_entry: crate::ids::EntryId,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{AgentEvent, EventDurability, EventEnvelope, ItemDelta, ItemDone, ItemStart};
    use crate::ids::{EntryId, ItemId};
    use crate::message::{Message, Role};

    #[test]
    fn command_roundtrip() {
        let c = ClientCommand::SendMessage { session_id: SessionId::new("s1"), text: "hi".into() };
        let j = serde_json::to_string(&c).unwrap();
        assert!(j.contains(r#""type":"send_message""#));
        assert_eq!(serde_json::from_str::<ClientCommand>(&j).unwrap(), c);
    }

    #[test]
    fn event_roundtrip_and_durability() {
        let delta = EventEnvelope {
            session_id: SessionId::new("s1"),
            seq: 7,
            ts: 0,
            event: AgentEvent::ItemDelta {
                item_id: ItemId::new("item-1"),
                delta: ItemDelta::Text { text: "x".into() },
            },
        };
        assert_eq!(delta.event.durability(), EventDurability::Ephemeral);
        assert!(!delta.event.is_durable());
        let j = serde_json::to_string(&delta).unwrap();
        assert_eq!(serde_json::from_str::<EventEnvelope>(&j).unwrap(), delta);

        let started = AgentEvent::ItemStarted {
            item_id: ItemId::new("item-1"),
            item: ItemStart::Message { role: Role::Assistant },
        };
        assert!(started.is_durable());

        let completed = AgentEvent::ItemCompleted {
            item_id: ItemId::new("item-1"),
            item: ItemDone::Message { entry: EntryId::new("e1"), message: Message::user_text("hi") },
        };
        assert!(completed.is_durable());
        let j2 = serde_json::to_string(&completed).unwrap();
        assert_eq!(serde_json::from_str::<AgentEvent>(&j2).unwrap(), completed);
    }
}
