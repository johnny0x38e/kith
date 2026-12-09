//! `kith run`: send one prompt to `kithd`, stream the response, handle terminal approvals, and
//! exit with a code reflecting [`StopReason`].

use futures::StreamExt;
use kith_client::{ClientError, CreateSessionOpts, HttpSseTransport};
use kith_i18n::{FluentValue, I18n};
use kith_protocol::event::{AgentEvent, ItemDelta, ItemDone, ItemStart, StopReason};
use kith_protocol::ids::{ItemId, ProfileId, SessionId};
use kith_protocol::permission::{PermissionMode, PermissionReply, PermissionRequest, Risk, RuleScope};
use std::collections::HashMap;
use std::io::{BufRead, Write};

/// Options for one `kith run` invocation.
#[derive(Debug, Clone)]
pub struct RunOptions {
    pub prompt: String,
    pub session: Option<SessionId>,
    pub profile: Option<ProfileId>,
    pub model: Option<String>,
    pub cwd: Option<String>,
    pub mode: Option<PermissionMode>,
}

/// Map a terminal [`StopReason`] to a process exit code.
pub fn exit_code_for_stop(reason: StopReason) -> u8 {
    match reason {
        StopReason::EndTurn => 0,
        StopReason::Error => 1,
        StopReason::Denied => 2,
        StopReason::MaxSteps | StopReason::MaxTokens | StopReason::BudgetExceeded => 3,
        StopReason::Interrupted => 130,
    }
}

/// Parse one line of terminal approval input into a [`PermissionReply`].
///
/// - `a` / `y` / `yes` / `allow` -> `AllowOnce`
/// - `A` / `always` -> `AllowAlways` at `RuleScope::Session` matching `resource`
/// - `d <reason>` / `deny <reason>` -> `Deny { reason: Some(...) }`
/// - `d` / `n` / `no` / `deny` / empty / EOF -> `Deny { reason: None }`
pub fn parse_approval_input(line: &str, resource: &str) -> PermissionReply {
    let trimmed = line.trim();
    if trimmed == "A" || trimmed.eq_ignore_ascii_case("always") {
        return PermissionReply::AllowAlways { rule_scope: RuleScope::Session, pattern: resource.to_string() };
    }
    if matches!(trimmed.to_ascii_lowercase().as_str(), "a" | "y" | "yes" | "allow") {
        return PermissionReply::AllowOnce;
    }
    if let Some(rest) = trimmed.strip_prefix("d ").or_else(|| trimmed.strip_prefix("deny ")) {
        let reason = rest.trim();
        if !reason.is_empty() {
            return PermissionReply::Deny { reason: Some(reason.to_string()) };
        }
    }
    PermissionReply::Deny { reason: None }
}

fn risk_label(risk: Risk) -> &'static str {
    match risk {
        Risk::ReadOnly => "R0 (read-only)",
        Risk::LocalWrite => "R1 (local write)",
        Risk::Exec => "R2 (exec)",
        Risk::Critical => "R3 (critical)",
    }
}

fn stop_reason_label(reason: StopReason) -> &'static str {
    match reason {
        StopReason::EndTurn => "end_turn",
        StopReason::MaxSteps => "max_steps",
        StopReason::MaxTokens => "max_tokens",
        StopReason::BudgetExceeded => "budget_exceeded",
        StopReason::Denied => "denied",
        StopReason::Interrupted => "interrupted",
        StopReason::Error => "error",
    }
}

fn prompt_for_approval<R: BufRead, WErr: Write>(
    req: &PermissionRequest,
    locale: &str,
    input: &mut R,
    err: &mut WErr,
) -> std::io::Result<PermissionReply> {
    let i18n = I18n::global();
    writeln!(err)?;
    writeln!(err, "=== {} ===", i18n.t(locale, "permission-title"))?;
    let summary = i18n.t_args(
        locale,
        "permission-summary",
        &[
            ("tool", FluentValue::from(req.tool.as_str())),
            ("action", FluentValue::from(req.action.as_str())),
            ("resource", FluentValue::from(req.resource.as_str())),
        ],
    );
    writeln!(err, "{summary}")?;
    writeln!(
        err,
        "{}",
        i18n.t_args(locale, "cli-permission-risk", &[("risk", FluentValue::from(risk_label(req.risk)))])
    )?;
    if let Some(sub) = &req.subagent {
        writeln!(
            err,
            "{}",
            i18n.t_args(locale, "cli-permission-subagent", &[("name", FluentValue::from(sub.as_str()))])
        )?;
    }
    write!(err, "{} ", i18n.t(locale, "cli-permission-prompt"))?;
    err.flush()?;

    let mut line = String::new();
    let n = input.read_line(&mut line)?;
    if n == 0 {
        return Ok(PermissionReply::Deny { reason: None });
    }
    Ok(parse_approval_input(&line, &req.resource))
}

/// Run one turn against `kithd`, streaming assistant text to `out` and tool/approval/error notices
/// to `err`. Returns the process exit code corresponding to the turn's [`StopReason`].
pub async fn execute_run<R, WOut, WErr>(
    client: &HttpSseTransport,
    opts: RunOptions,
    locale: &str,
    input: &mut R,
    out: &mut WOut,
    err: &mut WErr,
) -> anyhow::Result<u8>
where
    R: BufRead,
    WOut: Write,
    WErr: Write,
{
    let i18n = I18n::global();
    let session_id = match opts.session {
        Some(id) => id,
        None => {
            let cwd = opts.cwd.or_else(|| std::env::current_dir().ok().map(|p| p.to_string_lossy().into_owned()));
            let created = client
                .create_session(CreateSessionOpts {
                    profile_id: opts.profile,
                    cwd,
                    model: opts.model,
                    permission_mode: opts.mode,
                })
                .await?;
            created.id
        }
    };

    let mut stream = client.subscribe_events(&session_id, None).await?;
    client.send_message(&session_id, opts.prompt).await?;

    let mut last_seq = 0u64;
    let mut streamed_text = false;
    let mut last_char_newline = true;
    let mut tool_names: HashMap<ItemId, String> = HashMap::new();

    loop {
        let next = tokio::select! {
            item = stream.next() => item,
            _ = tokio::signal::ctrl_c() => {
                let _ = client.interrupt(&session_id).await;
                continue;
            }
        };

        let Some(item) = next else {
            return Err(anyhow::anyhow!("event stream closed before turn finished"));
        };

        match item {
            Ok(env) => {
                last_seq = env.seq;
                match env.event {
                    AgentEvent::ItemDelta { delta: ItemDelta::Text { text }, .. } => {
                        if !text.is_empty() {
                            streamed_text = true;
                            last_char_newline = text.ends_with('\n');
                            out.write_all(text.as_bytes())?;
                            out.flush()?;
                        }
                    }
                    AgentEvent::ItemStarted { item_id, item: ItemStart::ToolCall { name, .. } } => {
                        if streamed_text && !last_char_newline {
                            writeln!(out)?;
                            out.flush()?;
                            last_char_newline = true;
                        }
                        writeln!(
                            err,
                            "{}",
                            i18n.t_args(locale, "cli-tool-started", &[("name", FluentValue::from(name.as_str()))])
                        )?;
                        err.flush()?;
                        tool_names.insert(item_id, name);
                    }
                    AgentEvent::ItemCompleted { item_id, item: ItemDone::ToolCall { is_error, .. } } => {
                        let name = tool_names.remove(&item_id).unwrap_or_else(|| "tool".into());
                        let status = i18n.t(locale, if is_error { "cli-tool-error" } else { "cli-tool-ok" });
                        writeln!(
                            err,
                            "{}",
                            i18n.t_args(
                                locale,
                                "cli-tool-done",
                                &[
                                    ("name", FluentValue::from(name.as_str())),
                                    ("status", FluentValue::from(status.as_str())),
                                ],
                            )
                        )?;
                        err.flush()?;
                    }
                    AgentEvent::PermissionRequested { request } => {
                        if streamed_text && !last_char_newline {
                            writeln!(out)?;
                            out.flush()?;
                            last_char_newline = true;
                        }
                        let reply = prompt_for_approval(&request, locale, input, err)?;
                        client.resolve_permission(&session_id, &request.id, reply).await?;
                    }
                    AgentEvent::RetryScheduled { attempt, max_attempts, delay_ms } => {
                        let seconds = delay_ms.div_ceil(1000);
                        writeln!(
                            err,
                            "{}",
                            i18n.t_args(
                                locale,
                                "cli-retrying",
                                &[
                                    ("seconds", FluentValue::from(seconds)),
                                    ("attempt", FluentValue::from(attempt)),
                                    ("max", FluentValue::from(max_attempts)),
                                ],
                            )
                        )?;
                        err.flush()?;
                    }
                    AgentEvent::Error { message } => {
                        writeln!(
                            err,
                            "{}",
                            i18n.t_args(locale, "cli-error", &[("message", FluentValue::from(message.as_str()))])
                        )?;
                        err.flush()?;
                    }
                    AgentEvent::TurnFinished { reason } => {
                        if streamed_text && !last_char_newline {
                            writeln!(out)?;
                            out.flush()?;
                        }
                        if reason != StopReason::EndTurn {
                            writeln!(
                                err,
                                "{}",
                                i18n.t_args(
                                    locale,
                                    "cli-stopped",
                                    &[("reason", FluentValue::from(stop_reason_label(reason)))],
                                )
                            )?;
                            err.flush()?;
                        }
                        return Ok(exit_code_for_stop(reason));
                    }
                    AgentEvent::TurnStarted { .. }
                    | AgentEvent::ItemStarted { .. }
                    | AgentEvent::ItemDelta { .. }
                    | AgentEvent::ItemCompleted { .. }
                    | AgentEvent::PermissionResolved { .. }
                    | AgentEvent::UserQuestionAsked { .. }
                    | AgentEvent::UserQuestionAnswered { .. }
                    | AgentEvent::TodoUpdated { .. }
                    | AgentEvent::UsageUpdated { .. } => {}
                }
            }
            Err(ClientError::ResyncRequired { .. }) => {
                let snap = client.get_session(&session_id).await?;
                last_seq = snap.last_event_seq.max(last_seq);
                stream = client.subscribe_events(&session_id, Some(last_seq)).await?;
            }
            Err(e) => return Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approval_input_parsing_covers_allow_always_deny_and_reason() {
        assert_eq!(parse_approval_input("a\n", "/tmp/a"), PermissionReply::AllowOnce);
        assert_eq!(parse_approval_input("yes", "/tmp/a"), PermissionReply::AllowOnce);
        assert_eq!(
            parse_approval_input("A\n", "/tmp/a"),
            PermissionReply::AllowAlways { rule_scope: RuleScope::Session, pattern: "/tmp/a".into() }
        );
        assert_eq!(parse_approval_input("d\n", "/tmp/a"), PermissionReply::Deny { reason: None });
        assert_eq!(parse_approval_input("", "/tmp/a"), PermissionReply::Deny { reason: None });
        assert_eq!(
            parse_approval_input("d use read instead\n", "/tmp/a"),
            PermissionReply::Deny { reason: Some("use read instead".into()) }
        );
    }

    #[test]
    fn exit_codes_match_stop_reasons() {
        assert_eq!(exit_code_for_stop(StopReason::EndTurn), 0);
        assert_eq!(exit_code_for_stop(StopReason::Error), 1);
        assert_eq!(exit_code_for_stop(StopReason::Denied), 2);
        assert_eq!(exit_code_for_stop(StopReason::MaxSteps), 3);
        assert_eq!(exit_code_for_stop(StopReason::BudgetExceeded), 3);
        assert_eq!(exit_code_for_stop(StopReason::Interrupted), 130);
    }
}
