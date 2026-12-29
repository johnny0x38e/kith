//! Background connection to the selected `kithd`.
//!
//! GPUI's executor is not asked to run `reqwest`. A dedicated tokio thread owns the HTTP client and
//! talks to the view through `futures` channels, which any waker can poll. The browser build must
//! not enable this path: `kith-client/native` pulls reqwest.

use super::connection::Server;
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender};
use kith_client::{ClientError, CompactResult, HttpSseTransport, SessionResume, SessionSnapshot, SessionSummary};
use kith_protocol::auth::{DeviceTokenSummary, IssuedDeviceToken};
use kith_protocol::command::{BusyMode, QueueAction, QueuedMessage};
use kith_protocol::config::{Config, SaveWebSearchRequest, WebSearchSettings};
use kith_protocol::event::EventEnvelope;
use kith_protocol::extensions::SessionExtensions;
use kith_protocol::files::{Browse, Contents};
use kith_protocol::ids::ToolCallId;
use kith_protocol::ids::{EntryId, PermissionRequestId, ProjectId, QuestionId, RuleId, SessionId};
use kith_protocol::memory::MemoryRecord;
use kith_protocol::model::Project;
use kith_protocol::permission::PermissionReply;
use kith_protocol::permission::PermissionRule;
use kith_protocol::provider::{ProviderSettings, ProviderTestResult, SaveProviderRequest};
use std::path::PathBuf;
use std::time::Duration;

/// How often the session list is refreshed for sidebar status badges.
const STATUS_POLL: Duration = Duration::from_secs(3);

#[derive(Debug, Clone)]
pub(super) enum UiCmd {
    Browse(Browse, Option<ToolCallId>),
    DocumentImage(super::document_images::Request),
    /// Recursive workspace file-name search; `seq` discards stale replies.
    SearchFiles {
        session: SessionId,
        query: String,
        show_hidden: bool,
        include_ignored: bool,
        seq: u64,
    },
    /// Fetch skills, agents, and commands visible to a draft page (optional project).
    ListProjectExtensions(Option<ProjectId>),
    /// Search workspace files/directories for `@` composer completion; `seq` discards stale replies.
    SearchMentionFiles {
        session: Option<SessionId>,
        project: Option<ProjectId>,
        query: String,
        seq: u64,
    },
    Send(SessionId, String, Vec<kith_protocol::message::ImageAttachment>, BusyMode),
    Queue(SessionId, i64, QueueAction),
    Interrupt {
        id: SessionId,
    },
    GitStatus(SessionId),
    TurnFiles(SessionId),
    SessionContext(SessionId),
    /// Fetch the daemon's recent log lines for the developer-mode log viewer.
    RecentLogs(usize),
    TurnFileContent {
        id: SessionId,
        turn: u32,
        path: String,
    },
    ProjectGitStatus(ProjectId),
    ListAllArtifacts,
    ListSessionArtifacts(SessionId),
    /// Background shell jobs and their recent output (K-179).
    ListShellJobs(SessionId),
    /// Stop one background shell job (K-213).
    StopShellJob {
        session: SessionId,
        job: String,
    },
    /// Running subagent tasks of a session (K-213).
    ListSubagents(SessionId),
    /// Stop one running subagent task (K-213).
    StopSubagent {
        session: SessionId,
        child: SessionId,
    },
    /// Process and result of one subagent child session (K-213).
    SubagentDetail {
        session: SessionId,
        child: SessionId,
    },
    FetchArtifactContent {
        id: kith_protocol::ids::ArtifactId,
        name: String,
        download: bool,
    },
    /// Download a remote session file (bounded) and open it locally.
    DownloadFile {
        session: SessionId,
        path: String,
    },
    /// Upload a picked local file into the session workspace and return its relative path.
    UploadFile {
        session: SessionId,
        name: String,
        bytes: Vec<u8>,
    },
    GitDiff {
        id: SessionId,
        path: String,
        staged: bool,
    },
    SetMode {
        id: SessionId,
        mode: kith_protocol::permission::PermissionMode,
    },
    SetProjectSandbox {
        project: kith_protocol::ids::ProjectId,
        enabled: Option<bool>,
    },
    SetProjectMemory {
        project: kith_protocol::ids::ProjectId,
        enabled: bool,
    },
    SetProjectUseGlobal {
        project: kith_protocol::ids::ProjectId,
        setting: kith_protocol::config::ProjectSandboxSetting,
    },
    ListMemories {
        scope: kith_protocol::memory::MemoryScope,
        project: Option<kith_protocol::ids::ProjectId>,
    },
    RefreshVersion,
    CheckForUpdates {
        channel: kith_client::update::UpdateChannel,
        etag: Option<String>,
        manual: bool,
    },
    InstallUpdate {
        info: Box<kith_client::update::UpdateInfo>,
    },
    RefreshWebSearch,
    SaveWebSearch(SaveWebSearchRequest),
    RefreshPlugins {
        project: Option<kith_protocol::ids::ProjectId>,
    },
    RefreshSkills {
        project: Option<kith_protocol::ids::ProjectId>,
    },
    RefreshMcp,
    SaveMcp {
        request: kith_protocol::mcp::SaveMcpConfig,
    },
    SetSkillGlobal {
        name: String,
        enabled: Option<bool>,
    },
    SetProjectSkill {
        project: kith_protocol::ids::ProjectId,
        name: String,
        enabled: Option<bool>,
    },
    SetPluginGlobal {
        id: String,
        enabled: Option<bool>,
        project: Option<kith_protocol::ids::ProjectId>,
    },
    SetProjectPlugin {
        project: kith_protocol::ids::ProjectId,
        id: String,
        enabled: Option<bool>,
    },
    StartSession {
        epoch: u64,
        project: Option<Project>,
        permission_mode: kith_protocol::permission::PermissionMode,
        model: Option<String>,
        text: String,
        images: Vec<kith_protocol::message::ImageAttachment>,
    },
    Open {
        id: SessionId,
        epoch: u64,
        after: Option<SessionResume>,
    },
    LoadHistory {
        session: SessionId,
        cursor: kith_protocol::history::HistoryCursor,
        from: Option<usize>,
    },
    Resolve {
        session: SessionId,
        id: PermissionRequestId,
        reply: PermissionReply,
    },
    AnswerQuestion {
        session: SessionId,
        id: QuestionId,
        answer: String,
    },
    ResolveMemoryProposal {
        session: SessionId,
        id: String,
        accepted: bool,
    },
    CancelQuestion {
        session: SessionId,
        id: QuestionId,
    },
    SaveConfig {
        previous: Box<Config>,
        config: Box<Config>,
        dismiss: bool,
    },
    SaveRules(Option<RuleId>, Vec<kith_protocol::permission::RuleInput>),
    DeleteRule(RuleId),
    RefreshRules,
    RefreshDevices,
    RefreshAuthMethods,
    SetOwnerPassword(String),
    ClearOwnerPassword,
    RefreshRemote,
    OpenWeb,
    ShareWeb(String, u64),
    UpdateRemote(kith_protocol::remote::UpdateRemoteAccessRequest),
    CreateDevice {
        label: String,
    },
    RevokeDevice(String),
    ChatGpt(bool),
    SaveProvider(SaveProviderRequest),
    DeleteProvider(String),
    RefreshProviderModels(String),
    TestProvider(SaveProviderRequest),
    SelectModel {
        id: SessionId,
        provider: String,
        model: String,
    },
    RenameSession {
        id: SessionId,
        title: String,
    },
    RegenerateSessionTitle(SessionId),
    ArchiveSession {
        id: SessionId,
        archived: bool,
    },
    PinSession {
        id: SessionId,
        pinned: bool,
    },
    ListArchivedSessions,
    DeleteSession(SessionId),
    /// Register a directory on the kithd machine as a project (K-170).
    AddProject(String),
    PinProject {
        id: ProjectId,
        pinned: bool,
    },
    DeleteProject(ProjectId),
    BrowseWorkspace(u64),
    CompactSession(SessionId),
    ForkSession {
        id: SessionId,
        from_entry: Option<EntryId>,
        before: bool,
        prompt: Option<String>,
    },
    EditMessage {
        id: SessionId,
        entry_id: EntryId,
        text: String,
        restore_checkpoint: Option<kith_protocol::ids::CheckpointId>,
        reply: Option<UnboundedSender<Result<(), String>>>,
    },
    ListCheckpoints(SessionId),
    SessionDetails {
        id: SessionId,
        request: super::session_actions::DetailRequest,
        reply: UnboundedSender<Result<super::session_actions::SessionDetails, String>>,
    },
    DeleteMemory {
        id: String,
        scope: kith_protocol::memory::MemoryScope,
        project: Option<ProjectId>,
    },
    UpdateMemory {
        id: String,
        content: String,
        scope: kith_protocol::memory::MemoryScope,
        project: Option<ProjectId>,
    },
}

#[derive(Debug)]
pub(super) enum UiUpdate {
    Browsed(Browse, Option<ToolCallId>, Result<Contents, String>),
    FileSearchResults {
        seq: u64,
        result: Result<super::app::FileSearchOutcome, String>,
    },
    ApprovalResult {
        id: PermissionRequestId,
        result: Result<(), String>,
    },
    QuestionResult {
        id: QuestionId,
        result: Result<(), String>,
    },
    RefreshGit,
    GitStatus(SessionId, Option<kith_protocol::files::GitStatus>),
    TurnFiles(SessionId, Result<Vec<kith_protocol::files::TurnFileResult>, String>),
    SessionContext(SessionId, kith_protocol::context::SessionContext),
    RecentLogs(Result<kith_client::RecentLogs, String>),
    TurnFileContent {
        session: SessionId,
        turn: u32,
        path: String,
        content: Option<kith_protocol::files::TurnFileContent>,
    },
    ProjectGitStatus(ProjectId, Option<kith_protocol::files::GitStatus>),
    AllArtifacts(Vec<kith_protocol::artifact::Artifact>),
    SessionArtifacts(SessionId, Vec<kith_protocol::artifact::Artifact>),
    ShellJobs(SessionId, Vec<kith_protocol::event::ShellJobView>),
    ShellJobStopped {
        session: SessionId,
        result: Result<kith_protocol::event::ShellJob, String>,
    },
    Subagents(SessionId, Vec<kith_protocol::event::SubagentTask>),
    SubagentStopped {
        session: SessionId,
        result: Result<kith_protocol::event::SubagentStopResult, String>,
    },
    Subagent(Box<kith_protocol::event::SubagentDetail>),
    Checkpoints(SessionId, Vec<kith_protocol::checkpoint::CheckpointSummary>),
    ArtifactContent {
        id: kith_protocol::ids::ArtifactId,
        result: Result<kith_protocol::artifact::ArtifactContent, String>,
        download: bool,
    },
    /// Bytes of a remote file fetched for local opening.
    FileDownloaded {
        path: String,
        result: Result<(String, Vec<u8>), String>,
    },
    /// Uploaded file's path relative to the session working directory.
    FileUploaded {
        name: String,
        result: Result<String, String>,
    },
    GitDiff {
        session: SessionId,
        path: String,
        staged: bool,
        diff: Option<kith_protocol::files::GitDiff>,
    },
    Mode(kith_client::SetModeResult),
    Created(SessionId),
    ComposerPrefill(String),
    StartFailed {
        text: String,
        images: Vec<kith_protocol::message::ImageAttachment>,
        error: String,
    },
    Project(Project),
    ProjectAdded(Project),
    Plugins(Vec<kith_client::PluginSummary>),
    Skills(Vec<kith_client::SkillToggleState>),
    McpConfig(Result<kith_protocol::mcp::McpConfig, String>),
    McpSaved(Result<kith_protocol::mcp::McpConfig, String>),
    Link(String),
    Error(String),
    Sessions(Vec<SessionSummary>),
    Projects(Vec<Project>),
    Config(Config),
    WebSearchSettings(WebSearchSettings),
    WebSearchSaved {
        result: Result<WebSearchSettings, String>,
        cleared: bool,
    },
    ProxySaveFailed {
        value: String,
        message: String,
    },
    ConfigSaved {
        result: Result<Config, String>,
        dismiss: bool,
    },
    ScopedMemories(Vec<MemoryRecord>),
    Version(Result<String, String>),
    Update(Box<super::updater_ui::UpdateUiEvent>),
    /// Version and OS reported by one service's `GET /v1/version`.
    HostInfo {
        version: String,
        os_id: String,
        os: String,
    },
    Rules(Vec<PermissionRule>),
    RuleSaved(Result<(), String>),
    Devices(Vec<DeviceTokenSummary>),
    DevicesForbidden,
    AuthMethods(bool),
    PasswordAction(Result<bool, String>),
    RemoteAccess(Result<kith_protocol::remote::RemoteAccessStatus, String>),
    LoginLink(u64, Result<kith_protocol::auth::IssuedLoginCode, String>),
    DeviceIssued(Result<IssuedDeviceToken, String>),
    ProviderSettings(ProviderSettings),
    ProviderModelsRefreshed(Result<ProviderSettings, String>),
    PlanChanged(Result<(ProviderSettings, &'static str), String>),
    ProviderSaved(Result<ProviderSettings, String>),
    ProviderDeleted(Result<ProviderSettings, String>),
    ProviderTest(Result<ProviderTestResult, String>),
    SessionDeleted(SessionId),
    ProjectDeleted(ProjectId),
    Extensions(SessionExtensions),
    ProjectExtensions {
        project: Option<ProjectId>,
        extensions: SessionExtensions,
    },
    MentionFiles {
        seq: u64,
        entries: Vec<kith_protocol::files::FileEntry>,
    },
    MemoryAction(String, Result<(), String>),
    Queue(SessionId, Vec<QueuedMessage>),
    /// A session snapshot request is in flight (K-260).
    SessionLoading(SessionId),
    /// The snapshot request gave up after its retries.
    SessionLoadFailed(SessionId),
    Snapshot(Box<SessionSnapshot>),
    HistoryPage {
        session: SessionId,
        cursor: kith_protocol::history::HistoryCursor,
        result: Result<kith_protocol::history::HistoryPage, String>,
    },
    Event(EventEnvelope),
    CompactStarted(SessionId),
    TitleRegenerated {
        session: SessionId,
        result: Result<(), String>,
    },
    CompactFinished {
        session: SessionId,
        result: Result<CompactResult, String>,
    },
    ArchivedSessions(Vec<SessionSummary>),
    /// Whether the connected service offers the summary stream.
    SummaryAvailable(bool),
    #[cfg(feature = "gpui")]
    SummaryChange {
        session: SessionId,
        kind: kith_client::SummaryChangeKind,
        stop_reason: Option<kith_protocol::event::StopReason>,
    },
    /// An update from one service connection in the desktop pool (K-230).
    #[cfg(feature = "gpui")]
    FromService(String, Box<UiUpdate>),
}

struct LinkOut {
    tx: UnboundedSender<(u64, UiUpdate)>,
    epoch: u64,
}

impl LinkOut {
    fn send(&self, update: UiUpdate) {
        let _ = self.tx.unbounded_send((self.epoch, update));
    }
}

pub(super) type DaemonLink = (UnboundedSender<UiCmd>, UnboundedReceiver<(u64, UiUpdate)>);

pub(super) fn kith_home() -> PathBuf {
    kith_paths::home()
}

async fn publish_queue(client: &HttpSseTransport, id: &SessionId, out: &LinkOut) {
    match client.list_queued(id).await {
        Ok(rows) => out.send(UiUpdate::Queue(id.clone(), rows)),
        Err(err) => {
            out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
        }
    }
}

async fn publish_extensions(client: &HttpSseTransport, session: &SessionId, out: &LinkOut) {
    if let Ok(ext) = client.list_extensions(session).await {
        out.send(UiUpdate::Extensions(ext));
    }
}

async fn publish_providers(client: &HttpSseTransport, out: &LinkOut) -> Result<(), ClientError> {
    out.send(UiUpdate::ProviderSettings(client.provider_settings().await?));
    Ok(())
}

async fn publish_rules(client: &HttpSseTransport, out: &LinkOut) -> Result<(), ClientError> {
    out.send(UiUpdate::Rules(client.list_rules().await?));
    Ok(())
}

async fn publish_devices(client: &HttpSseTransport, out: &LinkOut) -> Result<(), ClientError> {
    out.send(UiUpdate::Devices(client.list_devices().await?));
    Ok(())
}

async fn publish_host_info(client: &HttpSseTransport, out: &LinkOut) {
    if let Ok(info) = client.version().await {
        out.send(UiUpdate::HostInfo {
            version: info.version,
            os_id: info.os_id.unwrap_or_default(),
            os: info.os.unwrap_or_default(),
        });
    }
}

async fn publish_sessions(client: &HttpSseTransport, out: &LinkOut) -> Result<(), ClientError> {
    out.send(UiUpdate::Projects(client.list_projects().await?));
    publish_rules(client, out).await?;
    let sessions = client.list_sessions(None, Some(50)).await?;
    out.send(UiUpdate::Sessions(sessions));
    publish_archived(client, out).await;
    Ok(())
}

async fn publish_archived(client: &HttpSseTransport, out: &LinkOut) {
    if let Ok(rows) = client.list_sessions_with_archived(None, true, Some(500)).await {
        out.send(UiUpdate::ArchivedSessions(rows.into_iter().filter(|row| row.archived_at.is_some()).collect()));
    }
}

async fn connect(client: &HttpSseTransport, out: &LinkOut) -> Result<Option<SessionId>, ClientError> {
    client.healthz().await?;
    publish_host_info(client, out).await;
    out.send(UiUpdate::Config(client.config().await?));
    publish_rules(client, out).await?;
    publish_providers(client, out).await?;
    out.send(UiUpdate::Link(String::new()));
    let sessions = client.list_sessions(None, Some(50)).await?;
    out.send(UiUpdate::Projects(client.list_projects().await?));
    out.send(UiUpdate::Sessions(sessions));
    Ok(None)
}

/// Returns the snapshot's last durable event sequence.
///
/// A slow or flaky connection retries with an exponential backoff while the UI shows a loading
/// state, so a 5G link that drops the first request still opens the session (K-260).
async fn open_and_publish(
    client: &HttpSseTransport,
    id: &SessionId,
    out: &LinkOut,
) -> Result<SessionResume, ClientError> {
    out.send(UiUpdate::SessionLoading(id.clone()));
    let policy = kith_client::RetryPolicy::default();
    let loaded = kith_client::retry_async(
        policy,
        || async { client.get_session_tail(id).await },
        |ms| tokio::time::sleep(Duration::from_millis(ms)),
    )
    .await;
    match loaded {
        Ok(snap) => {
            let resume = snap.resume_cursor();
            out.send(UiUpdate::Snapshot(Box::new(snap)));
            publish_queue(client, id, out).await;
            publish_extensions(client, id, out).await;
            Ok(resume)
        }
        Err(err) => {
            out.send(UiUpdate::SessionLoadFailed(id.clone()));
            Err(err)
        }
    }
}

enum CmdEffect {
    Stay,
    Reopen(Option<SessionResume>),
}

async fn refresh_scoped_memories(
    client: &HttpSseTransport,
    out: &LinkOut,
    id: String,
    scope: kith_protocol::memory::MemoryScope,
    project: Option<&ProjectId>,
) {
    match client.list_memories(scope, project).await {
        Ok(memories) => {
            out.send(UiUpdate::ScopedMemories(memories));
            out.send(UiUpdate::MemoryAction(id, Ok(())));
        }
        Err(err) => out.send(UiUpdate::MemoryAction(id, Err(super::i18n::localize_client_error(&err)))),
    }
}

async fn apply_cmd(
    client: &HttpSseTransport,
    out: &mut LinkOut,
    current: &mut Option<SessionId>,
    cmd: UiCmd,
) -> CmdEffect {
    match cmd {
        UiCmd::LoadHistory { session, cursor, from } => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                let result = client
                    .get_history(&session, &cursor, from)
                    .await
                    .map_err(|err| super::i18n::localize_client_error(&err));
                reply.send(UiUpdate::HistoryPage { session, cursor, result });
            });
            CmdEffect::Stay
        }
        UiCmd::Browse(req, tool) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                let result = client.browse(&req).await.map_err(|err| super::i18n::localize_client_error(&err));
                reply.send(UiUpdate::Browsed(req, tool, result));
            });
            CmdEffect::Stay
        }
        UiCmd::SearchFiles { session, query, show_hidden, include_ignored, seq } => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                let req = Browse::Search { session, query, show_hidden, include_ignored };
                let result = match client.browse(&req).await {
                    Ok(Contents::SearchResults { entries }) => Ok(super::app::FileSearchOutcome { entries }),
                    Ok(_) => Err("unexpected search response".into()),
                    Err(err) => Err(super::i18n::localize_client_error(&err)),
                };
                reply.send(UiUpdate::FileSearchResults { seq, result });
            });
            CmdEffect::Stay
        }
        UiCmd::ListProjectExtensions(project) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                if let Ok(extensions) = client.list_project_extensions(project.as_ref()).await {
                    reply.send(UiUpdate::ProjectExtensions { project, extensions });
                }
            });
            CmdEffect::Stay
        }
        UiCmd::SearchMentionFiles { session, project, query, seq } => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                let empty = query.trim().is_empty();
                let req = match session {
                    Some(session) if empty => Browse::Tree { session, path: String::new() },
                    Some(session) => Browse::Search { session, query, show_hidden: false, include_ignored: false },
                    None => Browse::ProjectSearch { project, query, show_hidden: false, include_ignored: false },
                };
                let entries = match client.browse(&req).await {
                    Ok(Contents::Directory { entries, .. }) => {
                        entries.into_iter().filter(|e| !e.is_hidden && !e.ignored).collect()
                    }
                    Ok(Contents::SearchResults { entries }) => entries,
                    _ => Vec::new(),
                };
                reply.send(UiUpdate::MentionFiles { seq, entries });
            });
            CmdEffect::Stay
        }
        UiCmd::GitStatus(id) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                let status = client.git_status(&id).await.unwrap_or_default();
                reply.send(UiUpdate::GitStatus(id, status));
            });
            CmdEffect::Stay
        }
        UiCmd::TurnFiles(id) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                let result = client.turn_files(&id).await.map_err(|err| super::i18n::localize_client_error(&err));
                reply.send(UiUpdate::TurnFiles(id, result));
            });
            CmdEffect::Stay
        }
        UiCmd::SessionContext(id) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                if let Ok(context) = client.session_context(&id).await {
                    reply.send(UiUpdate::SessionContext(id, context));
                }
            });
            CmdEffect::Stay
        }
        UiCmd::RecentLogs(limit) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                let result = client.recent_logs(limit).await.map_err(|err| super::i18n::localize_client_error(&err));
                reply.send(UiUpdate::RecentLogs(result));
            });
            CmdEffect::Stay
        }
        UiCmd::TurnFileContent { id, turn, path } => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                let content = client.turn_file_content(&id, turn, &path).await.unwrap_or_default();
                reply.send(UiUpdate::TurnFileContent { session: id, turn, path, content });
            });
            CmdEffect::Stay
        }
        UiCmd::ProjectGitStatus(id) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                let status = client.project_git_status(&id).await.unwrap_or_default();
                reply.send(UiUpdate::ProjectGitStatus(id, status));
            });
            CmdEffect::Stay
        }
        UiCmd::ListAllArtifacts => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                if let Ok(items) = client.list_artifacts(None, None, None, Some(500)).await {
                    reply.send(UiUpdate::AllArtifacts(items));
                }
            });
            CmdEffect::Stay
        }
        UiCmd::ListSessionArtifacts(id) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                if let Ok(items) = client.list_session_artifacts(&id).await {
                    reply.send(UiUpdate::SessionArtifacts(id, items));
                }
            });
            CmdEffect::Stay
        }
        UiCmd::ListShellJobs(id) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                if let Ok(items) = client.list_shell_jobs(&id).await {
                    reply.send(UiUpdate::ShellJobs(id, items));
                }
            });
            CmdEffect::Stay
        }
        UiCmd::StopShellJob { session, job } => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                let result =
                    client.stop_shell_job(&session, &job).await.map_err(|err| super::i18n::localize_client_error(&err));
                reply.send(UiUpdate::ShellJobStopped { session, result });
            });
            CmdEffect::Stay
        }
        UiCmd::ListSubagents(id) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                if let Ok(tasks) = client.list_subagents(&id).await {
                    reply.send(UiUpdate::Subagents(id, tasks));
                }
            });
            CmdEffect::Stay
        }
        UiCmd::StopSubagent { session, child } => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                let result = client
                    .stop_subagent(&session, &child)
                    .await
                    .map_err(|err| super::i18n::localize_client_error(&err));
                reply.send(UiUpdate::SubagentStopped { session, result });
            });
            CmdEffect::Stay
        }
        UiCmd::SubagentDetail { session, child } => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                if let Ok(detail) = client.subagent_detail(&session, &child).await {
                    reply.send(UiUpdate::Subagent(Box::new(detail)));
                }
            });
            CmdEffect::Stay
        }
        UiCmd::ListCheckpoints(id) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                if let Ok(items) = client.list_checkpoints(&id).await {
                    reply.send(UiUpdate::Checkpoints(id, items));
                }
            });
            CmdEffect::Stay
        }
        UiCmd::FetchArtifactContent { id, name, download } => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                let result = client.artifact_content(&id, &name).await.map_err(|err| err.to_string());
                reply.send(UiUpdate::ArtifactContent { id, result, download });
            });
            CmdEffect::Stay
        }
        UiCmd::DocumentImage(request) => {
            let client = client.clone();
            tokio::spawn(async move {
                let local = match request.browse() {
                    Some(req) => client.browse(&req).await.ok(),
                    None => None,
                };
                request.finish(local).await;
            });
            CmdEffect::Stay
        }
        UiCmd::DownloadFile { session, path } => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                let req = kith_protocol::files::Browse::Download { session, path: path.clone() };
                let result = match client.browse(&req).await {
                    Ok(kith_protocol::files::Contents::Binary { file_name, bytes }) => Ok((file_name, bytes)),
                    Ok(_) => Err("unexpected browse response".into()),
                    Err(err) => Err(super::i18n::localize_client_error(&err)),
                };
                reply.send(UiUpdate::FileDownloaded { path, result });
            });
            CmdEffect::Stay
        }
        UiCmd::UploadFile { session, name, bytes } => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                let result = match client.upload_file(&session, &name, bytes).await {
                    Ok(saved) => Ok(saved.path),
                    Err(err) => Err(super::i18n::localize_client_error(&err)),
                };
                reply.send(UiUpdate::FileUploaded { name, result });
            });
            CmdEffect::Stay
        }
        UiCmd::GitDiff { id, path, staged } => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                let diff = client.git_diff(&id, &path, staged).await.unwrap_or_default();
                reply.send(UiUpdate::GitDiff { session: id, path, staged, diff });
            });
            CmdEffect::Stay
        }
        UiCmd::SetMode { id, mode } => {
            match client.set_mode(&id, mode).await {
                Ok(result) => out.send(UiUpdate::Mode(result)),
                Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::SetProjectMemory { project, enabled } => {
            match client.set_project_memory(&project, enabled).await {
                Ok(project) => out.send(UiUpdate::Project(project)),
                Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::SetProjectUseGlobal { project, setting } => {
            match client.set_project_use_global_memory(&project, setting).await {
                Ok(project) => out.send(UiUpdate::Project(project)),
                Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::ListMemories { scope, project } => {
            match client.list_memories(scope, project.as_ref()).await {
                Ok(memories) => out.send(UiUpdate::ScopedMemories(memories)),
                Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::RefreshVersion => {
            match client.version().await {
                Ok(version) => out.send(UiUpdate::Version(Ok(version.version))),
                Err(err) => out.send(UiUpdate::Version(Err(super::i18n::localize_client_error(&err)))),
            }
            CmdEffect::Stay
        }
        UiCmd::CheckForUpdates { .. } | UiCmd::InstallUpdate { .. } => CmdEffect::Stay,
        UiCmd::RefreshWebSearch => {
            if let Ok(settings) = client.web_search_settings().await {
                out.send(UiUpdate::WebSearchSettings(settings));
            }
            CmdEffect::Stay
        }
        UiCmd::SaveWebSearch(req) => {
            let cleared = req.clear_api_key;
            let result =
                client.save_web_search_settings(&req).await.map_err(|err| super::i18n::localize_client_error(&err));
            out.send(UiUpdate::WebSearchSaved { result, cleared });
            CmdEffect::Stay
        }
        UiCmd::SetProjectSandbox { project, enabled } => {
            let setting = match enabled {
                None => kith_protocol::config::ProjectSandboxSetting::Inherit,
                Some(true) => kith_protocol::config::ProjectSandboxSetting::On,
                Some(false) => kith_protocol::config::ProjectSandboxSetting::Off,
            };
            match client.set_project_sandbox(&project, setting).await {
                Ok(project) => out.send(UiUpdate::Project(project)),
                Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::RefreshPlugins { project } => {
            match client.list_plugins_for(project.as_ref()).await {
                Ok(list) => out.send(UiUpdate::Plugins(list)),
                Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::SetPluginGlobal { id, enabled, project } => {
            let result = match client.set_plugin_global(&id, enabled).await {
                Ok(_) => client.list_plugins_for(project.as_ref()).await,
                Err(err) => Err(err),
            };
            match result {
                Ok(list) => out.send(UiUpdate::Plugins(list)),
                Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::SetProjectPlugin { project, id, enabled } => {
            let result = match client.set_project_plugin(&project, &id, enabled).await {
                Ok(_) => client.list_plugins_for(Some(&project)).await,
                Err(err) => Err(err),
            };
            match result {
                Ok(list) => out.send(UiUpdate::Plugins(list)),
                Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::RefreshSkills { project } => {
            match client.list_skills(project.as_ref()).await {
                Ok(list) => out.send(UiUpdate::Skills(list)),
                Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::RefreshMcp => {
            let result = client.mcp_config().await.map_err(|err| super::i18n::localize_client_error(&err));
            out.send(UiUpdate::McpConfig(result));
            CmdEffect::Stay
        }
        UiCmd::SaveMcp { request } => {
            let result = client.save_mcp_config(&request).await.map_err(|err| super::i18n::localize_client_error(&err));
            if result.is_ok()
                && let Ok(list) = client.list_plugins_for(None).await
            {
                out.send(UiUpdate::Plugins(list));
            }
            out.send(UiUpdate::McpSaved(result));
            CmdEffect::Stay
        }
        UiCmd::SetSkillGlobal { name, enabled } => {
            match client.set_skill_global(&name, enabled).await {
                Ok(list) => out.send(UiUpdate::Skills(list)),
                Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::SetProjectSkill { project, name, enabled } => {
            match client.set_project_skill(&project, &name, enabled).await {
                Ok(list) => out.send(UiUpdate::Skills(list)),
                Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::Queue(id, row, action) => {
            match client.update_queued(&id, row, action).await {
                Ok(rows) => {
                    out.send(UiUpdate::Queue(id, rows));
                    out.send(UiUpdate::Link(String::new()));
                }
                Err(err) => {
                    out.send(UiUpdate::Error(super::i18n::localize_client_error(&err)));
                    publish_queue(client, &id, out).await;
                }
            }
            CmdEffect::Stay
        }
        UiCmd::Send(id, text, images, mode) => {
            if let Err(err) = client.send_with_mode_and_images(&id, text, images, mode).await {
                out.send(UiUpdate::Error(super::i18n::localize_client_error(&err)));
            } else {
                out.send(UiUpdate::Link(String::new()));
                publish_queue(client, &id, out).await;
            }
            CmdEffect::Stay
        }
        UiCmd::Interrupt { id } => {
            match client.interrupt(&id).await {
                Ok(_) => out.send(UiUpdate::Link(String::new())),
                Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::Resolve { session, id, reply } => {
            let result = client.resolve_permission(&session, &id, reply).await;
            let missing = matches!(result, Err(ClientError::NotFound(_)));
            out.send(UiUpdate::ApprovalResult {
                id,
                result: result.map_err(|err| super::i18n::localize_client_error(&err)),
            });
            if missing { CmdEffect::Reopen(None) } else { CmdEffect::Stay }
        }
        UiCmd::ResolveMemoryProposal { session, id, accepted } => {
            let result = client.resolve_memory_proposal(&session, &id, accepted).await;
            let missing = matches!(result, Err(ClientError::NotFound(_)));
            if missing { CmdEffect::Reopen(None) } else { CmdEffect::Stay }
        }
        UiCmd::AnswerQuestion { session, id, answer } => {
            let result = client.answer_question(&session, &id, answer).await;
            let missing = matches!(result, Err(ClientError::NotFound(_)));
            out.send(UiUpdate::QuestionResult {
                id,
                result: result.map_err(|err| super::i18n::localize_client_error(&err)),
            });
            if missing { CmdEffect::Reopen(None) } else { CmdEffect::Stay }
        }
        UiCmd::CancelQuestion { session, id } => {
            let result = client.interrupt(&session).await.map(|_| ());
            let missing = matches!(result, Err(ClientError::NotFound(_)));
            out.send(UiUpdate::QuestionResult {
                id,
                result: result.map_err(|err| super::i18n::localize_client_error(&err)),
            });
            if missing { CmdEffect::Reopen(None) } else { CmdEffect::Stay }
        }
        UiCmd::Open { id, epoch, after } => {
            out.epoch = epoch;
            if after.is_some() {
                let client = client.clone();
                let id = id.clone();
                let reply = LinkOut { tx: out.tx.clone(), epoch };
                tokio::spawn(async move {
                    publish_queue(&client, &id, &reply).await;
                    publish_extensions(&client, &id, &reply).await;
                });
            }
            *current = Some(id);
            CmdEffect::Reopen(after)
        }
        UiCmd::SaveRules(id, inputs) => {
            let mut edited = id.as_ref();
            let mut result = Ok(());
            for input in &inputs {
                if let Err(err) = client.save_rule(edited.take(), input).await {
                    result = Err(err);
                    break;
                }
            }
            match result {
                Ok(()) => {
                    out.send(UiUpdate::RuleSaved(Ok(())));
                    if let Err(err) = publish_rules(client, out).await {
                        out.send(UiUpdate::Error(super::i18n::localize_client_error(&err)));
                    }
                }
                Err(err) => {
                    let _ = publish_rules(client, out).await;
                    out.send(UiUpdate::RuleSaved(Err(super::i18n::localize_client_error(&err))));
                }
            }
            CmdEffect::Stay
        }
        UiCmd::DeleteRule(id) => {
            match client.delete_rule(&id).await {
                Ok(()) => {
                    if let Err(err) = publish_rules(client, out).await {
                        out.send(UiUpdate::Error(super::i18n::localize_client_error(&err)));
                    }
                }
                Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::RefreshRules => {
            if let Err(err) = publish_rules(client, out).await {
                out.send(UiUpdate::Error(super::i18n::localize_client_error(&err)));
            }
            CmdEffect::Stay
        }
        UiCmd::RefreshDevices => {
            match publish_devices(client, out).await {
                Ok(()) => {}
                Err(ClientError::Forbidden(_)) => out.send(UiUpdate::DevicesForbidden),
                Err(err) => out.send(UiUpdate::DeviceIssued(Err(super::i18n::localize_client_error(&err)))),
            }
            CmdEffect::Stay
        }
        UiCmd::RefreshAuthMethods => {
            if let Ok(methods) = client.auth_methods().await {
                out.send(UiUpdate::AuthMethods(methods.password_enabled));
            }
            CmdEffect::Stay
        }
        UiCmd::SetOwnerPassword(password) => {
            match client.set_owner_password(&password).await {
                Ok(()) => out.send(UiUpdate::PasswordAction(Ok(true))),
                Err(ClientError::Forbidden(_)) => out.send(UiUpdate::DevicesForbidden),
                Err(err) => out.send(UiUpdate::PasswordAction(Err(super::i18n::localize_client_error(&err)))),
            }
            CmdEffect::Stay
        }
        UiCmd::ClearOwnerPassword => {
            match client.clear_owner_password().await {
                Ok(()) => out.send(UiUpdate::PasswordAction(Ok(false))),
                Err(ClientError::Forbidden(_)) => out.send(UiUpdate::DevicesForbidden),
                Err(err) => out.send(UiUpdate::PasswordAction(Err(super::i18n::localize_client_error(&err)))),
            }
            CmdEffect::Stay
        }
        UiCmd::OpenWeb => {
            match client.issue_login_code(&client.endpoint().base_url, false).await {
                Ok(link) => {
                    if let Err(err) = open::that(&link.url) {
                        out.send(UiUpdate::Error(err.to_string()));
                    }
                }
                Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::ShareWeb(origin, request) => {
            let result =
                client.issue_login_code(&origin, true).await.map_err(|err| super::i18n::localize_client_error(&err));
            out.send(UiUpdate::LoginLink(request, result));
            CmdEffect::Stay
        }
        UiCmd::RefreshRemote => {
            match client.remote_access().await {
                Ok(status) => out.send(UiUpdate::RemoteAccess(Ok(status))),
                Err(ClientError::Forbidden(_)) => out.send(UiUpdate::DevicesForbidden),
                Err(err) => out.send(UiUpdate::RemoteAccess(Err(super::i18n::localize_client_error(&err)))),
            }
            CmdEffect::Stay
        }
        UiCmd::UpdateRemote(req) => {
            match client.update_remote_access(&req).await {
                Ok(status) => out.send(UiUpdate::RemoteAccess(Ok(status))),
                Err(ClientError::Forbidden(_)) => out.send(UiUpdate::DevicesForbidden),
                Err(err) => {
                    // Resync the real state, but keep the update error so the refreshed status does not hide it.
                    let localized = super::i18n::localize_client_error(&err);
                    match client.remote_access().await {
                        Ok(mut status) => {
                            if req.tailscale_mode.is_some() {
                                if status.tailscale.error.is_none() {
                                    status.tailscale.error = Some(localized);
                                }
                            } else if status.error.is_none() {
                                status.error = Some(localized);
                            }
                            out.send(UiUpdate::RemoteAccess(Ok(status)));
                        }
                        Err(_) => out.send(UiUpdate::RemoteAccess(Err(localized))),
                    }
                }
            }
            CmdEffect::Stay
        }
        UiCmd::CreateDevice { label } => {
            match client.create_device(label, None).await {
                Ok(issued) => {
                    let _ = publish_devices(client, out).await;
                    out.send(UiUpdate::DeviceIssued(Ok(issued)));
                }
                Err(ClientError::Forbidden(_)) => out.send(UiUpdate::DevicesForbidden),
                Err(err) => out.send(UiUpdate::DeviceIssued(Err(super::i18n::localize_client_error(&err)))),
            }
            CmdEffect::Stay
        }
        UiCmd::RevokeDevice(id) => {
            match client.revoke_device(&id).await {
                Ok(()) => match publish_devices(client, out).await {
                    Ok(()) => {}
                    Err(ClientError::Forbidden(_)) => out.send(UiUpdate::DevicesForbidden),
                    Err(err) => out.send(UiUpdate::DeviceIssued(Err(super::i18n::localize_client_error(&err)))),
                },
                Err(ClientError::Forbidden(_)) => out.send(UiUpdate::DevicesForbidden),
                Err(err) => out.send(UiUpdate::DeviceIssued(Err(super::i18n::localize_client_error(&err)))),
            }
            CmdEffect::Stay
        }
        UiCmd::SelectModel { id, provider, model } => {
            match client.select_model(&id, &provider, &model).await {
                Ok(()) => {
                    if let Err(err) = publish_sessions(client, out).await {
                        out.send(UiUpdate::Error(super::i18n::localize_client_error(&err)));
                    }
                }
                Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::RenameSession { id, title } => {
            match client.rename_session(&id, &title).await {
                Ok(()) => {
                    if let Err(err) = publish_sessions(client, out).await {
                        out.send(UiUpdate::Error(super::i18n::localize_client_error(&err)));
                    }
                }
                Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::RegenerateSessionTitle(id) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                match client.regenerate_session_title(&id).await {
                    Ok(()) => {
                        let _ = publish_sessions(&client, &reply).await;
                        reply.send(UiUpdate::TitleRegenerated { session: id, result: Ok(()) });
                    }
                    Err(err) => {
                        reply.send(UiUpdate::TitleRegenerated {
                            session: id,
                            result: Err(super::i18n::localize_client_error(&err)),
                        });
                    }
                }
            });
            CmdEffect::Stay
        }
        UiCmd::ArchiveSession { id, archived } => {
            match client.set_session_archived(&id, archived).await {
                Ok(()) => {
                    if let Err(err) = publish_sessions(client, out).await {
                        out.send(UiUpdate::Error(super::i18n::localize_client_error(&err)));
                    }
                }
                Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::PinSession { id, pinned } => {
            match client.set_session_pinned(&id, pinned).await {
                Ok(()) => {
                    if let Err(err) = publish_sessions(client, out).await {
                        out.send(UiUpdate::Error(super::i18n::localize_client_error(&err)));
                    }
                }
                Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::ListArchivedSessions => {
            publish_archived(client, out).await;
            CmdEffect::Stay
        }
        UiCmd::CompactSession(id) => {
            out.send(UiUpdate::CompactStarted(id.clone()));
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                let result = client.compact_session(&id).await.map_err(|err| super::i18n::localize_client_error(&err));
                reply.send(UiUpdate::CompactFinished { session: id, result });
            });
            CmdEffect::Stay
        }
        UiCmd::ForkSession { id, from_entry, before, prompt } => {
            match client.fork_session_at(&id, from_entry.as_ref(), before).await {
                Ok(forked) => {
                    if let Err(err) = publish_sessions(client, out).await {
                        out.send(UiUpdate::Error(super::i18n::localize_client_error(&err)));
                    }
                    out.send(UiUpdate::Created(forked.id.clone()));
                    if let Some(prompt) = prompt {
                        out.send(UiUpdate::ComposerPrefill(prompt));
                    }
                    *current = Some(forked.id);
                    CmdEffect::Reopen(None)
                }
                Err(err) => {
                    out.send(UiUpdate::Error(super::i18n::localize_client_error(&err)));
                    CmdEffect::Stay
                }
            }
        }
        UiCmd::EditMessage { id, entry_id, text, restore_checkpoint, reply } => {
            match client.edit_message_with_restore(&id, &entry_id, text, restore_checkpoint.as_ref()).await {
                Ok(()) => {
                    if let Some(reply) = reply {
                        let _ = reply.unbounded_send(Ok(()));
                    }
                    if let Err(err) = publish_sessions(client, out).await {
                        out.send(UiUpdate::Error(super::i18n::localize_client_error(&err)));
                    }
                    *current = Some(id);
                    CmdEffect::Reopen(None)
                }
                Err(err) => {
                    let msg = super::i18n::localize_client_error(&err);
                    if let Some(reply) = reply {
                        let _ = reply.unbounded_send(Err(msg));
                    } else {
                        out.send(UiUpdate::Error(msg));
                    }
                    CmdEffect::Stay
                }
            }
        }
        UiCmd::SessionDetails { id, request, reply } => {
            let result = request.load(client, &id).await;
            let _ = reply.unbounded_send(result.map_err(|err| super::i18n::localize_client_error(&err)));
            CmdEffect::Stay
        }
        UiCmd::DeleteMemory { id, scope, project } => {
            match client.delete_memory(&id).await {
                Ok(()) => refresh_scoped_memories(client, out, id, scope, project.as_ref()).await,
                Err(err) => out.send(UiUpdate::MemoryAction(id, Err(super::i18n::localize_client_error(&err)))),
            }
            CmdEffect::Stay
        }
        UiCmd::UpdateMemory { id, content, scope, project } => {
            match client.update_memory(&id, &content).await {
                Ok(()) => refresh_scoped_memories(client, out, id, scope, project.as_ref()).await,
                Err(err) => out.send(UiUpdate::MemoryAction(id, Err(super::i18n::localize_client_error(&err)))),
            }
            CmdEffect::Stay
        }
        UiCmd::BrowseWorkspace(epoch) => {
            out.epoch = epoch;
            *current = None;
            if let Err(err) = publish_sessions(client, out).await {
                out.send(UiUpdate::Error(super::i18n::localize_client_error(&err)));
            }
            CmdEffect::Reopen(None)
        }
        UiCmd::AddProject(path) => {
            match client.add_project(&path).await {
                Ok(added) => match client.list_projects().await {
                    Ok(projects) => {
                        out.send(UiUpdate::Projects(projects));
                        out.send(UiUpdate::ProjectAdded(added));
                        out.send(UiUpdate::Link(String::new()));
                    }
                    Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
                },
                Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::PinProject { id, pinned } => {
            match client.set_project_pinned(&id, pinned).await {
                Ok(_) => match client.list_projects().await {
                    Ok(projects) => out.send(UiUpdate::Projects(projects)),
                    Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
                },
                Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::DeleteProject(id) => match client.delete_project(&id).await {
            Ok(()) | Err(ClientError::NotFound(_)) => {
                if let Ok(projects) = client.list_projects().await {
                    out.send(UiUpdate::Projects(projects));
                }
                let _ = publish_rules(client, out).await;
                match client.list_sessions(None, Some(50)).await {
                    Ok(sessions) => {
                        let active_removed =
                            current.as_ref().is_some_and(|cur| !sessions.iter().any(|row| &row.id == cur));
                        if active_removed {
                            *current = sessions.first().map(|row| row.id.clone());
                        }
                        out.send(UiUpdate::Sessions(sessions));
                        out.send(UiUpdate::Link(String::new()));
                        out.send(UiUpdate::ProjectDeleted(id));
                        if active_removed { CmdEffect::Reopen(None) } else { CmdEffect::Stay }
                    }
                    Err(err) => {
                        out.send(UiUpdate::Error(super::i18n::localize_client_error(&err)));
                        out.send(UiUpdate::ProjectDeleted(id));
                        CmdEffect::Stay
                    }
                }
            }
            Err(err) => {
                out.send(UiUpdate::Error(super::i18n::localize_client_error(&err)));
                CmdEffect::Stay
            }
        },
        UiCmd::DeleteSession(id) if Some(&id) != current.as_ref() => {
            match client.delete_session(&id).await {
                Ok(()) | Err(ClientError::NotFound(_)) => {
                    if let Err(err) = publish_sessions(client, out).await {
                        out.send(UiUpdate::Error(super::i18n::localize_client_error(&err)));
                    } else {
                        out.send(UiUpdate::Link(String::new()));
                    }
                    out.send(UiUpdate::SessionDeleted(id));
                    publish_archived(client, out).await;
                }
                Err(err) => out.send(UiUpdate::Error(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::DeleteSession(id) => match client.delete_session(&id).await {
            Ok(()) | Err(ClientError::NotFound(_)) => {
                let sessions = client.list_sessions(None, Some(50)).await;
                match sessions {
                    Ok(sessions) => {
                        *current = sessions.first().map(|row| row.id.clone());
                        out.send(UiUpdate::Sessions(sessions));
                        publish_archived(client, out).await;
                        out.send(UiUpdate::Link(String::new()));
                        out.send(UiUpdate::SessionDeleted(id));
                        CmdEffect::Reopen(None)
                    }
                    Err(err) => {
                        out.send(UiUpdate::Error(super::i18n::localize_client_error(&err)));
                        CmdEffect::Stay
                    }
                }
            }
            Err(err) => {
                out.send(UiUpdate::Error(super::i18n::localize_client_error(&err)));
                CmdEffect::Stay
            }
        },
        UiCmd::RefreshProviderModels(provider) => {
            let result =
                client.refresh_provider_models(&provider).await.map_err(|err| super::i18n::localize_client_error(&err));
            out.send(UiUpdate::ProviderModelsRefreshed(result));
            CmdEffect::Stay
        }
        UiCmd::ChatGpt(login) => {
            let client = client.clone();
            let out = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                let result = async {
                    let message = if login {
                        let start = client.start_chatgpt_login().await?;
                        open::that(&start.url)
                            .map_err(|_| ClientError::Transport(super::i18n::t("plan-use-cli").to_string()))?;
                        client.finish_chatgpt_login(&start.id).await?;
                        "plan-active"
                    } else if client.logout_chatgpt().await? {
                        "plan-signed-out"
                    } else {
                        "plan-revoke-failed"
                    };
                    Ok::<_, ClientError>((client.provider_settings().await?, message))
                }
                .await;
                if result.is_ok() {
                    let _ = publish_sessions(&client, &out).await;
                }
                out.send(UiUpdate::PlanChanged(result.map_err(|err| super::i18n::localize_client_error(&err))));
            });
            CmdEffect::Stay
        }
        UiCmd::SaveProvider(request) => {
            match client.save_provider(&request).await {
                Ok(settings) => {
                    if let Ok(cfg) = client.config().await {
                        out.send(UiUpdate::Config(cfg));
                    }
                    out.send(UiUpdate::ProviderSaved(Ok(settings)));
                    // Sessions created before any key existed adopt the new default model; refresh
                    // the list so the composer shows it without reopening the session.
                    let _ = publish_sessions(client, out).await;
                }
                Err(err) => out.send(UiUpdate::ProviderSaved(Err(super::i18n::localize_client_error(&err)))),
            }
            CmdEffect::Stay
        }
        UiCmd::DeleteProvider(id) => {
            match client.delete_provider(&id).await {
                Ok(settings) => {
                    if let Ok(cfg) = client.config().await {
                        out.send(UiUpdate::Config(cfg));
                    }
                    out.send(UiUpdate::ProviderDeleted(Ok(settings)));
                    let _ = publish_sessions(client, out).await;
                }
                Err(err) => out.send(UiUpdate::ProviderDeleted(Err(super::i18n::localize_client_error(&err)))),
            }
            CmdEffect::Stay
        }
        UiCmd::TestProvider(request) => {
            match client.test_provider(&request).await {
                Ok(result) => out.send(UiUpdate::ProviderTest(Ok(result))),
                Err(err) => out.send(UiUpdate::ProviderTest(Err(super::i18n::localize_client_error(&err)))),
            }
            CmdEffect::Stay
        }
        UiCmd::SaveConfig { previous, config, dismiss } => {
            let request = kith_protocol::config::SaveConfigRequest { previous: *previous, config: *config };
            match client.save_config(&request).await {
                Ok(saved) => {
                    out.send(UiUpdate::ConfigSaved { result: Ok(saved), dismiss });
                    let _ = publish_providers(client, out).await;
                }
                Err(err) if !dismiss && request.previous.proxy_url != request.config.proxy_url => {
                    out.send(UiUpdate::ProxySaveFailed {
                        value: request.config.proxy_url.unwrap_or_default(),
                        message: super::i18n::localize_client_error(&err),
                    })
                }
                Err(err) => {
                    out.send(UiUpdate::ConfigSaved { result: Err(super::i18n::localize_client_error(&err)), dismiss })
                }
            }
            CmdEffect::Stay
        }
        UiCmd::StartSession { epoch, project, permission_mode, model, text, images } => {
            out.epoch = epoch;
            let mut opts =
                kith_client::CreateSessionOpts { permission_mode: Some(permission_mode), model, ..Default::default() };
            if let Some(project) = project {
                opts.cwd = Some(project.root_path);
                opts.expected_project_id = Some(project.id);
            }
            match client.create_session(opts).await {
                Ok(created) => {
                    let id = created.id.clone();
                    out.send(UiUpdate::Created(id.clone()));
                    if let Err(err) = publish_sessions(client, out).await {
                        out.send(UiUpdate::Error(super::i18n::localize_client_error(&err)));
                    } else {
                        out.send(UiUpdate::Link(String::new()));
                    }
                    if let Err(err) = client.send_with_mode_and_images(&id, text, images, BusyMode::FollowUp).await {
                        out.send(UiUpdate::Error(super::i18n::localize_client_error(&err)));
                    }
                    *current = Some(id);
                    CmdEffect::Reopen(None)
                }
                Err(err) => {
                    out.send(UiUpdate::StartFailed { text, images, error: super::i18n::localize_client_error(&err) });
                    CmdEffect::Stay
                }
            }
        }
    }
}

async fn follow(
    client: &HttpSseTransport,
    out: &mut LinkOut,
    cmds: &mut UnboundedReceiver<UiCmd>,
    mut current: Option<SessionId>,
) {
    let mut cursor = None;
    while !out.tx.is_closed() {
        let Some(active) = current.clone() else {
            loop {
                let Some(cmd) = cmds.next().await else { return };
                if let CmdEffect::Reopen(after) = apply_cmd(client, out, &mut current, cmd).await {
                    cursor = after;
                }
                if current.is_some() {
                    break;
                }
            }
            continue;
        };
        let opened = match cursor.take() {
            Some(after) => Ok(after),
            None => open_and_publish(client, &active, out).await,
        };
        let subscribed_stream = match opened {
            Ok(after) => {
                let result = client.subscribe_from(&active, &after).await;
                cursor = Some(after);
                result
            }
            Err(err) => Err(err),
        };
        let mut stream = match subscribed_stream {
            Ok(stream) => {
                out.send(UiUpdate::Link(String::new()));
                stream
            }
            Err(ClientError::NotFound(_)) => {
                if let Ok(sessions) = client.list_sessions(None, Some(50)).await {
                    let sessions: Vec<_> = sessions.into_iter().filter(|row| row.id != active).collect();
                    current = sessions.first().map(|row| row.id.clone());
                    out.send(UiUpdate::Sessions(sessions));
                    out.send(UiUpdate::Link(String::new()));
                } else {
                    current = None;
                }
                out.send(UiUpdate::SessionDeleted(active));
                cursor = None;
                continue;
            }
            Err(err) => {
                out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
                tokio::select! {
                    cmd = cmds.next() => {
                        let Some(cmd) = cmd else { return };
                        if let CmdEffect::Reopen(after) = apply_cmd(client, out, &mut current, cmd).await {
                            cursor = after;
                        }
                    }
                    _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                }
                continue;
            }
        };
        // Own the SSE stream on a task that is never cancelled mid-item. The select below only
        // polls this channel, which keeps an item if the other branch wins.
        let subscribed = active;
        let (ev_tx, mut ev_rx) = futures::channel::mpsc::unbounded();
        // Session list badges come from the persistent service summary stream.
        let mut status_tick = tokio::time::interval(STATUS_POLL);
        status_tick.tick().await;
        let forward = tokio::spawn(async move {
            while let Some(item) = stream.next().await {
                if ev_tx.unbounded_send(item).is_err() {
                    break;
                }
            }
        });
        loop {
            tokio::select! {
                cmd = cmds.next() => {
                    let Some(cmd) = cmd else {
                        forward.abort();
                        return;
                    };
                    if let CmdEffect::Reopen(after) = apply_cmd(client, out, &mut current, cmd).await {
                        cursor = after;
                        break;
                    }
                }
                _ = status_tick.tick() => {
                    out.send(UiUpdate::RefreshGit);
                    publish_queue(client, &subscribed, out).await;
                }
                ev = ev_rx.next() => {
                    match ev {
                        Some(Ok(env)) => {
                            if env.event.is_durable() && env.seq > 0 && let Some(resume) = &mut cursor {
                                resume.seq = env.seq;
                            }
                            if matches!(
                                env.event,
                                kith_protocol::event::AgentEvent::ItemCompleted {
                                    item: kith_protocol::event::ItemDone::Compaction { .. },
                                    ..
                                } | kith_protocol::event::AgentEvent::SessionRewound
                            ) {
                                cursor = None;
                                break;
                            }
                            if let kith_protocol::event::AgentEvent::ItemCompleted {
                                item: kith_protocol::event::ItemDone::Message { message, .. }, ..
                            } = &env.event && message.role == kith_protocol::message::Role::User && !message.text().is_empty() {
                                publish_queue(client, &subscribed, out).await;
                            }
                            out.send(UiUpdate::Event(env));
                        }
                        Some(Err(ClientError::ResyncRequired { .. })) => {
                            cursor = None;
                            break;
                        }
                        None => break,
                        Some(Err(err)) => {
                            out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
                            tokio::time::sleep(Duration::from_secs(1)).await;
                            break;
                        }
                    }
                }
            }
        }
        forward.abort();
    }
}

async fn daemon_loop(
    mut cmds: UnboundedReceiver<UiCmd>,
    tx: UnboundedSender<(u64, UiUpdate)>,
    server: Server,
    epoch: u64,
) {
    let mut out = LinkOut { tx, epoch };
    while !out.tx.is_closed() {
        let client = match server.client() {
            Ok(client) => client,
            Err(message) => {
                out.send(UiUpdate::Link(message));
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
        };
        match connect(&client, &out).await {
            Ok(current) => {
                follow(&client, &mut out, &mut cmds, current).await;
                return;
            }
            Err(err) => {
                out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

    #[tokio::test]
    async fn settings_survive_failed_first_session() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let client = HttpSseTransport::new(kith_client::Endpoint { base_url, token: None });
        let server = tokio::spawn(async move {
            loop {
                let (socket, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(socket);
                let mut request = String::new();
                reader.read_line(&mut request).await.unwrap();
                let mut size = 0;
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).await.unwrap();
                    if header.trim().is_empty() {
                        break;
                    }
                    if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                        size = value.trim().parse().unwrap();
                    }
                }
                let mut data = vec![0; size];
                reader.read_exact(&mut data).await.unwrap();
                let mut status = "200 OK";
                let body = match request.split_whitespace().collect::<Vec<_>>().as_slice() {
                    ["GET", "/healthz", _] => "{}".into(),
                    ["GET", "/v1/version", _] => {
                        r#"{"name":"kithd","version":"0.1.0","protocol":1,"plugin_api":1}"#.into()
                    }
                    ["GET", "/v1/config", _] => serde_json::to_string(&Config::default()).unwrap(),
                    ["GET", "/v1/rules", _] => r#"{"rules":[]}"#.into(),
                    ["GET", "/v1/providers", _] => r#"{"providers":[]}"#.into(),
                    ["GET", "/v1/projects", _] => r#"{"projects":[]}"#.into(),
                    ["GET", path, _] if path.starts_with("/v1/sessions?") => r#"{"sessions":[]}"#.into(),
                    ["DELETE", "/v1/sessions/last", _] => "{}".into(),
                    ["POST", "/v1/sessions", _] => {
                        status = "400 Bad Request";
                        "model disabled".into()
                    }
                    ["PUT", "/v1/config", _] => {
                        let body: serde_json::Value = serde_json::from_slice(&data).unwrap();
                        assert!(body.get("previous").is_some(), "save sends the snapshot it read");
                        serde_json::to_string(&body["config"]).unwrap()
                    }
                    _ => panic!("unexpected request {request}"),
                };
                let response =
                    format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                reader.get_mut().write_all(response.as_bytes()).await.unwrap();
            }
        });
        let (tx, mut updates) = futures::channel::mpsc::unbounded();
        let mut out = LinkOut { tx, epoch: 0 };
        let current = connect(&client, &out).await.unwrap();
        assert!(current.is_none());
        let last = SessionId::new("last");
        let mut current = Some(last.clone());
        let effect = apply_cmd(&client, &mut out, &mut current, UiCmd::DeleteSession(last)).await;
        assert!(matches!(effect, CmdEffect::Reopen(None)));
        assert!(current.is_none());
        let effect = apply_cmd(
            &client,
            &mut out,
            &mut current,
            UiCmd::StartSession {
                epoch: 1,
                project: None,
                permission_mode: Default::default(),
                model: None,
                text: "retry me".into(),
                images: vec![],
            },
        )
        .await;
        assert!(matches!(effect, CmdEffect::Stay));
        assert!(current.is_none());
        let (sender, mut cmds) = futures::channel::mpsc::unbounded();
        let mut config = Config::default();
        config.model.default = Some("example/enabled".into());
        sender
            .unbounded_send(UiCmd::SaveConfig {
                previous: Box::new(Config::default()),
                config: Box::new(config.clone()),
                dismiss: true,
            })
            .unwrap();
        drop(sender);
        tokio::time::timeout(Duration::from_secs(5), follow(&client, &mut out, &mut cmds, current)).await.unwrap();
        drop(out);
        server.abort();
        let mut projects = false;
        let mut error = false;
        let mut saved = false;
        while let Some((_, update)) = updates.next().await {
            match update {
                UiUpdate::Projects(_) => projects = true,
                UiUpdate::StartFailed { text, error: message, .. } => {
                    error = text == "retry me" && message.contains("model disabled");
                }
                UiUpdate::ConfigSaved { result: Ok(value), dismiss: true } => saved = value == config,
                _ => {}
            }
        }
        assert!(projects && error && saved);
    }

    #[tokio::test]
    async fn follow_recovers_from_deleted_session_and_delete_ignores_not_found() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let client = HttpSseTransport::new(kith_client::Endpoint { base_url, token: None });
        let server = tokio::spawn(async move {
            loop {
                let (socket, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(socket);
                let mut request = String::new();
                reader.read_line(&mut request).await.unwrap();
                let mut size = 0;
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).await.unwrap();
                    if header.trim().is_empty() {
                        break;
                    }
                    if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                        size = value.trim().parse().unwrap();
                    }
                }
                let mut data = vec![0; size];
                reader.read_exact(&mut data).await.unwrap();
                let mut status = "200 OK";
                let body = match request.split_whitespace().collect::<Vec<_>>().as_slice() {
                    ["GET", "/v1/projects", _] => r#"{"projects":[]}"#.into(),
                    ["GET", "/v1/rules", _] => r#"{"rules":[]}"#.into(),
                    ["GET", path, _] if path.starts_with("/v1/sessions?") => r#"{"sessions":[]}"#.into(),
                    ["DELETE", "/v1/sessions/gone", _] => {
                        status = "404 Not Found";
                        r#"{"error":{"code":"not_found","message":"session not found"}}"#.into()
                    }
                    ["GET", path, _] if path.starts_with("/v1/sessions/gone") => {
                        status = "404 Not Found";
                        r#"{"error":{"code":"not_found","message":"session not found"}}"#.into()
                    }
                    ["PUT", "/v1/config", _] => {
                        let body: serde_json::Value = serde_json::from_slice(&data).unwrap();
                        assert!(body.get("previous").is_some(), "save sends the snapshot it read");
                        serde_json::to_string(&body["config"]).unwrap()
                    }
                    _ => panic!("unexpected request {request}"),
                };
                let response =
                    format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                reader.get_mut().write_all(response.as_bytes()).await.unwrap();
            }
        });

        let (tx, mut updates) = futures::channel::mpsc::unbounded();
        let mut out = LinkOut { tx, epoch: 0 };
        let gone = SessionId::new("gone");
        let mut current = Some(SessionId::new("other"));
        let effect = apply_cmd(&client, &mut out, &mut current, UiCmd::DeleteSession(gone.clone())).await;
        assert!(matches!(effect, CmdEffect::Stay));

        // If `follow` starts on a session that is already deleted (404), it must recover and still serve commands.
        let (sender, mut cmds) = futures::channel::mpsc::unbounded();
        let config = Config::default();
        sender
            .unbounded_send(UiCmd::SaveConfig {
                previous: Box::new(Config::default()),
                config: Box::new(config.clone()),
                dismiss: true,
            })
            .unwrap();
        drop(sender);
        tokio::time::timeout(Duration::from_secs(5), follow(&client, &mut out, &mut cmds, Some(gone.clone())))
            .await
            .unwrap();
        drop(out);
        server.abort();

        let mut deleted_count = 0usize;
        let mut saved = false;
        let mut last_link = String::new();
        while let Some((_, update)) = updates.next().await {
            match update {
                UiUpdate::SessionDeleted(id) if id == gone => deleted_count += 1,
                UiUpdate::Link(message) => last_link = message,
                UiUpdate::ConfigSaved { result: Ok(value), dismiss: true } => saved = value == config,
                _ => {}
            }
        }
        assert_eq!(deleted_count, 2);
        assert!(saved);
        assert!(last_link.is_empty(), "expected recovered link status, got {last_link:?}");
    }
}

/// Commands understood by the desktop connection pool (K-230).
#[cfg(feature = "gpui")]
pub(super) enum PoolCmd {
    Ui(UiCmd),
    /// Show another service; its connection stays open.
    Activate {
        key: String,
        server: Server,
        epoch: u64,
        resume: Option<kith_protocol::ids::SessionId>,
        draft_project: Option<kith_protocol::ids::ProjectId>,
    },
    /// Connect a saved service in the background, or reconnect it after its address changed.
    Connect(String, Server),
    Disconnect(String),
}

#[cfg(feature = "gpui")]
enum LinkCmd {
    Ui(UiCmd),
    Foreground { epoch: u64 },
    Background,
}

/// Desktop link: a pool that keeps one connection per service and routes commands to the active one.
#[cfg(feature = "gpui")]
#[derive(Clone)]
pub(super) struct ServicePool {
    tx: UnboundedSender<PoolCmd>,
}

#[cfg(feature = "gpui")]
impl ServicePool {
    pub fn send(&self, cmd: UiCmd) -> Result<(), ()> {
        self.tx.unbounded_send(PoolCmd::Ui(cmd)).map_err(|_| ())
    }

    pub fn control(&self, cmd: PoolCmd) {
        let _ = self.tx.unbounded_send(cmd);
    }
}

/// Key of the local `kithd` in the pool; saved services use their profile id.
#[cfg(feature = "gpui")]
pub(super) const LOCAL_SERVICE: &str = "";

#[cfg(feature = "gpui")]
pub(super) fn service_key(server: &Server) -> String {
    server.id.clone().unwrap_or_else(|| LOCAL_SERVICE.to_owned())
}

/// Start the local connection and background connections to every saved remote service.
#[cfg(feature = "gpui")]
pub(super) fn spawn_pool() -> (ServicePool, UnboundedReceiver<(String, u64, UiUpdate)>) {
    let (pool_tx, pool_rx) = futures::channel::mpsc::unbounded();
    let (ui_tx, ui_rx) = futures::channel::mpsc::unbounded();
    let startup = Server::startup();
    let saved = super::connection::load_services(&kith_home());
    let _ = std::thread::Builder::new().name("kith-ui-pool".into()).spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_multi_thread().enable_all().build() else {
            let _ = ui_tx.unbounded_send((
                LOCAL_SERVICE.to_owned(),
                0,
                UiUpdate::Link("failed to start the background runtime".into()),
            ));
            return;
        };
        rt.block_on(pool_loop(pool_rx, ui_tx, startup, saved));
    });
    (ServicePool { tx: pool_tx }, ui_rx)
}

#[cfg(feature = "gpui")]
async fn pool_loop(
    mut cmds: UnboundedReceiver<PoolCmd>,
    ui_tx: UnboundedSender<(String, u64, UiUpdate)>,
    startup: Server,
    saved: Vec<super::connection::SavedService>,
) {
    let mut links: std::collections::HashMap<String, UnboundedSender<LinkCmd>> = std::collections::HashMap::new();
    let update_busy = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let active_key = service_key(&startup);
    let mut active = active_key.clone();
    links.insert(active_key, start_link(startup, true, 0, ui_tx.clone()));
    for service in saved {
        let server = service.server();
        let key = service_key(&server);
        if key != active && server.remote {
            links.insert(key, start_link(server, false, 0, ui_tx.clone()));
        }
    }
    while let Some(cmd) = cmds.next().await {
        match cmd {
            PoolCmd::Ui(UiCmd::CheckForUpdates { channel, etag, manual }) => {
                spawn_update_check(channel, etag, manual, update_busy.clone(), ui_tx.clone());
            }
            PoolCmd::Ui(UiCmd::InstallUpdate { info }) => {
                spawn_update_install(*info, update_busy.clone(), ui_tx.clone());
            }
            PoolCmd::Ui(cmd) => {
                let key = if matches!(cmd, UiCmd::RefreshRemote | UiCmd::UpdateRemote(_)) {
                    LOCAL_SERVICE
                } else {
                    active.as_str()
                };
                if let Some(link) = links.get(key) {
                    let _ = link.unbounded_send(LinkCmd::Ui(cmd));
                }
            }
            PoolCmd::Activate { key, server, epoch, resume, draft_project } => {
                if key != active {
                    if let Some(link) = links.get(&active) {
                        let _ = link.unbounded_send(LinkCmd::Background);
                    }
                    match links.get(&key) {
                        Some(link) => {
                            let _ = link.unbounded_send(LinkCmd::Foreground { epoch });
                        }
                        None => {
                            links.insert(key.clone(), start_link(server, true, epoch, ui_tx.clone()));
                        }
                    }
                    active = key;
                }
                if let Some(link) = links.get(&active) {
                    let cmd = match resume {
                        Some(id) => UiCmd::Open { id, epoch, after: None },
                        None => UiCmd::BrowseWorkspace(epoch),
                    };
                    let _ = link.unbounded_send(LinkCmd::Ui(cmd));
                    if let Some(project) = draft_project {
                        let _ = link.unbounded_send(LinkCmd::Ui(UiCmd::ProjectGitStatus(project)));
                    }
                }
            }
            PoolCmd::Connect(key, server) => {
                if let Some(old) = links.remove(&key) {
                    drop(old);
                }
                let foreground = key == active;
                links.insert(key, start_link(server, foreground, 0, ui_tx.clone()));
            }
            PoolCmd::Disconnect(key) => {
                links.remove(&key);
            }
        }
    }
}

#[cfg(feature = "gpui")]
fn start_link(
    server: Server,
    foreground: bool,
    epoch: u64,
    ui_tx: UnboundedSender<(String, u64, UiUpdate)>,
) -> UnboundedSender<LinkCmd> {
    let (tx, rx) = futures::channel::mpsc::unbounded();
    let key = service_key(&server);
    tokio::spawn(service_loop(rx, ui_tx, key, server, foreground, epoch));
    tx
}

/// Connection of one service. In the foreground it serves commands and follows the open session;
/// in the background it only keeps the service summary stream and reports list and status changes.
#[cfg(feature = "gpui")]
async fn service_loop(
    mut cmds: UnboundedReceiver<LinkCmd>,
    ui_tx: UnboundedSender<(String, u64, UiUpdate)>,
    key: String,
    server: Server,
    mut foreground: bool,
    epoch: u64,
) {
    let (link_tx, mut link_rx) = futures::channel::mpsc::unbounded::<(u64, UiUpdate)>();
    let tag_key = key.clone();
    let forward_tx = ui_tx.clone();
    let forward = tokio::spawn(async move {
        while let Some((epoch, update)) = link_rx.next().await {
            if forward_tx.unbounded_send((tag_key.clone(), epoch, update)).is_err() {
                break;
            }
        }
    });
    let watcher = tokio::spawn(background_loop(link_tx.clone(), server.clone()));
    let start = |epoch| {
        let (tx, rx) = futures::channel::mpsc::unbounded::<UiCmd>();
        let worker = tokio::spawn(daemon_loop(rx, link_tx.clone(), server.clone(), epoch));
        (tx, worker)
    };
    let mut worker = foreground.then(|| start(epoch));
    while let Some(cmd) = cmds.next().await {
        match cmd {
            LinkCmd::Ui(cmd) => {
                if let Some((tx, _)) = &worker {
                    let _ = tx.unbounded_send(cmd);
                }
            }
            LinkCmd::Foreground { epoch: next } if !foreground => {
                foreground = true;
                worker = Some(start(next));
            }
            LinkCmd::Background if foreground => {
                if let Some((_, worker)) = worker.take() {
                    worker.abort();
                }
                foreground = false;
            }
            LinkCmd::Foreground { .. } | LinkCmd::Background => {}
        }
    }
    if let Some((_, worker)) = worker {
        worker.abort();
    }
    watcher.abort();
    forward.abort();
}

/// Keep session and project lists current: summary stream when the service offers it, otherwise polling.
#[cfg(feature = "gpui")]
async fn watch_lists(client: HttpSseTransport, tx: UnboundedSender<(u64, UiUpdate)>, epoch: u64) {
    let out = LinkOut { tx, epoch };
    loop {
        if out.tx.is_closed() {
            return;
        }
        match client.subscribe_summary().await {
            Ok(mut stream) => {
                out.send(UiUpdate::Link(String::new()));
                let mut reconcile = false;
                loop {
                    let item = tokio::select! {
                        item = stream.next() => item,
                        _ = tokio::time::sleep(STATUS_POLL), if reconcile => {
                            // Status and pending brokers can settle just after the summary event.
                            reconcile = false;
                            if let Ok(sessions) = client.list_sessions(None, Some(200)).await {
                                out.send(UiUpdate::Sessions(sessions));
                            }
                            continue;
                        }
                    };
                    let Some(item) = item else { break };
                    match item {
                        Ok(kith_client::ServiceSummaryEvent::Sessions { sessions }) => {
                            out.send(UiUpdate::Sessions(sessions));
                            out.send(UiUpdate::SummaryAvailable(true));
                            if let Ok(projects) = client.list_projects().await {
                                out.send(UiUpdate::Projects(projects));
                            }
                        }
                        Ok(kith_client::ServiceSummaryEvent::Change { session_id, kind, stop_reason }) => {
                            reconcile |= matches!(
                                kind,
                                kith_client::SummaryChangeKind::Approval
                                    | kith_client::SummaryChangeKind::ApprovalResolved
                                    | kith_client::SummaryChangeKind::TurnFinished
                            );
                            out.send(UiUpdate::SummaryChange { session: session_id, kind, stop_reason });
                            if let Ok(sessions) = client.list_sessions(None, Some(200)).await {
                                out.send(UiUpdate::Sessions(sessions));
                            }
                            if kind == kith_client::SummaryChangeKind::List
                                && let Ok(projects) = client.list_projects().await
                            {
                                out.send(UiUpdate::Projects(projects));
                            }
                        }
                        Ok(kith_client::ServiceSummaryEvent::Resync) => {
                            if let Ok(sessions) = client.list_sessions(None, Some(200)).await {
                                out.send(UiUpdate::Sessions(sessions));
                            }
                            if let Ok(projects) = client.list_projects().await {
                                out.send(UiUpdate::Projects(projects));
                            }
                        }
                        Err(err) => {
                            out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
                            break;
                        }
                    }
                }
                out.send(UiUpdate::SummaryAvailable(false));
            }
            Err(_) => {
                out.send(UiUpdate::SummaryAvailable(false));
                for _ in 0..5 {
                    match (client.list_sessions(None, Some(200)).await, client.list_projects().await) {
                        (Ok(sessions), Ok(projects)) => {
                            out.send(UiUpdate::Sessions(sessions));
                            out.send(UiUpdate::Projects(projects));
                            out.send(UiUpdate::Link(String::new()));
                        }
                        (Err(err), _) | (_, Err(err)) => {
                            out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
                            break;
                        }
                    }
                    tokio::time::sleep(STATUS_POLL).await;
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

/// Background service connection: summary stream when the service offers it, otherwise list polling.
#[cfg(feature = "gpui")]
async fn background_loop(tx: UnboundedSender<(u64, UiUpdate)>, server: Server) {
    let out = LinkOut { tx: tx.clone(), epoch: 0 };
    while !out.tx.is_closed() {
        let client = match server.client() {
            Ok(client) => client,
            Err(message) => {
                out.send(UiUpdate::Link(message));
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }
        };
        if let Err(err) = client.healthz().await {
            out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
            tokio::time::sleep(Duration::from_secs(5)).await;
            continue;
        }
        publish_host_info(&client, &out).await;
        out.send(UiUpdate::Link(String::new()));
        watch_lists(client, tx.clone(), 0).await;
    }
}

#[cfg(feature = "gpui")]
struct UpdateBusyGuard(std::sync::Arc<std::sync::atomic::AtomicBool>);

#[cfg(feature = "gpui")]
impl Drop for UpdateBusyGuard {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(feature = "gpui")]
fn send_update_event(tx: &UnboundedSender<(String, u64, UiUpdate)>, event: super::updater_ui::UpdateUiEvent) {
    let _ = tx.unbounded_send((LOCAL_SERVICE.to_owned(), 0, UiUpdate::Update(Box::new(event))));
}

#[cfg(feature = "gpui")]
fn spawn_update_check(
    channel: kith_client::update::UpdateChannel,
    etag: Option<String>,
    manual: bool,
    busy: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ui_tx: UnboundedSender<(String, u64, UiUpdate)>,
) {
    if busy
        .compare_exchange(false, true, std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let guard = UpdateBusyGuard(busy);
    tokio::spawn(async move {
        let _guard = guard;
        if manual {
            send_update_event(&ui_tx, super::updater_ui::UpdateUiEvent::Checking);
        }
        let mut cfg = kith_client::update::CheckConfig::new(
            env!("CARGO_PKG_VERSION"),
            channel,
            kith_client::update::AssetKind::Desktop,
        );
        cfg.etag = etag;
        let checked_at = super::updater_ui::now_unix_secs();
        match kith_client::update::check_for_updates(&cfg).await {
            Ok(kith_client::update::UpdateCheckOutcome::UpToDate { etag, .. }) => {
                send_update_event(&ui_tx, super::updater_ui::UpdateUiEvent::UpToDate { checked_at, etag });
            }
            Ok(kith_client::update::UpdateCheckOutcome::NotModified { etag }) => {
                send_update_event(&ui_tx, super::updater_ui::UpdateUiEvent::NotModified { checked_at, etag });
            }
            Ok(kith_client::update::UpdateCheckOutcome::Available { info, etag }) => {
                send_update_event(
                    &ui_tx,
                    super::updater_ui::UpdateUiEvent::Available { info: *info, checked_at, etag },
                );
            }
            Err(err) => {
                let message = match err {
                    kith_client::update::UpdateError::SigningKeyUnconfigured => {
                        super::i18n::t("settings-update-error-unconfigured").to_string()
                    }
                    other => other.to_string(),
                };
                send_update_event(&ui_tx, super::updater_ui::UpdateUiEvent::Failed { message, info: None, manual });
            }
        }
    });
}

#[cfg(feature = "gpui")]
fn spawn_update_install(
    info: kith_client::update::UpdateInfo,
    busy: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ui_tx: UnboundedSender<(String, u64, UiUpdate)>,
) {
    if busy
        .compare_exchange(false, true, std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let guard = UpdateBusyGuard(busy);
    tokio::spawn(async move {
        let _guard = guard;
        let Some(asset) = info.asset.clone() else {
            send_update_event(
                &ui_tx,
                super::updater_ui::UpdateUiEvent::Failed {
                    message: super::i18n::t("settings-update-no-asset").to_string(),
                    info: Some(info),
                    manual: true,
                },
            );
            return;
        };
        let cache_dir = kith_paths::data(&kith_home()).join(kith_paths::UPDATES_CACHE);
        let progress_tx = ui_tx.clone();
        let progress_info = info.clone();
        let downloaded_path = match kith_client::update::download_and_verify_asset(
            &asset,
            &cache_dir,
            info.allow_loopback_http,
            move |progress| {
                send_update_event(
                    &progress_tx,
                    super::updater_ui::UpdateUiEvent::DownloadProgress {
                        info: progress_info.clone(),
                        downloaded: progress.downloaded,
                        total: progress.total,
                    },
                );
            },
        )
        .await
        {
            Ok(path) => path,
            Err(err) => {
                send_update_event(
                    &ui_tx,
                    super::updater_ui::UpdateUiEvent::Failed {
                        message: err.to_string(),
                        info: Some(info),
                        manual: true,
                    },
                );
                return;
            }
        };

        send_update_event(&ui_tx, super::updater_ui::UpdateUiEvent::Installing { info: info.clone() });
        let install_res =
            tokio::task::spawn_blocking(move || kith_client::update::install_desktop_update(&downloaded_path, &asset))
                .await;
        match install_res {
            Ok(Ok(kith_client::update::InstallOutcome::Relaunching)) => {
                send_update_event(&ui_tx, super::updater_ui::UpdateUiEvent::Relaunching);
            }
            Ok(Ok(kith_client::update::InstallOutcome::ManualInstall { downloaded_path, command })) => {
                send_update_event(
                    &ui_tx,
                    super::updater_ui::UpdateUiEvent::ManualReady { info, path: downloaded_path, command },
                );
            }
            Ok(Ok(_)) => {}
            Ok(Err(kith_client::update::UpdateError::Cancelled)) => {
                send_update_event(&ui_tx, super::updater_ui::UpdateUiEvent::Cancelled { info });
            }
            Ok(Err(err)) => {
                send_update_event(
                    &ui_tx,
                    super::updater_ui::UpdateUiEvent::Failed {
                        message: err.to_string(),
                        info: Some(info),
                        manual: true,
                    },
                );
            }
            Err(err) => {
                send_update_event(
                    &ui_tx,
                    super::updater_ui::UpdateUiEvent::Failed {
                        message: err.to_string(),
                        info: Some(info),
                        manual: true,
                    },
                );
            }
        }
    });
}

#[cfg(all(test, feature = "gpui"))]
mod pool_tests {

    #[test]
    fn summary_events_decode_from_wire_shape() {
        let change: kith_client::SummaryChangeKind = serde_json::from_str("\"turn_finished\"").unwrap();
        assert_eq!(change, kith_client::SummaryChangeKind::TurnFinished);
        let event: kith_client::ServiceSummaryEvent =
            serde_json::from_str(r#"{"type":"sessions","sessions":[]}"#).unwrap();
        assert!(matches!(event, kith_client::ServiceSummaryEvent::Sessions { sessions } if sessions.is_empty()));
    }

    #[test]
    fn activate_carries_resume_session_and_epoch() {
        let mut server = super::super::connection::Server::default();
        server.id = Some("s1".into());
        server.remote = true;
        let cmd = super::PoolCmd::Activate {
            key: "s1".into(),
            server,
            epoch: 4,
            resume: Some(kith_protocol::ids::SessionId::new("sess")),
            draft_project: None,
        };
        match cmd {
            super::PoolCmd::Activate { key, epoch, resume, draft_project, .. } => {
                assert_eq!(key, "s1");
                assert_eq!(epoch, 4);
                assert_eq!(resume.unwrap().as_str(), "sess");
                assert!(draft_project.is_none());
            }
            _ => panic!("expected activate"),
        }
    }
}
