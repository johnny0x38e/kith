//! Minimal incremental Server-Sent-Events parser (WHATWG `text/event-stream` subset).
//!
//! Only `data:` fields matter to the provider adapters. Comment lines (`: keep-alive`, which DeepSeek
//! sends while a request is queued) and the `event:`/`id:`/`retry:` fields are ignored. Bytes may be
//! split anywhere between network chunks, including inside a multi-byte UTF-8 character, so the parser
//! buffers raw bytes and only decodes complete lines.

#[derive(Debug, Default)]
pub struct SseParser {
    buf: Vec<u8>,
    data: Vec<String>,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed bytes; returns the `data` payload of every event completed by them.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        while let Some(nl) = self.buf.iter().position(|b| *b == b'\n') {
            let mut line: Vec<u8> = self.buf.drain(..=nl).collect();
            line.pop(); // \n
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            self.line(&String::from_utf8_lossy(&line), &mut out);
        }
        out
    }

    /// Stream ended: flush an event the server did not terminate with a blank line.
    pub fn finish(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.buf.is_empty() {
            let rest = std::mem::take(&mut self.buf);
            let line = String::from_utf8_lossy(&rest).trim_end_matches('\r').to_string();
            self.line(&line, &mut out);
        }
        self.line("", &mut out);
        out
    }

    fn line(&mut self, line: &str, out: &mut Vec<String>) {
        if line.is_empty() {
            if !self.data.is_empty() {
                out.push(self.data.join("\n"));
                self.data.clear();
            }
        } else if line.starts_with(':') {
            // comment / keep-alive
        } else {
            let (field, value) = line.split_once(':').unwrap_or((line, ""));
            if field == "data" {
                self.data.push(value.strip_prefix(' ').unwrap_or(value).to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_events_and_skips_comments() {
        let mut p = SseParser::new();
        let out = p.push(b": keep-alive\n\ndata: {\"a\":1}\n\n: keep-alive\ndata: [DONE]\n\n");
        assert_eq!(out, vec!["{\"a\":1}", "[DONE]"]);
    }

    #[test]
    fn handles_crlf_and_multiline_data() {
        let mut p = SseParser::new();
        let out = p.push(b"event: x\r\ndata: a\r\ndata: b\r\n\r\n");
        assert_eq!(out, vec!["a\nb"]);
    }

    #[test]
    fn split_at_every_byte_including_inside_utf8() {
        let src = "data: {\"t\":\"你好 👋\"}\n\ndata: [DONE]\n\n".as_bytes();
        let mut p = SseParser::new();
        let mut out = Vec::new();
        for b in src {
            out.extend(p.push(std::slice::from_ref(b)));
        }
        assert_eq!(out, vec!["{\"t\":\"你好 👋\"}", "[DONE]"]);
    }

    #[test]
    fn finish_flushes_unterminated_event() {
        let mut p = SseParser::new();
        assert!(p.push(b"data: tail").is_empty());
        assert_eq!(p.finish(), vec!["tail"]);
    }
}
