//! Incremental Server-Sent Events (SSE) decoder shared by native and WASM transports.
//!
//! Operates on raw byte chunks so arbitrary TCP/fetch splits (including inside multi-byte UTF-8
//! characters) are buffered cleanly until line boundaries.

use crate::ClientError;
use kith_protocol::event::EventEnvelope;

/// One parsed SSE event frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseFrame {
    pub id: Option<String>,
    pub event: Option<String>,
    pub data: String,
}

/// Streaming byte-to-frame SSE parser.
#[derive(Default)]
pub struct SseDecoder {
    buf: Vec<u8>,
    event_id: Option<String>,
    event_type: Option<String>,
    data_lines: Vec<String>,
}

impl SseDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed a chunk of bytes and return any complete SSE frames decoded so far.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<SseFrame> {
        self.buf.extend_from_slice(chunk);
        let mut frames = Vec::new();
        while let Some(nl) = self.buf.iter().position(|&b| b == b'\n') {
            let mut line_bytes: Vec<u8> = self.buf.drain(..=nl).collect();
            line_bytes.pop(); // remove '\n'
            if line_bytes.last() == Some(&b'\r') {
                line_bytes.pop();
            }
            let line = String::from_utf8_lossy(&line_bytes);
            if line.is_empty() {
                if let Some(frame) = self.flush_frame() {
                    frames.push(frame);
                }
            } else {
                self.process_line(&line);
            }
        }
        frames
    }

    /// Flush any pending buffered frame when the underlying byte stream reaches EOF.
    pub fn finish(&mut self) -> Vec<SseFrame> {
        let mut frames = Vec::new();
        if !self.buf.is_empty() {
            let mut rest = std::mem::take(&mut self.buf);
            if rest.last() == Some(&b'\r') {
                rest.pop();
            }
            let line = String::from_utf8_lossy(&rest);
            if !line.is_empty() {
                self.process_line(&line);
            }
        }
        if let Some(frame) = self.flush_frame() {
            frames.push(frame);
        }
        frames
    }

    fn process_line(&mut self, line: &str) {
        if line.starts_with(':') {
            return;
        }
        let (field, value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line, ""),
        };
        match field {
            "id" => self.event_id = Some(value.to_string()),
            "event" => self.event_type = Some(value.to_string()),
            "data" => self.data_lines.push(value.to_string()),
            _ => {}
        }
    }

    fn flush_frame(&mut self) -> Option<SseFrame> {
        if self.data_lines.is_empty() && self.event_type.is_none() && self.event_id.is_none() {
            return None;
        }
        let data = self.data_lines.join("\n");
        self.data_lines.clear();
        Some(SseFrame { id: self.event_id.take(), event: self.event_type.take(), data })
    }
}

/// Convert one parsed SSE frame into an [`EventEnvelope`] or a [`ClientError::ResyncRequired`].
pub fn decode_envelope(frame: SseFrame) -> Result<EventEnvelope, ClientError> {
    if frame.event.as_deref() == Some("resync") {
        let skipped = serde_json::from_str::<serde_json::Value>(&frame.data)
            .ok()
            .and_then(|v| v.get("skipped").and_then(serde_json::Value::as_u64))
            .unwrap_or(0);
        return Err(ClientError::ResyncRequired { skipped });
    }
    serde_json::from_str::<EventEnvelope>(&frame.data)
        .map_err(|e| ClientError::Transport(format!("invalid SSE event JSON: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::event::{AgentEvent, ItemDelta};
    use kith_protocol::ids::{ItemId, SessionId};

    #[test]
    fn decodes_chunked_utf8_and_resync_frames() {
        let env = EventEnvelope {
            session_id: SessionId::new("s1"),
            seq: 42,
            ts: 1234,
            event: AgentEvent::ItemDelta {
                item_id: ItemId::new("item-1"),
                delta: ItemDelta::Text { text: "你好，世界".into() },
            },
        };
        let payload = format!(
            ": keep-alive\r\nid: 42\r\ndata: {}\r\n\r\nevent: resync\ndata: {{\"skipped\":7}}\n\n",
            serde_json::to_string(&env).unwrap()
        );
        let raw = payload.as_bytes();

        // Feed 1 byte at a time to exercise mid-UTF-8 and CRLF splits.
        let mut decoder = SseDecoder::new();
        let mut frames = Vec::new();
        for b in raw {
            frames.extend(decoder.push(std::slice::from_ref(b)));
        }
        frames.extend(decoder.finish());

        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].id.as_deref(), Some("42"));
        assert_eq!(decode_envelope(frames[0].clone()).unwrap(), env);
        assert!(matches!(decode_envelope(frames[1].clone()), Err(ClientError::ResyncRequired { skipped: 7 })));
    }
}
