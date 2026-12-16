use kith_protocol::command::ClientCommand;
use serde_json::{Value, json};

use crate::ClientError;

pub(crate) fn command_request(command: ClientCommand) -> Result<(&'static str, String, Option<Value>), ClientError> {
    let request = match command {
        ClientCommand::CreateSession { cwd, model } => (
            "POST",
            "/v1/sessions".to_string(),
            Some(json!({"cwd": cwd, "model": model.as_deref().map(kith_protocol::provider::ModelIdentity::from_spec)})),
        ),
        ClientCommand::SendMessage { session_id, text } => {
            ("POST", format!("/v1/sessions/{session_id}/messages"), Some(json!({"text": text})))
        }
        ClientCommand::Steer { session_id, text } => {
            ("POST", format!("/v1/sessions/{session_id}/steer"), Some(json!({"text": text, "now": false})))
        }
        ClientCommand::SendNow { session_id, text } => {
            ("POST", format!("/v1/sessions/{session_id}/steer"), Some(json!({"text": text, "now": true})))
        }
        ClientCommand::Interrupt { session_id } => ("POST", format!("/v1/sessions/{session_id}/interrupt"), None),
        ClientCommand::ResolvePermission { session_id, request_id, reply } => {
            ("POST", format!("/v1/sessions/{session_id}/permissions/{request_id}"), Some(json!(reply)))
        }
        ClientCommand::SetMode { session_id, mode } => {
            ("PUT", format!("/v1/sessions/{session_id}/mode"), Some(json!({"mode": mode})))
        }
        ClientCommand::Compact { session_id } => ("POST", format!("/v1/sessions/{session_id}/compact"), None),
        ClientCommand::Fork { session_id, from_entry } => {
            ("POST", format!("/v1/sessions/{session_id}/fork"), Some(json!({"from_entry": from_entry})))
        }
    };
    Ok(request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::ids::{EntryId, SessionId};
    use kith_protocol::permission::PermissionMode;

    #[test]
    fn maps_commands_to_server_routes_and_payloads() {
        let session_id = SessionId::new("s1");
        let cases = [
            (
                ClientCommand::CreateSession { cwd: None, model: None },
                "POST",
                "/v1/sessions",
                Some(json!({"cwd":null, "model":null})),
            ),
            (
                ClientCommand::SendMessage { session_id: session_id.clone(), text: "hello".into() },
                "POST",
                "/v1/sessions/s1/messages",
                Some(json!({"text":"hello"})),
            ),
            (
                ClientCommand::Steer { session_id: session_id.clone(), text: "later".into() },
                "POST",
                "/v1/sessions/s1/steer",
                Some(json!({"text":"later", "now":false})),
            ),
            (
                ClientCommand::SendNow { session_id: session_id.clone(), text: "now".into() },
                "POST",
                "/v1/sessions/s1/steer",
                Some(json!({"text":"now", "now":true})),
            ),
            (ClientCommand::Interrupt { session_id: session_id.clone() }, "POST", "/v1/sessions/s1/interrupt", None),
            (
                ClientCommand::SetMode { session_id: session_id.clone(), mode: PermissionMode::NeverAsk },
                "PUT",
                "/v1/sessions/s1/mode",
                Some(json!({"mode":"never_ask"})),
            ),
            (ClientCommand::Compact { session_id: session_id.clone() }, "POST", "/v1/sessions/s1/compact", None),
            (
                ClientCommand::Fork { session_id: session_id.clone(), from_entry: EntryId::new("e1") },
                "POST",
                "/v1/sessions/s1/fork",
                Some(json!({"from_entry":"e1"})),
            ),
        ];
        for (command, method, path, body) in cases {
            let actual = command_request(command).unwrap();
            assert_eq!((actual.0, actual.1.as_str(), actual.2), (method, path, body));
        }
    }
}
