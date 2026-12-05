//! hestor-client: what every frontend (CLI, desktop, web) uses to talk to hestd.
//!
//! Frontends depend only on [`Transport`]; concrete transports are:
//!  - `HttpSse` (native, reqwest)            — hest, desktop talking to local/remote hestd
//!  - `FetchSse` (wasm32, web-sys fetch)     — web client
//!  - `InProcess` (tokio channels)           — `hest --in-process`, tests

use async_trait::async_trait;
use futures::stream::BoxStream;
use hestor_protocol::command::ClientCommand;
use hestor_protocol::event::EventEnvelope;
use hestor_protocol::ids::SessionId;

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("transport: {0}")]
    Transport(String),
    #[error("unauthorized")]
    Unauthorized,
    #[error("server: {0}")]
    Server(String),
}

/// `?Send` so the same trait works on single-threaded wasm.
#[async_trait(?Send)]
pub trait Transport {
    async fn send(&self, command: ClientCommand) -> Result<(), ClientError>;

    /// Subscribe to a session's events, resuming after `after_seq` (maps to SSE `Last-Event-ID`).
    async fn subscribe(
        &self,
        session: &SessionId,
        after_seq: Option<u64>,
    ) -> Result<BoxStream<'static, Result<EventEnvelope, ClientError>>, ClientError>;
}

/// Server location + credential. Local: loopback/UDS + token file. Remote: https URL + bearer token.
#[derive(Debug, Clone)]
pub struct Endpoint {
    pub base_url: String,
    pub token: Option<String>,
}

impl Default for Endpoint {
    fn default() -> Self {
        Self { base_url: "http://127.0.0.1:7433".into(), token: None }
    }
}
