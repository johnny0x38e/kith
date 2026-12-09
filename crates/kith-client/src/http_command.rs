use kith_protocol::command::ClientCommand;
use serde_json::{Value, json};

use crate::ClientError;

pub(crate) fn command_request(command: ClientCommand) -> Result<(&'static str, String, Option<Value>), ClientError> {
    let request = match command {
        ClientCommand::CreateSession { profile_id, cwd, model } => {
            ("POST", "/v1/sessions".to_string(), Some(json!({"profile_id": profile_id, "cwd": cwd, "model": model})))
        }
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
        ClientCommand::Compact { .. } | ClientCommand::Fork { .. } => {
            return Err(ClientError::Server("command not yet supported by HTTP transport".into()));
        }
    };
    Ok(request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::ids::{ProfileId, SessionId};
    use kith_protocol::permission::PermissionMode;

    #[test]
    fn maps_commands_to_server_routes_and_payloads() {
        let session_id = SessionId::new("s1");
        let cases = [
            (
                ClientCommand::CreateSession { profile_id: ProfileId::new("p1"), cwd: None, model: None },
                "POST",
                "/v1/sessions",
                Some(json!({"profile_id":"p1", "cwd":null, "model":null})),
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
                ClientCommand::SetMode { session_id: session_id.clone(), mode: PermissionMode::Plan },
                "PUT",
                "/v1/sessions/s1/mode",
                Some(json!({"mode":"plan"})),
            ),
        ];
        for (command, method, path, body) in cases {
            let actual = command_request(command).unwrap();
            assert_eq!((actual.0, actual.1.as_str(), actual.2), (method, path, body));
        }
        assert!(matches!(command_request(ClientCommand::Compact { session_id }), Err(ClientError::Server(_))));
    }
}
