//! `kith run`: send one prompt to `kithd`, stream the response, handle terminal approvals, and
//! exit with a code reflecting [`StopReason`].

use futures::StreamExt;
use futures::stream::BoxStream;
use kith_client::{ClientError, CreateSessionOpts, HttpSseTransport};
use kith_i18n::{FluentValue, I18n};
use kith_protocol::event::{AgentEvent, EventEnvelope, ItemDelta, ItemDone, ItemStart, StopReason, UserQuestion};
use kith_protocol::ids::{ItemId, ProjectId, SessionId};
use kith_protocol::permission::{PermissionMode, PermissionReply, PermissionRequest, Risk, RuleScope};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use tokio::io::{AsyncBufRead, AsyncBufReadExt};
use tokio::sync::mpsc;

pub(crate) type EventStream = BoxStream<'static, Result<EventEnvelope, ClientError>>;

pub(crate) trait LineInput {
    async fn next_line(&mut self, buf: &mut String) -> std::io::Result<usize>;
}

struct SyncLines<'a, R>(&'a mut R);

impl<R: BufRead> LineInput for SyncLines<'_, R> {
    async fn next_line(&mut self, buf: &mut String) -> std::io::Result<usize> {
        self.0.read_line(buf)
    }
}

pub(crate) struct AsyncLines<'a, R>(pub &'a mut R);

impl<R: AsyncBufRead + Unpin> LineInput for AsyncLines<'_, R> {
    async fn next_line(&mut self, buf: &mut String) -> std::io::Result<usize> {
        self.0.read_line(buf).await
    }
}

/// Options for one `kith run` invocation.
#[derive(Debug, Clone)]
pub struct RunOptions {
    pub prompt: String,
    pub session: Option<SessionId>,
    pub project: Option<ProjectId>,
    pub model: Option<String>,
    pub cwd: Option<String>,
    pub no_project: bool,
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
/// - `A` / `always` / `p` / `project` -> `AllowAlways` at `RuleScope::Project` matching `resource` (K-167)
/// - `s` / `session` -> `AllowAlways` at `RuleScope::Session`
/// - `g` / `global` -> `AllowAlways` at `RuleScope::Global`
/// - `d <reason>` / `deny <reason>` -> `Deny { reason: Some(...) }`
/// - `d` / `n` / `no` / `deny` / empty / EOF -> `Deny { reason: None }`
pub fn parse_approval_input(line: &str, resource: &str) -> PermissionReply {
    let trimmed = line.trim();
    if trimmed == "A"
        || trimmed.eq_ignore_ascii_case("always")
        || trimmed.eq_ignore_ascii_case("p")
        || trimmed.eq_ignore_ascii_case("project")
    {
        return PermissionReply::AllowAlways { rule_scope: RuleScope::Project, pattern: resource.to_string() };
    }
    if trimmed.eq_ignore_ascii_case("s") || trimmed.eq_ignore_ascii_case("session") {
        return PermissionReply::AllowAlways { rule_scope: RuleScope::Session, pattern: resource.to_string() };
    }
    if trimmed.eq_ignore_ascii_case("g") || trimmed.eq_ignore_ascii_case("global") {
        return PermissionReply::AllowAlways { rule_scope: RuleScope::Global, pattern: resource.to_string() };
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

enum PromptOutcome<T> {
    Value(T),
    Eof,
    Interrupted,
}

async fn prompt_for_approval<R: LineInput, WErr: Write>(
    req: &PermissionRequest,
    has_project: bool,
    locale: &str,
    input: &mut R,
    err: &mut WErr,
    interrupt_rx: &mut Option<&mut mpsc::UnboundedReceiver<()>>,
) -> std::io::Result<PromptOutcome<PermissionReply>> {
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
    write!(
        err,
        "{} ",
        i18n.t(locale, if has_project { "cli-permission-prompt" } else { "cli-permission-no-project" })
    )?;
    err.flush()?;

    let mut line = String::new();
    let read_res = tokio::select! {
        res = input.next_line(&mut line) => res,
        () = wait_for_interrupt(interrupt_rx) => return Ok(PromptOutcome::Interrupted),
    };
    let n = read_res?;
    if n == 0 {
        return Ok(PromptOutcome::Eof);
    }
    let pattern = req.default_allow_pattern();
    let reply = parse_approval_input(&line, &pattern);
    if !has_project && matches!(reply, PermissionReply::AllowAlways { rule_scope: RuleScope::Project, .. }) {
        return Ok(PromptOutcome::Value(PermissionReply::Deny { reason: None }));
    }
    Ok(PromptOutcome::Value(reply))
}

/// Parse one line of terminal input for an [`UserQuestion`] (`ask_user`).
///
/// Accepts a 1-based option number when `question.options` is non-empty, or free text when
/// `question.allow_free_text` is true (or no options were listed).
pub fn parse_question_input(line: &str, question: &UserQuestion) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    if !question.options.is_empty() {
        if let Ok(idx) = trimmed.parse::<usize>()
            && (1..=question.options.len()).contains(&idx)
        {
            return Some(question.options[idx - 1].clone());
        }
        if let Some(matched) = question.options.iter().find(|opt| opt.eq_ignore_ascii_case(trimmed)) {
            return Some(matched.clone());
        }
        if !question.allow_free_text {
            return None;
        }
    }
    Some(trimmed.to_owned())
}

async fn prompt_for_question<R: LineInput, WErr: Write>(
    question: &UserQuestion,
    locale: &str,
    input: &mut R,
    err: &mut WErr,
    interrupt_rx: &mut Option<&mut mpsc::UnboundedReceiver<()>>,
) -> std::io::Result<PromptOutcome<String>> {
    let i18n = I18n::global();
    writeln!(err)?;
    writeln!(err, "=== {} ===", i18n.t(locale, "cli-question-title"))?;
    writeln!(err, "{}", question.question)?;
    for (i, opt) in question.options.iter().enumerate() {
        writeln!(err, "  {}. {opt}", i + 1)?;
    }
    let prompt_key = if question.options.is_empty() {
        "cli-question-prompt"
    } else if question.allow_free_text {
        "cli-question-options-prompt"
    } else {
        "cli-question-options-only-prompt"
    };
    loop {
        write!(err, "{} ", i18n.t(locale, prompt_key))?;
        err.flush()?;
        let mut line = String::new();
        let read_res = tokio::select! {
            res = input.next_line(&mut line) => res,
            () = wait_for_interrupt(interrupt_rx) => return Ok(PromptOutcome::Interrupted),
        };
        let n = read_res?;
        if n == 0 {
            return Ok(PromptOutcome::Eof);
        }
        if let Some(answer) = parse_question_input(&line, question) {
            return Ok(PromptOutcome::Value(answer));
        }
    }
}

pub(crate) async fn wait_for_interrupt(rx: &mut Option<&mut mpsc::UnboundedReceiver<()>>) {
    match rx {
        Some(ch) => {
            if ch.recv().await.is_none() {
                std::future::pending::<()>().await;
            }
        }
        None => {
            if tokio::signal::ctrl_c().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
    }
}

/// Consume events from `stream` for one turn until [`AgentEvent::TurnFinished`], streaming text
/// to `out`, printing tool/retry/error notices to `err`, and handling approvals, `ask_user`
/// questions, `ResyncRequired`, and interrupts.
#[expect(clippy::too_many_arguments)]
pub(crate) async fn drive_turn<R, WOut, WErr>(
    client: &HttpSseTransport,
    session_id: &SessionId,
    has_project: bool,
    stream: &mut EventStream,
    last_seq: &mut u64,
    locale: &str,
    input: &mut R,
    out: &mut WOut,
    err: &mut WErr,
    mut interrupt_rx: Option<&mut mpsc::UnboundedReceiver<()>>,
) -> anyhow::Result<StopReason>
where
    R: LineInput,
    WOut: Write,
    WErr: Write,
{
    let i18n = I18n::global();
    let mut streamed_text = false;
    let mut last_char_newline = true;
    let mut interrupted = false;
    let mut tool_names: HashMap<ItemId, String> = HashMap::new();

    loop {
        let next = tokio::select! {
            item = stream.next() => item,
            () = wait_for_interrupt(&mut interrupt_rx) => {
                interrupted = true;
                writeln!(err)?;
                writeln!(err, "{}", i18n.t(locale, "cli-chat-interrupting"))?;
                err.flush()?;
                let _ = client.interrupt(session_id).await;
                continue;
            }
        };

        let Some(item) = next else {
            return Err(anyhow::anyhow!("event stream closed before turn finished"));
        };

        match item {
            Ok(env) => {
                *last_seq = env.seq.max(*last_seq);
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
                    AgentEvent::ItemCompleted { item_id, item: ItemDone::ToolCall { status, .. } } => {
                        let name = tool_names.remove(&item_id).unwrap_or_else(|| "tool".into());
                        let status_key = match status {
                            kith_protocol::message::ToolResultStatus::Ok => "cli-tool-ok",
                            kith_protocol::message::ToolResultStatus::Error => "cli-tool-error",
                            kith_protocol::message::ToolResultStatus::Denied => "cli-tool-denied",
                            kith_protocol::message::ToolResultStatus::Interrupted => "cli-tool-interrupted",
                            kith_protocol::message::ToolResultStatus::Cancelled => "cli-tool-cancelled",
                        };
                        let status = i18n.t(locale, status_key);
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
                        if interrupted {
                            continue;
                        }
                        if streamed_text && !last_char_newline {
                            writeln!(out)?;
                            out.flush()?;
                            last_char_newline = true;
                        }
                        match prompt_for_approval(&request, has_project, locale, input, err, &mut interrupt_rx).await? {
                            PromptOutcome::Value(reply) => {
                                match client.resolve_permission(session_id, &request.id, reply).await {
                                    Ok(()) | Err(ClientError::NotFound(_)) => {}
                                    Err(e) => return Err(e.into()),
                                }
                            }
                            PromptOutcome::Eof => {
                                let _ = client
                                    .resolve_permission(session_id, &request.id, PermissionReply::Deny { reason: None })
                                    .await;
                            }
                            PromptOutcome::Interrupted => {
                                interrupted = true;
                                writeln!(err)?;
                                writeln!(err, "{}", i18n.t(locale, "cli-chat-interrupting"))?;
                                err.flush()?;
                                let _ = client.interrupt(session_id).await;
                            }
                        }
                    }
                    AgentEvent::MemoryProposalAsked { proposal } => {
                        if interrupted {
                            continue;
                        }
                        writeln!(err, "{}", i18n.t(locale, "memory-proposal-title"))?;
                        for change in &proposal.changes {
                            let line = match change.op {
                                kith_protocol::memory::MemoryChangeOp::Add => {
                                    format!("{} {}", i18n.t(locale, "memory-proposal-add"), change.content)
                                }
                                kith_protocol::memory::MemoryChangeOp::Update => format!(
                                    "{} {} → {}",
                                    i18n.t(locale, "memory-proposal-update"),
                                    change.previous.clone().unwrap_or_default(),
                                    change.content
                                ),
                                kith_protocol::memory::MemoryChangeOp::Delete => format!(
                                    "{} {}",
                                    i18n.t(locale, "memory-proposal-delete"),
                                    change.previous.clone().unwrap_or_else(|| change.content.clone())
                                ),
                            };
                            writeln!(err, "{line}")?;
                        }
                        write!(
                            err,
                            "{} / {}: ",
                            i18n.t(locale, "memory-proposal-accept"),
                            i18n.t(locale, "memory-proposal-decline")
                        )?;
                        err.flush()?;
                        let mut answer = String::new();
                        let accepted = input.next_line(&mut answer).await.is_ok()
                            && matches!(answer.trim(), "y" | "Y" | "yes" | "写入");
                        let _ = client.resolve_memory_proposal(session_id, &proposal.id, accepted).await;
                    }
                    AgentEvent::UserQuestionAsked { question } => {
                        if interrupted {
                            continue;
                        }
                        if streamed_text && !last_char_newline {
                            writeln!(out)?;
                            out.flush()?;
                            last_char_newline = true;
                        }
                        match prompt_for_question(&question, locale, input, err, &mut interrupt_rx).await? {
                            PromptOutcome::Value(answer) => {
                                match client.answer_question(session_id, &question.id, answer).await {
                                    Ok(()) | Err(ClientError::NotFound(_)) => {}
                                    Err(e) => return Err(e.into()),
                                }
                            }
                            PromptOutcome::Eof => {
                                interrupted = true;
                                let _ = client.interrupt(session_id).await;
                            }
                            PromptOutcome::Interrupted => {
                                interrupted = true;
                                writeln!(err)?;
                                writeln!(err, "{}", i18n.t(locale, "cli-chat-interrupting"))?;
                                err.flush()?;
                                let _ = client.interrupt(session_id).await;
                            }
                        }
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
                    AgentEvent::PluginUnavailable { plugin_id, error } => {
                        writeln!(
                            err,
                            "{}",
                            i18n.t_args(
                                locale,
                                "cli-plugin-unavailable",
                                &[
                                    ("plugin", FluentValue::from(plugin_id.as_str())),
                                    ("error", FluentValue::from(error.as_str())),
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
                        return Ok(reason);
                    }
                    AgentEvent::TurnStarted { .. }
                    | AgentEvent::TurnFilesReady { .. }
                    | AgentEvent::ItemStarted { .. }
                    | AgentEvent::ItemDelta { .. }
                    | AgentEvent::ItemCompleted { .. }
                    | AgentEvent::PermissionResolved { .. }
                    | AgentEvent::UserQuestionAnswered { .. }
                    | AgentEvent::MemoryProposalResolved { .. }
                    | AgentEvent::TodoUpdated { .. }
                    | AgentEvent::ShellJobStarted { .. }
                    | AgentEvent::ShellJobOutput { .. }
                    | AgentEvent::ShellJobFinished { .. }
                    | AgentEvent::ArtifactsRecorded { .. }
                    | AgentEvent::UsageUpdated { .. }
                    | AgentEvent::SessionTitleUpdated { .. }
                    | AgentEvent::SessionTitleGenerating { .. }
                    | AgentEvent::SessionRewound => {}
                }
            }
            Err(ClientError::ResyncRequired { .. }) => {
                let snap = client.get_session(session_id).await?;
                *last_seq = snap.last_event_seq.max(*last_seq);
                *stream = client.subscribe_events(session_id, Some(*last_seq)).await?;
            }
            Err(e) => return Err(e.into()),
        }
    }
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
    let cwd =
        crate::session_cwd(client, opts.project.clone(), opts.cwd, opts.session.is_some(), opts.no_project).await?;
    let (session_id, has_project) = match opts.session {
        Some(id) => {
            let has_project = client.get_session(&id).await?.project_id.is_some();
            (id, has_project)
        }
        None => {
            let created = client
                .create_session(CreateSessionOpts {
                    cwd,
                    model: opts.model,
                    permission_mode: opts.mode,
                    expected_project_id: opts.project.clone(),
                })
                .await?;
            crate::check_session_project(opts.project.as_ref(), &created)?;
            (created.id, created.project_id.is_some())
        }
    };

    let mut stream = client.subscribe_events(&session_id, None).await?;
    client.send_message(&session_id, opts.prompt).await?;

    let mut last_seq = 0u64;
    let mut lines = SyncLines(input);
    let reason =
        drive_turn(client, &session_id, has_project, &mut stream, &mut last_seq, locale, &mut lines, out, err, None)
            .await?;
    Ok(exit_code_for_stop(reason))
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
            PermissionReply::AllowAlways { rule_scope: RuleScope::Project, pattern: "/tmp/a".into() }
        );
        assert_eq!(
            parse_approval_input("always", "/tmp/a"),
            PermissionReply::AllowAlways { rule_scope: RuleScope::Project, pattern: "/tmp/a".into() }
        );
        assert_eq!(
            parse_approval_input("s\n", "/tmp/a"),
            PermissionReply::AllowAlways { rule_scope: RuleScope::Session, pattern: "/tmp/a".into() }
        );
        assert_eq!(
            parse_approval_input("p\n", "/tmp/a"),
            PermissionReply::AllowAlways { rule_scope: RuleScope::Project, pattern: "/tmp/a".into() }
        );
        assert_eq!(
            parse_approval_input("global", "/tmp/a"),
            PermissionReply::AllowAlways { rule_scope: RuleScope::Global, pattern: "/tmp/a".into() }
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

    #[test]
    fn question_input_parsing_resolves_option_numbers_and_free_text() {
        let q = UserQuestion {
            id: kith_protocol::ids::QuestionId::new("q1"),
            session_id: SessionId::new("s1"),
            question: "Pick a language".into(),
            options: vec!["Rust".into(), "Go".into()],
            allow_free_text: true,
        };
        assert_eq!(parse_question_input("1\n", &q), Some("Rust".into()));
        assert_eq!(parse_question_input("2", &q), Some("Go".into()));
        assert_eq!(parse_question_input("go", &q), Some("Go".into()));
        assert_eq!(parse_question_input("Zig", &q), Some("Zig".into()));
        assert_eq!(parse_question_input("   \n", &q), None);

        let strict = UserQuestion { allow_free_text: false, ..q };
        assert_eq!(parse_question_input("Zig", &strict), None);
        assert_eq!(parse_question_input("3", &strict), None);
        assert_eq!(parse_question_input("2", &strict), Some("Go".into()));
    }
}
