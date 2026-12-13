use super::approval::{ApprovalDiff, ApprovalForm};
use super::diff;
use super::file_tree::FileTree;
use super::i18n::{t, t_args};
use super::live::{self, UiCmd, UiUpdate};
use super::question::QuestionForm;
use super::transcript::{self, Transcript};
use futures::StreamExt;
use futures::channel::mpsc::UnboundedSender;
use gpui_kit::component::diff::{DiffFile, DiffState};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::text::TextViewState;
use gpui_kit::component::{ActiveTheme as _, ThemeMode, v_flex};
use gpui_kit::component::{WindowExt as _, dialog::DialogId};
use gpui_kit::*;
use kith_client::SessionSummary;
use kith_protocol::auth::DeviceTokenSummary;
use kith_protocol::ids::{SessionId, ToolCallId};
use kith_protocol::memory::MemoryRecord;
use kith_protocol::model::Project;
use kith_protocol::owner::{ColorMode, OwnerConfig};
use kith_protocol::permission::PermissionRule;
use kith_protocol::provider::ProviderSettings;
use kith_protocol::usage::UsageSummary;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

#[derive(Clone)]
pub(super) struct CachedToolDiff {
    pub state: Entity<DiffState>,
    pub additions: usize,
    pub deletions: usize,
    pub line_count: usize,
}

pub struct AppView {
    pub(super) sidebar_open: bool,
    pub(super) drawer_open: bool,
    pub(super) drawer_tab: usize,
    pub(super) file_tree: FileTree,
    pub(super) file_tree_scroll: UniformListScrollHandle,
    pub(super) composer: Entity<TextareaState>,
    pub(super) chat_scroll: ScrollHandle,
    /// Scroll the conversation to its end on the next render.
    pub(super) stick_bottom: bool,
    pub(super) link: String,
    pub(super) sessions: Vec<SessionSummary>,
    pub(super) projects: Vec<Project>,
    /// Projects folded in the sidebar (K-170).
    pub(super) collapsed_projects: HashSet<kith_protocol::ids::ProjectId>,
    pub(super) owner_config: OwnerConfig,
    pub(super) rules: Vec<PermissionRule>,
    pub(super) devices: Vec<DeviceTokenSummary>,
    /// Plugins with toggle layers for the current project and work mode (K-158).
    pub(super) plugins: Vec<kith_client::PluginSummary>,
    pub(super) providers: ProviderSettings,
    pub(super) current_usage: UsageSummary,
    pub(super) current_project_usage: UsageSummary,
    pub(super) pending_memories: Vec<MemoryRecord>,
    pub(super) listed_memories: Vec<MemoryRecord>,
    pub(super) daemon_version: Option<String>,
    /// Set when `KITH_PROTO_THEME` pins the theme until the user changes color mode.
    theme_env: Option<ThemeMode>,
    pub(super) extensions: kith_protocol::extensions::SessionExtensions,
    pub(super) memory_edit: Entity<InputState>,
    pub(super) editing_memory: Option<String>,
    pub(super) memory_error: Option<String>,
    pub(super) current: Option<SessionId>,
    pub(super) transcript: Transcript,
    pub(super) tool_diffs: HashMap<ToolCallId, CachedToolDiff>,
    /// Main-area tabs per session (K-171); switching sessions swaps the set.
    pub(super) tabs: HashMap<SessionId, super::tabs::SessionTabs>,
    /// Read-only file previews by absolute path, kept while their tabs may reopen.
    pub(super) file_previews: HashMap<PathBuf, Entity<gpui_kit::component::input::EditorState>>,
    /// Inline diffs expanded under their tool cards in the conversation (K-172).
    pub(super) inline_open: HashSet<ToolCallId>,
    /// Lines typed locally, removed when kithd echoes the same user text.
    pub(super) outgoing: Vec<String>,
    pub(super) live: Entity<TextViewState>,
    approval: Option<(DialogId, Entity<ApprovalForm>)>,
    pub(super) question: Option<(DialogId, Entity<QuestionForm>)>,
    epoch: u64,
    pub(super) settings: Option<super::settings::SettingsPage>,
    pub(super) session_actions: Option<super::session_actions::SessionActionsPage>,
    pub(super) cmd_tx: UnboundedSender<UiCmd>,
    _subscriptions: Vec<Subscription>,
}

impl AppView {
    pub(super) fn new((cmd_tx, mut updates): live::DaemonLink, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let composer = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 6).placeholder(t("chat-placeholder")));
        let memory_edit = cx.new(|cx| InputState::new(window, cx).placeholder(t("memory-edit-placeholder")));
        let enter = cx.subscribe_in(&composer, window, |this, _, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { secondary: false, .. } = event {
                this.send_message(window, cx);
            }
        });
        let handle = window.window_handle();
        let view = cx.weak_entity();
        App::on_action(cx, move |_: &super::palette::OpenPalette, cx| {
            if cx.active_window() == Some(handle) {
                let view = view.clone();
                cx.defer(move |cx| {
                    let _ =
                        handle.update(cx, |_, window, cx| view.update(cx, |view, cx| view.open_palette(window, cx)));
                });
            }
        });
        let theme_env = super::theme_env_override();
        let initial = theme_env.unwrap_or_else(|| ThemeMode::from(window.appearance()));
        super::apply_theme(initial, Some(window), cx, theme_env.is_some());
        let theme_view = cx.weak_entity();
        let theme_sub = window.observe_window_appearance(move |window, cx| {
            let mode = ThemeMode::from(window.appearance());
            let _ = theme_view.update(cx, |this, cx| {
                if this.theme_env.is_none() && this.owner_config.color_mode == ColorMode::System {
                    super::apply_theme(mode, None, cx, false);
                }
            });
        });
        let live = cx.new(|cx| TextViewState::markdown("", cx));
        cx.spawn_in(window, async move |this, cx| {
            while let Some((epoch, update)) = updates.next().await {
                if this.update_in(cx, |view, window, cx| view.apply_update(epoch, update, window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        Self {
            sidebar_open: true,
            drawer_open: true,
            drawer_tab: 0,
            file_tree: FileTree::default(),
            file_tree_scroll: UniformListScrollHandle::default(),
            composer,
            chat_scroll: ScrollHandle::new(),
            stick_bottom: true,
            link: t("link-connecting").to_string(),
            sessions: Vec::new(),
            projects: Vec::new(),
            collapsed_projects: HashSet::new(),
            owner_config: OwnerConfig::default(),
            rules: Vec::new(),
            devices: Vec::new(),
            plugins: Vec::new(),
            providers: ProviderSettings { default: None, providers: Vec::new() },
            current_usage: UsageSummary::default(),
            current_project_usage: UsageSummary::default(),
            pending_memories: Vec::new(),
            listed_memories: Vec::new(),
            daemon_version: None,
            theme_env,
            extensions: kith_protocol::extensions::SessionExtensions::default(),
            memory_edit,
            editing_memory: None,
            memory_error: None,
            current: None,
            transcript: Transcript::default(),
            tool_diffs: HashMap::new(),
            tabs: HashMap::new(),
            file_previews: HashMap::new(),
            inline_open: HashSet::new(),
            outgoing: Vec::new(),
            live,
            approval: None,
            question: None,
            settings: None,
            session_actions: None,
            epoch: 0,
            cmd_tx,
            _subscriptions: vec![enter, theme_sub],
        }
    }

    pub(super) fn current_session(&self) -> Option<&SessionSummary> {
        self.sessions.iter().find(|session| self.current.as_ref() == Some(&session.id))
    }

    fn apply_owner_config(&mut self, config: OwnerConfig, window: &mut Window, cx: &mut Context<Self>) {
        self.owner_config = config;
        super::i18n::apply_owner_locale(self.owner_config.locale.as_deref());
        self.composer.update(cx, |state, cx| state.set_placeholder(t("chat-placeholder"), window, cx));
        self.paint_saved_theme(window, cx);
    }

    fn paint_saved_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (mode, lock) = if let Some(pinned) = self.theme_env {
            (pinned, true)
        } else {
            match self.owner_config.color_mode {
                ColorMode::Light => (ThemeMode::Light, true),
                ColorMode::Dark => (ThemeMode::Dark, true),
                ColorMode::System => (ThemeMode::from(window.appearance()), false),
            }
        };
        super::apply_theme(mode, Some(window), cx, lock);
    }

    pub(super) fn set_color_mode(&mut self, mode: ColorMode, window: &mut Window, cx: &mut Context<Self>) {
        self.theme_env = None;
        self.owner_config.color_mode = mode;
        self.paint_saved_theme(window, cx);
        self.save_owner_config(false, cx);
    }

    /// Switch the current session between coding and office mode; the next turn uses it (K-158).
    pub(super) fn toggle_work_mode(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.current_session() else { return };
        let mode = match session.work_mode {
            kith_client::WorkMode::Coding => kith_client::WorkMode::Office,
            kith_client::WorkMode::Office => kith_client::WorkMode::Coding,
        };
        self.send_work_mode(session.id.clone(), mode, cx);
    }

    pub(super) fn send_work_mode(&mut self, id: SessionId, mode: kith_client::WorkMode, cx: &mut Context<Self>) {
        if self.cmd_tx.unbounded_send(UiCmd::SetWorkMode { id, mode }).is_err() {
            self.link = t("settings-link-closed").to_string();
            cx.notify();
        }
    }

    /// Reload plugin toggle rows for the current session's project and work mode.
    pub(super) fn refresh_plugins(&mut self) {
        let (project, mode) = self.plugin_scope();
        let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshPlugins { project, mode });
    }

    pub(super) fn plugin_scope(&self) -> (Option<kith_protocol::ids::ProjectId>, Option<kith_client::WorkMode>) {
        match self.current_session() {
            Some(session) => (Some(session.project_id.clone()), Some(session.work_mode)),
            None => (None, None),
        }
    }

    pub(super) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_open = !self.sidebar_open;
        cx.notify();
    }

    pub(super) fn toggle_drawer(&mut self, cx: &mut Context<Self>) {
        self.drawer_open = !self.drawer_open;
        cx.notify();
    }

    pub(super) fn show_files(&mut self, cx: &mut Context<Self>) {
        self.settings = None;
        self.drawer_open = true;
        self.drawer_tab = super::drawer::DRAWER_TAB_FILES;
        self.sync_file_tree_from_session();
        cx.notify();
    }

    pub(super) fn sync_file_tree_from_session(&mut self) {
        let cwd = self.current_session().and_then(|session| session.cwd.clone());
        self.set_file_tree_cwd(cwd.as_deref());
    }

    fn set_file_tree_cwd(&mut self, cwd: Option<&str>) {
        let root = cwd.map(str::trim).filter(|path| !path.is_empty()).map(PathBuf::from);
        self.file_tree.set_root(root);
    }

    pub(super) fn reference_file(&mut self, rel_path: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.update(cx, |state, cx| {
            let existing = state.value();
            let cursor = state.cursor();
            let snippet = super::file_tree::format_file_reference(&existing, cursor, rel_path);
            state.insert(snippet, window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    pub(super) fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = if cx.theme().is_dark() { ColorMode::Light } else { ColorMode::Dark };
        self.set_color_mode(next, window, cx);
    }

    pub(super) fn save_owner_config(&mut self, dismiss: bool, cx: &mut Context<Self>) {
        if self
            .cmd_tx
            .unbounded_send(UiCmd::SaveConfig { config: Box::new(self.owner_config.clone()), dismiss })
            .is_err()
        {
            self.link = t("settings-link-closed").to_string();
            cx.notify();
        }
    }

    pub(super) fn open_session(&mut self, id: SessionId, cx: &mut Context<Self>) {
        self.settings = None;
        self.session_actions = None;
        cx.notify();
        if self.current.as_ref() == Some(&id) {
            return;
        }
        self.epoch = self.epoch.saturating_add(1);
        self.current = Some(id.clone());
        self.reset_transcript(cx);
        self.sync_file_tree_from_session();
        let _ = self.cmd_tx.unbounded_send(UiCmd::Open { id, epoch: self.epoch });
        cx.notify();
    }

    pub(super) fn new_session(&mut self, cx: &mut Context<Self>) {
        let project = self
            .current_session()
            .and_then(|session| self.projects.iter().find(|p| p.id == session.project_id))
            .cloned();
        self.new_session_for_project(project, cx);
    }

    pub(super) fn new_session_for_project(&mut self, project: Option<Project>, cx: &mut Context<Self>) {
        self.settings = None;
        self.session_actions = None;
        self.epoch = self.epoch.saturating_add(1);
        self.current = None;
        self.reset_transcript(cx);
        self.file_tree.set_root(None);
        let _ = self.cmd_tx.unbounded_send(UiCmd::NewSession { epoch: self.epoch, project });
        cx.notify();
    }

    fn reset_transcript(&mut self, cx: &mut Context<Self>) {
        self.transcript = Transcript::default();
        self.tool_diffs.clear();
        self.outgoing.clear();
        self.live.update(cx, |state, cx| state.set_text("", cx));
        self.stick_bottom = true;
    }

    pub(super) fn tool_diff(&mut self, id: &ToolCallId, cx: &mut Context<Self>) -> Option<CachedToolDiff> {
        if let Some(cached) = self.tool_diffs.get(id) {
            return Some(cached.clone());
        }
        let line = self.transcript.tool_by_id(id)?.clone();
        let cwd = self.file_tree.root();
        let read_disk = line.output.is_none();
        let tool_diff = diff::build_tool_diff(&line.name, &line.input, cwd, line.before.as_deref(), read_disk)?;
        let files = DiffFile::parse(&tool_diff.patch).ok()?;
        let line_count = tool_diff.patch.lines().count();
        let state = cx.new(|cx| DiffState::new(files, cx));
        let cached =
            CachedToolDiff { state, additions: tool_diff.additions, deletions: tool_diff.deletions, line_count };
        self.tool_diffs.insert(id.clone(), cached.clone());
        Some(cached)
    }

    fn build_approval_diff(
        &self,
        request: &kith_protocol::permission::PermissionRequest,
        cx: &mut Context<Self>,
    ) -> Option<ApprovalDiff> {
        let line = self.transcript.tool_by_id(&request.tool_call_id)?;
        let cwd = self.file_tree.root();
        let tool_diff = diff::build_tool_diff(&request.tool, &line.input, cwd, line.before.as_deref(), true)?;
        let files = DiffFile::parse(&tool_diff.patch).ok()?;
        let state = cx.new(|cx| DiffState::new(files, cx));
        Some(ApprovalDiff { state, additions: tool_diff.additions, deletions: tool_diff.deletions })
    }

    fn sync_approval(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((dialog, form)) = &self.approval {
            if self.transcript.pending.iter().any(|req| req.id == form.read(cx).request.id) {
                return;
            }
            window.close_dialog_by_id(*dialog, cx);
            self.approval = None;
        }
        if let (Some(request), Some(session)) = (self.transcript.pending.first().cloned(), self.current.clone()) {
            let approval_diff = self.build_approval_diff(&request, cx);
            let wide = approval_diff.is_some();
            let form = cx.new(|cx| ApprovalForm::new(request, session, approval_diff, self.cmd_tx.clone(), window, cx));
            let content = form.clone();
            let dialog = window.open_dialog(cx, move |dialog, _, _| {
                let dialog = dialog
                    .title(t("permission-title"))
                    .keyboard(false)
                    .overlay_closable(false)
                    .close_button(false)
                    .child(content.clone());
                if wide { dialog.w(px(720.)) } else { dialog }
            });
            self.approval = Some((dialog, form));
        }
    }

    fn sync_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((dialog, form)) = &self.question {
            let keep = self.approval.is_none()
                && self.current.as_ref() == Some(&form.read(cx).session)
                && self.transcript.pending_questions.iter().any(|q| q.id == form.read(cx).question.id);
            if keep {
                return;
            }
            window.close_dialog_by_id(*dialog, cx);
            self.question = None;
        }
        if self.approval.is_some() {
            return;
        }
        if let (Some(question), Some(session)) =
            (self.transcript.pending_questions.first().cloned(), self.current.clone())
        {
            let form = cx.new(|cx| QuestionForm::new(question, session, self.cmd_tx.clone(), window, cx));
            let content = form.clone();
            let dialog = window.open_dialog(cx, move |dialog, _, _| {
                dialog
                    .title(t("question-title"))
                    .keyboard(false)
                    .overlay_closable(false)
                    .close_button(false)
                    .child(content.clone())
            });
            self.question = Some((dialog, form));
        }
    }

    pub(super) fn send_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        self.send_text(text, cx);
        self.composer.update(cx, |state, cx| state.set_value("", window, cx));
    }

    pub(super) fn send_text(&mut self, text: String, cx: &mut Context<Self>) {
        if text.trim().is_empty() {
            return;
        }
        self.outgoing.push(text.clone());
        let _ = self.cmd_tx.unbounded_send(UiCmd::Send(text));
        self.stick_bottom = true;
        cx.notify();
    }

    pub(super) fn prefill_composer(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.settings = None;
        self.session_actions = None;
        self.composer.update(cx, |state, cx| state.set_value(&text, window, cx));
        self.composer.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn apply_update(&mut self, epoch: u64, update: UiUpdate, window: &mut Window, cx: &mut Context<Self>) {
        if epoch != self.epoch {
            return;
        }
        match update {
            UiUpdate::ApprovalResult { id, result } => match result {
                Ok(()) => self.transcript.pending.retain(|req| req.id != id),
                Err(error) => {
                    if let Some((_, form)) = &self.approval
                        && form.read(cx).request.id == id
                    {
                        form.update(cx, |form, cx| form.failed(error, cx));
                    }
                }
            },
            UiUpdate::QuestionResult { id, result } => match result {
                Ok(()) => self.transcript.pending_questions.retain(|q| q.id != id),
                Err(error) => {
                    if let Some((_, form)) = &self.question
                        && form.read(cx).question.id == id
                    {
                        form.update(cx, |form, cx| form.failed(error, cx));
                    }
                }
            },
            UiUpdate::Mode(result) => {
                if let Some(row) = self.sessions.iter_mut().find(|row| row.id == result.session_id) {
                    row.permission_mode = result.permission_mode;
                }
                self.link.clear();
            }
            UiUpdate::Link(message) => self.link = message,
            UiUpdate::WorkMode(result) => {
                if let Some(row) = self.sessions.iter_mut().find(|row| row.id == result.session_id) {
                    row.work_mode = result.work_mode;
                }
                self.link.clear();
                if self.settings.is_some() {
                    self.refresh_plugins();
                }
            }
            UiUpdate::Project(project) => {
                if let Some(row) = self.projects.iter_mut().find(|row| row.id == project.id) {
                    *row = project;
                }
            }
            UiUpdate::Plugins(plugins) => self.plugins = plugins,
            UiUpdate::Projects(projects) => self.projects = projects,
            UiUpdate::Rules(rules) => self.rules = rules,
            UiUpdate::Devices(devices) => self.devices = devices,
            UiUpdate::DeviceIssued(result) => {
                if let Some(page) = &mut self.settings {
                    match result {
                        Ok(issued) => {
                            page.device_label.update(cx, |state, cx| state.set_value("", window, cx));
                            page.device_message = Some(
                                t_args(
                                    "settings-device-created",
                                    &[("token", kith_i18n::FluentValue::from(issued.token.as_str()))],
                                )
                                .to_string(),
                            );
                        }
                        Err(message) => page.device_message = Some(message),
                    }
                }
            }
            UiUpdate::ProviderSettings(settings) => self.providers = settings,
            UiUpdate::ProviderModelsRefreshed(result) => match result {
                Ok(settings) => {
                    self.providers = settings;
                    if let Some(page) = &mut self.settings {
                        page.provider_message = None;
                    }
                }
                Err(message) => {
                    if let Some(page) = &mut self.settings {
                        page.provider_message = Some(message);
                    }
                }
            },
            UiUpdate::ProviderSaved(result) => match result {
                Ok(settings) => {
                    self.providers = settings;
                    if let Some(page) = &mut self.settings {
                        page.provider_message = Some(t("settings-provider-saved").to_string());
                        page.api_key.update(cx, |state, cx| state.set_value("", window, cx));
                    }
                }
                Err(message) => {
                    if let Some(page) = &mut self.settings {
                        page.provider_message = Some(message);
                    }
                }
            },
            UiUpdate::SessionAction(result) => match result {
                Ok(()) => self.session_actions = None,
                Err(message) => {
                    if let Some(page) = &mut self.session_actions {
                        page.error = Some(message);
                    }
                }
            },
            UiUpdate::SessionDeleted(id) => {
                self.tabs.remove(&id);
                if self.current.as_ref() == Some(&id) {
                    self.current = None;
                    self.session_actions = None;
                }
            }
            UiUpdate::Checkpoints(checkpoints) => {
                if let Some(page) = &mut self.session_actions {
                    page.checkpoints = checkpoints;
                }
            }
            UiUpdate::CheckpointRestore(result) => match result {
                Ok(res) => {
                    if let Some(page) = &mut self.session_actions {
                        page.error = None;
                        if res.applied {
                            page.restore_preview = None;
                            page.restore_status = Some(
                                super::i18n::t_args(
                                    "session-checkpoint-restored",
                                    &[("turn", kith_i18n::FluentValue::from(u64::from(res.turn)))],
                                )
                                .to_string(),
                            );
                        } else {
                            page.restore_status = None;
                            page.restore_preview = Some(res);
                        }
                    }
                }
                Err(message) => {
                    if let Some(page) = &mut self.session_actions {
                        page.error = Some(message);
                    }
                }
            },
            UiUpdate::Extensions(extensions) => {
                self.extensions = extensions;
            }
            UiUpdate::ScopedMemories(memories) => self.listed_memories = memories,
            UiUpdate::Version(result) => {
                if let Ok(version) = result {
                    self.daemon_version = Some(version);
                }
            }
            UiUpdate::Memories(memories) => {
                if let Some(id) = &self.editing_memory
                    && !memories.iter().any(|memory| &memory.id == id)
                {
                    self.editing_memory = None;
                }
                self.pending_memories = memories;
            }
            UiUpdate::MemoryAction(result) => match result {
                Ok(()) => {
                    self.editing_memory = None;
                    self.memory_error = None;
                }
                Err(message) => self.memory_error = Some(message),
            },
            UiUpdate::ProviderTest(result) => {
                if let Some(page) = &mut self.settings {
                    page.provider_message = Some(match result {
                        Ok(result) if result.ok => t("settings-provider-connected").to_string(),
                        Ok(result) => t_args(
                            "settings-provider-failed",
                            &[("message", kith_i18n::FluentValue::from(result.message.as_str()))],
                        )
                        .to_string(),
                        Err(message) => t_args(
                            "settings-provider-failed",
                            &[("message", kith_i18n::FluentValue::from(message.as_str()))],
                        )
                        .to_string(),
                    });
                }
            }
            UiUpdate::OwnerConfig(config) => {
                self.apply_owner_config(config, window, cx);
            }
            UiUpdate::ConfigSaved { result, dismiss } => match result {
                Ok(config) => {
                    self.apply_owner_config(config, window, cx);
                    if dismiss {
                        self.settings = None;
                    }
                }
                Err(message) => {
                    if let Some(page) = &mut self.settings {
                        page.error = Some(message);
                    } else {
                        self.link = message;
                    }
                }
            },
            UiUpdate::Sessions(rows) => {
                if self.current.is_none() {
                    self.current = rows.first().map(|session| session.id.clone());
                }
                self.sessions = rows;
                self.sync_file_tree_from_session();
            }
            UiUpdate::Snapshot(snap) => {
                self.current = Some(snap.id.clone());
                if let Some(row) = self.sessions.iter_mut().find(|session| session.id == snap.id) {
                    row.model.clone_from(&snap.model);
                    row.title.clone_from(&snap.title);
                    row.cwd.clone_from(&snap.cwd);
                    row.permission_mode = snap.permission_mode;
                    row.work_mode = snap.work_mode;
                    row.status.clone_from(&snap.status);
                }
                self.current_usage = snap.usage.clone();
                self.current_project_usage = snap.project_usage.clone();
                self.set_file_tree_cwd(snap.cwd.as_deref());
                self.outgoing.clear();
                self.tool_diffs.clear();
                self.transcript.apply_snapshot(&snap);
                let draft = self.transcript.draft.clone();
                self.live.update(cx, |state, cx| state.set_text(&draft, cx));
            }
            UiUpdate::Event(env) => {
                if self.current.as_ref() != Some(&env.session_id) {
                    return;
                }
                if let kith_protocol::event::AgentEvent::SessionTitleUpdated { title } = &env.event
                    && let Some(row) = self.sessions.iter_mut().find(|row| row.id == env.session_id)
                {
                    row.title = Some(title.clone());
                }
                if let kith_protocol::event::AgentEvent::ItemCompleted {
                    item: kith_protocol::event::ItemDone::Message { message, .. },
                    ..
                } = &env.event
                {
                    transcript::take_outgoing(&mut self.outgoing, message);
                }
                self.transcript.apply_event(&env);
                if let kith_protocol::event::AgentEvent::ItemStarted {
                    item: kith_protocol::event::ItemStart::ToolCall { tool_call_id, name, input },
                    ..
                } = &env.event
                {
                    if name == "write"
                        && let Some(raw_path) = input.get("path").and_then(serde_json::Value::as_str)
                        && let Some(before) = diff::read_local_file(raw_path, self.file_tree.root())
                    {
                        self.transcript.set_tool_before(tool_call_id, before);
                    }
                    self.tool_diffs.remove(tool_call_id);
                }
                let draft = self.transcript.draft.clone();
                self.live.update(cx, |state, cx| state.set_text(&draft, cx));
            }
        }
        self.sync_approval(window, cx);
        self.sync_question(window, cx);
        self.stick_bottom = true;
        cx.notify();
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let drawer_open = self.drawer_open && self.settings.is_none();
        let center = match &self.settings {
            Some(page) => self.render_settings(page, cx),
            None => match &self.session_actions {
                Some(page) => self.render_session_actions(page, cx),
                None => self.render_main(window, cx).into_any_element(),
            },
        };
        v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(super::title_bar().child(self.render_toolbar(cx)))
            .child(
                div().flex_1().min_h_0().child(
                    h_resizable("main-split")
                        .child(
                            resizable_panel()
                                .size(px(272.))
                                .size_range(px(220.)..px(360.))
                                .fixed()
                                .visible(self.sidebar_open)
                                .child(self.render_sidebar(cx)),
                        )
                        .child(resizable_panel().size_range(px(420.)..px(4000.)).child(center))
                        .child(
                            resizable_panel()
                                .size(px(340.))
                                .size_range(px(280.)..px(560.))
                                .fixed()
                                .visible(drawer_open)
                                .child(self.render_drawer(cx)),
                        ),
                ),
            )
    }
}
