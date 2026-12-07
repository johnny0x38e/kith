//! Client -> server commands. Over HTTP each variant maps to a REST call (see docs §2); the enum
//! exists so a WebSocket transport / in-process transport can carry the same payloads.

use crate::ids::{PermissionRequestId, ProfileId, SessionId};
use crate::permission::{PermissionMode, PermissionReply};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientCommand {
    CreateSession {
        profile_id: ProfileId,
        cwd: Option<String>,
        model: Option<String>,
    },
    SendMessage {
        session_id: SessionId,
        text: String,
    },
    /// Steer: delivered at the next safe point between steps of the running turn.
    Steer {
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
    use crate::event::{AgentEvent, EventEnvelope};

    #[test]
    fn command_roundtrip() {
        let c = ClientCommand::SendMessage { session_id: SessionId::new("s1"), text: "hi".into() };
        let j = serde_json::to_string(&c).unwrap();
        assert!(j.contains(r#""type":"send_message""#));
        assert_eq!(serde_json::from_str::<ClientCommand>(&j).unwrap(), c);
    }

    #[test]
    fn event_roundtrip() {
        let e = EventEnvelope {
            session_id: SessionId::new("s1"),
            seq: 7,
            ts: 0,
            event: AgentEvent::TextDelta { text: "x".into() },
        };
        let j = serde_json::to_string(&e).unwrap();
        assert_eq!(serde_json::from_str::<EventEnvelope>(&j).unwrap(), e);
    }
}
