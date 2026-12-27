//! Secret redaction for tool results, events, audit summaries, and logs (K-143).

use kith_protocol::event::{AgentEvent, ItemDelta, ItemDone};
use kith_protocol::message::ContentBlock;
use regex::Regex;
use std::io::{self, Write};
use std::sync::LazyLock;

pub const REDACTED: &str = "[REDACTED]";
pub const REDACTED_PRIVATE_KEY: &str = "[REDACTED:PRIVATE_KEY]";

static PEM_BLOCK: LazyLock<Regex> = LazyLock::new(|| {
    #[expect(clippy::expect_used, reason = "compile-time constant regex")]
    Regex::new(r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----(?:.*?-----END [A-Z0-9 ]*PRIVATE KEY-----|.+)")
        .expect("valid PEM regex")
});

static KNOWN_TOKENS: LazyLock<Regex> = LazyLock::new(|| {
    #[expect(clippy::expect_used, reason = "compile-time constant regex")]
    Regex::new(concat!(
        r"(?:",
        r"sk-ant-[A-Za-z0-9_-]{16,}",
        r"|sk-(?:proj-|live-|test-)?[A-Za-z0-9_-]{20,}",
        r"|\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{20,}\b",
        r"|\bgithub_pat_[A-Za-z0-9_]{20,}\b",
        r"|\bglpat-[A-Za-z0-9_-]{20,}\b",
        r"|\bxox[baprs]-[A-Za-z0-9-]{10,}\b",
        r"|\b(?:AKIA|ASIA|AGPA|AIDA|AROA|AIPA|ANPA|ANVA)[0-9A-Z]{16}\b",
        r"|\bAIza[0-9A-Za-z_-]{35}\b",
        r"|\bhf_[A-Za-z0-9]{20,}\b",
        r"|\bnpm_[A-Za-z0-9]{20,}\b",
        r"|\bkith_dev_[0-9a-f]{32,}\b",
        r"|\btvly-[A-Za-z0-9_-]{16,}\b",
        r"|\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b",
        r")",
    ))
    .expect("valid token regex")
});

static AUTH_HEADER: LazyLock<Regex> = LazyLock::new(|| {
    #[expect(clippy::expect_used, reason = "compile-time constant regex")]
    Regex::new(r"(?i)\b(Authorization\s*:\s*(?:Bearer|Basic|Token)\s+)([^\s\x22',;}{]{8,})")
        .expect("valid auth header regex")
});

static BEARER_TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    #[expect(clippy::expect_used, reason = "compile-time constant regex")]
    Regex::new(r"(?i)\b(Bearer\s+)([A-Za-z0-9._~+/=-]{16,})").expect("valid bearer regex")
});

// Matches env / config / JSON assignments to secret-named keys, keeping the key name and quotes.
static SECRET_ASSIGNMENT: LazyLock<Regex> = LazyLock::new(|| {
    #[expect(clippy::expect_used, reason = "compile-time constant regex")]
    Regex::new(concat!(
        r"(?i)",
        r"(?P<prefix>(?:['\x22]?[A-Za-z0-9_.-]*(?:api[_-]?key|secret[_-]?key|access[_-]?token|auth[_-]?token|private[_-]?key|client[_-]?secret|password|passwd|secret|token)[A-Za-z0-9_.-]*['\x22]?)\s*[:=]\s*)",
        r"(?P<quote>['\x22]?)",
        r"(?P<value>[^\s\x22',;}{\r\n]{8,})",
    ))
    .expect("valid secret assignment regex")
});

fn is_placeholder_value(val: &str) -> bool {
    let lower = val.to_ascii_lowercase();
    val.starts_with('$')
        || val.starts_with('<')
        || val.starts_with('[')
        || matches!(
            lower.as_str(),
            "redacted" | "changeme" | "placeholder" | "example" | "your_api_key" | "your-api-key" | "undefined"
        )
        || lower.starts_with("your_")
        || lower.starts_with("your-")
}

/// Mask private key blocks, API keys, bearer/JWT tokens, and secret key-value assignments.
pub fn redact_secrets(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }
    let stage1 = PEM_BLOCK.replace_all(input, REDACTED_PRIVATE_KEY);
    let stage2 = AUTH_HEADER.replace_all(&stage1, format!("${{1}}{REDACTED}"));
    let stage3 = BEARER_TOKEN.replace_all(&stage2, format!("${{1}}{REDACTED}"));
    let stage4 = KNOWN_TOKENS.replace_all(&stage3, REDACTED);
    let stage5 = SECRET_ASSIGNMENT.replace_all(&stage4, |caps: &regex::Captures<'_>| {
        let val = &caps["value"];
        if is_placeholder_value(val) {
            caps[0].to_string()
        } else {
            format!("{}{}{}", &caps["prefix"], &caps["quote"], REDACTED)
        }
    });
    stage5.into_owned()
}

/// Redact secret-bearing fields inside an [`AgentEvent`] before persistence or SSE broadcast.
pub fn redact_event(event: &mut AgentEvent) {
    match event {
        AgentEvent::ItemDelta { delta: ItemDelta::ToolOutput { chunk }, .. } => {
            *chunk = redact_secrets(chunk);
        }
        AgentEvent::ItemCompleted { item: ItemDone::ToolCall { summary, .. }, .. } => {
            *summary = redact_secrets(summary);
        }
        AgentEvent::ItemCompleted { item: ItemDone::Message { message, .. }, .. } => {
            for block in &mut message.content {
                if let ContentBlock::ToolResult { content, .. } = block {
                    *content = redact_secrets(content);
                }
            }
        }
        AgentEvent::ShellJobOutput { chunk, .. } => {
            *chunk = redact_secrets(chunk);
        }
        AgentEvent::ShellJobStarted { job } | AgentEvent::ShellJobFinished { job } => {
            // The command line travels in job metadata as well as in the output; mask it here
            // too so no path (SSE, persistence, snapshots) can leak a token from argv.
            job.command = redact_secrets(&job.command);
        }
        AgentEvent::Error { message } => {
            *message = redact_secrets(message);
        }
        _ => {}
    }
}

/// [`std::io::Write`] adapter that buffers each write and redacts secrets before forwarding.
pub struct RedactingWriter<W: Write> {
    inner: W,
    buf: Vec<u8>,
}

impl<W: Write> RedactingWriter<W> {
    pub fn new(inner: W) -> Self {
        Self { inner, buf: Vec::new() }
    }

    fn flush_buffer(&mut self) -> io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let text = String::from_utf8_lossy(&self.buf);
        let cleaned = redact_secrets(&text);
        self.buf.clear();
        self.inner.write_all(cleaned.as_bytes())
    }
}

impl<W: Write> Write for RedactingWriter<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(data);
        if data.contains(&b'\n') {
            self.flush_buffer()?;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flush_buffer()?;
        self.inner.flush()
    }
}

impl<W: Write> Drop for RedactingWriter<W> {
    fn drop(&mut self) {
        let _ = self.flush_buffer();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::ids::{EntryId, ItemId, ToolCallId};
    use kith_protocol::message::{Message, Role};

    #[test]
    fn redacts_provider_keys_tokens_headers_assignments_and_private_keys() {
        let pem = "-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA1234567890\n-----END RSA PRIVATE KEY-----";
        assert_eq!(redact_secrets(pem), REDACTED_PRIVATE_KEY);

        let truncated_pem = "prefix -----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAA";
        assert_eq!(redact_secrets(truncated_pem), format!("prefix {REDACTED_PRIVATE_KEY}"));

        let cases = [
            "key=sk-ant-api03-abcdefghijklmnopqrstuvwx",
            "key=sk-proj-1234567890abcdefghijklmnop",
            "gh=ghp_1234567890abcdefghij1234567890abcd",
            "gl=glpat-abcdefghijklmnopqrst1234",
            "slack=xoxb-123456789012-abcdef123456",
            "aws=AKIAIOSFODNN7EXAMPLE",
            "gcp=AIzaSyDaGmWKa4JsXZ-HjGw7ISLn_3namBGewQe",
            "dev=kith_dev_0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "search=tvly-dev-0123456789abcdef012345",
            "jwt=eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U",
            "Authorization: Bearer super_secret_token_value_123",
            "DEEPSEEK_API_KEY=plainsecretvalue1234",
            "\"client_secret\": \"topsecretvalue99\"",
        ];
        for sample in cases {
            let out = redact_secrets(sample);
            assert!(out.contains(REDACTED), "expected redaction for `{sample}`, got `{out}`");
            assert_ne!(out, sample, "sample was not modified: `{sample}`");
        }
    }

    #[test]
    fn preserves_ordinary_code_placeholders_and_git_hashes() {
        let normal =
            "commit 9885168a3f9c4e12b7d01234567890abcdef1234\nAPI_KEY=${API_KEY}\nTOKEN=$KITH_TOKEN\nlet x = 42;";
        assert_eq!(redact_secrets(normal), normal);
    }

    #[test]
    fn redacts_tool_results_summaries_and_errors_in_events() {
        let secret = "sk-ant-api03-abcdefghijklmnopqrstuvwx";
        let mut tool_done = AgentEvent::ItemCompleted {
            item_id: ItemId::new("i1"),
            item: ItemDone::ToolCall {
                tool_call_id: ToolCallId::new("t1"),
                is_error: false,
                status: kith_protocol::message::ToolResultStatus::Ok,
                summary: format!("read: {secret}"),
            },
        };
        redact_event(&mut tool_done);
        let AgentEvent::ItemCompleted { item: ItemDone::ToolCall { summary, .. }, .. } = tool_done else {
            panic!("unexpected variant");
        };
        assert!(!summary.contains(secret));
        assert!(summary.contains(REDACTED));

        let mut msg_event = AgentEvent::ItemCompleted {
            item_id: ItemId::new("i2"),
            item: ItemDone::Message {
                entry: EntryId::new("e1"),
                message: Message {
                    role: Role::User,
                    content: vec![ContentBlock::tool_result(
                        ToolCallId::new("t1"),
                        format!("DB_PASSWORD=myverysecretpass\n{secret}"),
                        kith_protocol::message::ToolResultStatus::Ok,
                    )],
                },
            },
        };
        redact_event(&mut msg_event);
        let AgentEvent::ItemCompleted { item: ItemDone::Message { message, .. }, .. } = msg_event else {
            panic!("unexpected variant");
        };
        let ContentBlock::ToolResult { content, .. } = &message.content[0] else {
            panic!("expected tool result");
        };
        assert!(!content.contains("myverysecretpass"));
        assert!(!content.contains(secret));
    }

    #[test]
    fn redacting_writer_masks_secrets_written_to_logs() {
        let mut sink = Vec::new();
        {
            let mut writer = RedactingWriter::new(&mut sink);
            writeln!(writer, "token=ghp_1234567890abcdefghij1234567890abcd").unwrap();
        }
        let logged = String::from_utf8(sink).unwrap();
        assert!(!logged.contains("ghp_1234567890"));
        assert!(logged.contains(REDACTED));
    }
}
