//! Background connection to the selected `kithd`.
//!
//! GPUI's executor is not asked to run `reqwest`. A dedicated tokio thread owns the HTTP client and
//! talks to the view through `futures` channels, which any waker can poll. The browser build must
//! not enable this path: `kith-client/native` pulls reqwest.

use super::connection::Server;
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender};
use kith_client::MemoryUpdate;
use kith_client::{ClientError, CreatedSession, HttpSseTransport, SessionSnapshot, SessionSummary};
use kith_protocol::auth::{DeviceTokenSummary, IssuedDeviceToken};
use kith_protocol::command::{BusyMode, QueueAction, QueuedMessage};
use kith_protocol::event::EventEnvelope;
use kith_protocol::extensions::SessionExtensions;
use kith_protocol::files::{Browse, Contents};
use kith_protocol::ids::ToolCallId;
use kith_protocol::ids::{EntryId, PermissionRequestId, ProjectId, QuestionId, RuleId, SessionId};
use kith_protocol::memory::MemoryRecord;
use kith_protocol::model::Project;
use kith_protocol::owner::{OwnerConfig, SaveWebSearchRequest, WebSearchSettings};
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
    Send(SessionId, String, Vec<kith_protocol::message::ImageAttachment>, BusyMode),
    Queue(SessionId, i64, QueueAction),
    Interrupt {
        id: SessionId,
    },
    GitStatus(SessionId),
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
        setting: kith_protocol::owner::ProjectSandboxSetting,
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
        mode: Option<kith_client::WorkMode>,
    },
    SetPluginGlobal {
        id: String,
        enabled: Option<bool>,
        project: Option<kith_protocol::ids::ProjectId>,
        mode: Option<kith_client::WorkMode>,
    },
    SetProjectPlugin {
        project: kith_protocol::ids::ProjectId,
        id: String,
        enabled: Option<bool>,
        mode: Option<kith_client::WorkMode>,
    },
    NewSession {
        mode: kith_client::WorkMode,
        epoch: u64,
        project: Option<Project>,
    },
    Open {
        id: SessionId,
        epoch: u64,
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
    CancelQuestion {
        session: SessionId,
        id: QuestionId,
    },
    SaveConfig {
        config: Box<OwnerConfig>,
        dismiss: bool,
    },
    SaveRules(Option<RuleId>, Vec<kith_protocol::permission::RuleInput>),
    DeleteRule(RuleId),
    RefreshRules,
    RefreshDevices,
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
    ArchiveSession {
        id: SessionId,
        archived: bool,
    },
    DeleteSession(SessionId),
    /// Register a directory on the kithd machine as a project (K-170).
    AddProject(String),
    DeleteProject(ProjectId),
    BrowseWorkspace(u64),
    CompactSession(SessionId),
    ForkSession {
        id: SessionId,
        from_entry: Option<EntryId>,
    },
    SessionDetails {
        id: SessionId,
        request: super::session_actions::DetailRequest,
        reply: UnboundedSender<Result<super::session_actions::SessionDetails, String>>,
    },
    RefreshMemory,
    ConfirmMemory(String),
    RejectMemory(String),
    UpdateMemory {
        id: String,
        content: String,
    },
}

#[derive(Debug)]
pub(super) enum UiUpdate {
    Browsed(Browse, Option<ToolCallId>, Result<Contents, String>),
    ApprovalResult { id: PermissionRequestId, result: Result<(), String> },
    QuestionResult { id: QuestionId, result: Result<(), String> },
    RefreshGit,
    GitStatus(SessionId, Option<kith_protocol::files::GitStatus>),
    GitDiff { session: SessionId, path: String, staged: bool, diff: Option<kith_protocol::files::GitDiff> },
    Mode(kith_client::SetModeResult),
    Created(SessionId),
    Project(Project),
    Plugins(Vec<kith_client::PluginSummary>),
    Link(String),
    Sessions(Vec<SessionSummary>),
    Projects(Vec<Project>),
    OwnerConfig(OwnerConfig),
    WebSearchSettings(WebSearchSettings),
    WebSearchSaved { result: Result<WebSearchSettings, String>, cleared: bool },
    ConfigSaved { result: Result<OwnerConfig, String>, dismiss: bool },
    ScopedMemories(Vec<MemoryRecord>),
    Version(Result<String, String>),
    Rules(Vec<PermissionRule>),
    RuleSaved(Result<(), String>),
    Devices(Vec<DeviceTokenSummary>),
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
    Memories(Vec<MemoryRecord>),
    MemoryAction(Result<(), String>),
    Queue(SessionId, Vec<QueuedMessage>),
    Snapshot(SessionSnapshot),
    Event(EventEnvelope),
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

pub(super) fn spawn_daemon() -> DaemonLink {
    spawn_server(Server::startup())
}

pub(super) fn spawn_server(server: Server) -> DaemonLink {
    let (cmd_tx, cmd_rx) = futures::channel::mpsc::unbounded();
    let (ui_tx, ui_rx) = futures::channel::mpsc::unbounded();
    let _ = std::thread::Builder::new().name("kith-ui-link".into()).spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_multi_thread().enable_all().build() else {
            let _ = ui_tx.unbounded_send((0, UiUpdate::Link("failed to start the background runtime".into())));
            return;
        };
        rt.block_on(daemon_loop(cmd_rx, ui_tx, server));
    });
    (cmd_tx, ui_rx)
}

pub(super) fn kith_home() -> PathBuf {
    if let Ok(path) = std::env::var("KITH_HOME")
        && !path.trim().is_empty()
    {
        return PathBuf::from(path);
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return PathBuf::from(home).join(".kith");
    }
    if let Ok(home) = std::env::var("USERPROFILE")
        && !home.trim().is_empty()
    {
        return PathBuf::from(home).join(".kith");
    }
    PathBuf::from(".kith")
}

fn summary_from_created(created: CreatedSession) -> SessionSummary {
    SessionSummary {
        id: created.id,
        project_id: created.project_id,
        title: None,
        archived_at: None,
        cwd: created.cwd,
        model: created.model,
        permission_mode: created.permission_mode,
        work_mode: created.work_mode,
        status: created.status,
        last_event_seq: 0,
        created_at: created.created_at,
        updated_at: created.created_at,
    }
}

async fn publish_memories(client: &HttpSseTransport, session: &SessionId, out: &LinkOut) -> Result<(), ClientError> {
    out.send(UiUpdate::Memories(client.pending_memories(Some(session)).await?));
    Ok(())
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

async fn publish_sessions(client: &HttpSseTransport, out: &LinkOut) -> Result<(), ClientError> {
    out.send(UiUpdate::Projects(client.list_projects().await?));
    publish_rules(client, out).await?;
    let sessions = client.list_sessions(None, Some(50)).await?;
    out.send(UiUpdate::Sessions(sessions));
    Ok(())
}

async fn create_session(
    client: &HttpSseTransport,
    project: Option<Project>,
    mode: kith_client::WorkMode,
) -> Result<CreatedSession, ClientError> {
    let mut opts = kith_client::CreateSessionOpts { work_mode: Some(mode), ..Default::default() };
    if let Some(project) = project {
        opts.cwd = Some(project.root_path);
        opts.expected_project_id = Some(project.id);
    }
    client.create_session(opts).await
}

async fn connect(client: &HttpSseTransport, out: &LinkOut) -> Result<Option<SessionId>, ClientError> {
    client.healthz().await?;
    out.send(UiUpdate::OwnerConfig(client.owner_config().await?));
    publish_rules(client, out).await?;
    publish_providers(client, out).await?;
    out.send(UiUpdate::Link(String::new()));
    let mut sessions = client.list_sessions(None, Some(50)).await?;
    if sessions.is_empty() {
        let created = match create_session(client, None, Default::default()).await {
            Ok(created) => created,
            Err(err) => {
                out.send(UiUpdate::Projects(client.list_projects().await?));
                out.send(UiUpdate::Sessions(sessions));
                out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
                return Ok(None);
            }
        };
        sessions = client.list_sessions(None, Some(50)).await.unwrap_or_default();
        if sessions.is_empty() {
            sessions.push(summary_from_created(created));
        }
    }
    let Some(current) = sessions.first().map(|session| session.id.clone()) else {
        return Err(ClientError::Transport("no session".into()));
    };
    out.send(UiUpdate::Projects(client.list_projects().await?));
    out.send(UiUpdate::Sessions(sessions));
    publish_memories(client, &current, out).await?;
    Ok(Some(current))
}

/// Returns the snapshot's last seq. On failure the caller keeps the cursor it already has.
async fn open_and_publish(client: &HttpSseTransport, id: &SessionId, out: &LinkOut) -> Option<u64> {
    match client.get_session(id).await {
        Ok(snap) => {
            let seq = snap.last_event_seq;
            out.send(UiUpdate::Snapshot(snap));
            publish_queue(client, id, out).await;
            publish_extensions(client, id, out).await;
            Some(seq)
        }
        Err(err) => {
            out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
            None
        }
    }
}

enum CmdEffect {
    Stay,
    Reopen,
}

async fn memory_action(client: &HttpSseTransport, out: &LinkOut, current: &SessionId, id: &str, update: MemoryUpdate) {
    match client.update_memory(id, &update).await {
        Ok(()) => {
            if let Err(err) = publish_memories(client, current, out).await {
                out.send(UiUpdate::MemoryAction(Err(super::i18n::localize_client_error(&err))));
            } else {
                out.send(UiUpdate::MemoryAction(Ok(())));
            }
        }
        Err(err) => out.send(UiUpdate::MemoryAction(Err(super::i18n::localize_client_error(&err)))),
    }
}

async fn apply_cmd(
    client: &HttpSseTransport,
    out: &mut LinkOut,
    current: &mut Option<SessionId>,
    cmd: UiCmd,
) -> CmdEffect {
    match cmd {
        UiCmd::Browse(req, tool) => {
            let client = client.clone();
            let reply = LinkOut { tx: out.tx.clone(), epoch: out.epoch };
            tokio::spawn(async move {
                let result = client.browse(&req).await.map_err(|err| super::i18n::localize_client_error(&err));
                reply.send(UiUpdate::Browsed(req, tool, result));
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
                Err(err) => out.send(UiUpdate::Link(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::SetProjectMemory { project, enabled } => {
            match client.set_project_memory(&project, enabled).await {
                Ok(project) => out.send(UiUpdate::Project(project)),
                Err(err) => out.send(UiUpdate::Link(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::SetProjectUseGlobal { project, setting } => {
            match client.set_project_use_global_memory(&project, setting).await {
                Ok(project) => out.send(UiUpdate::Project(project)),
                Err(err) => out.send(UiUpdate::Link(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::ListMemories { scope, project } => {
            match client.list_memories(scope, project.as_ref()).await {
                Ok(memories) => out.send(UiUpdate::ScopedMemories(memories)),
                Err(err) => out.send(UiUpdate::Link(super::i18n::localize_client_error(&err))),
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
                None => kith_protocol::owner::ProjectSandboxSetting::Inherit,
                Some(true) => kith_protocol::owner::ProjectSandboxSetting::On,
                Some(false) => kith_protocol::owner::ProjectSandboxSetting::Off,
            };
            match client.set_project_sandbox(&project, setting).await {
                Ok(project) => out.send(UiUpdate::Project(project)),
                Err(err) => out.send(UiUpdate::Link(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::RefreshPlugins { project, mode } => {
            match client.list_plugins_for(project.as_ref(), mode).await {
                Ok(list) => out.send(UiUpdate::Plugins(list)),
                Err(err) => out.send(UiUpdate::Link(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::SetPluginGlobal { id, enabled, project, mode } => {
            let result = match client.set_plugin_global(&id, enabled).await {
                Ok(_) => client.list_plugins_for(project.as_ref(), mode).await,
                Err(err) => Err(err),
            };
            match result {
                Ok(list) => out.send(UiUpdate::Plugins(list)),
                Err(err) => out.send(UiUpdate::Link(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::SetProjectPlugin { project, id, enabled, mode } => {
            let result = match client.set_project_plugin(&project, &id, enabled).await {
                Ok(_) => client.list_plugins_for(Some(&project), mode).await,
                Err(err) => Err(err),
            };
            match result {
                Ok(list) => out.send(UiUpdate::Plugins(list)),
                Err(err) => out.send(UiUpdate::Link(super::i18n::localize_client_error(&err))),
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
                    out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
                    publish_queue(client, &id, out).await;
                }
            }
            CmdEffect::Stay
        }
        UiCmd::Send(id, text, images, mode) => {
            if let Err(err) = client.send_with_mode_and_images(&id, text, images, mode).await {
                out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
            } else {
                out.send(UiUpdate::Link(String::new()));
                publish_queue(client, &id, out).await;
            }
            CmdEffect::Stay
        }
        UiCmd::Interrupt { id } => {
            match client.interrupt(&id).await {
                Ok(_) => out.send(UiUpdate::Link(String::new())),
                Err(err) => out.send(UiUpdate::Link(super::i18n::localize_client_error(&err))),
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
            if missing { CmdEffect::Reopen } else { CmdEffect::Stay }
        }
        UiCmd::AnswerQuestion { session, id, answer } => {
            let result = client.answer_question(&session, &id, answer).await;
            let missing = matches!(result, Err(ClientError::NotFound(_)));
            out.send(UiUpdate::QuestionResult {
                id,
                result: result.map_err(|err| super::i18n::localize_client_error(&err)),
            });
            if missing { CmdEffect::Reopen } else { CmdEffect::Stay }
        }
        UiCmd::CancelQuestion { session, id } => {
            let result = client.interrupt(&session).await.map(|_| ());
            let missing = matches!(result, Err(ClientError::NotFound(_)));
            out.send(UiUpdate::QuestionResult {
                id,
                result: result.map_err(|err| super::i18n::localize_client_error(&err)),
            });
            if missing { CmdEffect::Reopen } else { CmdEffect::Stay }
        }
        UiCmd::Open { id, epoch } => {
            out.epoch = epoch;
            *current = Some(id);
            CmdEffect::Reopen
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
                        out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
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
                        out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
                    }
                }
                Err(err) => out.send(UiUpdate::Link(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::RefreshRules => {
            if let Err(err) = publish_rules(client, out).await {
                out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
            }
            CmdEffect::Stay
        }
        UiCmd::RefreshDevices => {
            if let Err(err) = publish_devices(client, out).await {
                out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
            }
            CmdEffect::Stay
        }
        UiCmd::CreateDevice { label } => {
            match client.create_device(label, None).await {
                Ok(issued) => {
                    let _ = publish_devices(client, out).await;
                    out.send(UiUpdate::DeviceIssued(Ok(issued)));
                }
                Err(err) => out.send(UiUpdate::DeviceIssued(Err(super::i18n::localize_client_error(&err)))),
            }
            CmdEffect::Stay
        }
        UiCmd::RevokeDevice(id) => {
            match client.revoke_device(&id).await {
                Ok(()) => {
                    if let Err(err) = publish_devices(client, out).await {
                        out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
                    }
                }
                Err(err) => out.send(UiUpdate::Link(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::SelectModel { id, provider, model } => {
            match client.select_model(&id, &provider, &model).await {
                Ok(()) => {
                    if let Err(err) = publish_sessions(client, out).await {
                        out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
                    }
                }
                Err(err) => out.send(UiUpdate::Link(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::RenameSession { id, title } => {
            match client.rename_session(&id, &title).await {
                Ok(()) => {
                    if let Err(err) = publish_sessions(client, out).await {
                        out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
                    }
                }
                Err(err) => out.send(UiUpdate::Link(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::ArchiveSession { id, archived } => {
            match client.set_session_archived(&id, archived).await {
                Ok(()) => {
                    if let Err(err) = publish_sessions(client, out).await {
                        out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
                    }
                }
                Err(err) => out.send(UiUpdate::Link(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::CompactSession(id) => match client.compact_session(&id).await {
            Ok(_) if current.as_ref() == Some(&id) => CmdEffect::Reopen,
            Ok(_) => CmdEffect::Stay,
            Err(err) => {
                out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
                CmdEffect::Stay
            }
        },
        UiCmd::ForkSession { id, from_entry } => match client.fork_session(&id, from_entry.as_ref()).await {
            Ok(forked) => {
                if let Err(err) = publish_sessions(client, out).await {
                    out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
                }
                out.send(UiUpdate::Created(forked.id.clone()));
                *current = Some(forked.id);
                CmdEffect::Reopen
            }
            Err(err) => {
                out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
                CmdEffect::Stay
            }
        },
        UiCmd::SessionDetails { id, request, reply } => {
            let result = request.load(client, &id).await;
            let _ = reply.unbounded_send(result.map_err(|err| super::i18n::localize_client_error(&err)));
            CmdEffect::Stay
        }
        UiCmd::RefreshMemory => {
            if let Some(current) = current.as_ref()
                && let Err(err) = publish_memories(client, current, out).await
            {
                out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
            }
            CmdEffect::Stay
        }
        UiCmd::ConfirmMemory(id) => {
            if let Some(current) = current.as_ref() {
                memory_action(client, out, current, &id, MemoryUpdate::Confirm).await;
            }
            CmdEffect::Stay
        }
        UiCmd::RejectMemory(id) => {
            if let Some(current) = current.as_ref() {
                memory_action(client, out, current, &id, MemoryUpdate::Reject).await;
            }
            CmdEffect::Stay
        }
        UiCmd::UpdateMemory { id, content } => {
            if let Some(current) = current.as_ref() {
                memory_action(client, out, current, &id, MemoryUpdate::Content(content)).await;
            }
            CmdEffect::Stay
        }
        UiCmd::BrowseWorkspace(epoch) => {
            out.epoch = epoch;
            if let Err(err) = publish_sessions(client, out).await {
                out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
            }
            CmdEffect::Stay
        }
        UiCmd::AddProject(path) => {
            match client.add_project(&path).await {
                Ok(_) => match client.list_projects().await {
                    Ok(projects) => {
                        out.send(UiUpdate::Projects(projects));
                        out.send(UiUpdate::Link(String::new()));
                    }
                    Err(err) => out.send(UiUpdate::Link(super::i18n::localize_client_error(&err))),
                },
                Err(err) => out.send(UiUpdate::Link(super::i18n::localize_client_error(&err))),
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
                    Ok(mut sessions) => {
                        let active_removed =
                            current.as_ref().is_some_and(|cur| !sessions.iter().any(|row| &row.id == cur));
                        let mut message = String::new();
                        let mut created_id = None;
                        if active_removed {
                            if sessions.is_empty() {
                                match create_session(client, None, Default::default()).await {
                                    Ok(created) => {
                                        created_id = Some(created.id.clone());
                                        sessions.push(summary_from_created(created));
                                    }
                                    Err(err) => message = super::i18n::localize_client_error(&err),
                                }
                            }
                            *current = sessions.first().map(|row| row.id.clone());
                        }
                        out.send(UiUpdate::Sessions(sessions));
                        out.send(UiUpdate::Link(message));
                        if let Some(created) = created_id {
                            out.send(UiUpdate::Created(created));
                        }
                        out.send(UiUpdate::ProjectDeleted(id));
                        if active_removed { CmdEffect::Reopen } else { CmdEffect::Stay }
                    }
                    Err(err) => {
                        out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
                        out.send(UiUpdate::ProjectDeleted(id));
                        CmdEffect::Stay
                    }
                }
            }
            Err(err) => {
                out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
                CmdEffect::Stay
            }
        },
        UiCmd::DeleteSession(id) if Some(&id) != current.as_ref() => {
            match client.delete_session(&id).await {
                Ok(()) | Err(ClientError::NotFound(_)) => {
                    if let Err(err) = publish_sessions(client, out).await {
                        out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
                    } else {
                        out.send(UiUpdate::Link(String::new()));
                    }
                    out.send(UiUpdate::SessionDeleted(id));
                }
                Err(err) => out.send(UiUpdate::Link(super::i18n::localize_client_error(&err))),
            }
            CmdEffect::Stay
        }
        UiCmd::DeleteSession(id) => match client.delete_session(&id).await {
            Ok(()) | Err(ClientError::NotFound(_)) => {
                let sessions = client.list_sessions(None, Some(50)).await;
                match sessions {
                    Ok(mut sessions) => {
                        let mut message = String::new();
                        let mut created_id = None;
                        if sessions.is_empty() {
                            match create_session(client, None, Default::default()).await {
                                Ok(created) => {
                                    created_id = Some(created.id.clone());
                                    sessions.push(summary_from_created(created));
                                }
                                Err(err) => message = super::i18n::localize_client_error(&err),
                            }
                        }
                        *current = sessions.first().map(|row| row.id.clone());
                        out.send(UiUpdate::Sessions(sessions));
                        out.send(UiUpdate::Link(message));
                        if let Some(created) = created_id {
                            out.send(UiUpdate::Created(created));
                        }
                        out.send(UiUpdate::SessionDeleted(id));
                        CmdEffect::Reopen
                    }
                    Err(err) => {
                        out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
                        CmdEffect::Stay
                    }
                }
            }
            Err(err) => {
                out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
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
                    if let Ok(cfg) = client.owner_config().await {
                        out.send(UiUpdate::OwnerConfig(cfg));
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
                    if let Ok(cfg) = client.owner_config().await {
                        out.send(UiUpdate::OwnerConfig(cfg));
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
        UiCmd::SaveConfig { config, dismiss } => {
            match client.save_owner_config(&config).await {
                Ok(saved) => {
                    out.send(UiUpdate::ConfigSaved { result: Ok(saved), dismiss });
                    let _ = publish_providers(client, out).await;
                }
                Err(err) => {
                    out.send(UiUpdate::ConfigSaved { result: Err(super::i18n::localize_client_error(&err)), dismiss })
                }
            }
            CmdEffect::Stay
        }
        UiCmd::NewSession { epoch, project, mode } => {
            out.epoch = epoch;
            match create_session(client, project, mode).await {
                Ok(created) => {
                    out.send(UiUpdate::Created(created.id.clone()));
                    match publish_sessions(client, out).await {
                        Ok(()) => out.send(UiUpdate::Link(String::new())),
                        Err(err) => out.send(UiUpdate::Link(super::i18n::localize_client_error(&err))),
                    }
                    *current = Some(created.id);
                    CmdEffect::Reopen
                }
                Err(err) => {
                    out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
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
    let mut after = 0;
    let mut reopen = true;
    while !out.tx.is_closed() {
        let Some(active) = current.clone() else {
            let Some(cmd) = cmds.next().await else { return };
            let _ = apply_cmd(client, out, &mut current, cmd).await;
            continue;
        };
        if reopen {
            after = open_and_publish(client, &active, out).await.unwrap_or(after);
            reopen = false;
        }
        let mut stream = match client.subscribe_events(&active, Some(after)).await {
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
                after = 0;
                reopen = true;
                continue;
            }
            Err(err) => {
                out.send(UiUpdate::Link(super::i18n::localize_client_error(&err)));
                tokio::select! {
                    cmd = cmds.next() => {
                        let Some(cmd) = cmd else { return };
                        if matches!(apply_cmd(client, out, &mut current, cmd).await, CmdEffect::Reopen) {
                            after = 0;
                            reopen = true;
                        }
                    }
                    _ = tokio::time::sleep(Duration::from_secs(1)) => {
                        if let Some(seq) = open_and_publish(client, &active, out).await {
                            after = seq;
                        }
                    }
                }
                continue;
            }
        };
        // Own the SSE stream on a task that is never cancelled mid-item. The select below only
        // polls this channel, which keeps an item if the other branch wins.
        let subscribed = active;
        let (ev_tx, mut ev_rx) = futures::channel::mpsc::unbounded();
        // Background sessions have no event stream here; poll the list so sidebar badges stay current.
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
                    if matches!(apply_cmd(client, out, &mut current, cmd).await, CmdEffect::Reopen) {
                        break;
                    }
                }
                _ = status_tick.tick() => {
                    out.send(UiUpdate::RefreshGit);
                    publish_queue(client, &subscribed, out).await;
                    if let Ok(sessions) = client.list_sessions(None, Some(50)).await {
                        out.send(UiUpdate::Sessions(sessions));
                    }
                }
                ev = ev_rx.next() => {
                    match ev {
                        Some(Ok(env)) => {
                            if env.seq > 0 {
                                after = env.seq;
                            }
                            if let kith_protocol::event::AgentEvent::ItemCompleted {
                                item: kith_protocol::event::ItemDone::Message { message, .. }, ..
                            } = &env.event && message.role == kith_protocol::message::Role::User && !message.text().is_empty() {
                                publish_queue(client, &subscribed, out).await;
                            }
                            out.send(UiUpdate::Event(env));
                        }
                        Some(Err(ClientError::ResyncRequired { .. })) | None => break,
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
        if current.as_ref() != Some(&subscribed) {
            after = 0;
        }
        reopen = true;
    }
}

async fn daemon_loop(mut cmds: UnboundedReceiver<UiCmd>, tx: UnboundedSender<(u64, UiUpdate)>, server: Server) {
    let mut out = LinkOut { tx, epoch: 0 };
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
                    ["GET", "/v1/config", _] => serde_json::to_string(&OwnerConfig::default()).unwrap(),
                    ["GET", "/v1/rules", _] => r#"{"rules":[]}"#.into(),
                    ["GET", "/v1/providers", _] => r#"{"providers":[]}"#.into(),
                    ["GET", "/v1/projects", _] => r#"{"projects":[]}"#.into(),
                    ["GET", path, _] if path.starts_with("/v1/sessions?") => r#"{"sessions":[]}"#.into(),
                    ["DELETE", "/v1/sessions/last", _] => "{}".into(),
                    ["POST", "/v1/sessions", _] => {
                        status = "400 Bad Request";
                        "model disabled".into()
                    }
                    ["PUT", "/v1/config", _] => String::from_utf8(data).unwrap(),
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
        assert!(matches!(effect, CmdEffect::Reopen));
        assert!(current.is_none());
        let (sender, mut cmds) = futures::channel::mpsc::unbounded();
        let mut config = OwnerConfig::default();
        config.model.default = Some("example/enabled".into());
        sender.unbounded_send(UiCmd::SaveConfig { config: Box::new(config.clone()), dismiss: true }).unwrap();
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
                UiUpdate::Link(message) => error = message.contains("model disabled"),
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
                    ["PUT", "/v1/config", _] => String::from_utf8(data).unwrap(),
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
        let config = OwnerConfig::default();
        sender.unbounded_send(UiCmd::SaveConfig { config: Box::new(config.clone()), dismiss: true }).unwrap();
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
