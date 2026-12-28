mod analyze;
mod powershell;
#[cfg(any(windows, test))]
mod windows;

pub use analyze::{CommandAnalysis, SubCommand, WriteRedirect, analyze_command};
pub use powershell::{PowerShellVersion, analyze_powershell_command};

/// 当前平台 `shell` 实际使用的命令语言。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellDialect {
    /// POSIX sh / bash（Unix 与 Windows 的 Git Bash）。
    Bash,
    /// PowerShell 7 或 Windows PowerShell 5.1。
    PowerShell(PowerShellVersion),
}

/// 按当前平台实际使用的解释器分析 `command` 的风险。
///
/// Unix 与 Windows 的 Git Bash 用 `tree-sitter-bash`；Windows 的 PowerShell 7 / 5.1 用
/// `tree-sitter-powershell` 并按对应版本解析别名。
pub fn analyze_shell_command(command: &str) -> CommandAnalysis {
    analyze_shell_command_for(command, current_dialect())
}

/// 按指定语言分析 `command` 的风险，供测试与需要显式选择解释器的调用方使用。
pub fn analyze_shell_command_for(command: &str, dialect: ShellDialect) -> CommandAnalysis {
    match dialect {
        ShellDialect::Bash => analyze_command(command),
        ShellDialect::PowerShell(version) => analyze_powershell_command(command, version),
    }
}

fn current_dialect() -> ShellDialect {
    #[cfg(windows)]
    match windows::SHELL.as_ref().map(|shell| shell.kind) {
        Some(windows::Kind::Pwsh) => ShellDialect::PowerShell(PowerShellVersion::PowerShell7),
        Some(windows::Kind::WindowsPowerShell) => ShellDialect::PowerShell(PowerShellVersion::WindowsPowerShell51),
        _ => ShellDialect::Bash,
    }
    #[cfg(not(windows))]
    ShellDialect::Bash
}

use crate::tool::*;
use async_trait::async_trait;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

/// Runs a command via `sh -c` on Unix and the detected interpreter on Windows in the session cwd with a timeout.
///
/// `assess` parses the command line with the tree-sitter parser that matches the active shell
/// (bash for `sh` / Git Bash, PowerShell for `pwsh` / Windows PowerShell), classifies every
/// sub-command and output redirection, and reports the highest risk across the command.
/// When the session sandbox is on, the same shell is started by the OS sandbox helper.
pub struct ShellTool;

fn child_cwd(cwd: &std::path::Path) -> std::path::PathBuf {
    kith_paths::strip_verbatim_prefix(cwd)
}

fn shell_description() -> String {
    #[cfg(windows)]
    let description = windows::SHELL.as_ref().map_or(windows::UNAVAILABLE, |shell| shell.kind.description());
    #[cfg(not(windows))]
    let description = concat!(
        "Run a command in POSIX sh (`sh -c`). ",
        "Use POSIX-compatible shell syntax rather than bash-only extensions."
    );
    format!(
        "{description} Prefer read/grep/glob/edit/write for file operations; \
         use shell for builds, tests, git, or system commands. Optional `timeout_ms` (default 120000; \
         when a foreground command hits it, it moves to the background instead of being killed). \
         Set `background: true` for servers, watchers, or other long-running jobs: it returns a job \
         handle right away and `shell_job` reads its new output, status, and exit code or stops it."
    )
}

#[cfg(windows)]
fn shell_argv(command: &str) -> Result<(std::ffi::OsString, Vec<std::ffi::OsString>), ToolError> {
    let shell = windows::SHELL.as_ref().ok_or_else(|| std::io::Error::other(windows::UNAVAILABLE))?;
    Ok((shell.program.clone().into_os_string(), shell.kind.args(command)))
}

#[cfg(not(windows))]
fn shell_argv(command: &str) -> (std::ffi::OsString, Vec<std::ffi::OsString>) {
    ("sh".into(), vec!["-c".into(), command.into()])
}

pub const MAX_SHELL_OUTPUT_CHARS: usize = 30_000;

#[async_trait]
impl Tool for ShellTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "shell".into(),
            description: shell_description(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "command": {"type": "string"},
                    "timeout_ms": {"type": "integer"},
                    "background": {"type": "boolean"}
                },
                "required": ["command"]
            }),
            read_only: false,
        }
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let cmd = str_field(input, "command")?;
        let analysis = analyze_shell_command(cmd);
        Ok(ActionAssessment {
            action: "shell.exec".into(),
            resource: cmd.to_string(),
            risk: analysis.risk,
            summary: format!("Run: {cmd}"),
        })
    }

    async fn call(&self, input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let cmd = str_field(&input, "command")?.to_owned();
        // Clamp the model-supplied timeout so one call cannot wait (and capture) for days.
        let timeout_ms = input.get("timeout_ms").and_then(Value::as_u64).unwrap_or(120_000).min(3_600_000);
        let timeout = Duration::from_millis(timeout_ms);
        let background = input.get("background").and_then(Value::as_bool).unwrap_or(false);
        let cwd = child_cwd(&ctx.cwd);
        #[cfg(windows)]
        let (program, args) = shell_argv(&cmd)?;
        #[cfg(not(windows))]
        let (program, args) = shell_argv(&cmd);
        let plan = match kith_sandbox::plan_shell(&ctx.sandbox, &ctx.project_root, &cwd, &program, &args) {
            Ok(plan) => plan,
            Err(reason) => return Ok(ToolOutput::err(reason)),
        };
        let mut command = tokio::process::Command::new(&plan.program);
        command.args(&plan.args);
        kith_paths::hide_console(command.as_std_mut());
        // Own process group on Unix so a stop reaches the shell and every child it started.
        #[cfg(unix)]
        command.process_group(0);
        let mut child = command
            .current_dir(&cwd)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            // `JobSlot` owns the lifecycle: dropping a background call future must not kill it.
            .kill_on_drop(false)
            .spawn()?;
        let pid = child.id();
        let slot = Arc::new(crate::jobs::JobSlot::new(cmd, !background));
        slot.set_pid(pid);
        let stdout = child.stdout.take().ok_or_else(|| ToolError::Io(std::io::Error::other("stdout not piped")))?;
        let stderr = child.stderr.take().ok_or_else(|| ToolError::Io(std::io::Error::other("stderr not piped")))?;
        let monitor = monitor::spawn(ctx.jobs.sink(), Arc::clone(&slot), child, stdout, stderr);

        if background {
            let id = ctx.jobs.register(&slot, false);
            // Detach: the monitor task owns the pipes and the slot for the rest of the process.
            monitor.detach();
            return Ok(ToolOutput::ok(format!(
                "{}\n[job {id} started in background]\nUse `shell_job` with action \"read\" to read its output, \"status\" to check it, or \"stop\" to end it.",
                plan.status_line
            )));
        }

        // Foreground: wait for completion, cancellation, or the timeout. Hitting the timeout
        // while the process is still alive promotes it to the background (K-179). An explicit
        // turn stop is different: the user pressed Stop, so the process is killed and reported
        // as stopped instead of silently continuing in the background.
        let mut guard = monitor.into_guard();
        let outcome = tokio::select! {
            biased;
            result = guard.wait() => Outcome::Done(result),
            _ = ctx.cancel.cancelled() => Outcome::Cancelled,
            _ = tokio::time::sleep(timeout) => Outcome::TimedOut,
        };
        match outcome {
            Outcome::Done(exit_code) => {
                // The process already exited; the guard must not kill that (possibly reused) pid.
                guard.detach();
                let (stdout, stderr, out_truncated, err_truncated) = slot.take_captured();
                Ok(finish_foreground(&plan, &stdout, &stderr, out_truncated || err_truncated, exit_code))
            }
            Outcome::Cancelled => {
                if slot.is_finished() {
                    guard.detach();
                    let (stdout, stderr, out_truncated, err_truncated) = slot.take_captured();
                    let exit = slot.meta().exit_code;
                    return Ok(finish_foreground(&plan, &stdout, &stderr, out_truncated || err_truncated, exit));
                }
                // User stop: end the job instead of promoting it. Register first so the stop
                // is observable, then kill through the normal stop path and wait briefly for
                // the monitor to record the exit.
                let id = ctx.jobs.register(&slot, true);
                ctx.jobs.stop_slot(&slot, crate::jobs::JOB_STOP_GRACE).await;
                guard.detach();
                let (stdout, stderr, out_truncated, err_truncated) = slot.take_captured();
                let seen = merge_captured(&stdout, &stderr, out_truncated || err_truncated);
                let text = if seen.trim().is_empty() { String::new() } else { format!("{seen}\n") };
                Ok(ToolOutput::ok(format!(
                    "{}\nturn stopped; stopped background job {id}. Output so far:\n{text}Use `shell_job` with action \"read\" to read its remaining output.",
                    plan.status_line
                )))
            }
            Outcome::TimedOut => {
                if slot.is_finished() {
                    guard.detach();
                    let (stdout, stderr, out_truncated, err_truncated) = slot.take_captured();
                    let exit = slot.meta().exit_code;
                    return Ok(finish_foreground(&plan, &stdout, &stderr, out_truncated || err_truncated, exit));
                }
                let seen = slot.seen_output();
                slot.promote();
                let id = ctx.jobs.register(&slot, true);
                // The monitor task keeps running in the background and reports completion.
                guard.detach();
                let reason = format!("timed out after {}ms", timeout.as_millis());
                let mut text = String::new();
                if !seen.trim().is_empty() {
                    let (prefix, total) = truncate_chars(&seen, MAX_SHELL_OUTPUT_CHARS);
                    text.push_str(prefix);
                    if total > MAX_SHELL_OUTPUT_CHARS {
                        text.push_str(&format!(
                            "\n[output truncated to {MAX_SHELL_OUTPUT_CHARS} chars (total {total})]"
                        ));
                    }
                    text.push('\n');
                }
                Ok(ToolOutput::ok(format!(
                    "{}\n{reason}; moved to background as job {id}. Output so far:\n{text}Use `shell_job` with action \"read\" for new output, \"status\" to check it, or \"stop\" to end it.",
                    plan.status_line
                )))
            }
        }
    }
}

enum Outcome {
    Done(Option<i32>),
    Cancelled,
    TimedOut,
}

fn merge_captured(stdout: &str, stderr: &str, truncated: bool) -> String {
    let mut text = stdout.to_owned();
    if !stderr.is_empty() {
        text.push_str("\n[stderr]\n");
        text.push_str(stderr);
    }
    if truncated {
        text.push_str("\n[earlier output was dropped from the in-memory capture; the full log is in the session shell.log if one is configured]");
    }
    text
}

/// Format a finished foreground result: status line, merged output (truncated with a spill file
/// when long), and exit code. `capture_truncated` means the bounded capture already dropped
/// older text, so the spill can only contain what survived in memory.
fn finish_foreground(
    plan: &kith_sandbox::SpawnPlan,
    stdout: &str,
    stderr: &str,
    capture_truncated: bool,
    exit_code: Option<i32>,
) -> ToolOutput {
    let text = merge_captured(stdout, stderr, capture_truncated);
    let (prefix, total_chars) = truncate_chars(&text, MAX_SHELL_OUTPUT_CHARS);
    let display = if capture_truncated {
        format!("{prefix}\n[output truncated: earlier output was dropped from the bounded in-memory capture]")
    } else if total_chars > MAX_SHELL_OUTPUT_CHARS {
        let spill_note = match spill_to_temp("shell", &text) {
            Ok(path) => format!("; full output saved to {}", path.display()),
            Err(_) => String::new(),
        };
        format!("{prefix}\n[output truncated to {MAX_SHELL_OUTPUT_CHARS} chars (total {total_chars}){spill_note}]")
    } else {
        text
    };
    let code = exit_code.unwrap_or(-1);
    let success = exit_code == Some(0);
    ToolOutput { content: format!("{}\n{display}\n[exit {code}]", plan.status_line), is_error: !success }
}

/// Streams both pipes of a shell process into its [`crate::jobs::JobSlot`] and records the exit
/// code when it ends. The monitor is a detached task so a background job outlives the tool call
/// that started it; a foreground call waits on it and may promote the job or leave it running.
mod monitor {
    use std::sync::Arc;
    use tokio::io::{AsyncRead, AsyncReadExt as _};
    use tokio::process::{Child, ChildStderr, ChildStdout};
    use tokio::sync::oneshot;
    use tokio::task::JoinHandle;

    pub(super) struct Monitor {
        task: JoinHandle<()>,
        exit: oneshot::Receiver<Option<i32>>,
        slot: Arc<crate::jobs::JobSlot>,
        pid: Option<u32>,
    }

    /// Pump one pipe into the sink, decoding UTF-8 incrementally. A multi-byte character
    /// (or a secret) split across reads must not be mangled by per-chunk `from_utf8_lossy`:
    /// incomplete trailing bytes are carried into the next read; genuinely invalid bytes
    /// fall back to lossy decoding for that chunk.
    async fn pump<R: AsyncRead + Unpin>(
        mut reader: R,
        sink: crate::jobs::JobSink,
        slot: Arc<crate::jobs::JobSlot>,
        stderr: bool,
    ) {
        let mut pending: Vec<u8> = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    pending.extend_from_slice(&buf[..n]);
                    match std::str::from_utf8(&pending) {
                        Ok(text) => {
                            if !text.is_empty() {
                                sink.push(&slot, text, stderr);
                            }
                            pending.clear();
                        }
                        Err(err) if err.error_len().is_none() => {
                            let valid = err.valid_up_to();
                            if valid > 0 {
                                if let Ok(text) = std::str::from_utf8(&pending[..valid]) {
                                    sink.push(&slot, text, stderr);
                                }
                                pending.drain(..valid);
                            }
                        }
                        Err(_) => {
                            let text = String::from_utf8_lossy(&pending).into_owned();
                            sink.push(&slot, &text, stderr);
                            pending.clear();
                        }
                    }
                }
            }
        }
        if !pending.is_empty() {
            let text = String::from_utf8_lossy(&pending).into_owned();
            sink.push(&slot, &text, stderr);
        }
    }

    pub(super) fn spawn(
        sink: crate::jobs::JobSink,
        slot: Arc<crate::jobs::JobSlot>,
        mut child: Child,
        stdout: ChildStdout,
        stderr: ChildStderr,
    ) -> Monitor {
        let pid = child.id();
        let (exit_tx, exit_rx) = oneshot::channel();
        let slot_task = Arc::clone(&slot);
        let task = tokio::spawn(async move {
            let out = tokio::spawn(pump(stdout, sink.clone(), Arc::clone(&slot_task), false));
            let err = tokio::spawn(pump(stderr, sink.clone(), Arc::clone(&slot_task), true));
            let status = child.wait().await;
            let _ = out.await;
            let _ = err.await;
            let code = status.ok().and_then(|status| status.code());
            sink.finish(&slot_task, code);
            let _ = exit_tx.send(code);
        });
        Monitor { task, exit: exit_rx, slot, pid }
    }

    impl Monitor {
        /// Let the detached task keep running without waiting for it (background jobs).
        pub(super) fn detach(self) {
            let _ = (self.task, self.exit, self.slot);
        }

        pub(super) fn into_guard(self) -> ForegroundGuard {
            ForegroundGuard { task: self.task, exit: self.exit, slot: self.slot, pid: self.pid, detached: false }
        }
    }

    /// Owns a foreground monitor. Dropping it before the process finishes (without promoting or
    /// detaching) ends the job's process group so no orphan shell is left behind.
    pub(super) struct ForegroundGuard {
        task: JoinHandle<()>,
        exit: oneshot::Receiver<Option<i32>>,
        slot: Arc<crate::jobs::JobSlot>,
        pid: Option<u32>,
        detached: bool,
    }

    impl ForegroundGuard {
        /// Wait until the process exits and return its exit code.
        pub(super) async fn wait(&mut self) -> Option<i32> {
            (&mut self.exit).await.ok().flatten()
        }

        /// The process is promoted or kept as a background job: the task keeps running.
        pub(super) fn detach(&mut self) {
            self.detached = true;
        }
    }

    impl Drop for ForegroundGuard {
        fn drop(&mut self) {
            if self.detached {
                return;
            }
            // Only signal a job that is still running. If it already exited, the pid (and
            // process group) may have been reused by an unrelated process.
            if !self.slot.is_finished()
                && let Some(pid) = self.pid
            {
                crate::jobs::force_stop_group(pid);
            }
            self.task.abort();
            let _ = &self.slot;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::ids::SessionId;
    use tokio_util::sync::CancellationToken;

    #[test]
    fn spec_names_shell_and_platform_interpreter() {
        let spec = ShellTool.spec();
        assert_eq!(spec.name, "shell");
        #[cfg(windows)]
        match windows::SHELL.as_ref() {
            Some(shell) => {
                let (program, args) = shell_argv("echo hi").unwrap();
                assert_eq!(program, shell.program.as_os_str());
                assert_eq!(args, shell.kind.args("echo hi"));
                assert!(spec.description.contains(shell.kind.description()));
            }
            None => {
                assert!(shell_argv("echo hi").is_err());
                assert!(spec.description.contains(windows::UNAVAILABLE));
            }
        }
        #[cfg(not(windows))]
        {
            assert!(spec.description.contains("sh -c"));
            assert!(spec.description.contains("POSIX"));
            assert_eq!(shell_argv("echo hi"), ("sh".into(), vec!["-c".into(), "echo hi".into()]));
        }
    }

    #[tokio::test]
    async fn runs_echo() {
        let ctx = ToolContext::new(SessionId::new("t"), std::env::temp_dir(), CancellationToken::new());
        let out = ShellTool.call(json!({"command": "echo hi"}), &ctx).await.unwrap();
        assert!(out.content.contains("hi") && !out.is_error);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn truncates_over_30k_chars_and_spills_full_output_to_temp_file() {
        let ctx = ToolContext::new(SessionId::new("t"), std::env::temp_dir(), CancellationToken::new());
        let out = ShellTool.call(json!({"command": "yes 1234567890 | head -n 4000"}), &ctx).await.unwrap();
        assert!(!out.is_error);
        assert!(out.content.contains("output truncated to 30000 chars"));
        let marker = "full output saved to ";
        let start = out.content.find(marker).expect("missing spill path") + marker.len();
        let end = out.content[start..].find(']').expect("missing closing bracket") + start;
        let spill_path = &out.content[start..end];
        let full = std::fs::read_to_string(spill_path).unwrap();
        assert!(full.chars().count() > MAX_SHELL_OUTPUT_CHARS);
        let _ = std::fs::remove_file(spill_path);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn background_job_returns_a_handle_and_streams_output_until_exit() {
        use crate::builtin::ShellJobTool;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ToolContext::new(SessionId::new("t"), dir.path().to_path_buf(), CancellationToken::new());
        let out = ShellTool
            .call(json!({"command": "echo started; sleep 0.2; echo done; exit 3", "background": true}), &ctx)
            .await
            .unwrap();
        assert!(!out.is_error, "{}", out.content);
        assert!(out.content.contains("[job job-1 started in background]"), "{}", out.content);
        let jobs = ctx.jobs.list();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].job.id, "job-1");
        assert!(jobs[0].job.command.ends_with("exit 3"));

        let status = ShellJobTool.call(json!({"job_id": "job-1", "action": "status"}), &ctx).await.unwrap();
        assert!(status.content.contains("[job job-1: running]"), "{}", status.content);

        tokio::time::sleep(Duration::from_millis(600)).await;
        let read = ShellJobTool.call(json!({"job_id": "job-1"}), &ctx).await.unwrap();
        assert!(read.content.contains("failed, exit 3"), "{}", read.content);
        assert!(read.content.contains("started") && read.content.contains("done"), "{}", read.content);
        let job = ctx.jobs.get("job-1").unwrap();
        assert_eq!(job.job.status, kith_protocol::event::ShellJobStatus::Failed);
        assert_eq!(job.job.exit_code, Some(3));

        // A second read returns only new output; the exit status and code stay visible.
        let again = ShellJobTool.call(json!({"job_id": "job-1"}), &ctx).await.unwrap();
        assert!(again.content.contains("(no new output)"), "{}", again.content);
        assert!(again.content.contains("failed, exit 3"), "{}", again.content);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn foreground_timeout_promotes_the_job_instead_of_killing_it() {
        use crate::builtin::ShellJobTool;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ToolContext::new(SessionId::new("t"), dir.path().to_path_buf(), CancellationToken::new());
        let out = ShellTool
            .call(json!({"command": "echo early; sleep 0.4; echo late", "timeout_ms": 100}), &ctx)
            .await
            .unwrap();
        assert!(!out.is_error, "{}", out.content);
        assert!(out.content.contains("timed out after 100ms; moved to background as job job-1"), "{}", out.content);
        assert!(out.content.contains("early"), "{}", out.content);
        let job = ctx.jobs.get("job-1").unwrap();
        assert!(job.job.backgrounded);
        assert_eq!(job.job.status, kith_protocol::event::ShellJobStatus::Running);

        tokio::time::sleep(Duration::from_millis(600)).await;
        let read = ShellJobTool.call(json!({"job_id": "job-1", "action": "read"}), &ctx).await.unwrap();
        assert!(read.content.contains("completed, exit 0"), "{}", read.content);
        assert!(read.content.contains("late"), "{}", read.content);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn turn_cancel_stops_a_running_foreground_shell() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = CancellationToken::new();
        let ctx = ToolContext::new(SessionId::new("t"), dir.path().to_path_buf(), cancel.clone());
        let c = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(80)).await;
            c.cancel();
        });
        let out = ShellTool.call(json!({"command": "sleep 0.3; echo after"}), &ctx).await.unwrap();
        assert!(!out.is_error, "{}", out.content);
        assert!(out.content.contains("turn stopped; stopped background job job-1"), "{}", out.content);
        let jobs = ctx.jobs.list();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].job.status, kith_protocol::event::ShellJobStatus::Stopped);
        assert!(!jobs[0].output.contains("after"), "cancelled job kept running: {}", jobs[0].output);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn shell_job_stop_ends_the_job_and_its_children_and_keeps_output() {
        use crate::builtin::ShellJobTool;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ToolContext::new(SessionId::new("t"), dir.path().to_path_buf(), CancellationToken::new());
        let out = ShellTool
            .call(json!({"command": "echo before; sleep 60 & echo child $!; wait", "background": true}), &ctx)
            .await
            .unwrap();
        assert!(out.content.contains("[job job-1 started in background]"), "{}", out.content);
        tokio::time::sleep(Duration::from_millis(250)).await;
        let stop = ShellJobTool.call(json!({"job_id": "job-1", "action": "stop"}), &ctx).await.unwrap();
        assert!(!stop.is_error, "{}", stop.content);
        assert!(stop.content.contains("stopped by user"), "{}", stop.content);
        let job = ctx.jobs.get("job-1").unwrap();
        assert_eq!(job.job.status, kith_protocol::event::ShellJobStatus::Stopped);
        assert!(job.output.contains("before"), "{}", job.output);
        let read = ShellJobTool.call(json!({"job_id": "job-1", "action": "read"}), &ctx).await.unwrap();
        assert!(read.content.contains("stopped by user"), "{}", read.content);
        assert!(read.content.contains("before"), "{}", read.content);
        // Stopping a finished job is a no-op.
        let again = ShellJobTool.call(json!({"job_id": "job-1", "action": "stop"}), &ctx).await.unwrap();
        assert!(again.content.contains("stopped by user"), "{}", again.content);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn shell_job_stop_reaches_a_job_that_ignores_sigterm() {
        use crate::builtin::ShellJobTool;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ToolContext::new(SessionId::new("t"), dir.path().to_path_buf(), CancellationToken::new());
        ShellTool
            .call(json!({"command": "trap '' TERM; while :; do sleep 1; done", "background": true}), &ctx)
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        let stop = ShellJobTool.call(json!({"job_id": "job-1", "action": "stop"}), &ctx).await.unwrap();
        assert!(stop.content.contains("stopped by user"), "{}", stop.content);
        assert_eq!(ctx.jobs.get("job-1").unwrap().job.status, kith_protocol::event::ShellJobStatus::Stopped);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn dropped_session_stops_running_background_jobs() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ToolContext::new(SessionId::new("t"), dir.path().to_path_buf(), CancellationToken::new());
        ShellTool.call(json!({"command": "exec sleep 60", "background": true}), &ctx).await.unwrap();
        let pid = ctx.jobs.slot_of("job-1").unwrap().pid().unwrap();
        drop(ctx);
        tokio::time::timeout(Duration::from_secs(5), async {
            while nix::sys::signal::killpg(nix::unistd::Pid::from_raw(pid as i32), None).is_ok() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("job process group {pid} still alive"));
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn restricted_token_failure_never_executes_the_command() {
        let dir = tempfile::tempdir().unwrap();
        let mut ctx = ToolContext::new(SessionId::new("t"), dir.path().to_owned(), CancellationToken::new());
        ctx.sandbox.enabled = true;
        for helper in [None, Some(dir.path().join("missing-helper.exe"))] {
            ctx.sandbox.helper = helper;
            let out = ShellTool.call(json!({"command": "echo unexpected > marker.txt"}), &ctx).await.unwrap();
            assert!(out.is_error && out.content.contains("command blocked"), "{}", out.content);
            assert!(!dir.path().join("marker.txt").exists());
        }
    }

    #[test]
    fn child_cwd_strips_windows_verbatim_prefixes() {
        for (input, expected) in [
            (r"\\?\C:\Users\Johnny\repo", r"C:\Users\Johnny\repo"),
            (r"\\?\UNC\server\share\repo", r"\\server\share\repo"),
            (r"C:\Users\Johnny\repo", r"C:\Users\Johnny\repo"),
            (r"\\server\share\repo", r"\\server\share\repo"),
            ("/tmp/repo", "/tmp/repo"),
        ] {
            assert_eq!(child_cwd(std::path::Path::new(input)), std::path::PathBuf::from(expected));
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_shell_runs_relative_commands_in_verbatim_cwd() {
        let dir = tempfile::tempdir().unwrap();
        let verbatim = std::path::PathBuf::from(format!(r"\\?\{}", dir.path().display()));
        let ctx = ToolContext::new(SessionId::new("t"), verbatim, CancellationToken::new());
        let out = ShellTool.call(json!({"command": "echo ok > marker.txt"}), &ctx).await.unwrap();
        assert!(!out.is_error, "{}", out.content);
        assert!(!out.content.contains("UNC paths are not supported"), "{}", out.content);
        assert!(dir.path().join("marker.txt").is_file());
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_shell_preserves_unicode_and_reports_failure() {
        let ctx = ToolContext::new(SessionId::new("t"), std::env::temp_dir(), CancellationToken::new());
        let out = ShellTool.call(json!({"command": "echo '中文 路径'; exit 9"}), &ctx).await.unwrap();
        assert!(out.is_error);
        assert!(out.content.contains("中文 路径"));
    }

    #[test]
    fn risk_bump() {
        use kith_protocol::permission::Risk;
        let ctx = ToolContext::new(SessionId::new("t"), ".".into(), CancellationToken::new());
        // `sudo` is Critical under both shell dialects; `rm -rf` is PowerShell's Remove-Item alias
        // with a non-recursive `-rf`, so it is not Critical on Windows.
        let a = ShellTool.assess(&json!({"command": "sudo rm -rf /tmp/x"}), &ctx).unwrap();
        assert_eq!(a.action, "shell.exec");
        assert_eq!(a.risk, Risk::Critical);
    }

    #[test]
    fn classifies_readonly_commands_and_pipelines() {
        use kith_protocol::permission::Risk;

        let simple = analyze_command("ls -la && git status && git diff HEAD~1 | head -n 20");
        assert!(!simple.parse_error);
        assert_eq!(simple.risk, Risk::ReadOnly);
        assert_eq!(simple.subcommands.len(), 4);
        assert_eq!(
            simple.subcommands.iter().filter_map(|c| c.program.as_deref()).collect::<Vec<_>>(),
            vec!["ls", "git", "git", "head"]
        );

        assert_eq!(analyze_command("rg foo src/ | wc -l").risk, Risk::ReadOnly);
        assert_eq!(analyze_command("git -C repo log --oneline -n 5").risk, Risk::ReadOnly);
        assert_eq!(analyze_command("ls 2>/dev/null | head -n 5").risk, Risk::ReadOnly);
        assert_eq!(analyze_command("ls 2>&1").risk, Risk::ReadOnly);
        assert_eq!(analyze_command("env LC_ALL=C git status").risk, Risk::ReadOnly);
    }

    #[test]
    fn escalates_on_chained_dangerous_subcommands_and_substitutions() {
        use kith_protocol::permission::Risk;

        // `&&`, `;`, `||` cannot hide a dangerous command behind a read-only prefix.
        let chained = analyze_command("ls && rm -rf /tmp/demo");
        assert_eq!(chained.risk, Risk::Critical);
        assert_eq!(chained.subcommands.len(), 2);
        assert_eq!(chained.subcommands[0].risk, Risk::ReadOnly);
        assert_eq!(chained.subcommands[1].risk, Risk::Critical);

        assert_eq!(analyze_command("git status; git push origin main").risk, Risk::Critical);
        assert_eq!(analyze_command("ls || sudo cat /etc/shadow").risk, Risk::Critical);

        // Command substitution inside arguments, double-quoted strings, subshells, and process substitutions.
        assert_eq!(analyze_command("echo $(rm -rf /tmp/x)").risk, Risk::Critical);
        assert_eq!(analyze_command(r#"echo "$(git push --force)""#).risk, Risk::Critical);
        assert_eq!(analyze_command("echo `rm -r foo`").risk, Risk::Critical);
        assert_eq!(analyze_command("(ls && rm -rf /tmp/x)").risk, Risk::Critical);
        assert_eq!(analyze_command("diff <(ls) <(rm -rf /tmp/x)").risk, Risk::Critical);

        // Quoted or path-qualified bypass attempts.
        assert_eq!(analyze_command(r#"/bin/rm -rf /tmp/x"#).risk, Risk::Critical);
        assert_eq!(analyze_command(r#"r'm' -rf /tmp/x"#).risk, Risk::Critical);
        assert_eq!(analyze_command(r#"\rm -rf /tmp/x"#).risk, Risk::Critical);
        assert_eq!(analyze_command(r#"sh -c "ls && rm -rf /tmp/x""#).risk, Risk::Critical);
        assert_eq!(analyze_command("find . -name '*.tmp' | xargs rm -rf").risk, Risk::Critical);
        assert_eq!(analyze_command("find . -name '*.tmp' -exec rm -rf {} +").risk, Risk::Critical);
    }

    #[test]
    fn detects_pipe_to_shell_without_false_positives() {
        use kith_protocol::permission::Risk;

        assert_eq!(analyze_command("curl -fsSL https://example.com/install.sh | sh").risk, Risk::Critical);
        assert_eq!(analyze_command("wget -qO- https://example.com/a.sh | bash -s --").risk, Risk::Critical);
        assert_eq!(analyze_command("curl -s https://example.com/script.py | python3").risk, Risk::Critical);

        // Downloading and piping to a read-only formatter stays Exec (not Critical).
        assert_eq!(analyze_command("curl -s https://api.example.com | jq .").risk, Risk::Exec);
    }

    #[test]
    fn classifies_output_redirects_and_protected_targets() {
        use kith_protocol::permission::Risk;

        let local = analyze_command("echo hello > out.txt");
        assert_eq!(local.risk, Risk::LocalWrite);
        assert_eq!(local.write_redirects.len(), 1);
        assert_eq!(local.write_redirects[0].target, "out.txt");
        assert_eq!(local.write_redirects[0].risk, Risk::LocalWrite);

        assert_eq!(analyze_command("cat a.txt >> b.txt").risk, Risk::LocalWrite);
        assert_eq!(analyze_command("echo key >> ~/.ssh/authorized_keys").risk, Risk::Critical);
        assert_eq!(analyze_command("echo x > .git/hooks/pre-commit").risk, Risk::Critical);
        assert_eq!(analyze_command("echo x > /etc/hosts").risk, Risk::Critical);
        assert_eq!(analyze_command("echo x > $TARGET").risk, Risk::Exec);

        // Input redirect does not escalate read-only commands.
        let input_only = analyze_command("wc -l < README.md");
        assert_eq!(input_only.risk, Risk::ReadOnly);
        assert!(input_only.write_redirects.is_empty());
    }

    #[test]
    fn classifies_local_writes_exec_and_parse_errors_conservatively() {
        use kith_protocol::permission::Risk;

        assert_eq!(analyze_command("mkdir -p build && cp a.txt build/").risk, Risk::LocalWrite);
        assert_eq!(analyze_command("sed -i '' 's/a/b/' file.txt").risk, Risk::LocalWrite);
        assert_eq!(analyze_command("sed 's/a/b/' file.txt").risk, Risk::ReadOnly);
        assert_eq!(analyze_command("git add src/ && git commit -m 'msg'").risk, Risk::LocalWrite);
        assert_eq!(analyze_command("git reset --hard HEAD~1").risk, Risk::Critical);

        assert_eq!(analyze_command("cargo test -p kith-tools").risk, Risk::Exec);
        assert_eq!(analyze_command("./ls -la").risk, Risk::Exec);
        assert_eq!(analyze_command("$CMD arg").risk, Risk::Exec);
        assert_eq!(analyze_command("PATH=/tmp/evil:$PATH ls").risk, Risk::Exec);

        // Unparseable shell syntax must never be classified as ReadOnly.
        let broken = analyze_command("ls && (echo 'unterminated");
        assert!(broken.parse_error);
        assert!(broken.risk >= Risk::Exec);
    }

    #[test]
    fn analyzes_a_command_with_the_interpreter_dialect() {
        use super::{ShellDialect, analyze_shell_command_for};
        use kith_protocol::permission::Risk;

        assert_eq!(analyze_shell_command_for("rm -rf x", ShellDialect::Bash).risk, Risk::Critical);
        assert_eq!(analyze_shell_command_for("Remove-Item -Recurse x", ShellDialect::Bash).risk, Risk::Exec);
        for version in [PowerShellVersion::WindowsPowerShell51, PowerShellVersion::PowerShell7] {
            let dialect = ShellDialect::PowerShell(version);
            assert_eq!(analyze_shell_command_for("Remove-Item -Recurse x", dialect).risk, Risk::Critical);
            assert_eq!(analyze_shell_command_for("sed -i 's/a/b/' f", dialect).risk, Risk::LocalWrite);
            assert_eq!(analyze_shell_command_for("Get-ChildItem", dialect).risk, Risk::ReadOnly);
        }
    }
}
