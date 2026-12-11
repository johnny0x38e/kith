//! Legacy two-endpoint MCP HTTP+SSE transport.

use futures::stream::BoxStream;
use futures::{StreamExt, TryStreamExt};
use reqwest_mcp::{Client, Url};
use rmcp::model::{ClientJsonRpcMessage, ServerJsonRpcMessage};
use rmcp::service::RoleClient;
use rmcp::transport::Transport;
use sse_stream::{Sse, SseStream};

const MAX_EVENT_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
#[error("legacy MCP HTTP transport failed")]
pub(super) struct SseTransportError;

pub(super) struct LegacySseTransport {
    client: Client,
    endpoint: Url,
    events: BoxStream<'static, Result<Sse, sse_stream::Error>>,
}

impl LegacySseTransport {
    pub(super) async fn connect(client: Client, url: &Url) -> Result<Self, SseTransportError> {
        let response = client
            .get(url.clone())
            .header("accept", "text/event-stream")
            .send()
            .await
            .map_err(|_| SseTransportError)?
            .error_for_status()
            .map_err(|_| SseTransportError)?;
        let content_type = response.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("");
        if !content_type.split(';').next().is_some_and(|v| v.trim().eq_ignore_ascii_case("text/event-stream")) {
            return Err(SseTransportError);
        }
        let bounded = response.bytes_stream().map_err(|_| std::io::Error::other("SSE stream failed")).scan(
            (0usize, false),
            |(size, line_has_data), chunk| {
                let result = chunk.and_then(|bytes| {
                    for byte in &bytes {
                        *size = size.saturating_add(1);
                        if *size > MAX_EVENT_BYTES {
                            return Err(std::io::Error::other("SSE event exceeds size limit"));
                        }
                        match byte {
                            b'\n' => {
                                if !*line_has_data {
                                    *size = 0;
                                }
                                *line_has_data = false;
                            }
                            b'\r' => {}
                            _ => *line_has_data = true,
                        }
                    }
                    Ok(bytes)
                });
                std::future::ready(Some(result))
            },
        );
        let mut events = SseStream::from_bytes_stream(bounded).boxed();
        let endpoint = loop {
            let event = events.next().await.ok_or(SseTransportError)?.map_err(|_| SseTransportError)?;
            if event.event.as_deref() == Some("endpoint") {
                let endpoint =
                    url.join(event.data.as_deref().ok_or(SseTransportError)?).map_err(|_| SseTransportError)?;
                if endpoint.origin() != url.origin() || !endpoint.username().is_empty() || endpoint.password().is_some()
                {
                    return Err(SseTransportError);
                }
                break endpoint;
            }
        };
        Ok(Self { client, endpoint, events })
    }
}

impl Transport<RoleClient> for LegacySseTransport {
    type Error = SseTransportError;

    fn send(
        &mut self,
        item: ClientJsonRpcMessage,
    ) -> impl std::future::Future<Output = Result<(), Self::Error>> + Send + 'static {
        let client = self.client.clone();
        let endpoint = self.endpoint.clone();
        async move {
            client
                .post(endpoint)
                .json(&item)
                .send()
                .await
                .map_err(|_| SseTransportError)?
                .error_for_status()
                .map_err(|_| SseTransportError)?;
            Ok(())
        }
    }

    async fn receive(&mut self) -> Option<ServerJsonRpcMessage> {
        while let Some(event) = self.events.next().await {
            let event = event.ok()?;
            if event.event.as_deref() == Some("message") {
                return serde_json::from_str(event.data.as_deref()?).ok();
            }
            if event.event.as_deref() == Some("endpoint") {
                return None;
            }
        }
        None
    }

    async fn close(&mut self) -> Result<(), Self::Error> {
        self.events = futures::stream::empty().boxed();
        Ok(())
    }
}
