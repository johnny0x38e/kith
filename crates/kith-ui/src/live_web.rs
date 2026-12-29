//! Browser connection to the same-origin `kithd`.

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender};
use futures::future::{AbortHandle, Abortable};
use futures::{FutureExt, StreamExt};
use gloo_timers::future::TimeoutFuture;

/// How often the session list is refreshed for sidebar status badges, in milliseconds.
const STATUS_POLL_MS: u32 = 3000;
use kith_client::{ClientError, CompactResult, Endpoint, FetchSse, SessionResume, SessionSnapshot, SessionSummary};
use kith_protocol::auth::{DeviceTokenSummary, IssuedDeviceToken};
use kith_protocol::command::{BusyMode, QueueAction, QueuedMessage};
use kith_protocol::config::{Config, SaveWebSearchRequest, WebSearchSettings};
use kith_protocol::event::EventEnvelope;
use kith_protocol::extensions::SessionExtensions;
use kith_protocol::files::{Browse, Contents};
use kith_protocol::ids::{EntryId, PermissionRequestId, ProjectId, QuestionId, RuleId, SessionId, ToolCallId};
use kith_protocol::model::Project;
use kith_protocol::permission::{PermissionReply, PermissionRule};
use kith_protocol::provider::{ProviderSettings, ProviderTestResult, SaveProviderRequest};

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
    Logout,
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
    /// (Unused on web: the browser cannot open local files.)
    #[allow(dead_code)]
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
    RefreshWebSearch,
    SaveWebSearch(SaveWebSearchRequest),
    RefreshPlugins {
        project: Option<kith_protocol::ids::ProjectId>,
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
    UpdateRemote(kith_protocol::remote::UpdateRemoteAccessRequest),
    ShareWeb(String, u64),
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
    RefreshServices,
    SaveService {
        id: Option<String>,
        request: kith_protocol::services::SaveServiceRequest,
        revision: u64,
    },
    DeleteService(String),
    TestService {
        key: String,
        request: kith_protocol::services::TestServiceRequest,
    },
    TestLocalService,
    SwitchService {
        id: Option<String>,
        epoch: u64,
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
    ScopedMemories(Vec<kith_protocol::memory::MemoryRecord>),
    Version(Result<String, String>),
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
    Services(Vec<kith_protocol::services::SavedServiceSummary>),
    ServicesForbidden,
    ServiceSaved {
        revision: u64,
        result: Result<kith_protocol::services::SavedServiceSummary, String>,
    },
    ServiceDeleted(Result<String, String>),
    ServiceTested {
        key: String,
        result: Result<(), String>,
    },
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

fn reload_login() {
    if let Some(window) = web_sys::window() {
        let _ = window.location().reload();
    }
}

fn report_error(out: &LinkOut, error: ClientError) {
    if matches!(error, ClientError::Unauthorized) {
        reload_login();
    } else {
        out.send(UiUpdate::Error(super::i18n::localize_client_error(&error)));
    }
}

pub(super) type DaemonLink = (UnboundedSender<UiCmd>, UnboundedReceiver<(u64, UiUpdate)>);

pub(super) fn spawn_daemon() -> DaemonLink {
    let (cmd_tx, cmd_rx) = futures::channel::mpsc::unbounded();
    let (ui_tx, ui_rx) = futures::channel::mpsc::unbounded();
    wasm_bindgen_futures::spawn_local(daemon_loop(cmd_rx, ui_tx));
    (cmd_tx, ui_rx)
}

async fn publish_queue(client: &FetchSse, id: &SessionId, out: &LinkOut) {
    match client.list_queued(id).await {
        Ok(rows) => out.send(UiUpdate::Queue(id.clone(), rows)),
        Err(err) => {
            report_error(out, err);
        }
    }
}

async fn publish_extensions(client: &FetchSse, session: &SessionId, out: &LinkOut) {
    if let Ok(ext) = client.list_extensions(session).await {
        out.send(UiUpdate::Extensions(ext));
    }
}

async fn publish_providers(client: &FetchSse, out: &LinkOut) -> Result<(), ClientError> {
    out.send(UiUpdate::ProviderSettings(client.provider_settings().await?));
    Ok(())
}

async fn publish_rules(client: &FetchSse, out: &LinkOut) -> Result<(), ClientError> {
    out.send(UiUpdate::Rules(client.list_rules().await?));
    Ok(())
}

async fn publish_devices(client: &FetchSse, out: &LinkOut) -> Result<(), ClientError> {
    out.send(UiUpdate::Devices(client.list_devices().await?));
    Ok(())
}

async fn publish_services(local_client: &FetchSse, out: &LinkOut) {
    match local_client.list_services().await {
        Ok(services) => out.send(UiUpdate::Services(services)),
        Err(ClientError::Forbidden(_)) => out.send(UiUpdate::ServicesForbidden),
        Err(ClientError::Unauthorized) => reload_login(),
        Err(_) => {}
    }
}

async fn publish_sessions(client: &FetchSse, out: &LinkOut) -> Result<(), ClientError> {
    out.send(UiUpdate::Projects(client.list_projects().await?));
    publish_rules(client, out).await?;
    let sessions = client.list_sessions(None, Some(50)).await?;
    out.send(UiUpdate::Sessions(sessions));
    publish_archived(client, out).await;
    Ok(())
}

async fn publish_archived(client: &FetchSse, out: &LinkOut) {
    if let Ok(rows) = client.list_sessions_with_archived(None, true, Some(500)).await {
        out.send(UiUpdate::ArchivedSessions(rows.into_iter().filter(|row| row.archived_at.is_some()).collect()));
    }
}

async fn connect(client: &FetchSse, out: &LinkOut) -> Result<Option<SessionId>, ClientError> {
    client.healthz().await?;
    if let Ok(info) = client.version().await {
        out.send(UiUpdate::HostInfo {
            version: info.version,
            os_id: info.os_id.unwrap_or_default(),
            os: info.os.unwrap_or_default(),
        });
    }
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
async fn open_and_publish(client: &FetchSse, id: &SessionId, out: &LinkOut) -> Result<SessionResume, ClientError> {
    out.send(UiUpdate::SessionLoading(id.clone()));
    let policy = kith_client::RetryPolicy::default();
    let loaded = kith_client::retry_async(
        policy,
        || async { client.get_session_tail(id).await },
        |ms| TimeoutFuture::new(ms.min(u64::from(u32::MAX)) as u32),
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
    SwitchService(Option<String>),
}

enum FollowOutcome {
    Exit,
    SwitchService(Option<String>),
}

async fn refresh_scoped_memories(
    client: &FetchSse,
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
    client: &FetchSse,
    local_client: &FetchSse,
    out: &mut LinkOut,
    current: &mut Option<SessionId>,
    cmd: UiCmd,
) -> CmdEffect {
    match cmd {
        UiCmd::LoadHistory { session, cursor, from } => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            wasm_bindgen_futures::spawn_local(async move {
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
            wasm_bindgen_futures::spawn_local(async move {
                let result = client.browse(&req).await;
                if matches!(result, Err(ClientError::Unauthorized)) {
                    reload_login();
                } else {
                    reply.send(UiUpdate::Browsed(
                        req,
                        tool,
                        result.map_err(|err| super::i18n::localize_client_error(&err)),
                    ));
                }
            });
            CmdEffect::Stay
        }
        UiCmd::SearchFiles { session, query, show_hidden, include_ignored, seq } => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            wasm_bindgen_futures::spawn_local(async move {
                let req = Browse::Search { session, query, show_hidden, include_ignored };
                match client.browse(&req).await {
                    Ok(Contents::SearchResults { entries }) => {
                        reply.send(UiUpdate::FileSearchResults {
                            seq,
                            result: Ok(super::app::FileSearchOutcome { entries }),
                        });
                    }
                    Ok(_) => reply
                        .send(UiUpdate::FileSearchResults { seq, result: Err("unexpected search response".into()) }),
                    Err(ClientError::Unauthorized) => reload_login(),
                    Err(err) => reply.send(UiUpdate::FileSearchResults {
                        seq,
                        result: Err(super::i18n::localize_client_error(&err)),
                    }),
                }
            });
            CmdEffect::Stay
        }
        UiCmd::ListProjectExtensions(project) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            wasm_bindgen_futures::spawn_local(async move {
                match client.list_project_extensions(project.as_ref()).await {
                    Ok(extensions) => reply.send(UiUpdate::ProjectExtensions { project, extensions }),
                    Err(ClientError::Unauthorized) => reload_login(),
                    Err(_) => {}
                }
            });
            CmdEffect::Stay
        }
        UiCmd::SearchMentionFiles { session, project, query, seq } => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            wasm_bindgen_futures::spawn_local(async move {
                let empty = query.trim().is_empty();
                let req = match session {
                    Some(session) if empty => Browse::Tree { session, path: String::new() },
                    Some(session) => Browse::Search { session, query, show_hidden: false, include_ignored: false },
                    None => Browse::ProjectSearch { project, query, show_hidden: false, include_ignored: false },
                };
                match client.browse(&req).await {
                    Ok(Contents::Directory { entries, .. }) => {
                        let entries = entries.into_iter().filter(|e| !e.is_hidden && !e.ignored).collect();
                        reply.send(UiUpdate::MentionFiles { seq, entries });
                    }
                    Ok(Contents::SearchResults { entries }) => {
                        reply.send(UiUpdate::MentionFiles { seq, entries });
                    }
                    Err(ClientError::Unauthorized) => reload_login(),
                    _ => reply.send(UiUpdate::MentionFiles { seq, entries: Vec::new() }),
                }
            });
            CmdEffect::Stay
        }
        UiCmd::Logout => {
            match local_client.logout().await {
                Ok(()) | Err(ClientError::Unauthorized) => reload_login(),
                Err(err) => report_error(out, err),
            }
            CmdEffect::Stay
        }
        UiCmd::RefreshServices => {
            publish_services(local_client, out).await;
            CmdEffect::Stay
        }
        UiCmd::SaveService { id, request, revision } => {
            let test_req = kith_protocol::services::TestServiceRequest {
                id: id.clone(),
                url: request.url.clone(),
                token: request.token.clone(),
            };
            match local_client.test_service(&test_req).await {
                Ok(test) if !test.ok => {
                    let msg = test.error.unwrap_or_else(|| super::i18n::t("server-invalid").to_string());
                    out.send(UiUpdate::ServiceSaved { revision, result: Err(msg) });
                }
                Err(err) => {
                    if matches!(err, ClientError::Unauthorized) {
                        reload_login();
                    }
                    out.send(UiUpdate::ServiceSaved {
                        revision,
                        result: Err(super::i18n::localize_client_error(&err)),
                    });
                }
                Ok(_) => {
                    let saved = match id {
                        Some(id) => local_client.update_service(&id, &request).await,
                        None => local_client.create_service(&request).await,
                    };
                    match saved {
                        Ok(summary) => {
                            publish_services(local_client, out).await;
                            out.send(UiUpdate::ServiceSaved { revision, result: Ok(summary) });
                        }
                        Err(err) => {
                            if matches!(err, ClientError::Unauthorized) {
                                reload_login();
                            }
                            out.send(UiUpdate::ServiceSaved {
                                revision,
                                result: Err(super::i18n::localize_client_error(&err)),
                            });
                        }
                    }
                }
            }
            CmdEffect::Stay
        }
        UiCmd::DeleteService(id) => {
            match local_client.delete_service(&id).await {
                Ok(()) => {
                    publish_services(local_client, out).await;
                    out.send(UiUpdate::ServiceDeleted(Ok(id)));
                }
                Err(err) => {
                    if matches!(err, ClientError::Unauthorized) {
                        reload_login();
                    }
                    out.send(UiUpdate::ServiceDeleted(Err(super::i18n::localize_client_error(&err))));
                }
            }
            CmdEffect::Stay
        }
        UiCmd::TestLocalService => {
            let result = match local_client.list_projects().await {
                Ok(_) => Ok(()),
                Err(err) => {
                    if matches!(err, ClientError::Unauthorized) {
                        reload_login();
                    }
                    Err(super::i18n::localize_client_error(&err))
                }
            };
            out.send(UiUpdate::ServiceTested { key: String::new(), result });
            CmdEffect::Stay
        }
        UiCmd::TestService { key, request } => {
            let result = match local_client.test_service(&request).await {
                Ok(resp) if resp.ok => Ok(()),
                Ok(resp) => Err(resp.error.unwrap_or_else(|| super::i18n::t("server-invalid").to_string())),
                Err(err) => {
                    if matches!(err, ClientError::Unauthorized) {
                        reload_login();
                    }
                    Err(super::i18n::localize_client_error(&err))
                }
            };
            out.send(UiUpdate::ServiceTested { key, result });
            CmdEffect::Stay
        }
        UiCmd::SwitchService { id, epoch } => {
            out.epoch = epoch;
            *current = None;
            CmdEffect::SwitchService(id)
        }
        UiCmd::GitStatus(id) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            wasm_bindgen_futures::spawn_local(async move {
                let status = client.git_status(&id).await.unwrap_or_default();
                reply.send(UiUpdate::GitStatus(id, status));
            });
            CmdEffect::Stay
        }
        UiCmd::TurnFiles(id) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            wasm_bindgen_futures::spawn_local(async move {
                let result = client.turn_files(&id).await.map_err(|err| super::i18n::localize_client_error(&err));
                reply.send(UiUpdate::TurnFiles(id, result));
            });
            CmdEffect::Stay
        }
        UiCmd::SessionContext(id) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            wasm_bindgen_futures::spawn_local(async move {
                if let Ok(context) = client.session_context(&id).await {
                    reply.send(UiUpdate::SessionContext(id, context));
                }
            });
            CmdEffect::Stay
        }
        UiCmd::RecentLogs(limit) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            wasm_bindgen_futures::spawn_local(async move {
                let result = client.recent_logs(limit).await.map_err(|err| super::i18n::localize_client_error(&err));
                reply.send(UiUpdate::RecentLogs(result));
            });
            CmdEffect::Stay
        }
        UiCmd::TurnFileContent { id, turn, path } => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            wasm_bindgen_futures::spawn_local(async move {
                let content = client.turn_file_content(&id, turn, &path).await.unwrap_or_default();
                reply.send(UiUpdate::TurnFileContent { session: id, turn, path, content });
            });
            CmdEffect::Stay
        }
        UiCmd::ProjectGitStatus(id) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            wasm_bindgen_futures::spawn_local(async move {
                let status = client.project_git_status(&id).await.unwrap_or_default();
                reply.send(UiUpdate::ProjectGitStatus(id, status));
            });
            CmdEffect::Stay
        }
        UiCmd::ListAllArtifacts => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            wasm_bindgen_futures::spawn_local(async move {
                if let Ok(items) = client.list_artifacts(None, None, None, Some(500)).await {
                    reply.send(UiUpdate::AllArtifacts(items));
                }
            });
            CmdEffect::Stay
        }
        UiCmd::ListSessionArtifacts(id) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            wasm_bindgen_futures::spawn_local(async move {
                if let Ok(items) = client.list_session_artifacts(&id).await {
                    reply.send(UiUpdate::SessionArtifacts(id, items));
                }
            });
            CmdEffect::Stay
        }
        UiCmd::ListShellJobs(id) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            wasm_bindgen_futures::spawn_local(async move {
                if let Ok(items) = client.list_shell_jobs(&id).await {
                    reply.send(UiUpdate::ShellJobs(id, items));
                }
            });
            CmdEffect::Stay
        }
        UiCmd::StopShellJob { session, job } => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            wasm_bindgen_futures::spawn_local(async move {
                let result =
                    client.stop_shell_job(&session, &job).await.map_err(|err| super::i18n::localize_client_error(&err));
                reply.send(UiUpdate::ShellJobStopped { session, result });
            });
            CmdEffect::Stay
        }
        UiCmd::ListSubagents(id) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            wasm_bindgen_futures::spawn_local(async move {
                if let Ok(tasks) = client.list_subagents(&id).await {
                    reply.send(UiUpdate::Subagents(id, tasks));
                }
            });
            CmdEffect::Stay
        }
        UiCmd::StopSubagent { session, child } => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            wasm_bindgen_futures::spawn_local(async move {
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
            wasm_bindgen_futures::spawn_local(async move {
                if let Ok(detail) = client.subagent_detail(&session, &child).await {
                    reply.send(UiUpdate::Subagent(Box::new(detail)));
                }
            });
            CmdEffect::Stay
        }
        UiCmd::ListCheckpoints(id) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            wasm_bindgen_futures::spawn_local(async move {
                if let Ok(items) = client.list_checkpoints(&id).await {
                    reply.send(UiUpdate::Checkpoints(id, items));
                }
            });
            CmdEffect::Stay
        }
        UiCmd::FetchArtifactContent { id, name, download } => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            wasm_bindgen_futures::spawn_local(async move {
                let result = client.artifact_content(&id, &name).await.map_err(|err| err.to_string());
                reply.send(UiUpdate::ArtifactContent { id, result, download });
            });
            CmdEffect::Stay
        }
        UiCmd::DocumentImage(request) => {
            let client = client.clone();
            wasm_bindgen_futures::spawn_local(async move {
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
            wasm_bindgen_futures::spawn_local(async move {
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
            wasm_bindgen_futures::spawn_local(async move {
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
            wasm_bindgen_futures::spawn_local(async move {
                let diff = client.git_diff(&id, &path, staged).await.unwrap_or_default();
                reply.send(UiUpdate::GitDiff { session: id, path, staged, diff });
            });
            CmdEffect::Stay
        }
        UiCmd::SetMode { id, mode } => {
            match client.set_mode(&id, mode).await {
                Ok(result) => out.send(UiUpdate::Mode(result)),
                Err(err) => report_error(out, err),
            }
            CmdEffect::Stay
        }
        UiCmd::SetProjectMemory { project, enabled } => {
            match client.set_project_memory(&project, enabled).await {
                Ok(project) => out.send(UiUpdate::Project(project)),
                Err(err) => report_error(out, err),
            }
            CmdEffect::Stay
        }
        UiCmd::SetProjectUseGlobal { project, setting } => {
            match client.set_project_use_global_memory(&project, setting).await {
                Ok(project) => out.send(UiUpdate::Project(project)),
                Err(err) => report_error(out, err),
            }
            CmdEffect::Stay
        }
        UiCmd::ListMemories { scope, project } => {
            match client.list_memories(scope, project.as_ref()).await {
                Ok(memories) => out.send(UiUpdate::ScopedMemories(memories)),
                Err(err) => report_error(out, err),
            }
            CmdEffect::Stay
        }
        UiCmd::RefreshVersion => {
            match client.version().await {
                Ok(info) => out.send(UiUpdate::HostInfo {
                    version: info.version,
                    os_id: info.os_id.unwrap_or_default(),
                    os: info.os.unwrap_or_default(),
                }),
                Err(err) => out.send(UiUpdate::Version(Err(super::i18n::localize_client_error(&err)))),
            }
            CmdEffect::Stay
        }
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
                Err(err) => report_error(out, err),
            }
            CmdEffect::Stay
        }
        UiCmd::RefreshPlugins { project } => {
            match client.list_plugins_for(project.as_ref()).await {
                Ok(list) => out.send(UiUpdate::Plugins(list)),
                Err(err) => report_error(out, err),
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
                Err(err) => report_error(out, err),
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
                Err(err) => report_error(out, err),
            }
            CmdEffect::Stay
        }
        UiCmd::RefreshSkills { project } => {
            match client.list_skills(project.as_ref()).await {
                Ok(list) => out.send(UiUpdate::Skills(list)),
                Err(err) => report_error(out, err),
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
                Err(err) => report_error(out, err),
            }
            CmdEffect::Stay
        }
        UiCmd::SetProjectSkill { project, name, enabled } => {
            match client.set_project_skill(&project, &name, enabled).await {
                Ok(list) => out.send(UiUpdate::Skills(list)),
                Err(err) => report_error(out, err),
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
                    report_error(out, err);
                    publish_queue(client, &id, out).await;
                }
            }
            CmdEffect::Stay
        }
        UiCmd::Send(id, text, images, mode) => {
            if let Err(err) = client.send_with_mode_and_images(&id, text, images, mode).await {
                report_error(out, err);
            } else {
                out.send(UiUpdate::Link(String::new()));
                publish_queue(client, &id, out).await;
            }
            CmdEffect::Stay
        }
        UiCmd::Interrupt { id } => {
            match client.interrupt(&id).await {
                Ok(_) => out.send(UiUpdate::Link(String::new())),
                Err(err) => report_error(out, err),
            }
            CmdEffect::Stay
        }
        UiCmd::Resolve { session, id, reply } => {
            let result = client.resolve_permission(&session, &id, reply).await;
            let missing = matches!(result, Err(ClientError::NotFound(_)));
            if matches!(result, Err(ClientError::Unauthorized)) {
                reload_login();
            }
            out.send(UiUpdate::ApprovalResult {
                id,
                result: result.map_err(|err| super::i18n::localize_client_error(&err)),
            });
            if missing { CmdEffect::Reopen(None) } else { CmdEffect::Stay }
        }
        UiCmd::ResolveMemoryProposal { session, id, accepted } => {
            let result = client.resolve_memory_proposal(&session, &id, accepted).await;
            let missing = matches!(result, Err(ClientError::NotFound(_)));
            if matches!(result, Err(ClientError::Unauthorized)) {
                reload_login();
            }
            if missing { CmdEffect::Reopen(None) } else { CmdEffect::Stay }
        }
        UiCmd::AnswerQuestion { session, id, answer } => {
            let result = client.answer_question(&session, &id, answer).await;
            let missing = matches!(result, Err(ClientError::NotFound(_)));
            if matches!(result, Err(ClientError::Unauthorized)) {
                reload_login();
            }
            out.send(UiUpdate::QuestionResult {
                id,
                result: result.map_err(|err| super::i18n::localize_client_error(&err)),
            });
            if missing { CmdEffect::Reopen(None) } else { CmdEffect::Stay }
        }
        UiCmd::CancelQuestion { session, id } => {
            let result = client.interrupt(&session).await.map(|_| ());
            let missing = matches!(result, Err(ClientError::NotFound(_)));
            if matches!(result, Err(ClientError::Unauthorized)) {
                reload_login();
            }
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
                wasm_bindgen_futures::spawn_local(async move {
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
                        report_error(out, err);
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
                        report_error(out, err);
                    }
                }
                Err(err) => report_error(out, err),
            }
            CmdEffect::Stay
        }
        UiCmd::RefreshRules => {
            if let Err(err) = publish_rules(client, out).await {
                report_error(out, err);
            }
            CmdEffect::Stay
        }
        UiCmd::RefreshRemote => {
            match client.remote_access().await {
                Ok(status) => out.send(UiUpdate::RemoteAccess(Ok(status))),
                Err(ClientError::Forbidden(_)) => out.send(UiUpdate::DevicesForbidden),
                Err(ClientError::Unauthorized) => reload_login(),
                Err(err) => out.send(UiUpdate::RemoteAccess(Err(super::i18n::localize_client_error(&err)))),
            }
            CmdEffect::Stay
        }
        UiCmd::UpdateRemote(req) => {
            match client.update_remote_access(&req).await {
                Ok(status) => out.send(UiUpdate::RemoteAccess(Ok(status))),
                Err(ClientError::Forbidden(_)) => out.send(UiUpdate::DevicesForbidden),
                Err(ClientError::Unauthorized) => reload_login(),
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
        UiCmd::ShareWeb(origin, request) => {
            match client.issue_login_code(&origin, true).await {
                Ok(link) => out.send(UiUpdate::LoginLink(request, Ok(link))),
                Err(ClientError::Forbidden(_)) => out.send(UiUpdate::DevicesForbidden),
                Err(ClientError::Unauthorized) => reload_login(),
                Err(err) => out.send(UiUpdate::LoginLink(request, Err(super::i18n::localize_client_error(&err)))),
            }
            CmdEffect::Stay
        }
        UiCmd::RefreshDevices => {
            match publish_devices(client, out).await {
                Ok(()) => {}
                Err(ClientError::Forbidden(_)) => out.send(UiUpdate::DevicesForbidden),
                Err(ClientError::Unauthorized) => reload_login(),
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
                Err(ClientError::Unauthorized) => reload_login(),
                Err(err) => out.send(UiUpdate::PasswordAction(Err(super::i18n::localize_client_error(&err)))),
            }
            CmdEffect::Stay
        }
        UiCmd::ClearOwnerPassword => {
            match client.clear_owner_password().await {
                Ok(()) => out.send(UiUpdate::PasswordAction(Ok(false))),
                Err(ClientError::Forbidden(_)) => out.send(UiUpdate::DevicesForbidden),
                Err(ClientError::Unauthorized) => reload_login(),
                Err(err) => out.send(UiUpdate::PasswordAction(Err(super::i18n::localize_client_error(&err)))),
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
                Err(err) => {
                    if matches!(err, ClientError::Unauthorized) {
                        reload_login();
                    }
                    out.send(UiUpdate::DeviceIssued(Err(super::i18n::localize_client_error(&err))));
                }
            }
            CmdEffect::Stay
        }
        UiCmd::RevokeDevice(id) => {
            match client.revoke_device(&id).await {
                Ok(()) => match publish_devices(client, out).await {
                    Ok(()) => {}
                    Err(ClientError::Forbidden(_)) => out.send(UiUpdate::DevicesForbidden),
                    Err(ClientError::Unauthorized) => reload_login(),
                    Err(err) => out.send(UiUpdate::DeviceIssued(Err(super::i18n::localize_client_error(&err)))),
                },
                Err(ClientError::Forbidden(_)) => out.send(UiUpdate::DevicesForbidden),
                Err(ClientError::Unauthorized) => reload_login(),
                Err(err) => out.send(UiUpdate::DeviceIssued(Err(super::i18n::localize_client_error(&err)))),
            }
            CmdEffect::Stay
        }
        UiCmd::SelectModel { id, provider, model } => {
            match client.select_model(&id, &provider, &model).await {
                Ok(()) => {
                    if let Err(err) = publish_sessions(client, out).await {
                        report_error(out, err);
                    }
                }
                Err(err) => report_error(out, err),
            }
            CmdEffect::Stay
        }
        UiCmd::RenameSession { id, title } => {
            match client.rename_session(&id, &title).await {
                Ok(()) => {
                    if let Err(err) = publish_sessions(client, out).await {
                        report_error(out, err);
                    }
                }
                Err(err) => report_error(out, err),
            }
            CmdEffect::Stay
        }
        UiCmd::RegenerateSessionTitle(id) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            wasm_bindgen_futures::spawn_local(async move {
                match client.regenerate_session_title(&id).await {
                    Ok(()) => {
                        let _ = publish_sessions(&client, &reply).await;
                        reply.send(UiUpdate::TitleRegenerated { session: id, result: Ok(()) });
                    }
                    Err(err) => {
                        if matches!(err, ClientError::Unauthorized) {
                            reload_login();
                        } else {
                            reply.send(UiUpdate::TitleRegenerated {
                                session: id,
                                result: Err(super::i18n::localize_client_error(&err)),
                            });
                        }
                    }
                }
            });
            CmdEffect::Stay
        }
        UiCmd::ArchiveSession { id, archived } => {
            match client.set_session_archived(&id, archived).await {
                Ok(()) => {
                    if let Err(err) = publish_sessions(client, out).await {
                        report_error(out, err);
                    }
                }
                Err(err) => report_error(out, err),
            }
            CmdEffect::Stay
        }
        UiCmd::PinSession { id, pinned } => {
            match client.set_session_pinned(&id, pinned).await {
                Ok(()) => {
                    if let Err(err) = publish_sessions(client, out).await {
                        report_error(out, err);
                    }
                }
                Err(err) => report_error(out, err),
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
            wasm_bindgen_futures::spawn_local(async move {
                match client.compact_session(&id).await {
                    Ok(result) => reply.send(UiUpdate::CompactFinished { session: id, result: Ok(result) }),
                    Err(err) => {
                        if matches!(err, ClientError::Unauthorized) {
                            reload_login();
                        }
                        reply.send(UiUpdate::CompactFinished {
                            session: id,
                            result: Err(super::i18n::localize_client_error(&err)),
                        });
                    }
                }
            });
            CmdEffect::Stay
        }
        UiCmd::ForkSession { id, from_entry, before, prompt } => {
            match client.fork_session_at(&id, from_entry.as_ref(), before).await {
                Ok(forked) => {
                    if let Err(err) = publish_sessions(client, out).await {
                        report_error(out, err);
                    }
                    out.send(UiUpdate::Created(forked.id.clone()));
                    if let Some(prompt) = prompt {
                        out.send(UiUpdate::ComposerPrefill(prompt));
                    }
                    *current = Some(forked.id);
                    CmdEffect::Reopen(None)
                }
                Err(err) => {
                    report_error(out, err);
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
                        report_error(out, err);
                    }
                    *current = Some(id);
                    CmdEffect::Reopen(None)
                }
                Err(err) => {
                    if let Some(reply) = reply {
                        if matches!(&err, ClientError::Unauthorized) {
                            reload_login();
                        }
                        let _ = reply.unbounded_send(Err(super::i18n::localize_client_error(&err)));
                    } else {
                        report_error(out, err);
                    }
                    CmdEffect::Stay
                }
            }
        }
        UiCmd::SessionDetails { id, request, reply } => {
            let result = request.load(client, &id).await;
            if matches!(&result, Err(ClientError::Unauthorized)) {
                reload_login();
            }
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
                    Err(err) => report_error(out, err),
                },
                Err(err) => report_error(out, err),
            }
            CmdEffect::Stay
        }
        UiCmd::PinProject { id, pinned } => {
            match client.set_project_pinned(&id, pinned).await {
                Ok(_) => match client.list_projects().await {
                    Ok(projects) => out.send(UiUpdate::Projects(projects)),
                    Err(err) => report_error(out, err),
                },
                Err(err) => report_error(out, err),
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
                        report_error(out, err);
                        out.send(UiUpdate::ProjectDeleted(id));
                        CmdEffect::Stay
                    }
                }
            }
            Err(err) => {
                report_error(out, err);
                CmdEffect::Stay
            }
        },
        UiCmd::DeleteSession(id) if Some(&id) != current.as_ref() => {
            match client.delete_session(&id).await {
                Ok(()) | Err(ClientError::NotFound(_)) => {
                    if let Ok(sessions) = client.list_sessions(None, Some(50)).await {
                        out.send(UiUpdate::Sessions(sessions));
                        out.send(UiUpdate::Link(String::new()));
                    }
                    publish_archived(client, out).await;
                    out.send(UiUpdate::SessionDeleted(id));
                }
                Err(err) => report_error(out, err),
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
                        report_error(out, err);
                        CmdEffect::Stay
                    }
                }
            }
            Err(err) => {
                report_error(out, err);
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
            let result = async {
                let message = if login {
                    return Err(ClientError::Transport(super::i18n::t("plan-use-cli").to_string()));
                } else if client.logout_chatgpt().await? {
                    "plan-signed-out"
                } else {
                    "plan-revoke-failed"
                };
                Ok::<_, ClientError>((client.provider_settings().await?, message))
            }
            .await;
            if result.is_ok() {
                let _ = publish_sessions(client, out).await;
            }
            out.send(UiUpdate::PlanChanged(result.map_err(|err| super::i18n::localize_client_error(&err))));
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
                Err(ClientError::Unauthorized) => reload_login(),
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
                        report_error(out, err);
                    } else {
                        out.send(UiUpdate::Link(String::new()));
                    }
                    if let Err(err) = client.send_with_mode_and_images(&id, text, images, BusyMode::FollowUp).await {
                        report_error(out, err);
                    }
                    *current = Some(id);
                    CmdEffect::Reopen(None)
                }
                Err(err) => {
                    let message = super::i18n::localize_client_error(&err);
                    if matches!(err, ClientError::Unauthorized) {
                        reload_login();
                    }
                    out.send(UiUpdate::StartFailed { text, images, error: message });
                    CmdEffect::Stay
                }
            }
        }
    }
}

async fn follow(
    client: &FetchSse,
    local_client: &FetchSse,
    out: &mut LinkOut,
    cmds: &mut UnboundedReceiver<UiCmd>,
    mut current: Option<SessionId>,
    wake_rx: &mut UnboundedReceiver<()>,
) -> FollowOutcome {
    let mut cursor = None;
    loop {
        let Some(active) = current.clone() else {
            let mut status_tick = TimeoutFuture::new(STATUS_POLL_MS).fuse();
            loop {
                futures::select! {
                    cmd = cmds.next().fuse() => {
                        let Some(cmd) = cmd else { return FollowOutcome::Exit };
                        match apply_cmd(client, local_client, out, &mut current, cmd).await {
                            CmdEffect::Reopen(after) => cursor = after,
                            CmdEffect::SwitchService(next) => return FollowOutcome::SwitchService(next),
                            CmdEffect::Stay => {}
                        }
                        if current.is_some() {
                            break;
                        }
                    }
                    _ = status_tick => {
                        if let Ok(sessions) = client.list_sessions(None, Some(50)).await {
                            out.send(UiUpdate::Sessions(sessions));
                        }
                        status_tick = TimeoutFuture::new(STATUS_POLL_MS).fuse();
                    }
                    () = wake::next(wake_rx).fuse() => {
                        if let Ok(sessions) = client.list_sessions(None, Some(50)).await {
                            out.send(UiUpdate::Sessions(sessions));
                        }
                    }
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
                report_error(out, err);
                let mut wait = TimeoutFuture::new(1000).fuse();
                futures::select! {
                    cmd = cmds.next().fuse() => {
                        let Some(cmd) = cmd else { return FollowOutcome::Exit };
                        match apply_cmd(client, local_client, out, &mut current, cmd).await {
                            CmdEffect::Reopen(after) => cursor = after,
                            CmdEffect::SwitchService(next) => return FollowOutcome::SwitchService(next),
                            CmdEffect::Stay => {}
                        }
                    }
                    _ = wait => {}
                    () = wake::next(wake_rx).fuse() => {}
                }
                continue;
            }
        };
        let subscribed = active;
        let (ev_tx, mut ev_rx) = futures::channel::mpsc::unbounded();
        let (abort, registration) = AbortHandle::new_pair();
        wasm_bindgen_futures::spawn_local(async move {
            let forward = async move {
                while let Some(item) = stream.next().await {
                    if ev_tx.unbounded_send(item).is_err() {
                        break;
                    }
                }
            };
            let _ = Abortable::new(forward, registration).await;
        });
        // Background sessions have no event stream here; poll the list so sidebar badges stay current.
        let mut status_tick = TimeoutFuture::new(STATUS_POLL_MS).fuse();
        loop {
            futures::select! {
                _ = status_tick => {
                    out.send(UiUpdate::RefreshGit);
                    publish_queue(client, &subscribed, out).await;
                    if let Ok(sessions) = client.list_sessions(None, Some(50)).await {
                        out.send(UiUpdate::Sessions(sessions));
                    }
                    status_tick = TimeoutFuture::new(STATUS_POLL_MS).fuse();
                }
                cmd = cmds.next().fuse() => {
                    let Some(cmd) = cmd else { abort.abort(); return FollowOutcome::Exit; };
                    match apply_cmd(client, local_client, out, &mut current, cmd).await {
                        CmdEffect::Reopen(after) => {
                            cursor = after;
                            break;
                        }
                        CmdEffect::SwitchService(next) => {
                            abort.abort();
                            return FollowOutcome::SwitchService(next);
                        }
                        CmdEffect::Stay => {}
                    }
                }
                () = wake::next(wake_rx).fuse() => {
                    // A foreground or online transition may leave a dead stream without an error.
                    let _ = publish_sessions(client, out).await;
                    break;
                }
                ev = ev_rx.next().fuse() => {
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
                            report_error(out, err);
                            TimeoutFuture::new(1000).await;
                            break;
                        }
                    }
                }
            }
        }
        abort.abort();
    }
}

async fn daemon_loop(mut cmds: UnboundedReceiver<UiCmd>, tx: UnboundedSender<(u64, UiUpdate)>) {
    let local_client = FetchSse::new(Endpoint { base_url: String::new(), token: None });
    let mut out = LinkOut { tx, epoch: 0 };
    publish_services(&local_client, &out).await;
    let mut wake_rx = wake::install();
    let mut active_service: Option<String> = None;
    loop {
        let client = match &active_service {
            None => local_client.clone(),
            Some(id) => FetchSse::new(Endpoint { base_url: format!("/v1/services/{id}"), token: None }),
        };
        match connect(&client, &out).await {
            Ok(current) => match follow(&client, &local_client, &mut out, &mut cmds, current, &mut wake_rx).await {
                FollowOutcome::Exit => return,
                FollowOutcome::SwitchService(next) => active_service = next,
            },
            Err(err) => {
                report_error(&out, err);
                let mut wait = TimeoutFuture::new(2000).fuse();
                let mut dummy_current = None;
                loop {
                    futures::select! {
                        cmd = cmds.next().fuse() => {
                            let Some(cmd) = cmd else { return };
                            if let CmdEffect::SwitchService(next) = apply_cmd(&client, &local_client, &mut out, &mut dummy_current, cmd).await {
                                active_service = next;
                                break;
                            }
                        }
                        _ = wait => break,
                    }
                }
            }
        }
    }
}
/// Browser events that mean the page may have missed data while frozen or offline: returning to
/// the foreground (visibilitychange to visible, pageshow) or regaining the network (online).
mod wake {
    use std::cell::RefCell;

    use futures::StreamExt as _;
    use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
    use wasm_bindgen::JsCast as _;
    use wasm_bindgen::closure::Closure;
    use web_sys::VisibilityState;

    type WakeListener = Closure<dyn FnMut(web_sys::Event)>;

    thread_local! {
        static LISTENERS: RefCell<Vec<WakeListener>> = const { RefCell::new(Vec::new()) };
    }

    fn page_visible() -> bool {
        web_sys::window()
            .and_then(|window| window.document())
            .is_none_or(|document| document.visibility_state() == VisibilityState::Visible)
    }

    /// Installs the listeners once and returns the receiving end of the wake signals.
    pub(super) fn install() -> UnboundedReceiver<()> {
        let (tx, rx) = unbounded();
        let Some(window) = web_sys::window() else { return rx };
        let Some(document) = window.document() else { return rx };
        let listen = |target: &web_sys::EventTarget, name: &str, tx: UnboundedSender<()>, only_visible: bool| {
            let closure = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
                if !only_visible || page_visible() {
                    let _ = tx.unbounded_send(());
                }
            });
            if target.add_event_listener_with_callback(name, closure.as_ref().unchecked_ref()).is_ok() {
                LISTENERS.with(|listeners| listeners.borrow_mut().push(closure));
            }
        };
        listen(document.as_ref(), "visibilitychange", tx.clone(), true);
        listen(window.as_ref(), "pageshow", tx.clone(), false);
        listen(window.as_ref(), "online", tx, false);
        rx
    }

    /// Waits for the next wake signal. Never resolves when the sender is gone.
    pub(super) async fn next(rx: &mut UnboundedReceiver<()>) {
        if rx.next().await.is_none() {
            futures::future::pending::<()>().await;
        }
        // Collapse bursts (for example pageshow right after visibilitychange).
        while rx.try_recv().is_ok() {}
    }
}
