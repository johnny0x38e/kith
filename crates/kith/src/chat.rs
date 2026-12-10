//! `kith chat`: interactive multi-turn terminal chat against `kithd` (K-069).
//!
//! Supports creating or resuming a session, multi-turn streaming replies, interactive tool
//! approvals and `ask_user` prompts, `Ctrl+C` turn interruption without leaving the session, and
//! local slash commands (`/mode`, `/compact`, `/entries`, `/fork`, `/session`, `/help`, `/exit`).

use crate::run::{AsyncLines, drive_turn, wait_for_interrupt};
use kith_client::{CreateSessionOpts, HttpSseTransport};
use kith_i18n::{FluentValue, I18n};
use kith_protocol::ids::{EntryId, ProjectId, SessionId};
use kith_protocol::permission::PermissionMode;
use std::io::Write;
use tokio::io::{AsyncBufRead, AsyncBufReadExt};
use tokio::sync::mpsc;

/// Options for one `kith chat` invocation.
#[derive(Debug, Clone, Default)]
pub struct ChatOptions {
    pub session: Option<SessionId>,
    pub project: Option<ProjectId>,
    pub locale: Option<String>,
    pub model: Option<String>,
    pub cwd: Option<String>,
    pub mode: Option<PermissionMode>,
}

/// Local slash commands handled by the REPL without sending a prompt to the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlashCommand {
    Exit,
    Help,
    Session,
    Compact,
    Entries,
    Fork(Option<EntryId>),
    ShowMode,
    SetMode(Result<PermissionMode, String>),
}

/// Parse a permission mode name accepted by `/mode <name>`.
pub fn parse_mode_name(raw: &str) -> Option<PermissionMode> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "plan" => Some(PermissionMode::Plan),
        "manual" => Some(PermissionMode::Manual),
        "accept-edits" | "accept_edits" => Some(PermissionMode::AcceptEdits),

        "dont-ask" | "dont_ask" => Some(PermissionMode::DontAsk),
        _ => None,
    }
}

/// Canonical CLI label for a [`PermissionMode`].
pub fn mode_label(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Plan => "plan",
        PermissionMode::Manual => "manual",
        PermissionMode::AcceptEdits => "accept-edits",
        PermissionMode::Auto => "auto",
        PermissionMode::DontAsk => "dont-ask",
    }
}

/// Parse one trimmed input line as a REPL slash command, or return `None` for normal prompts.
pub fn parse_slash_command(line: &str) -> Option<SlashCommand> {
    let trimmed = line.trim();
    if !trimmed.starts_with('/') {
        return None;
    }
    let mut parts = trimmed.split_whitespace();
    let cmd = parts.next()?;
    match cmd {
        "/exit" | "/quit" => Some(SlashCommand::Exit),
        "/help" => Some(SlashCommand::Help),
        "/session" => Some(SlashCommand::Session),
        "/compact" => Some(SlashCommand::Compact),
        "/entries" => Some(SlashCommand::Entries),
        "/fork" => Some(SlashCommand::Fork(parts.next().map(EntryId::new))),
        "/mode" => match parts.next() {
            None => Some(SlashCommand::ShowMode),
            Some(arg) => match parse_mode_name(arg) {
                Some(m) => Some(SlashCommand::SetMode(Ok(m))),
                None => Some(SlashCommand::SetMode(Err(arg.to_owned()))),
            },
        },
        _ => None,
    }
}

/// Run an interactive chat loop using process `Ctrl+C` for turn interruption.
pub async fn execute_chat<R, WOut, WErr>(
    client: &HttpSseTransport,
    opts: ChatOptions,
    locale: &str,
    input: &mut R,
    out: &mut WOut,
    err: &mut WErr,
) -> anyhow::Result<()>
where
    R: AsyncBufRead + Unpin,
    WOut: Write,
    WErr: Write,
{
    execute_chat_with_interrupt(client, opts, locale, input, out, err, None).await
}

/// Run an interactive chat loop with an optional external interrupt channel (used by tests to
/// trigger turn interruption deterministically without OS `SIGINT`).
pub async fn execute_chat_with_interrupt<R, WOut, WErr>(
    client: &HttpSseTransport,
    opts: ChatOptions,
    locale: &str,
    input: &mut R,
    out: &mut WOut,
    err: &mut WErr,
    mut interrupt_rx: Option<mpsc::UnboundedReceiver<()>>,
) -> anyhow::Result<()>
where
    R: AsyncBufRead + Unpin,
    WOut: Write,
    WErr: Write,
{
    let i18n = I18n::global();
    let cwd = crate::session_cwd(client, opts.project.clone(), opts.cwd, opts.session.is_some()).await?;
    let (mut session_id, mut last_seq) = match opts.session {
        Some(id) => {
            let snap = client.get_session(&id).await?;
            let count = snap.messages.len() as u64;
            writeln!(
                err,
                "{}",
                i18n.t_args(
                    locale,
                    "cli-chat-resumed",
                    &[("session", FluentValue::from(id.as_str())), ("messages", FluentValue::from(count))],
                )
            )?;
            err.flush()?;
            (id, snap.last_event_seq)
        }
        None => {
            let created = client
                .create_session(CreateSessionOpts {
                    cwd,
                    model: opts.model,
                    permission_mode: opts.mode,
                    expected_project_id: opts.project.clone(),
                    locale: opts.locale,
                })
                .await?;
            crate::check_session_project(opts.project.as_ref(), &created)?;
            writeln!(
                err,
                "{}",
                i18n.t_args(locale, "cli-chat-welcome", &[("session", FluentValue::from(created.id.as_str()))])
            )?;
            err.flush()?;
            (created.id, 0u64)
        }
    };

    let after = (last_seq > 0).then_some(last_seq);
    let mut stream = client.subscribe_events(&session_id, after).await?;

    loop {
        write!(err, "kith> ")?;
        err.flush()?;

        let mut line = String::new();
        let read_bytes = {
            let mut rx_ref = interrupt_rx.as_mut();
            tokio::select! {
                res = input.read_line(&mut line) => res?,
                () = wait_for_interrupt(&mut rx_ref) => {
                    writeln!(err)?;
                    writeln!(err, "{}", i18n.t(locale, "cli-chat-bye"))?;
                    err.flush()?;
                    return Ok(());
                }
            }
        };
        if read_bytes == 0 {
            writeln!(err)?;
            writeln!(err, "{}", i18n.t(locale, "cli-chat-bye"))?;
            err.flush()?;
            return Ok(());
        }

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        if let Some(cmd) = parse_slash_command(trimmed) {
            match cmd {
                SlashCommand::Exit => {
                    writeln!(err, "{}", i18n.t(locale, "cli-chat-bye"))?;
                    err.flush()?;
                    return Ok(());
                }
                SlashCommand::Help => {
                    writeln!(err, "{}", i18n.t(locale, "cli-chat-help"))?;
                    err.flush()?;
                }
                SlashCommand::Session => {
                    writeln!(
                        err,
                        "{}",
                        i18n.t_args(locale, "cli-chat-session", &[("session", FluentValue::from(session_id.as_str()))])
                    )?;
                    err.flush()?;
                }
                SlashCommand::Compact => {
                    let outcome = client.compact_session(&session_id).await?;
                    if outcome.compacted {
                        writeln!(
                            err,
                            "{}",
                            i18n.t_args(
                                locale,
                                "cli-chat-compacted",
                                &[
                                    ("before", FluentValue::from(outcome.tokens_before)),
                                    ("after", FluentValue::from(outcome.tokens_after)),
                                ],
                            )
                        )?;
                    } else {
                        writeln!(err, "{}", i18n.t(locale, "cli-chat-compact-empty"))?;
                    }
                    err.flush()?;
                }
                SlashCommand::Entries => {
                    let snap = client.get_session(&session_id).await?;
                    if snap.entries.is_empty() {
                        writeln!(err, "{}", i18n.t(locale, "cli-chat-entries-empty"))?;
                    } else {
                        for entry in &snap.entries {
                            writeln!(err, "{}  [{}] {}", entry.id, entry.kind, entry.preview)?;
                        }
                    }
                    err.flush()?;
                }
                SlashCommand::Fork(from_entry) => {
                    let forked = client.fork_session(&session_id, from_entry.as_ref()).await?;
                    let snap = client.get_session(&forked.id).await?;
                    session_id = forked.id;
                    last_seq = snap.last_event_seq;
                    let after = (last_seq > 0).then_some(last_seq);
                    stream = client.subscribe_events(&session_id, after).await?;
                    let count = snap.messages.len() as u64;
                    writeln!(
                        err,
                        "{}",
                        i18n.t_args(
                            locale,
                            "cli-chat-forked",
                            &[
                                ("session", FluentValue::from(session_id.as_str())),
                                ("messages", FluentValue::from(count))
                            ],
                        )
                    )?;
                    err.flush()?;
                }
                SlashCommand::ShowMode => {
                    let snap = client.get_session(&session_id).await?;
                    writeln!(
                        err,
                        "{}",
                        i18n.t_args(
                            locale,
                            "cli-chat-mode",
                            &[("mode", FluentValue::from(mode_label(snap.permission_mode)))],
                        )
                    )?;
                    err.flush()?;
                }
                SlashCommand::SetMode(Ok(mode)) => {
                    let res = client.set_mode(&session_id, mode).await?;
                    writeln!(
                        err,
                        "{}",
                        i18n.t_args(
                            locale,
                            "cli-chat-mode",
                            &[("mode", FluentValue::from(mode_label(res.permission_mode)))],
                        )
                    )?;
                    err.flush()?;
                }
                SlashCommand::SetMode(Err(bad)) => {
                    writeln!(
                        err,
                        "{}",
                        i18n.t_args(locale, "cli-chat-invalid-mode", &[("mode", FluentValue::from(bad.as_str()))])
                    )?;
                    err.flush()?;
                }
            }
            continue;
        }

        client.send_message(&session_id, trimmed.to_owned()).await?;
        let mut lines = AsyncLines(input);
        let _reason = drive_turn(
            client,
            &session_id,
            &mut stream,
            &mut last_seq,
            locale,
            &mut lines,
            out,
            err,
            interrupt_rx.as_mut(),
        )
        .await?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slash_command_parsing_covers_exit_help_session_and_modes() {
        assert_eq!(parse_slash_command("/exit"), Some(SlashCommand::Exit));
        assert_eq!(parse_slash_command(" /quit \n"), Some(SlashCommand::Exit));
        assert_eq!(parse_slash_command("/help"), Some(SlashCommand::Help));
        assert_eq!(parse_slash_command("/session"), Some(SlashCommand::Session));
        assert_eq!(parse_slash_command("/compact"), Some(SlashCommand::Compact));
        assert_eq!(parse_slash_command("/entries"), Some(SlashCommand::Entries));
        assert_eq!(parse_slash_command("/fork"), Some(SlashCommand::Fork(None)));
        assert_eq!(parse_slash_command("/fork e-s1-2"), Some(SlashCommand::Fork(Some(EntryId::new("e-s1-2")))));
        assert_eq!(parse_slash_command("/mode"), Some(SlashCommand::ShowMode));
        assert_eq!(
            parse_slash_command("/mode accept-edits"),
            Some(SlashCommand::SetMode(Ok(PermissionMode::AcceptEdits)))
        );
        assert_eq!(parse_slash_command("/mode plan"), Some(SlashCommand::SetMode(Ok(PermissionMode::Plan))));
        assert_eq!(parse_slash_command("/mode nope"), Some(SlashCommand::SetMode(Err("nope".into()))));
        assert_eq!(parse_mode_name("auto"), None);
        assert_eq!(parse_slash_command("hello world"), None);
        assert_eq!(parse_slash_command("/unknown"), None);
    }
}
