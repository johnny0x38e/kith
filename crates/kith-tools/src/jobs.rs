//! In-memory registry of background shell jobs for one session (K-179).
//!
//! A job is a shell process started by [`crate::builtin::ShellTool`] with `background: true`, by
//! a foreground `shell` call that exceeded its timeout, or managed through `shell_job`. Jobs are
//! independent of the turn that started them: turn cancellation and client disconnects do not
//! stop them; they end when the process exits, the owner stops them, or the session / daemon goes
//! away.
//!
//! Each job keeps its most recent [`MAX_JOB_OUTPUT_CHARS`] characters in memory; output evicted
//! from that window is appended to the session's output file so a slow reader can recover it.

use crate::tool::ToolOutput;
use kith_protocol::event::{ShellJob, ShellJobStatus, ShellJobView};
use regex::Regex;
use std::collections::VecDeque;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, LazyLock, Mutex, MutexGuard, PoisonError, Weak,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::Notify;

/// Characters of output kept in memory per job.
pub const MAX_JOB_OUTPUT_CHARS: usize = 30_000;
/// Characters of foreground output kept per stream before older text is dropped. The slot's
/// 30k ring already bounds what the model reads; this bound only stops a chatty foreground
/// command from growing process memory without limit while it runs (K-179 follow-up).
pub const MAX_CAPTURE_CHARS: usize = 120_000;
/// How long a stop request waits for the process to exit before forcing it (K-213).
pub const JOB_STOP_GRACE: Duration = Duration::from_millis(2_000);
/// Finished jobs retained per session registry. Running jobs are never pruned.
pub const MAX_RETAINED_FINISHED_JOBS: usize = 64;
/// Bytes of evicted output appended to one session's output file before spilling stops.
pub const MAX_SPILL_BYTES: u64 = 16 * 1024 * 1024;

const REDACTED: &str = "[REDACTED]";
const REDACTED_PRIVATE_KEY: &str = "[REDACTED:PRIVATE_KEY]";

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

/// Mask secrets with the same rules `kith-core::redact` applies to tool results (K-143).
/// Job output and commands reach HTTP routes, snapshots, the spill file, and SSE events, none
/// of which pass through the agent's tool-result redaction, so the registry redacts at the
/// sink boundary. Chunk-boundary splits are handled by the reader (see `shell::monitor`),
/// which carries incomplete UTF-8 across reads; a secret split across two reads can still
/// evade per-chunk regexes, so callers must not treat this as a proof of absence.
pub(crate) fn redact_job_secrets(input: &str) -> String {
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

/// Receives job lifecycle notices so the daemon can broadcast them on the session event stream.
pub trait ShellJobNotifier: Send + Sync {
    /// A job was registered with the session.
    fn started(&self, job: &ShellJob);
    /// A registered job produced output.
    fn output(&self, job_id: &str, chunk: &str);
    /// A registered job finished, failed, or was stopped.
    fn finished(&self, job: &ShellJob);
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Shared handle to one session's background shell jobs. Cloning shares the same registry.
#[derive(Clone)]
pub struct ShellJobs {
    inner: Arc<ShellJobsInner>,
}

/// Weak writer used by monitor tasks: appends output and records completion without keeping a
/// dropped session's registry alive.
#[derive(Clone)]
pub struct JobSink {
    inner: Weak<ShellJobsInner>,
}

struct ShellJobsInner {
    state: Mutex<JobsState>,
    /// Serializes appends to the session output file and tracks how much was written.
    file_lock: Mutex<()>,
    spilled_bytes: Mutex<u64>,
    notifier: Mutex<Option<Arc<dyn ShellJobNotifier>>>,
    output_file: Mutex<Option<PathBuf>>,
}

struct JobsState {
    seq: u64,
    /// Registered jobs in creation order.
    jobs: Vec<Arc<JobSlot>>,
}

impl Default for ShellJobs {
    fn default() -> Self {
        Self {
            inner: Arc::new(ShellJobsInner {
                state: Mutex::new(JobsState { seq: 0, jobs: Vec::new() }),
                file_lock: Mutex::new(()),
                spilled_bytes: Mutex::new(0),
                notifier: Mutex::new(None),
                output_file: Mutex::new(None),
            }),
        }
    }
}

impl ShellJobs {
    pub fn new() -> Self {
        Self::default()
    }

    /// A sink that pushes output and completion into this registry while it is alive.
    pub fn sink(&self) -> JobSink {
        JobSink { inner: Arc::downgrade(&self.inner) }
    }

    /// Attach the notifier that receives output and finished events for registered jobs.
    pub fn set_notifier(&self, notifier: Arc<dyn ShellJobNotifier>) {
        *lock(&self.inner.notifier) = Some(notifier);
    }

    /// Attach `notifier` only when none is set yet (the turn's sink is rebound per turn).
    pub fn set_notifier_if_missing(&self, notifier: Arc<dyn ShellJobNotifier>) {
        let mut slot = lock(&self.inner.notifier);
        if slot.is_none() {
            *slot = Some(notifier);
        }
    }

    /// Whether a lifecycle notifier is already attached.
    pub fn has_notifier(&self) -> bool {
        lock(&self.inner.notifier).is_some()
    }

    /// Set the per-session file that receives output evicted from the in-memory window.
    pub fn set_output_file(&self, path: PathBuf) {
        let existing = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        *lock(&self.inner.spilled_bytes) = existing;
        *lock(&self.inner.output_file) = Some(path.clone());
        for slot in lock(&self.inner.state).jobs.clone() {
            lock(&slot.state).output_file = Some(path.clone());
        }
    }

    /// The session output file, if one was set.
    pub fn output_file(&self) -> Option<PathBuf> {
        lock(&self.inner.output_file).clone()
    }

    /// Register `slot` as a visible job and assign it the next `job-N` handle.
    pub(crate) fn register(&self, slot: &Arc<JobSlot>, backgrounded: bool) -> String {
        let _notify = lock(&slot.notify_lock);
        let mut state = lock(&self.inner.state);
        state.seq += 1;
        let id = format!("job-{}", state.seq);
        let (meta, backlog, already_finished) = {
            let mut s = lock(&slot.state);
            s.id = Some(id.clone());
            s.backgrounded = backgrounded;
            s.output_file = lock(&self.inner.output_file).clone();
            let backlog: String = s.ring.iter().collect();
            let already_finished = s.status != ShellJobStatus::Running;
            (s.meta(), backlog, already_finished)
        };
        state.jobs.push(Arc::clone(slot));
        prune_finished(&mut state.jobs);
        drop(state);
        if let Some(notifier) = lock(&self.inner.notifier).clone() {
            notifier.started(&meta);
            if !backlog.is_empty() {
                notifier.output(&id, &backlog);
            }
            if already_finished {
                // A fast command exited before it could be registered.
                notifier.finished(&meta);
            }
        }
        id
    }

    /// All registered jobs in creation order, with the output currently kept in memory.
    pub fn list(&self) -> Vec<ShellJobView> {
        let jobs = lock(&self.inner.state).jobs.clone();
        jobs.iter().map(|slot| slot.view()).collect()
    }

    /// The slot of a registered job, for reading or stopping it.
    pub fn slot_of(&self, job_id: &str) -> Option<Arc<JobSlot>> {
        lock(&self.inner.state).jobs.iter().find(|slot| slot.id().as_deref() == Some(job_id)).cloned()
    }

    pub fn get(&self, job_id: &str) -> Option<ShellJobView> {
        self.slot_of(job_id).map(|slot| slot.view())
    }

    /// Stop a registered job: ask it to exit, then force the kill after the grace period.
    /// Returns the job's final state, or `None` when the handle is unknown.
    pub async fn stop(&self, job_id: &str) -> Option<ShellJob> {
        let slot = self.slot_of(job_id)?;
        self.stop_slot(&slot, JOB_STOP_GRACE).await;
        Some(slot.meta())
    }

    /// Stop `slot` with the given grace period. Stopping a finished job is a no-op.
    pub async fn stop_slot(&self, slot: &Arc<JobSlot>, grace: Duration) {
        let Some(pid) = slot.mark_stopped() else {
            return;
        };
        if stop_process::ask_exit(pid) {
            if !wait_on(slot, grace).await {
                stop_process::force_kill(pid).await;
                wait_on(slot, Duration::from_secs(2)).await;
            }
        } else {
            stop_process::force_kill(pid).await;
            wait_on(slot, Duration::from_secs(2)).await;
        }
        // One last signal only while the job is still running: after it finished, its pid (and
        // process group) may already belong to an unrelated process (PID reuse).
        if !slot.is_finished() {
            stop_process::force_kill(pid).await;
        }
    }

    /// Read output appended since the previous read and advance the shared read cursor.
    pub fn read_new(&self, slot: &Arc<JobSlot>) -> ToolOutput {
        let (meta, text, gap, spill) = {
            let mut s = lock(&slot.state);
            let ring_len = s.ring.len() as u64;
            let ring_start = s.produced.saturating_sub(ring_len);
            let mut gap = 0u64;
            let mut text = String::new();
            if s.cursor < ring_start {
                // The reader fell behind the in-memory window.
                gap = ring_start - s.cursor;
                text.extend(s.ring.iter());
                s.cursor = s.produced;
            } else if s.cursor < s.produced {
                let offset = (s.cursor - ring_start) as usize;
                let take = (s.produced - s.cursor) as usize;
                text.extend(s.ring.iter().skip(offset).take(take));
                s.cursor = s.produced;
            }
            (s.meta(), text, gap, s.output_file.clone())
        };
        let mut out = job_header(&meta);
        if gap > 0 {
            match spill {
                Some(path) => out.push_str(&format!(
                    "\n[{gap} earlier characters are no longer in memory; full output is in {}]",
                    path.display()
                )),
                None => out.push_str(&format!("\n[{gap} earlier characters are no longer available]")),
            }
        }
        if text.is_empty() {
            out.push_str("\n(no new output)");
        } else {
            out.push('\n');
            out.push_str(&text);
        }
        if meta.status == ShellJobStatus::Running {
            out.push_str("\n(finish with action \"status\" to check again, or \"stop\" to end it)");
        }
        ToolOutput::ok(out)
    }

    fn emit_finished(&self, slot: &Arc<JobSlot>) {
        if slot.id().is_some()
            && let Some(notifier) = lock(&self.inner.notifier).clone()
        {
            notifier.finished(&slot.meta());
        }
    }
}

impl JobSink {
    /// Append a chunk read from one pipe of `slot`; notifies when the job is registered.
    /// The chunk is redacted first so the ring, the foreground capture, the spill file, and
    /// SSE notifications all carry the same masked text.
    pub fn push(&self, slot: &Arc<JobSlot>, chunk: &str, stderr: bool) {
        if chunk.is_empty() {
            return;
        }
        let chunk_owned = redact_job_secrets(chunk);
        let chunk = chunk_owned.as_str();
        let mut text = chunk.to_owned();
        let (overflow, path) = {
            let _notify = lock(&slot.notify_lock);
            let (job_id, overflow, path) = {
                let mut s = lock(&slot.state);
                if stderr {
                    if let Some(captured) = &mut s.captured {
                        captured.push_stderr(chunk);
                    }
                    if !s.stderr_marker {
                        s.stderr_marker = true;
                        text.insert_str(0, "\n[stderr]\n");
                    }
                } else if let Some(captured) = &mut s.captured {
                    captured.push_stdout(chunk);
                }
                s.produced = s.produced.saturating_add(text.chars().count() as u64);
                s.ring.extend(text.chars());
                let mut overflow = String::new();
                while s.ring.len() > MAX_JOB_OUTPUT_CHARS {
                    overflow.push(s.ring.pop_front().unwrap_or_default());
                }
                (s.id.clone(), overflow, s.output_file.clone())
            };
            if let Some(id) = job_id
                && let Some(inner) = self.inner.upgrade()
                && let Some(notifier) = lock(&inner.notifier).clone()
            {
                notifier.output(&id, &text);
            }
            (overflow, path)
        };
        if !overflow.is_empty()
            && let Some(path) = path
            && let Some(inner) = self.inner.upgrade()
        {
            spill(&inner.file_lock, &inner.spilled_bytes, &path, &overflow);
        }
    }

    /// Record the process exit status and notify once for a registered job.
    pub fn finish(&self, slot: &Arc<JobSlot>, exit_code: Option<i32>) {
        let _notify = lock(&slot.notify_lock);
        if !slot.finish_state(exit_code) {
            return;
        }
        slot.finished.notify_waiters();
        if let Some(inner) = self.inner.upgrade() {
            let jobs = ShellJobs { inner };
            jobs.emit_finished(slot);
            prune_finished(&mut lock(&jobs.inner.state).jobs);
        }
    }
}

fn spill(file_lock: &Mutex<()>, spilled_bytes: &Mutex<u64>, path: &Path, text: &str) {
    let _guard = lock(file_lock);
    let mut total = lock(spilled_bytes);
    let existing = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    if existing > *total {
        *total = existing;
    }
    if *total >= MAX_SPILL_BYTES {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = create_private_dir(parent);
    }
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    if let Ok(mut file) = options.open(path) {
        let remaining = MAX_SPILL_BYTES - *total;
        let bytes = text.as_bytes();
        let take = bytes.len().min(remaining as usize);
        if take > 0 && file.write_all(&bytes[..take]).is_ok() {
            *total = total.saturating_add(take as u64);
        }
    }
}

/// Create `path` (and parents) with owner-only permissions on Unix, mirroring
/// `kith-store`'s private session directories. The spill file holds redacted output but can
/// still contain local file contents, so it must not be world-readable.
fn create_private_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Drop the oldest finished jobs beyond [`MAX_RETAINED_FINISHED_JOBS`]. Running jobs are
/// never pruned; finished slots keep working for any live reader that already holds them.
fn prune_finished(jobs: &mut Vec<Arc<JobSlot>>) {
    let finished = jobs.iter().filter(|slot| slot.is_finished()).count();
    let mut excess = finished.saturating_sub(MAX_RETAINED_FINISHED_JOBS);
    if excess == 0 {
        return;
    }
    jobs.retain(|slot| {
        if excess > 0 && slot.is_finished() {
            excess -= 1;
            false
        } else {
            true
        }
    });
}

impl Drop for ShellJobsInner {
    fn drop(&mut self) {
        let jobs = self.state.lock().unwrap_or_else(PoisonError::into_inner).jobs.clone();
        for slot in jobs {
            if !slot.is_finished()
                && let Some(pid) = slot.pid()
            {
                stop_process::force_kill_blocking(pid);
            }
        }
    }
}

pub(crate) fn job_header(job: &ShellJob) -> String {
    match job.status {
        ShellJobStatus::Running => format!("[job {}: running]", job.id),
        ShellJobStatus::Stopped => format!("[job {}: stopped by user]", job.id),
        ShellJobStatus::Completed => {
            format!("[job {}: completed, exit {}]", job.id, job.exit_code.unwrap_or(0))
        }
        ShellJobStatus::Failed => match job.exit_code {
            Some(code) => format!("[job {}: failed, exit {code}]", job.id),
            None => format!("[job {}: failed, killed]", job.id),
        },
    }
}

/// Wait until `slot` finishes or `timeout` elapses. Returns whether it finished.
pub(crate) async fn wait_on(slot: &Arc<JobSlot>, timeout: Duration) -> bool {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if slot.is_finished() {
            return true;
        }
        let notified = slot.finished.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if slot.is_finished() {
            return true;
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return slot.is_finished();
        }
        if tokio::time::timeout(remaining, notified).await.is_err() {
            return slot.is_finished();
        }
    }
}

/// Pipe output held for a foreground call until it returns or is promoted. Bounded per
/// stream: once a stream passes [`MAX_CAPTURE_CHARS`] the oldest text is dropped and the
/// truncation is remembered so the final reply can say so honestly instead of ballooning.
#[derive(Default)]
struct Captured {
    stdout: String,
    stderr: String,
    stdout_total: u64,
    stderr_total: u64,
}

impl Captured {
    fn push_stdout(&mut self, chunk: &str) {
        self.stdout_total = self.stdout_total.saturating_add(chunk.chars().count() as u64);
        push_bounded(&mut self.stdout, chunk);
    }

    fn push_stderr(&mut self, chunk: &str) {
        self.stderr_total = self.stderr_total.saturating_add(chunk.chars().count() as u64);
        push_bounded(&mut self.stderr, chunk);
    }

    fn stdout_truncated(&self) -> bool {
        self.stdout.chars().count() as u64 != self.stdout_total
    }

    fn stderr_truncated(&self) -> bool {
        self.stderr.chars().count() as u64 != self.stderr_total
    }
}

fn push_bounded(out: &mut String, chunk: &str) {
    out.push_str(chunk);
    let count = out.chars().count();
    if count > MAX_CAPTURE_CHARS {
        let drop_chars = count - MAX_CAPTURE_CHARS;
        let byte_idx = out.char_indices().nth(drop_chars).map(|(idx, _)| idx).unwrap_or(out.len());
        out.replace_range(..byte_idx, "");
    }
}

struct SlotState {
    id: Option<String>,
    command: String,
    status: ShellJobStatus,
    exit_code: Option<i32>,
    started_at: i64,
    finished_at: Option<i64>,
    backgrounded: bool,
    stopped: bool,
    pid: Option<u32>,
    /// Most recent output (at most [`MAX_JOB_OUTPUT_CHARS`] characters), streams merged
    /// with a one-time `[stderr]` marker.
    ring: VecDeque<char>,
    /// Total characters ever produced into the ring (including evicted ones).
    produced: u64,
    /// Characters already returned to the model by `shell_job` reads.
    cursor: u64,
    /// Whether a stderr marker has been written into the ring yet.
    stderr_marker: bool,
    /// Session output file that receives evicted output (set once registered).
    output_file: Option<PathBuf>,
    /// Complete stdout/stderr of a foreground call until it returns or is promoted.
    captured: Option<Captured>,
}

impl SlotState {
    fn meta(&self) -> ShellJob {
        ShellJob {
            id: self.id.clone().unwrap_or_default(),
            command: self.command.clone(),
            status: self.status,
            exit_code: self.exit_code,
            started_at: self.started_at,
            finished_at: self.finished_at,
            backgrounded: self.backgrounded,
        }
    }
}

/// One shell process with its output buffer and lifecycle state.
pub struct JobSlot {
    state: Mutex<SlotState>,
    /// Serializes `register`/`push`/`finish` notifications for this slot so pre-registration
    /// output is emitted once after `started` and before any subsequent live output or `finished`.
    notify_lock: Mutex<()>,
    finished: Notify,
    /// Set once the stop path has signalled the process.
    stopping: AtomicBool,
}

impl JobSlot {
    /// Create a slot. `capture_full` keeps bounded stdout and stderr for a foreground call
    /// until it returns or is promoted to the background. The command line is redacted here
    /// because it is echoed in every view, snapshot, and `ShellJobStarted` event.
    pub(crate) fn new(command: String, capture_full: bool) -> Self {
        Self {
            state: Mutex::new(SlotState {
                id: None,
                command: redact_job_secrets(&command),
                status: ShellJobStatus::Running,
                exit_code: None,
                started_at: now_ms(),
                finished_at: None,
                backgrounded: false,
                stopped: false,
                pid: None,
                ring: VecDeque::new(),
                produced: 0,
                cursor: 0,
                stderr_marker: false,
                output_file: None,
                captured: capture_full.then(Captured::default),
            }),
            notify_lock: Mutex::new(()),
            finished: Notify::new(),
            stopping: AtomicBool::new(false),
        }
    }

    pub(crate) fn set_pid(&self, pid: Option<u32>) {
        lock(&self.state).pid = pid;
    }

    pub fn pid(&self) -> Option<u32> {
        lock(&self.state).pid
    }

    /// The handle assigned once registered.
    pub fn id(&self) -> Option<String> {
        lock(&self.state).id.clone()
    }

    pub fn is_finished(&self) -> bool {
        lock(&self.state).status != ShellJobStatus::Running
    }

    pub fn status(&self) -> ShellJobStatus {
        lock(&self.state).status
    }

    pub fn meta(&self) -> ShellJob {
        lock(&self.state).meta()
    }

    pub fn view(&self) -> ShellJobView {
        let s = lock(&self.state);
        ShellJobView { job: s.meta(), output: s.ring.iter().collect() }
    }

    /// Whether the owner asked this job to stop.
    pub fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::Acquire)
    }

    /// Mark the job as owner-stopped and return its process id to signal.
    fn mark_stopped(&self) -> Option<u32> {
        let mut s = lock(&self.state);
        if s.status != ShellJobStatus::Running {
            return None;
        }
        s.stopped = true;
        self.stopping.store(true, Ordering::Release);
        s.pid
    }

    /// Take the captured stdout and stderr of a foreground call, with truncation flags so
    /// the caller can report dropped text instead of pretending the capture was complete.
    pub(crate) fn take_captured(&self) -> (String, String, bool, bool) {
        let mut s = lock(&self.state);
        let captured = s.captured.take().unwrap_or_default();
        let out_truncated = captured.stdout_truncated();
        let err_truncated = captured.stderr_truncated();
        (captured.stdout, captured.stderr, out_truncated, err_truncated)
    }

    /// The foreground call's merged output so far, for the promotion reply: captured
    /// stdout/stderr when still capturing, otherwise the merged in-memory window.
    pub(crate) fn seen_output(&self) -> String {
        let s = lock(&self.state);
        match &s.captured {
            Some(c) => {
                let mut text = c.stdout.clone();
                if !c.stderr.is_empty() {
                    text.push_str("\n[stderr]\n");
                    text.push_str(&c.stderr);
                }
                text
            }
            None => s.ring.iter().collect(),
        }
    }

    /// Move a foreground slot into the background: keep the buffered window as the job's unread
    /// history and stop keeping a full in-memory copy.
    pub(crate) fn promote(&self) {
        let mut s = lock(&self.state);
        s.captured = None;
        let window_len = s.ring.len() as u64;
        s.cursor = s.produced.saturating_sub(window_len);
    }

    /// Record the exit status. Returns `false` when the slot had already finished.
    fn finish_state(&self, exit_code: Option<i32>) -> bool {
        let mut s = lock(&self.state);
        if s.status != ShellJobStatus::Running {
            return false;
        }
        s.exit_code = exit_code;
        s.finished_at = Some(now_ms());
        s.status = if s.stopped {
            ShellJobStatus::Stopped
        } else if exit_code == Some(0) {
            ShellJobStatus::Completed
        } else {
            ShellJobStatus::Failed
        };
        true
    }
}

/// Kill the process group or tree rooted at `pid` immediately (blocking; for drop paths).
pub(crate) fn force_stop_group(pid: u32) {
    stop_process::force_kill_blocking(pid);
}

/// Process signalling used to stop a job together with the children it started.
mod stop_process {
    /// Ask the job's process group to exit gracefully. Returns `false` where no graceful stop
    /// exists (Windows), so the caller kills immediately.
    #[cfg(unix)]
    pub fn ask_exit(pid: u32) -> bool {
        use nix::sys::signal::{Signal, killpg};
        use nix::unistd::Pid;
        killpg(Pid::from_raw(pid as i32), Signal::SIGTERM).is_ok()
    }

    #[cfg(unix)]
    pub async fn force_kill(pid: u32) {
        use nix::sys::signal::{Signal, killpg};
        use nix::unistd::Pid;
        let _ = killpg(Pid::from_raw(pid as i32), Signal::SIGKILL);
    }

    #[cfg(unix)]
    pub fn force_kill_blocking(pid: u32) {
        use nix::sys::signal::{Signal, killpg};
        use nix::unistd::Pid;
        let _ = killpg(Pid::from_raw(pid as i32), Signal::SIGKILL);
    }

    #[cfg(not(unix))]
    pub fn ask_exit(_pid: u32) -> bool {
        false
    }

    #[cfg(not(unix))]
    pub async fn force_kill(pid: u32) {
        // `taskkill /T` ends the child processes the shell started as well. Async so the
        // runtime thread is not blocked waiting on process exit.
        let mut command = tokio::process::Command::new("taskkill");
        command
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        if let Ok(mut child) = command.spawn() {
            let _ = child.wait().await;
        }
    }

    #[cfg(not(unix))]
    pub fn force_kill_blocking(pid: u32) {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_keeps_the_latest_window_and_spills_the_overflow() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("session.log");
        let jobs = ShellJobs::new();
        jobs.set_output_file(file.clone());
        let slot = Arc::new(JobSlot::new("cmd".into(), false));
        jobs.register(&slot, false);
        let sink = jobs.sink();
        sink.push(&slot, &"a".repeat(MAX_JOB_OUTPUT_CHARS + 4), false);
        sink.push(&slot, "tail", false);
        let view = jobs.get("job-1").unwrap();
        assert_eq!(view.output.chars().count(), MAX_JOB_OUTPUT_CHARS);
        assert!(view.output.ends_with("tail"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "aaaaaaaa");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "spill file must be owner-only");
        }
    }

    #[test]
    fn read_returns_only_new_output_since_the_last_read() {
        let jobs = ShellJobs::new();
        let slot = Arc::new(JobSlot::new("cmd".into(), false));
        jobs.register(&slot, true);
        let sink = jobs.sink();
        sink.push(&slot, "one\n", false);
        let first = jobs.read_new(&slot);
        assert!(first.content.contains("[job job-1: running]"));
        assert!(first.content.contains("one"));
        assert!(first.content.contains("check again"));
        sink.push(&slot, "two\n", false);
        let second = jobs.read_new(&slot);
        assert!(second.content.contains("two") && !second.content.contains("one"));
        assert!(jobs.read_new(&slot).content.contains("(no new output)"));
    }

    #[test]
    fn read_reports_dropped_history_with_the_output_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("session.log");
        let jobs = ShellJobs::new();
        jobs.set_output_file(file.clone());
        let slot = Arc::new(JobSlot::new("cmd".into(), false));
        jobs.register(&slot, true);
        let sink = jobs.sink();
        sink.push(&slot, &"x".repeat(MAX_JOB_OUTPUT_CHARS + 100), false);
        let read = jobs.read_new(&slot);
        assert!(read.content.contains("100 earlier characters are no longer in memory"));
        assert!(read.content.contains(&file.display().to_string()));
    }

    #[test]
    fn finished_status_is_completed_failed_or_stopped() {
        let jobs = ShellJobs::new();
        let sink = jobs.sink();
        let ok = Arc::new(JobSlot::new("ok".into(), false));
        jobs.register(&ok, true);
        sink.finish(&ok, Some(0));
        assert_eq!(jobs.get("job-1").unwrap().job.status, ShellJobStatus::Completed);
        let bad = Arc::new(JobSlot::new("bad".into(), false));
        jobs.register(&bad, true);
        sink.finish(&bad, Some(3));
        assert_eq!(jobs.get("job-2").unwrap().job.status, ShellJobStatus::Failed);
        let stopped = Arc::new(JobSlot::new("stop".into(), false));
        jobs.register(&stopped, true);
        let _ = stopped.mark_stopped();
        sink.finish(&stopped, None);
        assert_eq!(jobs.get("job-3").unwrap().job.status, ShellJobStatus::Stopped);
        assert!(jobs.read_new(&stopped).content.contains("stopped by user"));
    }

    #[test]
    fn push_redacts_secrets_before_ring_capture_and_spill() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("session.log");
        let jobs = ShellJobs::new();
        jobs.set_output_file(file.clone());
        let slot = Arc::new(JobSlot::new("echo sk-12345678901234567890".into(), true));
        assert!(slot.meta().command.contains("[REDACTED]"), "command not redacted: {}", slot.meta().command);
        jobs.register(&slot, false);
        let sink = jobs.sink();
        sink.push(&slot, "leak sk-12345678901234567890 end", false);
        let view = jobs.get("job-1").unwrap();
        assert!(!view.output.contains("sk-12345678901234567890"), "ring leaked: {}", view.output);
        assert!(view.output.contains(REDACTED));
        let (stdout, _, _, _) = slot.take_captured();
        assert!(!stdout.contains("sk-12345678901234567890"), "capture leaked: {stdout}");
    }

    #[test]
    fn foreground_capture_is_bounded_and_reports_truncation() {
        let jobs = ShellJobs::new();
        let slot = Arc::new(JobSlot::new("cmd".into(), true));
        let sink = jobs.sink();
        sink.push(&slot, &"a".repeat(MAX_CAPTURE_CHARS + 100), false);
        let (stdout, _, out_truncated, _) = slot.take_captured();
        assert!(out_truncated, "capture should report truncation");
        assert_eq!(stdout.chars().count(), MAX_CAPTURE_CHARS);
    }

    #[test]
    fn register_prunes_oldest_finished_jobs_but_keeps_running_ones() {
        let jobs = ShellJobs::new();
        let sink = jobs.sink();
        let running = Arc::new(JobSlot::new("running".into(), false));
        jobs.register(&running, true);
        for _ in 0..(MAX_RETAINED_FINISHED_JOBS + 5) {
            let slot = Arc::new(JobSlot::new("done".into(), false));
            jobs.register(&slot, true);
            sink.finish(&slot, Some(0));
        }
        let views = jobs.list();
        let finished = views.iter().filter(|v| v.job.status != ShellJobStatus::Running).count();
        assert_eq!(finished, MAX_RETAINED_FINISHED_JOBS, "views: {}", views.len());
        assert!(views.iter().any(|v| v.job.command == "running"));
        assert!(jobs.slot_of("job-1").is_some(), "running job must survive pruning");
    }

    #[test]
    fn foreground_capture_keeps_streams_apart_until_promoted() {
        let jobs = ShellJobs::new();
        let slot = Arc::new(JobSlot::new("cmd".into(), true));
        let sink = jobs.sink();
        sink.push(&slot, "out", false);
        sink.push(&slot, "err", true);
        assert_eq!(slot.seen_output(), "out\n[stderr]\nerr");
        slot.promote();
        let (stdout, stderr, _, _) = slot.take_captured();
        assert!(stdout.is_empty() && stderr.is_empty());
        let read = jobs.read_new(&slot);
        assert!(read.content.contains("out") && read.content.contains("err"));
    }

    #[test]
    fn register_flushes_pre_registration_output_once_in_order() {
        #[derive(Default)]
        struct RecordingNotifier {
            events: Mutex<Vec<String>>,
        }
        impl ShellJobNotifier for RecordingNotifier {
            fn started(&self, job: &ShellJob) {
                lock(&self.events).push(format!("started:{}", job.id));
            }
            fn output(&self, job_id: &str, chunk: &str) {
                lock(&self.events).push(format!("output:{job_id}:{chunk}"));
            }
            fn finished(&self, job: &ShellJob) {
                lock(&self.events).push(format!("finished:{}", job.id));
            }
        }

        let notifier = Arc::new(RecordingNotifier::default());
        let jobs = ShellJobs::new();
        jobs.set_notifier(notifier.clone());
        let sink = jobs.sink();

        let slot = Arc::new(JobSlot::new("fast-cmd".into(), true));
        sink.push(&slot, "early-1 ", false);
        sink.push(&slot, "early-2", false);
        let id = jobs.register(&slot, true);
        sink.push(&slot, " late", false);
        sink.finish(&slot, Some(0));

        let events = lock(&notifier.events).clone();
        assert_eq!(
            events,
            vec![
                format!("started:{id}"),
                format!("output:{id}:early-1 early-2"),
                format!("output:{id}: late"),
                format!("finished:{id}"),
            ]
        );
    }

    #[test]
    fn spill_cap_accounts_for_existing_file_size_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shell.log");
        let existing_len = MAX_SPILL_BYTES - 10;
        std::fs::write(&path, vec![b'x'; existing_len as usize]).unwrap();

        let jobs = ShellJobs::new();
        jobs.set_output_file(path.clone());
        let slot = Arc::new(JobSlot::new("noisy".into(), false));
        jobs.register(&slot, true);
        let sink = jobs.sink();
        sink.push(&slot, &"y".repeat(MAX_JOB_OUTPUT_CHARS + 100), false);

        let final_len = std::fs::metadata(&path).unwrap().len();
        assert_eq!(final_len, MAX_SPILL_BYTES);
    }
}
