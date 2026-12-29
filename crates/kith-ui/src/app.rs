use super::approval::{ApprovalDiff, ApprovalForm, ApprovalFormParams};
use super::diff;
use super::error_ui;
use super::file_tree::FileTree;
use super::i18n::{t, t_args};
use super::live::{self, UiCmd, UiUpdate};
use super::question::QuestionForm;
use super::transcript::Transcript;
use crate::theme::{KithTheme as _, tokens};
use futures::StreamExt;
use futures::channel::mpsc::UnboundedSender;
use gpui_kit::base::{ResizeHandleContext, ResizeHandleRenderer, ResizeHandleState, Transition, transition};
use gpui_kit::component::diff::{DiffFile, DiffMode, DiffState};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::text::TextViewState;
use gpui_kit::component::{ActiveTheme as _, ThemeMode, WindowExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_client::SessionSummary;
use kith_protocol::auth::DeviceTokenSummary;
use kith_protocol::config::{ColorMode, Config, ConversationWidth, DiffLayout, DisplayPrefs};
use kith_protocol::context::SessionContext;
use kith_protocol::event::ShellJobStatus;
use kith_protocol::ids::{SessionId, ToolCallId};
use kith_protocol::memory::MemoryRecord;
use kith_protocol::message::ImageAttachment;
use kith_protocol::model::Project;
use kith_protocol::permission::PermissionRule;
use kith_protocol::provider::ProviderSettings;
use kith_protocol::usage::UsageSummary;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

fn diff_mode(layout: DiffLayout) -> DiffMode {
    match layout {
        DiffLayout::Unified => DiffMode::Unified,
        DiffLayout::Split => DiffMode::Split,
    }
}

#[derive(Clone)]
pub(super) struct CachedToolDiff {
    pub state: Entity<DiffState>,
    pub additions: usize,
    pub deletions: usize,
    pub line_count: usize,
    pub line_numbers: bool,
}

#[derive(Clone)]
pub(super) enum CachedGitDiff {
    Loading,
    Ready(CachedToolDiff),
    Binary,
    Empty,
    Unavailable,
}

/// One server file-search response shown in the drawer Files tab.
#[derive(Clone, Debug)]
pub(super) struct FileSearchOutcome {
    pub entries: Vec<kith_protocol::files::FileEntry>,
}

/// Debounce for drawer file search keystrokes before they hit the server.
pub(super) const FILE_SEARCH_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(250);

const SESSION_CACHE_CAPACITY: usize = 8;
const SESSION_CACHE_TTL_MS: f64 = 600_000.;

fn cache_now_ms() -> f64 {
    #[cfg(feature = "gpui")]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0., |elapsed| elapsed.as_secs_f64() * 1000.)
    }
    #[cfg(not(feature = "gpui"))]
    {
        js_sys::Date::now()
    }
}

struct CachedConversation {
    id: SessionId,
    saved_at: f64,
    transcript: Transcript,
    run_status: super::run_status::RunStatus,
    usage: UsageSummary,
    project_usage: UsageSummary,
    has_project: bool,
}

pub(super) struct MessageEditState {
    pub(super) index: usize,
    pub(super) entry_id: kith_protocol::ids::EntryId,
    pub(super) input: Entity<TextareaState>,
    pub(super) _sub: Subscription,
    /// Earliest active checkpoint at or after `entry_id`, if any file was modified.
    pub(super) checkpoint_id: Option<kith_protocol::ids::CheckpointId>,
}

pub struct AppView {
    initialized: bool,
    _updates: Task<()>,
    #[cfg(feature = "gpui")]
    pub(super) server: super::connection::Server,
    #[cfg(feature = "gpui")]
    pub(super) pool: Option<live::ServicePool>,
    /// Latest session list, projects, and link status of each service, by service key (K-230).
    #[cfg(feature = "gpui")]
    pub(super) service_views: std::collections::HashMap<String, super::connection::ServiceView>,
    #[cfg(feature = "gpui")]
    pub(super) services: Vec<super::connection::SavedService>,
    #[cfg(feature = "gpui")]
    pub(super) service_status: std::collections::HashMap<String, super::connection::ServiceStatus>,
    pub(super) sidebar_open: bool,
    pub(super) sidebar_width: f32,
    pub(super) drawer_open: bool,
    pub(super) drawer_width: f32,
    pub(super) drawer_tab: usize,
    pub(super) mobile: super::mobile::state::MobileState,
    /// Whether the last pointer press inside the mobile composer landed on the text editor.
    pub(super) composer_press_on_editor: bool,
    /// Conversation column width; K-190 wires this to the owner setting.
    pub(super) conversation_width: ConversationWidth,
    pub(super) file_tree: FileTree,
    pub(super) file_tree_scroll: UniformListScrollHandle,
    pub(super) composer: Entity<TextareaState>,
    /// Images picked for the next message, cleared after sending.
    pub(super) attachments: Vec<ImageAttachment>,
    /// File references pinned for the next message; each appears as `@path` text.
    pub(super) file_refs: Vec<super::attachments::FileRef>,
    /// Decoded images for composer previews and transcripts, keyed by content hash.
    pub(super) image_cache: HashMap<u64, Arc<gpui_kit::Image>>,
    /// Optional decoded app background wallpaper image.
    pub(super) wallpaper_image: Option<Arc<gpui_kit::Image>>,
    pub(super) chat_scroll: ListState,
    pub(super) conversation_layout: super::conversation::ConversationLayout,
    pub(super) conversation_inputs: Option<super::conversation::ConversationInputs>,
    pub(super) conversation_metrics: Option<(f32, bool, bool)>,
    pub(super) conversation_focus: Option<(super::conversation::RowKey, FocusHandle)>,
    pub(super) markdown_cache: HashMap<(usize, usize), Entity<TextViewState>>,
    pub(super) markdown_recency: VecDeque<(usize, usize)>,
    pub(super) history: super::history::History,
    pub(super) preview_scroll: ScrollHandle,
    pub(super) drawer_scroll: ScrollHandle,
    /// Follow the latest output while the user has not scrolled away.
    pub(super) stick_bottom: bool,
    /// Jump to the latest output on the next render even when the viewport is far above it.
    pub(super) scroll_to_bottom: bool,
    pub(super) link: String,
    pub(super) sessions: Vec<SessionSummary>,
    pub(super) archived_sessions: Vec<SessionSummary>,
    pub(super) projects: Vec<Project>,
    /// Projects folded in the sidebar (K-170).
    pub(super) collapsed_projects: HashSet<kith_protocol::ids::ProjectId>,
    /// Whether the Pinned section is folded in the sidebar.
    pub(super) collapsed_pinned: bool,
    /// Whether Kith Space is folded in the sidebar.
    pub(super) collapsed_space: bool,
    /// Whether the Projects section is folded in the sidebar.
    pub(super) collapsed_project_list: bool,
    /// Time buckets folded in the sidebar when grouping by date.
    pub(super) collapsed_time_buckets: HashSet<String>,
    /// Sidebar session groups expanded past the default preview limit.
    pub(super) expanded_session_groups: HashSet<String>,
    pub(super) config: Config,
    /// Last settings snapshot confirmed by the service. Edits update `config` only; this stays the
    /// `previous` value sent with `PUT /v1/config` so a stale edit is rejected with a conflict.
    pub(super) config_base: Config,
    /// Interface preferences of this device or browser (K-229); never taken from a service.
    pub(super) ui_prefs: super::ui_prefs::UiPrefs,
    pub(super) web_search: kith_protocol::config::WebSearchSettings,
    pub(super) rules: Vec<PermissionRule>,
    pub(super) devices: Vec<DeviceTokenSummary>,
    pub(super) devices_forbidden: bool,
    pub(super) owner_password_enabled: Option<bool>,
    pub(super) local_remote: Option<kith_protocol::remote::RemoteAccessStatus>,
    pub(super) local_remote_error: Option<String>,
    pub(super) folder_picker: Option<WeakEntity<super::remote_files::FolderPickerDialog>>,
    /// Plugins with toggle layers for the current project and work mode (K-158).
    pub(super) plugins: Vec<kith_client::PluginSummary>,
    pub(super) skills: Vec<kith_client::SkillToggleState>,
    pub(super) providers: ProviderSettings,
    pub(super) current_usage: UsageSummary,
    pub(super) current_project_usage: UsageSummary,
    pub(super) session_context: Option<SessionContext>,
    /// Recent daemon log lines for the developer-mode log viewer (K-281).
    pub(super) recent_log_lines: Vec<String>,
    pub(super) recent_log_path: Option<String>,
    pub(super) recent_log_error: Option<String>,
    pub(super) listed_memories: Vec<MemoryRecord>,
    pub(super) daemon_version: Option<String>,
    #[cfg(feature = "gpui")]
    pub(super) update_state: super::updater_ui::UpdateUiState,
    #[cfg(not(feature = "gpui"))]
    pub(super) daemon_os_id: String,
    #[cfg(not(feature = "gpui"))]
    pub(super) daemon_os: String,
    #[cfg(not(feature = "gpui"))]
    pub(super) web_local_session: bool,
    #[cfg(not(feature = "gpui"))]
    pub(super) web_active_service: Option<String>,
    #[cfg(not(feature = "gpui"))]
    pub(super) web_services: Vec<kith_protocol::services::SavedServiceSummary>,
    #[cfg(not(feature = "gpui"))]
    pub(super) web_service_status: std::collections::HashMap<String, super::connection::ServiceStatus>,
    #[cfg(not(feature = "gpui"))]
    pub(super) web_local_version: String,
    #[cfg(not(feature = "gpui"))]
    pub(super) web_local_os_id: String,
    #[cfg(not(feature = "gpui"))]
    pub(super) web_local_os: String,
    /// Set when `KITH_PROTO_THEME` pins the theme until the user changes color mode.
    theme_env: Option<ThemeMode>,
    pub(super) extensions: kith_protocol::extensions::SessionExtensions,
    pub(super) completion: super::composer_completion::ComposerCompletion,
    pub(super) memory_edit: Entity<TextareaState>,
    pub(super) editing_memory: Option<String>,
    pub(super) current: Option<SessionId>,
    /// Session whose snapshot is being fetched (K-260); drives the conversation loading state.
    pub(super) session_loading: Option<SessionId>,
    snapshot_ready: bool,
    session_cache: VecDeque<CachedConversation>,
    pub(super) history_loading: bool,
    pub(super) history_failed: bool,
    pub(super) pending_history_jump: Option<usize>,
    pub(super) history_autoload_paused: bool,
    #[cfg(feature = "gpui")]
    pub(super) dismissed_link_alerts: HashSet<String>,
    pub(super) draft_project: Option<Project>,
    pub(super) draft_git_branch: Option<String>,
    pub(super) draft_permission_mode: kith_protocol::permission::PermissionMode,
    draft_permission_overridden: bool,
    pub(super) draft_model: Option<String>,
    pub(super) select_added_project_for_draft: bool,
    pub(super) tray_tab: Option<super::chat::TrayTab>,
    pub(super) tray_expanded: Option<bool>,
    pub(super) tray_todo_scroll: ScrollHandle,
    pub(super) tray_task_scroll: ScrollHandle,
    /// The preview replaces the active tray list until dismissed.
    pub(super) expanded_task: Option<super::tasks::TaskRef>,
    pub(super) transcript: Transcript,
    pub(super) tool_diffs: HashMap<ToolCallId, CachedToolDiff>,
    /// Diffs drawn inside chat cards. They stay unified and unwrapped, so they keep their own state
    /// instead of following the diff tab's layout. Cleared together with `tool_diffs`.
    pub(super) inline_diffs: HashMap<ToolCallId, CachedToolDiff>,
    /// Main-area tabs per session (K-171); switching sessions swaps the set.
    pub(super) tabs: HashMap<SessionId, super::tabs::SessionTabs>,
    /// Read-only file previews by `(service, absolute path)`, kept while their tabs may reopen.
    pub(super) file_previews: HashMap<(String, PathBuf), Entity<gpui_kit::component::input::EditorState>>,
    /// Rendered Markdown for previews, keyed like `file_previews`. Only `.md` files get one.
    pub(super) file_preview_markdown: HashMap<(String, PathBuf), Entity<TextViewState>>,
    pub(super) document_images: Option<std::sync::Arc<super::document_images::Images>>,
    /// Explicit per-tab Markdown view mode overrides; absent entries follow `ui_prefs.markdown_default_mode`.
    pub(super) file_preview_mode: HashMap<(String, PathBuf), super::ui_prefs::MarkdownPreviewMode>,
    pub(super) queued: Vec<kith_protocol::command::QueuedMessage>,
    pub(super) queue_editor: Option<(i64, Entity<TextareaState>)>,
    pub(super) live: Entity<TextViewState>,
    /// The approval card that takes input now; other open cards wait their turn (K-173).
    pub(super) approval: Option<Entity<ApprovalForm>>,
    pub(super) question: Option<Entity<QuestionForm>>,
    /// Status line above the composer (K-174).
    pub(super) run_status: super::run_status::RunStatus,
    /// Result of the latest manual compact, shown under the conversation.
    pub(super) compact_notice: Option<(String, bool)>,
    /// Sessions whose manual compact is still in flight, including ones that are not open.
    pub(super) compacting: HashSet<SessionId>,
    /// Sessions whose manual title regeneration request is still in flight.
    pub(super) regenerating_titles: HashSet<SessionId>,
    /// Sessions whose server reported an active title generation request.
    pub(super) server_title_generating: HashSet<SessionId>,
    /// Session status before a manual compact, restored when that compact ends.
    compact_restore: HashMap<SessionId, String>,
    pub(super) has_project: bool,
    /// Session the drawer searches were last cleared for; rendering clears
    /// stale search text when the active session no longer matches.
    pub(super) drawer_search_session: Option<SessionId>,
    pub(super) git_status: Option<kith_protocol::files::GitStatus>,
    pub(super) turn_files: Option<Result<Vec<kith_protocol::files::TurnFileResult>, String>>,
    /// Turns whose result card is showing every changed file, not just the first five.
    pub(super) turn_files_expanded: HashSet<u32>,
    pub(super) turn_diffs: HashMap<(u32, String), CachedGitDiff>,
    /// Separate unified-mode diff states for inline expansion in turn summary cards.
    pub(super) turn_inline_diffs: HashMap<(u32, String), CachedGitDiff>,
    pub(super) turn_baseline: bool,
    /// Drawer file search: the bottom-bar input, its in-flight query id, and
    /// the last server result. `Some(query)` means the flat result list is
    /// showing instead of the lazy tree.
    pub(super) file_search: Entity<InputState>,
    pub(super) file_search_query: Option<String>,
    pub(super) file_search_seq: u64,
    pub(super) file_search_results: Option<Result<FileSearchOutcome, String>>,
    /// Drawer changes search: filters the already-loaded git/turn lists by
    /// path substring. Purely client-side, no request.
    pub(super) changes_search: Entity<InputState>,
    pub(super) git_diffs: HashMap<(String, bool), CachedGitDiff>,
    pub(super) session_artifacts: Vec<kith_protocol::artifact::Artifact>,
    pub(super) session_checkpoints: Vec<kith_protocol::checkpoint::CheckpointSummary>,
    pub(super) editing_message: Option<MessageEditState>,
    pub(super) all_artifacts: Vec<kith_protocol::artifact::Artifact>,
    pub(super) artifact_previews: HashMap<kith_protocol::ids::ArtifactId, super::artifacts::ArtifactPreviewState>,
    /// Rendered Markdown for text artifact previews, keyed by artifact id.
    pub(super) artifact_markdown: HashMap<kith_protocol::ids::ArtifactId, Entity<TextViewState>>,
    /// Text artifact previews shown as syntax-highlighted source.
    pub(super) artifact_editors:
        HashMap<kith_protocol::ids::ArtifactId, Entity<gpui_kit::component::input::EditorState>>,
    /// Explicit per-artifact Markdown view mode overrides; absent entries follow `ui_prefs.markdown_default_mode`.
    pub(super) artifact_preview_mode: HashMap<kith_protocol::ids::ArtifactId, super::ui_prefs::MarkdownPreviewMode>,
    pub(super) artifacts_page: Option<super::artifacts::ArtifactsPage>,
    pub(super) artifacts_search_sub: Option<Subscription>,
    pub(super) diff_mode: DiffMode,
    pub(super) diff_soft_wrap: bool,
    git_pending: bool,
    run_ticker: Option<Task<()>>,
    /// Repaints elapsed times while background tasks run without a turn (K-213).
    task_ticker: Option<Task<()>>,
    /// Periodic tick that refreshes relative sidebar timestamps and day labels (skipped in tests).
    _clock_ticker: Option<Task<()>>,
    /// Folded thinking blocks the owner opened, by message index; `usize::MAX` is the live block.
    pub(super) thinking_open: HashSet<usize>,
    pub(super) thinking_ticker: Option<Rc<std::cell::RefCell<super::prompt_cards::ThinkingTickerState>>>,
    pub(super) stream_groups_open: HashSet<String>,
    /// Explicit user expand/collapse overrides for work blocks (keyed by work group key).
    pub(super) work_groups_open: HashMap<String, bool>,
    /// Scroll handles for expanded work groups, keyed like `stream_groups_open`.
    pub(super) work_scrolls: HashMap<String, ScrollHandle>,
    /// Work blocks where the user scrolled away from the bottom while live.
    pub(super) work_scroll_detached: HashSet<String>,
    /// Persistent scroll handles for nested scrollable cards (`tool-output`, `memory-changes`, etc.).
    pub(super) card_scrolls: HashMap<String, ScrollHandle>,
    /// Resolved permission cards the owner expanded by hand; all start folded.
    pub(super) resolved_prompts_open: HashSet<String>,
    /// How long each reply thought, by message index, when measured live.
    pub(super) epoch: u64,
    pub(super) settings: Option<super::settings::SettingsPage>,
    pub(super) settings_focus: FocusHandle,
    pub(super) cmd_tx: UnboundedSender<UiCmd>,
    _subscriptions: Vec<Subscription>,
}

// Global shortcuts outlive a closed window. Keep only a weak reference to the current view.
struct ShortcutTarget {
    handle: AnyWindowHandle,
    view: WeakEntity<AppView>,
}

impl Global for ShortcutTarget {}

impl ShortcutTarget {
    fn dispatch(cx: &mut App, run: fn(&mut AppView, &mut Window, &mut Context<AppView>)) {
        let target = cx.global::<Self>();
        let handle = target.handle;
        if cx.active_window() != Some(handle) {
            return;
        }
        let view = target.view.clone();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = view.update(cx, |this, cx| run(this, window, cx));
            });
        });
    }
}

impl AppView {
    #[cfg(any(all(test, feature = "ui-tests"), not(feature = "gpui")))]
    pub(super) fn new(link: live::DaemonLink, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::init_view(link, true, window, cx)
    }

    /// Desktop entry: keep one connection per service and start on the local `kithd` (K-230).
    #[cfg(feature = "gpui")]
    pub(super) fn new_desktop(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (pool, mut service_updates) = live::spawn_pool();
        let (cmd_tx, mut cmds) = futures::channel::mpsc::unbounded();
        let forward_pool = pool.clone();
        std::thread::spawn(move || {
            while let Some(cmd) = futures::executor::block_on(futures::StreamExt::next(&mut cmds)) {
                if forward_pool.send(cmd).is_err() {
                    break;
                }
            }
        });
        let (update_tx, updates) = futures::channel::mpsc::unbounded();
        std::thread::spawn(move || {
            while let Some((service, epoch, update)) =
                futures::executor::block_on(futures::StreamExt::next(&mut service_updates))
            {
                if update_tx.unbounded_send((epoch, UiUpdate::FromService(service, Box::new(update)))).is_err() {
                    break;
                }
            }
        });
        let mut view = Self::init_view((cmd_tx, updates), true, window, cx);
        if super::updater_ui::should_auto_check(&view.ui_prefs, super::updater_ui::now_unix_secs()) {
            let _ = pool.send(UiCmd::CheckForUpdates {
                channel: view.ui_prefs.effective_update_channel(),
                etag: view.ui_prefs.update_etag.clone(),
                manual: false,
            });
        }
        view.pool = Some(pool);
        view
    }

    pub(super) fn init_view(
        (cmd_tx, mut updates): live::DaemonLink,
        first: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let composer = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 6).submit_on_enter(true));
        let memory_edit =
            cx.new(|cx| TextareaState::new(window, cx).auto_grow(6, 16).placeholder(t("memory-edit-placeholder")));
        let settings_focus = cx.focus_handle();
        let enter = cx.subscribe_in(&composer, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                this.sync_composer_completion(window, cx);
                cx.notify();
            }
            InputEvent::PressEnter { secondary: false, shift: false } => {
                if this.completion_is_open() {
                    this.confirm_completion(window, cx);
                } else {
                    this.send_message(window, cx);
                }
            }
            InputEvent::Focus => this.sync_composer_placeholder(window, cx),
            InputEvent::Blur => {
                this.close_completion(cx);
                this.sync_composer_placeholder(window, cx);
            }
            _ => {}
        });
        let file_search = cx.new(|cx| InputState::new(window, cx).placeholder(t("files-search-placeholder")));
        let file_search_sub = cx.subscribe_in(&file_search, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                this.on_file_search_edited(window, cx);
            }
        });
        let changes_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("drawer-changes-search-placeholder")));
        let changes_search_sub = cx.subscribe_in(&changes_search, window, |_this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        if first {
            if !cx.has_global::<ShortcutTarget>() {
                App::on_action(cx, |_: &super::palette::OpenPalette, cx| {
                    ShortcutTarget::dispatch(cx, Self::open_palette);
                });
                App::on_action(cx, |_: &super::palette::ToggleDrawer, cx| {
                    ShortcutTarget::dispatch(cx, |this, _, cx| this.toggle_drawer(cx));
                });
            }
            let view = cx.weak_entity();
            #[cfg(feature = "gpui")]
            super::notifications::register_click_handler(view.clone(), window.window_handle(), cx);
            cx.set_global(ShortcutTarget { handle: window.window_handle(), view });
        }
        let theme_env = super::theme_env_override();
        super::app_icon::apply(Default::default(), window);
        let initial = theme_env.unwrap_or_else(|| ThemeMode::from(window.appearance()));
        super::apply_theme(
            kith_protocol::config::AccentColor::default(),
            kith_protocol::config::EditorTheme::default(),
            initial,
            Some(window),
            cx,
            theme_env.is_some(),
        );
        let theme_view = cx.weak_entity();
        let theme_sub = window.observe_window_appearance(move |window, cx| {
            let mode = ThemeMode::from(window.appearance());
            let _ = theme_view.update(cx, |this, cx| {
                if this.theme_env.is_none() && this.ui_prefs.color_mode == ColorMode::System {
                    super::apply_theme(
                        this.ui_prefs.accent_color,
                        this.ui_prefs.display.editor_theme,
                        mode,
                        None,
                        cx,
                        false,
                    );
                    super::theme::apply_sizes(this.ui_prefs.display, cx);
                    this.sync_window_backdrop(window, cx);
                }
            });
        });
        let subscriptions = vec![enter, file_search_sub, changes_search_sub, theme_sub];
        #[cfg(feature = "gpui")]
        let subscriptions = {
            let mut subscriptions = subscriptions;
            subscriptions.push(super::window_state::observe(window, cx));
            subscriptions
        };
        let live = cx.new(|cx| TextViewState::markdown("", cx));
        let updates_task = cx.spawn_in(window, async move |this, cx| {
            while let Some((epoch, update)) = updates.next().await {
                if this.update_in(cx, |view, window, cx| view.apply_update(epoch, update, window, cx)).is_err() {
                    break;
                }
            }
        });
        #[cfg(target_family = "wasm")]
        {
            let (paste_tx, mut paste_rx) = futures::channel::mpsc::unbounded();
            cx.spawn_in(window, async move |this, cx| {
                while let Some(result) = paste_rx.next().await {
                    let _ = this.update_in(cx, |this, window, cx| this.receive_pasted_images(result, window, cx));
                }
            })
            .detach();
            let _ = super::attachments::install_web_paste_listener(paste_tx);
        }

        #[cfg(feature = "gpui")]
        let panels = super::window_state::initial_panels();
        #[cfg(feature = "gpui")]
        let (sidebar_open, sidebar_width, drawer_open, drawer_width) = (
            panels.sidebar_open,
            panels.sidebar_width.unwrap_or(tokens::SIDEBAR_WIDTH),
            panels.drawer_open,
            panels.drawer_width.unwrap_or(tokens::DRAWER_WIDTH),
        );
        #[cfg(not(feature = "gpui"))]
        let (sidebar_open, sidebar_width, drawer_open, drawer_width) =
            (true, tokens::SIDEBAR_WIDTH, false, tokens::DRAWER_WIDTH);

        let mut view = Self {
            _updates: updates_task,
            #[cfg(feature = "gpui")]
            server: super::connection::Server::startup(),
            #[cfg(feature = "gpui")]
            pool: None,
            #[cfg(feature = "gpui")]
            service_views: std::collections::HashMap::new(),
            #[cfg(feature = "gpui")]
            services: super::connection::load_services(&super::live::kith_home()),
            #[cfg(feature = "gpui")]
            service_status: std::collections::HashMap::new(),
            sidebar_open,
            sidebar_width,
            drawer_open,
            drawer_width,
            drawer_tab: 0,
            mobile: super::mobile::state::MobileState::default(),
            composer_press_on_editor: false,
            conversation_width: ConversationWidth::default(),
            file_tree: FileTree::default(),
            file_tree_scroll: UniformListScrollHandle::default(),
            composer,
            attachments: Vec::new(),
            file_refs: Vec::new(),
            image_cache: HashMap::new(),
            wallpaper_image: None,
            chat_scroll: ListState::new(0, ListAlignment::Top, px(600.)),
            conversation_layout: Default::default(),
            conversation_inputs: None,
            conversation_metrics: None,
            conversation_focus: None,
            markdown_cache: HashMap::new(),
            markdown_recency: VecDeque::new(),
            history: Default::default(),
            preview_scroll: ScrollHandle::new(),
            drawer_scroll: ScrollHandle::new(),
            stick_bottom: true,
            scroll_to_bottom: true,
            link: t("link-connecting").to_string(),
            initialized: false,
            sessions: Vec::new(),
            archived_sessions: Vec::new(),
            projects: Vec::new(),
            collapsed_projects: HashSet::new(),
            collapsed_pinned: false,
            collapsed_space: false,
            collapsed_project_list: false,
            collapsed_time_buckets: HashSet::new(),
            expanded_session_groups: HashSet::new(),
            config: Config::default(),
            config_base: Config::default(),
            ui_prefs: super::ui_prefs::load(),
            web_search: kith_protocol::config::WebSearchSettings::default(),
            rules: Vec::new(),
            devices: Vec::new(),
            devices_forbidden: false,
            owner_password_enabled: None,
            local_remote: None,
            local_remote_error: None,
            folder_picker: None,
            plugins: Vec::new(),
            skills: Vec::new(),
            providers: ProviderSettings { default: None, providers: Vec::new() },
            current_usage: UsageSummary::default(),
            current_project_usage: UsageSummary::default(),
            session_context: None,
            recent_log_lines: Vec::new(),
            recent_log_path: None,
            recent_log_error: None,
            listed_memories: Vec::new(),
            daemon_version: None,
            #[cfg(feature = "gpui")]
            update_state: super::updater_ui::UpdateUiState::Idle,
            #[cfg(not(feature = "gpui"))]
            daemon_os_id: String::new(),
            #[cfg(not(feature = "gpui"))]
            daemon_os: String::new(),
            #[cfg(not(feature = "gpui"))]
            web_local_session: false,
            #[cfg(not(feature = "gpui"))]
            web_active_service: None,
            #[cfg(not(feature = "gpui"))]
            web_services: Vec::new(),
            #[cfg(not(feature = "gpui"))]
            web_service_status: std::collections::HashMap::new(),
            #[cfg(not(feature = "gpui"))]
            web_local_version: String::new(),
            #[cfg(not(feature = "gpui"))]
            web_local_os_id: String::new(),
            #[cfg(not(feature = "gpui"))]
            web_local_os: String::new(),
            theme_env,
            extensions: kith_protocol::extensions::SessionExtensions::default(),
            completion: super::composer_completion::ComposerCompletion::default(),
            memory_edit,
            editing_memory: None,
            current: None,
            session_loading: None,
            draft_project: None,
            draft_git_branch: None,
            draft_permission_mode: kith_protocol::permission::PermissionMode::default(),
            draft_permission_overridden: false,
            draft_model: None,
            select_added_project_for_draft: false,
            tray_tab: None,
            tray_expanded: None,
            tray_todo_scroll: ScrollHandle::new(),
            tray_task_scroll: ScrollHandle::new(),
            expanded_task: None,
            transcript: Transcript::default(),
            snapshot_ready: false,
            session_cache: VecDeque::new(),
            history_loading: false,
            history_failed: false,
            pending_history_jump: None,
            history_autoload_paused: false,
            #[cfg(feature = "gpui")]
            dismissed_link_alerts: HashSet::new(),
            tool_diffs: HashMap::new(),
            inline_diffs: HashMap::new(),
            tabs: HashMap::new(),
            file_previews: HashMap::new(),
            file_preview_markdown: HashMap::new(),
            document_images: None,
            file_preview_mode: HashMap::new(),
            queued: Vec::new(),
            queue_editor: None,
            live,
            approval: None,
            question: None,
            run_status: Default::default(),
            compact_notice: None,
            compacting: HashSet::new(),
            regenerating_titles: HashSet::new(),
            server_title_generating: HashSet::new(),
            compact_restore: HashMap::new(),
            has_project: false,
            drawer_search_session: None,
            git_status: None,
            turn_files: None,
            turn_files_expanded: HashSet::new(),
            turn_diffs: HashMap::new(),
            turn_inline_diffs: HashMap::new(),
            turn_baseline: false,
            file_search,
            file_search_query: None,
            file_search_seq: 0,
            file_search_results: None,
            changes_search,
            git_diffs: HashMap::new(),
            session_artifacts: Vec::new(),
            session_checkpoints: Vec::new(),
            editing_message: None,
            all_artifacts: Vec::new(),
            artifact_previews: HashMap::new(),
            artifact_markdown: HashMap::new(),
            artifact_editors: HashMap::new(),
            artifact_preview_mode: HashMap::new(),
            artifacts_page: None,
            artifacts_search_sub: None,
            diff_mode: DiffMode::Unified,
            diff_soft_wrap: false,
            git_pending: false,
            run_ticker: None,
            task_ticker: None,
            _clock_ticker: None,
            thinking_open: HashSet::new(),
            thinking_ticker: None,
            stream_groups_open: HashSet::new(),
            work_groups_open: HashMap::new(),
            work_scrolls: HashMap::new(),
            work_scroll_detached: HashSet::new(),
            card_scrolls: HashMap::new(),
            resolved_prompts_open: HashSet::new(),
            settings: None,
            settings_focus,
            epoch: 0,
            cmd_tx,
            _subscriptions: subscriptions,
        };
        view.conversation_width = view.ui_prefs.conversation_width;
        view.wallpaper_image = view.ui_prefs.background_image.as_deref().and_then(super::wallpaper::load);
        super::app_icon::apply(view.ui_prefs.app_icon, window);
        super::i18n::apply_saved_locale(view.ui_prefs.locale.as_deref());
        view.paint_saved_theme(window, cx);
        #[cfg(not(test))]
        {
            view._clock_ticker = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(std::time::Duration::from_secs(60)).await;
                    let alive = this.update(cx, |_, cx| cx.notify()).is_ok();
                    if !alive {
                        break;
                    }
                }
            }));
        }
        view
    }

    /// Persist this device's interface preferences. A failed write is reported via the error toast.
    pub(super) fn save_ui_prefs(&mut self, window: &mut Window, cx: &mut App) {
        if let Err(message) = super::ui_prefs::save(&self.ui_prefs) {
            error_ui::push_error(message, window, cx);
        }
    }

    pub(super) fn checkpoint_for_entry(
        &self,
        entry_id: &kith_protocol::ids::EntryId,
    ) -> Option<&kith_protocol::checkpoint::CheckpointSummary> {
        self.session_checkpoints.iter().find(|cp| cp.entry_id.as_ref() == Some(entry_id))
    }

    pub(super) fn earliest_checkpoint_from_entry(
        &self,
        entry_id: &kith_protocol::ids::EntryId,
    ) -> Option<kith_protocol::ids::CheckpointId> {
        let pos = self.transcript.entries.iter().position(|entry| &entry.id == entry_id)?;
        for entry in &self.transcript.entries[pos..] {
            if let Some(cp) = self.session_checkpoints.iter().find(|cp| cp.entry_id.as_ref() == Some(&entry.id)) {
                return Some(cp.id.clone());
            }
        }
        None
    }

    pub(super) fn refresh_checkpoints(&self) {
        if let Some(id) = self.current.clone() {
            let _ = self.cmd_tx.unbounded_send(UiCmd::ListCheckpoints(id));
        }
    }

    pub(super) fn fork_from_entry(
        &mut self,
        entry_id: kith_protocol::ids::EntryId,
        before: bool,
        prompt: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.current.clone() else { return };
        if self.cmd_tx.unbounded_send(UiCmd::ForkSession { id, from_entry: Some(entry_id), before, prompt }).is_err() {
            error_ui::push_error(t("settings-link-closed"), window, cx);
        }
    }

    pub(super) fn begin_edit_message(
        &mut self,
        index: usize,
        entry_id: kith_protocol::ids::EntryId,
        initial_text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.run_status.is_running() {
            return;
        }
        let input = cx
            .new(|cx| TextareaState::new(window, cx).auto_grow(1, 8).submit_on_enter(true).default_value(initial_text));
        let sub = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { secondary: false, shift: false } => this.submit_edit_message(window, cx),
            _ => {}
        });
        let focus = input.focus_handle(cx);
        let checkpoint_id = self.earliest_checkpoint_from_entry(&entry_id);
        self.editing_message = Some(MessageEditState { index, entry_id, input, _sub: sub, checkpoint_id });
        focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn cancel_edit_message(&mut self, cx: &mut Context<Self>) {
        if self.editing_message.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn edit_message_can_submit(&self, index: usize, text: &str) -> bool {
        if self.run_status.is_running() {
            return false;
        }
        if !text.trim().is_empty() {
            return true;
        }
        self.transcript.messages.get(index).is_some_and(kith_protocol::message::Message::has_images)
    }

    pub(super) fn submit_edit_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session_id) = self.current.clone() else { return };
        let Some(edit) = self.editing_message.as_ref() else { return };
        let text = edit.input.read(cx).value().to_string();
        if !self.edit_message_can_submit(edit.index, &text) {
            return;
        }
        let entry_id = edit.entry_id.clone();
        if self
            .cmd_tx
            .unbounded_send(UiCmd::EditMessage {
                id: session_id,
                entry_id,
                text,
                restore_checkpoint: None,
                reply: None,
            })
            .is_err()
        {
            error_ui::push_error(t("settings-link-closed"), window, cx);
            return;
        }
        self.editing_message = None;
        cx.notify();
    }

    pub(super) fn submit_edit_message_with_rewind(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.editing_message.as_ref() else { return };
        let Some(checkpoint_id) = edit.checkpoint_id.clone() else { return };
        let text = edit.input.read(cx).value().to_string();
        if !self.edit_message_can_submit(edit.index, &text) {
            return;
        }
        let entry_id = edit.entry_id.clone();
        self.open_checkpoint_rewind_dialog(
            checkpoint_id,
            Some(super::session_actions::PendingEditAfterRestore { entry_id, text }),
            window,
            cx,
        );
    }

    pub(super) fn current_session(&self) -> Option<&SessionSummary> {
        self.sessions.iter().find(|session| self.current.as_ref() == Some(&session.id))
    }

    pub(super) fn active_model_spec(&self) -> Option<String> {
        let explicit = match self.current_session() {
            Some(session) => session.model.clone(),
            None => self.draft_model.clone(),
        };
        explicit
            .filter(|spec| spec.contains('/'))
            // The settings-page default model wins over the providers.toml
            // default; the server resolves new sessions the same way
            // (`config.model.default` else registry default).
            .or_else(|| self.config.model.default.clone().filter(|spec| spec.contains('/')))
            .or_else(|| self.providers.default.clone().filter(|spec| spec.contains('/')))
            .or_else(|| {
                let ready = |option: &&kith_protocol::provider::ProviderOption| {
                    option.has_key || !option.require_api_key || option.plan_account.is_some()
                };
                let pick = self
                    .providers
                    .providers
                    .iter()
                    .find(|option| option.selected && ready(option))
                    .or_else(|| self.providers.providers.iter().find(|option| ready(option)))?;
                let model = (!pick.current_model.is_empty())
                    .then(|| pick.current_model.clone())
                    .or_else(|| pick.models.first().map(|item| item.id.clone()))?;
                Some(format!("{}/{model}", pick.id))
            })
    }

    pub(super) fn active_permission_mode(&self) -> kith_protocol::permission::PermissionMode {
        self.current_session().map_or(self.draft_permission_mode, |session| session.permission_mode)
    }

    pub(super) fn set_draft_project(&mut self, project: Option<Project>, cx: &mut Context<Self>) {
        self.draft_git_branch = None;
        if let Some(project) = &project {
            let _ = self.cmd_tx.unbounded_send(UiCmd::ProjectGitStatus(project.id.clone()));
        }
        self.draft_project = project;
        self.completion.reset();
        self.refresh_draft_extensions();
        cx.notify();
    }

    pub(super) fn apply_display_prefs(&mut self, display: DisplayPrefs, cx: &mut Context<Self>) {
        let previous = std::mem::replace(&mut self.ui_prefs.display, display);
        if previous.preview_layout != display.preview_layout {
            for tabs in self.tabs.values_mut() {
                tabs.layout = None;
            }
        }
        let mode_changed = previous.diff_layout != display.diff_layout;
        let wrap_changed = previous.diff_soft_wrap != display.diff_soft_wrap;
        let mode = diff_mode(display.diff_layout);
        if mode_changed {
            self.diff_mode = mode;
            let git = self.git_diffs.values().filter_map(|entry| match entry {
                CachedGitDiff::Ready(diff) => Some(diff),
                _ => None,
            });
            for diff in self.tool_diffs.values().chain(git) {
                diff.state.update(cx, |state, cx| state.set_mode(mode, cx));
            }
        }
        if wrap_changed {
            self.diff_soft_wrap = display.diff_soft_wrap;
        }
        if let Some(form) = &self.approval
            && (mode_changed || wrap_changed || previous.diff_changes != display.diff_changes)
        {
            form.update(cx, |form, cx| {
                if mode_changed && let Some(diff) = &form.diff {
                    diff.state.update(cx, |state, cx| state.set_mode(mode, cx));
                }
                if wrap_changed {
                    form.diff_soft_wrap = display.diff_soft_wrap;
                }
                form.diff_changes = display.diff_changes;
                cx.notify();
            });
        }
    }

    fn apply_config(&mut self, config: Config, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = &self.settings {
            let previous = self.config.proxy_url.as_deref().unwrap_or_default();
            if page.proxy_url.read(cx).value().as_ref() == previous {
                let proxy = config.proxy_url.as_deref().unwrap_or_default();
                page.proxy_url.update(cx, |state, cx| state.set_value(proxy, window, cx));
            }
        }
        self.config = config.clone();
        self.config_base = config;
        if self.current.is_none() && !self.draft_permission_overridden {
            self.draft_permission_mode = self.config.permissions.mode;
        }
        self.sync_composer_placeholder(window, cx);
    }

    fn paint_saved_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (mode, lock) = if let Some(pinned) = self.theme_env {
            (pinned, true)
        } else {
            match self.ui_prefs.color_mode {
                ColorMode::Light => (ThemeMode::Light, true),
                ColorMode::Dark => (ThemeMode::Dark, true),
                ColorMode::System => {
                    // The window can still cache the forced appearance until the next native event.
                    #[cfg(target_os = "macos")]
                    let appearance = {
                        cx.set_window_appearance(None);
                        cx.window_appearance()
                    };
                    #[cfg(not(target_os = "macos"))]
                    let appearance = window.appearance();
                    (ThemeMode::from(appearance), false)
                }
            }
        };
        super::apply_theme(
            self.ui_prefs.accent_color,
            self.ui_prefs.display.editor_theme,
            mode,
            Some(window),
            cx,
            lock,
        );
        super::markdown_preview::set_mermaid_prefs(self.ui_prefs.mermaid_theme, self.ui_prefs.mermaid_edge_style, cx);
        super::theme::apply_sizes(self.ui_prefs.display, cx);
        self.sync_window_backdrop(window, cx);
    }

    pub(super) fn has_wallpaper(&self) -> bool {
        self.wallpaper_image.is_some()
    }

    pub(super) fn sidebar_blur_active(&self) -> bool {
        cfg!(feature = "gpui") && self.ui_prefs.sidebar_opacity < 100 && !self.has_wallpaper()
    }

    pub(super) fn sidebar_surface_color(&self, theme: &gpui_kit::component::Theme) -> Hsla {
        if self.has_wallpaper() || self.sidebar_blur_active() {
            theme.sidebar.opacity(f32::from(self.ui_prefs.sidebar_opacity) / 100.)
        } else {
            theme.sidebar
        }
    }

    pub(super) fn workspace_surface_color(&self, theme: &gpui_kit::component::Theme) -> Hsla {
        if self.has_wallpaper() { gpui_kit::transparent_black() } else { theme.background }
    }

    pub(super) fn sync_window_backdrop(&self, window: &Window, cx: &mut App) {
        let transparent_root = self.sidebar_blur_active();
        let transparent_sidebar = self.has_wallpaper() || self.sidebar_blur_active();
        super::theme::set_surface_transparency(transparent_root, transparent_sidebar, cx);
        #[cfg(feature = "gpui")]
        {
            window.set_background_appearance(if self.sidebar_blur_active() {
                WindowBackgroundAppearance::Blurred
            } else {
                WindowBackgroundAppearance::Opaque
            });
        }
        #[cfg(not(feature = "gpui"))]
        let _ = window;
    }

    pub(super) fn set_sidebar_opacity(&mut self, opacity: u8, window: &mut Window, cx: &mut Context<Self>) {
        if !super::ui_prefs::SIDEBAR_OPACITY_RANGE.contains(&opacity) {
            return;
        }
        self.ui_prefs.sidebar_opacity = opacity;
        self.sync_window_backdrop(window, cx);
        self.save_ui_prefs(window, cx);
        cx.notify();
    }

    pub(super) fn set_background_overlay_opacity(&mut self, opacity: u8, window: &mut Window, cx: &mut Context<Self>) {
        if !super::ui_prefs::BACKGROUND_OVERLAY_RANGE.contains(&opacity) {
            return;
        }
        self.ui_prefs.background_overlay_opacity = opacity;
        self.save_ui_prefs(window, cx);
        cx.notify();
    }

    pub(super) fn clear_wallpaper(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let previous = self.ui_prefs.background_image.take();
        super::wallpaper::clear(previous.as_deref());
        self.wallpaper_image = None;
        self.sync_window_backdrop(window, cx);
        self.save_ui_prefs(window, cx);
        cx.notify();
    }

    fn apply_saved_wallpaper(
        &mut self,
        result: Result<(String, Arc<gpui_kit::Image>), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok((name, image)) => {
                self.ui_prefs.background_image = Some(name);
                self.wallpaper_image = Some(image);
                self.sync_window_backdrop(window, cx);
                self.save_ui_prefs(window, cx);
            }
            Err(err) => {
                error_ui::push_error(err, window, cx);
            }
        }
        cx.notify();
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn pick_wallpaper(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("settings-wallpaper-pick")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let result = cx
                .background_executor()
                .spawn(async move {
                    let bytes = std::fs::read(&path).map_err(|err| err.to_string())?;
                    super::wallpaper::save(&bytes)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| this.apply_saved_wallpaper(result, window, cx));
        })
        .detach();
    }

    #[cfg(target_family = "wasm")]
    pub(super) fn pick_wallpaper(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = match web_wallpaper_picker() {
            Ok(receiver) => receiver,
            Err(err) => {
                error_ui::push_error(err, window, cx);
                cx.notify();
                return;
            }
        };
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(file)) = receiver.await else { return };
            let result = read_web_wallpaper(file).await;
            let _ = this.update_in(cx, |this, window, cx| this.apply_saved_wallpaper(result, window, cx));
        })
        .detach();
    }

    /// Show the composer placeholder only while the input is focused.
    pub(super) fn sync_composer_placeholder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self.composer.focus_handle(cx).is_focused(window);
        #[cfg(target_family = "wasm")]
        super::attachments::set_web_composer_focused(focused);
        let placeholder: SharedString = if focused { t("chat-placeholder") } else { SharedString::default() };
        self.composer.update(cx, |state, cx| state.set_placeholder(placeholder, window, cx));
        cx.notify();
    }

    pub(super) fn set_color_mode(&mut self, mode: ColorMode, window: &mut Window, cx: &mut Context<Self>) {
        self.theme_env = None;
        self.ui_prefs.color_mode = mode;
        self.paint_saved_theme(window, cx);
        self.save_ui_prefs(window, cx);
    }

    pub(super) fn set_accent_color(
        &mut self,
        accent: kith_protocol::config::AccentColor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ui_prefs.accent_color = accent;
        self.paint_saved_theme(window, cx);
        self.save_ui_prefs(window, cx);
    }

    pub(super) fn set_editor_theme(
        &mut self,
        editor_theme: kith_protocol::config::EditorTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ui_prefs.display.editor_theme = editor_theme;
        self.paint_saved_theme(window, cx);
        self.save_ui_prefs(window, cx);
    }

    /// Cache key for a file preview on the shown service.
    pub(super) fn preview_cache_key(&self, path: PathBuf) -> (String, PathBuf) {
        #[cfg(feature = "gpui")]
        {
            (live::service_key(&self.server), path)
        }
        #[cfg(not(feature = "gpui"))]
        {
            (self.web_active_service.clone().unwrap_or_default(), path)
        }
    }

    /// Sessions of the shown service.
    #[cfg(feature = "gpui")]
    pub(super) fn shown_service_sessions(&self) -> Vec<SessionSummary> {
        self.sessions.clone()
    }

    #[cfg(feature = "gpui")]
    pub(super) fn service_label(&self, key: &str) -> String {
        if key.is_empty() {
            let os_id = self.service_views.get(key).map(|view| view.os_id.as_str()).unwrap_or("");
            local_service_name(os_id)
        } else {
            self.services
                .iter()
                .find(|service| service.id == key)
                .map(|service| service.label())
                .unwrap_or_else(|| key.to_owned())
        }
    }

    #[cfg(feature = "gpui")]
    pub(super) fn capture_service_view(&self, cx: &App) -> super::connection::ServiceView {
        let sessions = self.sessions.clone();
        let cached = self.service_views.get(&live::service_key(&self.server));
        let summary = cached.is_some_and(|view| view.summary);
        let version = cached.map(|view| view.version.clone()).unwrap_or_default();
        let os_id = cached.map(|view| view.os_id.clone()).unwrap_or_default();
        let os = cached.map(|view| view.os.clone()).unwrap_or_default();
        super::connection::ServiceView {
            sessions,
            projects: self.projects.clone(),
            link: self.link.clone(),
            version,
            os_id,
            os,
            summary,
            current: self.current.clone(),
            draft: self.composer.read(cx).value().to_string(),
            draft_project: self.draft_project.clone(),
            draft_git_branch: self.draft_git_branch.clone(),
            draft_permission_mode: self.draft_permission_mode,
            draft_permission_overridden: self.draft_permission_overridden,
            draft_model: self.draft_model.clone(),
            attachments: self.attachments.clone(),
            file_refs: self.file_refs.clone(),
            tabs: self.tabs.clone(),
            collapsed_projects: self.collapsed_projects.clone(),
            collapsed_pinned: self.collapsed_pinned,
            collapsed_space: self.collapsed_space,
            collapsed_project_list: self.collapsed_project_list,
            collapsed_time_buckets: self.collapsed_time_buckets.clone(),
            expanded_session_groups: self.expanded_session_groups.clone(),
        }
    }

    #[cfg(feature = "gpui")]
    pub(super) fn restore_service_view(
        &mut self,
        view: super::connection::ServiceView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<kith_protocol::ids::SessionId> {
        let resume = view.current.clone().filter(|id| view.sessions.iter().any(|session| &session.id == id));
        self.sessions = view.sessions;
        self.server_title_generating =
            self.sessions.iter().filter(|session| session.title_generating).map(|session| session.id.clone()).collect();
        self.projects = view.projects;
        self.link = view.link;
        self.tabs = view.tabs;
        self.collapsed_projects = view.collapsed_projects;
        self.collapsed_pinned = view.collapsed_pinned;
        self.collapsed_space = view.collapsed_space;
        self.collapsed_project_list = view.collapsed_project_list;
        self.collapsed_time_buckets = view.collapsed_time_buckets;
        self.expanded_session_groups = view.expanded_session_groups;
        self.draft_project = view.draft_project;
        self.draft_git_branch = view.draft_git_branch;
        self.draft_permission_mode = view.draft_permission_mode;
        self.draft_permission_overridden = view.draft_permission_overridden;
        self.draft_model = view.draft_model;
        let attachments = view.attachments;
        let file_refs = view.file_refs;
        self.composer.update(cx, |state, cx| state.set_value(&view.draft, window, cx));
        self.settings = None;
        self.artifacts_page = None;
        self.artifacts_search_sub = None;
        self.approval = None;
        self.question = None;
        self.plugins.clear();
        self.extensions = Default::default();
        self.completion.reset();
        if self.current.is_none() {
            self.refresh_draft_extensions();
        }
        self.listed_memories.clear();
        self.editing_memory = None;
        self.config = Default::default();
        self.config_base = Default::default();
        self.providers = ProviderSettings { default: None, providers: Vec::new() };
        self.rules.clear();
        self.devices.clear();
        self.devices_forbidden = false;
        self.owner_password_enabled = None;
        #[cfg(feature = "gpui")]
        {
            self.folder_picker = None;
        }
        self.epoch = self.epoch.saturating_add(1);
        if let Some(id) = resume.clone() {
            self.current = Some(id);
            self.reset_transcript(cx);
            self.attachments = attachments;
            self.file_refs = file_refs;
            self.sync_file_tree_from_session();
        } else {
            self.current = None;
            self.session_context = None;
            self.reset_transcript(cx);
            self.attachments = attachments;
            self.file_refs = file_refs;
            self.file_tree.set_root(None);
        }
        self.reveal_tab();
        resume
    }

    /// Reload plugin toggle rows for the current session's project.
    pub(super) fn refresh_plugins(&mut self) {
        let project = self.current_session().and_then(|session| session.project_id.clone());
        let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshPlugins { project });
    }

    pub(super) fn persist_panel_state(&self) {
        #[cfg(feature = "gpui")]
        super::window_state::save_panels(super::window_state::PanelState {
            sidebar_open: self.sidebar_open,
            sidebar_width: Some(self.sidebar_width),
            drawer_open: self.drawer_open,
            drawer_width: Some(self.drawer_width),
        });
    }

    pub(super) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            return;
        }
        self.sidebar_open = !self.sidebar_open;
        self.persist_panel_state();
        self.reveal_tab();
        cx.notify();
    }

    pub(super) fn toggle_drawer(&mut self, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            return;
        }
        self.drawer_open = !self.drawer_open;
        self.persist_panel_state();
        if self.drawer_open && self.drawer_tab == super::drawer::DRAWER_TAB_FILES {
            self.sync_and_refresh_file_tree();
        }
        self.drawer_scroll.scroll_to_item(self.drawer_tab);
        self.reveal_tab();
        cx.notify();
    }

    pub(super) fn conversation_full(&self) -> bool {
        self.conversation_width == ConversationWidth::Full
    }

    pub(super) fn set_conversation_width(
        &mut self,
        width: ConversationWidth,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.conversation_width = width;
        self.ui_prefs.conversation_width = width;
        self.save_ui_prefs(window, cx);
        cx.notify();
    }

    pub(super) fn show_files(&mut self, cx: &mut Context<Self>) {
        self.settings = None;
        self.artifacts_page = None;
        self.artifacts_search_sub = None;
        self.drawer_open = true;
        self.persist_panel_state();
        self.drawer_tab = super::drawer::DRAWER_TAB_FILES;
        self.drawer_scroll.scroll_to_item(self.drawer_tab);
        self.sync_and_refresh_file_tree();
        cx.notify();
    }

    pub(super) fn sync_file_tree_from_session(&mut self) {
        let cwd = self.current_session().and_then(|session| session.cwd.clone());
        self.set_file_tree_cwd(cwd.as_deref());
    }

    /// Sync the file tree root to the active session and re-read it when the path is unchanged.
    pub(super) fn sync_and_refresh_file_tree(&mut self) {
        let cwd = self.current_session().and_then(|session| session.cwd.clone());
        let prev = self.file_tree.root().map(PathBuf::from);
        self.set_file_tree_cwd(cwd.as_deref());
        if self.file_tree.root().is_some() && self.file_tree.root() == prev.as_deref() {
            self.refresh_file_tree();
        }
    }

    pub(super) fn refresh_file_tree(&mut self) {
        if self.file_tree.root().is_none() {
            return;
        }
        self.file_tree.refresh();
        if self.file_tree.remote {
            self.load_tree("");
        }
    }

    fn refresh_file_tree_after_activity(&mut self) {
        if self.file_tree.root().is_none() {
            return;
        }
        if !self.file_tree.remote || (self.drawer_open && self.drawer_tab == super::drawer::DRAWER_TAB_FILES) {
            self.refresh_file_tree();
        }
    }

    /// Drawer file search input changed. Empty input returns to the tree;
    /// otherwise bump the sequence (invalidating older replies) and let the
    /// debounce task send the newest query. Only the latest sequence ever
    /// reaches the server, so a burst of keystrokes costs one request.
    pub(super) fn on_file_search_edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.file_search.read(cx).value().trim().to_owned();
        self.file_search_seq += 1;
        let seq = self.file_search_seq;
        if query.is_empty() {
            self.file_search_query = None;
            self.file_search_results = None;
            cx.notify();
            return;
        }
        self.file_search_query = Some(query.clone());
        let session = self.current.clone();
        let show_hidden = self.file_tree.show_hidden();
        let include_ignored = self.file_tree.include_ignored();
        let cmd_tx = self.cmd_tx.clone();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(FILE_SEARCH_DEBOUNCE).await;
            let _ = this.update_in(cx, |this, _, _| {
                if this.file_search_seq != seq || this.file_search_query.as_deref() != Some(query.as_str()) {
                    return;
                }
                if let Some(session) = session.clone() {
                    let _ = cmd_tx.unbounded_send(UiCmd::SearchFiles {
                        session,
                        query: query.clone(),
                        show_hidden,
                        include_ignored,
                        seq,
                    });
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Re-run the active file search after visibility toggles change, so the
    /// result list always matches the toggles shown in the bottom bar.
    pub(super) fn refresh_file_search(&mut self) {
        let Some(query) = self.file_search_query.clone() else { return };
        let Some(session) = self.current.clone() else { return };
        self.file_search_seq += 1;
        let seq = self.file_search_seq;
        let _ = self.cmd_tx.unbounded_send(UiCmd::SearchFiles {
            session,
            query,
            show_hidden: self.file_tree.show_hidden(),
            include_ignored: self.file_tree.include_ignored(),
            seq,
        });
    }

    /// Clear both drawer search boxes (session switch). The file-search
    /// sequence bump in `reset_transcript` already discards in-flight replies.
    pub(super) fn clear_drawer_searches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.file_search_query = None;
        self.file_search_results = None;
        self.file_search.update(cx, |state, cx| state.set_value("", window, cx));
        self.changes_search.update(cx, |state, cx| state.set_value("", window, cx));
    }

    /// Reveal a file-search directory hit in the tree: clear the search,
    /// expand every ancestor, and load anything not yet fetched.
    pub(super) fn reveal_search_dir(&mut self, rel_path: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_drawer_searches(window, cx);
        let mut parts: Vec<&str> = rel_path.split('/').collect();
        parts.pop();
        let mut prefix = String::new();
        for part in parts {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            if !self.file_tree.is_expanded(&prefix) {
                self.file_tree.toggle_dir(&prefix);
            }
            if self.file_tree.needs_load(&prefix) {
                self.load_tree(&prefix);
            }
        }
        cx.notify();
    }

    fn set_file_tree_cwd(&mut self, cwd: Option<&str>) {
        let root = cwd.map(str::trim).filter(|path| !path.is_empty()).map(PathBuf::from);
        #[cfg(feature = "gpui")]
        let remote = self.server.remote;
        #[cfg(not(feature = "gpui"))]
        let remote = true;
        if self.file_tree.remote != remote {
            self.file_tree.set_root(None);
        }
        self.file_tree.remote = remote;
        let needs_load = remote && root.is_some() && self.file_tree.root() != root.as_deref();
        self.file_tree.set_root(root);
        if needs_load {
            self.load_tree("");
        }
    }

    pub(super) fn reference_file(&mut self, rel_path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview_layout() == kith_protocol::config::PreviewLayout::Full {
            self.show_conversation(cx);
        }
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

    pub(super) fn save_config(&mut self, dismiss: bool, window: &mut Window, cx: &mut Context<Self>) {
        let cmd = UiCmd::SaveConfig {
            previous: Box::new(self.config_base.clone()),
            config: Box::new(self.config.clone()),
            dismiss,
        };
        if self.cmd_tx.unbounded_send(cmd).is_err() {
            error_ui::push_error(t("settings-link-closed"), window, cx);
            cx.notify();
        }
    }

    pub(super) fn is_saved_remote_service(&self) -> bool {
        #[cfg(feature = "gpui")]
        {
            self.server.remote
        }
        #[cfg(not(feature = "gpui"))]
        {
            self.web_active_service.is_some()
        }
    }

    pub(super) fn can_manage_services(&self) -> bool {
        #[cfg(feature = "gpui")]
        {
            true
        }
        #[cfg(not(feature = "gpui"))]
        {
            self.web_local_session
        }
    }

    #[cfg(not(feature = "gpui"))]
    pub(super) fn focus_service(&mut self, _: Option<String>, _: &mut Window, _: &mut Context<Self>) {}

    #[cfg(not(feature = "gpui"))]
    pub(super) fn open_session_on_service(
        &mut self,
        _: Option<String>,
        id: SessionId,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_session(id, cx);
    }

    #[cfg(feature = "gpui")]
    pub(super) fn acknowledge_session_error(
        &mut self,
        service_key: &str,
        session: &SessionSummary,
        window: Option<&mut Window>,
        cx: &mut App,
    ) {
        if self.ui_prefs.dismiss_session_error(
            service_key,
            session.id.as_str(),
            super::ui_prefs::SessionErrorStamp::from_summary(session),
        ) {
            if let Some(window) = window {
                self.save_ui_prefs(window, cx);
            } else {
                let _ = super::ui_prefs::save(&self.ui_prefs);
            }
        }
    }

    pub(super) fn open_session(&mut self, id: SessionId, cx: &mut Context<Self>) {
        self.settings = None;
        self.artifacts_page = None;
        self.artifacts_search_sub = None;
        self.mobile.dismiss_overlay();
        #[cfg(feature = "gpui")]
        if let Some(session) = self.sessions.iter().find(|s| s.id == id && s.status == "error").cloned() {
            self.acknowledge_session_error(&live::service_key(&self.server), &session, None, cx);
        }
        cx.notify();
        if self.current.as_ref() == Some(&id) {
            return;
        }
        self.cache_current_session();
        self.epoch = self.epoch.saturating_add(1);
        self.current = Some(id.clone());
        self.reveal_session_in_sidebar(&id);
        self.reveal_tab();
        self.reset_transcript(cx);
        let after = self.restore_cached_session(&id);
        self.session_cache.truncate(SESSION_CACHE_CAPACITY);
        let resumed = after.is_some();
        if self.file_tree.remote {
            self.file_tree.set_root(None);
        }
        let _ = self.cmd_tx.unbounded_send(UiCmd::Open { id: id.clone(), epoch: self.epoch, after });
        self.sync_file_tree_from_session();
        if resumed {
            self.refresh_session_context();
            self.refresh_git();
            self.refresh_turn_files();
            let _ = self.cmd_tx.unbounded_send(UiCmd::ListSessionArtifacts(id.clone()));
            let _ = self.cmd_tx.unbounded_send(UiCmd::ListCheckpoints(id));
        }
        cx.notify();
    }

    fn cache_current_session(&mut self) {
        let Some(id) = self.current.clone().filter(|_| self.snapshot_ready) else { return };
        let mut transcript = std::mem::take(&mut self.transcript);
        // Partial streaming text cannot be replayed after a client disconnects.
        transcript.draft.clear();
        transcript.thinking.clear();
        self.session_cache.retain(|cached| cached.id != id);
        self.session_cache.push_front(CachedConversation {
            id,
            saved_at: cache_now_ms(),
            transcript,
            run_status: self.run_status.clone(),
            usage: self.current_usage.clone(),
            project_usage: self.current_project_usage.clone(),
            has_project: self.has_project,
        });
    }

    fn restore_cached_session(&mut self, id: &SessionId) -> Option<kith_client::SessionResume> {
        let now = cache_now_ms();
        self.session_cache.retain(|cached| (0.0..SESSION_CACHE_TTL_MS).contains(&(now - cached.saved_at)));
        let index = self.session_cache.iter().position(|cached| &cached.id == id)?;
        let cached = self.session_cache.remove(index)?;
        self.transcript = cached.transcript;
        self.run_status = cached.run_status;
        if self.run_status.is_running() {
            self.transcript.process_timings.tick((now - cached.saved_at).max(0.) as i64);
        }
        self.current_usage = cached.usage;
        self.current_project_usage = cached.project_usage;
        self.has_project = cached.has_project;
        self.snapshot_ready = true;
        Some(kith_client::SessionResume {
            seq: self.transcript.last_seq,
            generation: self.transcript.generation.clone(),
        })
    }

    pub(super) fn clear_session_cache(&mut self) {
        self.session_cache.clear();
        self.snapshot_ready = false;
    }

    pub(super) fn load_older_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.history_autoload_paused = false;
        self.pending_history_jump = None;
        self.request_history(None, window, cx);
    }

    pub(super) fn jump_to_history(&mut self, message_index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.stick_bottom = false;
        self.scroll_to_bottom = false;
        self.history_autoload_paused = false;
        self.pending_history_jump = Some(message_index);
        self.history_failed = false;
        self.history.clear_hover();
        self.request_history(Some(message_index), window, cx);
    }

    fn request_history(&mut self, from: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        if self.history_loading || !self.snapshot_ready || self.session_loading.is_some() {
            return;
        }
        let (Some(session), Some(cursor)) = (self.current.clone(), self.transcript.history_cursor.clone()) else {
            return;
        };
        let from = from.filter(|&target| target < cursor.before);
        self.history_loading = self.cmd_tx.unbounded_send(UiCmd::LoadHistory { session, cursor, from }).is_ok();
        self.history_failed = !self.history_loading;
        if self.history_failed {
            error_ui::push_error(t("settings-link-closed"), window, cx);
        }
        cx.notify();
    }

    pub(super) fn new_session(&mut self, cx: &mut Context<Self>) {
        let project = self.current_session().and_then(|session| {
            session.project_id.as_ref().and_then(|id| self.projects.iter().find(|project| &project.id == id).cloned())
        });
        self.new_session_for_project(project, cx);
    }

    pub(super) fn new_session_for_project(&mut self, project: Option<Project>, cx: &mut Context<Self>) {
        self.settings = None;
        self.artifacts_page = None;
        self.artifacts_search_sub = None;
        self.mobile.dismiss_overlay();
        self.cache_current_session();
        self.session_cache.truncate(SESSION_CACHE_CAPACITY);
        self.epoch = self.epoch.saturating_add(1);
        self.current = None;
        self.session_context = None;
        self.reset_transcript(cx);
        self.file_tree.set_root(None);
        self.draft_permission_mode = self.config.permissions.mode;
        self.draft_permission_overridden = false;
        self.draft_model = None;
        let _ = self.cmd_tx.unbounded_send(UiCmd::BrowseWorkspace(self.epoch));
        self.set_draft_project(project, cx);
        cx.notify();
    }

    pub(super) fn set_draft_permission_mode(
        &mut self,
        mode: kith_protocol::permission::PermissionMode,
        cx: &mut Context<Self>,
    ) {
        self.draft_permission_mode = mode;
        self.draft_permission_overridden = true;
        cx.notify();
    }

    pub(super) fn reset_transcript(&mut self, cx: &mut Context<Self>) {
        self.session_loading = None;
        self.snapshot_ready = false;
        self.history_loading = false;
        self.history_failed = false;
        self.pending_history_jump = None;
        self.history_autoload_paused = false;
        self.reset_conversation_layout();
        self.run_status = Default::default();
        self.current_usage = Default::default();
        self.current_project_usage = Default::default();
        self.session_context = None;
        self.session_artifacts.clear();
        self.session_checkpoints.clear();
        self.editing_message = None;
        self.approval = None;
        self.question = None;
        self.has_project = false;
        self.git_status = None;
        self.turn_files = None;
        self.turn_files_expanded.clear();
        self.turn_diffs.clear();
        self.turn_inline_diffs.clear();
        self.turn_baseline = false;
        self.file_search_seq += 1;
        self.file_search_query = None;
        self.file_search_results = None;
        self.git_diffs.clear();
        self.git_pending = false;
        self.transcript = Transcript::default();
        self.clear_tool_diffs();
        self.history = Default::default();
        self.queued.clear();
        self.queue_editor = None;
        self.tray_todo_scroll = ScrollHandle::new();
        self.tray_task_scroll = ScrollHandle::new();
        self.tray_tab = None;
        self.tray_expanded = None;
        self.expanded_task = None;
        self.attachments.clear();
        self.file_refs.clear();
        self.completion.reset();
        self.live.update(cx, |state, cx| state.set_text("", cx));
        self.compact_notice = None;
        self.resolved_prompts_open.clear();
        self.stream_groups_open.clear();
        self.work_groups_open.clear();
        self.work_scrolls.clear();
        self.work_scroll_detached.clear();
        self.card_scrolls.clear();
        self.thinking_open.clear();
        self.thinking_ticker = None;
        self.stick_bottom = true;
        self.scroll_to_bottom = true;
    }

    pub(super) fn forget_tool_diff(&mut self, id: &ToolCallId) {
        self.tool_diffs.remove(id);
        self.inline_diffs.remove(id);
    }

    pub(super) fn preview_task(&mut self, task: super::tasks::TaskRef, cx: &mut Context<Self>) {
        if let super::tasks::TaskRef::Subagent(child) = &task {
            self.request_tab_data(&super::tabs::TabKind::Subagent(child.clone()));
        }
        self.tray_tab = Some(match &task {
            super::tasks::TaskRef::Todo(_) => super::chat::TrayTab::Todos,
            _ => super::chat::TrayTab::Tasks,
        });
        self.tray_expanded = Some(true);
        self.expanded_task = Some(task);
        cx.notify();
    }

    /// Ask the session's shell job to stop (K-213).
    pub(super) fn stop_shell_job(&mut self, job: String, cx: &mut Context<Self>) {
        let Some(session) = self.current.clone() else { return };
        let _ = self.cmd_tx.unbounded_send(UiCmd::StopShellJob { session, job });
        cx.notify();
    }

    /// Ask a running subagent task to stop (K-213).
    pub(super) fn stop_subagent(&mut self, child: SessionId, cx: &mut Context<Self>) {
        let Some(session) = self.current.clone() else { return };
        if child.as_str().starts_with("pending:") {
            return;
        }
        let _ = self.cmd_tx.unbounded_send(UiCmd::StopSubagent { session, child });
        cx.notify();
    }

    fn clear_tool_diffs(&mut self) {
        self.tool_diffs.clear();
        self.inline_diffs.clear();
    }

    pub(super) fn tool_diff(&mut self, id: &ToolCallId, cx: &mut Context<Self>) -> Option<CachedToolDiff> {
        if let Some(cached) = self.tool_diffs.get(id) {
            return Some(cached.clone());
        }
        let mode = self.diff_mode;
        let cached = self.build_tool_diff(id, mode, cx)?;
        self.tool_diffs.insert(id.clone(), cached.clone());
        Some(cached)
    }

    /// Diff for the chat card: side-by-side layout is only offered by the diff tab, so the card always
    /// stays unified and unwrapped and keeps no layout controls of its own.
    pub(super) fn inline_diff(&mut self, id: &ToolCallId, cx: &mut Context<Self>) -> Option<CachedToolDiff> {
        if let Some(cached) = self.inline_diffs.get(id) {
            return Some(cached.clone());
        }
        let cached = self.build_tool_diff(id, DiffMode::Unified, cx)?;
        self.inline_diffs.insert(id.clone(), cached.clone());
        Some(cached)
    }

    fn build_tool_diff(&mut self, id: &ToolCallId, mode: DiffMode, cx: &mut Context<Self>) -> Option<CachedToolDiff> {
        let line = self.transcript.tool_by_id(id)?.clone();
        let cwd = self.file_tree.root();
        let read_disk = !self.file_tree.remote && line.output.is_none();
        if self.file_tree.remote && line.name == "write" && line.before.is_none() && !line.new_file {
            return None;
        }
        let tool_diff = diff::build_tool_diff(&line.name, &line.input, cwd, line.before.as_deref(), read_disk)?;
        let files = DiffFile::parse(&tool_diff.patch).ok()?;
        let line_count = diff::rendered_row_count(&tool_diff.patch);
        let state = cx.new(|cx| {
            let mut state = DiffState::new(files, cx);
            state.set_mode(mode, cx);
            state
        });
        Some(CachedToolDiff {
            state,
            additions: tool_diff.additions,
            deletions: tool_diff.deletions,
            line_count,
            line_numbers: !line.edit_is_snippet(),
        })
    }

    pub(super) fn build_approval_diff(
        &self,
        request: &kith_protocol::permission::PermissionRequest,
        cx: &mut Context<Self>,
    ) -> Option<ApprovalDiff> {
        let line = self.transcript.tool_by_id(&request.tool_call_id)?;
        let cwd = self.file_tree.root();
        if self.file_tree.remote && line.name == "write" && line.before.is_none() && !line.new_file {
            return None;
        }
        let tool_diff =
            diff::build_tool_diff(&request.tool, &line.input, cwd, line.before.as_deref(), !self.file_tree.remote)?;
        let files = DiffFile::parse(&tool_diff.patch).ok()?;
        let mode = diff_mode(self.ui_prefs.display.diff_layout);
        let state = cx.new(|cx| {
            let mut state = DiffState::new(files, cx);
            state.set_mode(mode, cx);
            state
        });
        Some(ApprovalDiff { state, additions: tool_diff.additions, deletions: tool_diff.deletions })
    }

    /// Give the first open approval an input form; it renders inside its card in the conversation.
    fn sync_approval(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = &self.approval {
            let form = form.read(cx);
            if self.current.as_ref() == Some(&form.session)
                && self.transcript.pending.iter().any(|req| req.id == form.request.id)
            {
                return;
            }
            self.approval = None;
        }
        if let (Some(request), Some(session)) = (self.transcript.pending.first().cloned(), self.current.clone()) {
            if self.file_tree.remote
                && let Some(line) = self.transcript.tool_by_id(&request.tool_call_id)
                && line.name == "edit"
                && line.before.is_none()
                && let Some(path) = line.input.get("path").and_then(serde_json::Value::as_str)
            {
                self.load_preview(path, Some(request.tool_call_id.clone()));
            }
            let approval_diff = self.build_approval_diff(&request, cx);
            let display = self.ui_prefs.display;
            let take_focus = self.settings.is_none() && !window.has_active_dialog(cx);
            self.approval = Some(cx.new(|cx| {
                ApprovalForm::new(
                    ApprovalFormParams {
                        request,
                        session,
                        has_project: self.has_project,
                        diff: approval_diff,
                        display,
                        tx: self.cmd_tx.clone(),
                        take_focus,
                    },
                    window,
                    cx,
                )
            }));
        }
    }

    /// Questions take input once no approval is open, so one card asks at a time.
    fn sync_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = &self.question {
            let form = form.read(cx);
            let keep = self.approval.is_none()
                && self.current.as_ref() == Some(&form.session)
                && self.transcript.pending_questions.iter().any(|q| q.id == form.question.id);
            if keep {
                return;
            }
            self.question = None;
        }
        if self.approval.is_some() {
            return;
        }
        if let (Some(question), Some(session)) =
            (self.transcript.pending_questions.first().cloned(), self.current.clone())
        {
            let take_focus = self.settings.is_none() && !window.has_active_dialog(cx);
            self.question =
                Some(cx.new(|cx| QuestionForm::new(question, session, self.cmd_tx.clone(), take_focus, window, cx)));
        }
    }

    pub(super) fn refresh_git(&mut self) {
        if !self.git_pending
            && let Some(id) = self.current.clone()
            && self.file_tree.root().is_some()
        {
            self.git_pending = self.cmd_tx.unbounded_send(UiCmd::GitStatus(id)).is_ok();
        }
    }

    pub(super) fn refresh_turn_files(&self) {
        if let Some(id) = self.current.clone() {
            let _ = self.cmd_tx.unbounded_send(UiCmd::TurnFiles(id));
        }
    }

    pub(super) fn request_turn_diff(&mut self, turn: u32, path: &str) {
        let key = (turn, path.to_owned());
        if self.turn_diffs.contains_key(&key) {
            return;
        }
        self.turn_diffs.insert(key.clone(), CachedGitDiff::Loading);
        self.turn_inline_diffs.insert(key, CachedGitDiff::Loading);
        if let Some(id) = self.current.clone() {
            let _ = self.cmd_tx.unbounded_send(UiCmd::TurnFileContent { id, turn, path: path.to_owned() });
        }
    }

    pub(super) fn request_git_diff(&mut self, rel_path: &str, staged: bool) {
        let key = (rel_path.to_owned(), staged);
        self.git_diffs.entry(key).or_insert(CachedGitDiff::Loading);
        if let Some(id) = self.current.clone() {
            let _ = self.cmd_tx.unbounded_send(UiCmd::GitDiff { id, path: rel_path.to_owned(), staged });
        }
    }

    /// Mark `id` as compacting as soon as the owner asks, even when another session is open.
    pub(super) fn begin_session_compact(&mut self, id: &SessionId, cx: &mut Context<Self>) {
        self.compacting.insert(id.clone());
        if let Some(row) = self.sessions.iter_mut().find(|row| row.id == *id) {
            self.compact_restore.entry(id.clone()).or_insert_with(|| row.status.clone());
            row.status = "running".into();
        }
        if self.current.as_ref() == Some(id) {
            self.compact_notice = None;
            self.run_status.begin_compacting();
            self.sync_run_ticker(cx);
        }
        cx.notify();
    }

    /// Show the loading animation on `id`'s title until regeneration finishes or is replaced.
    pub(super) fn begin_title_regeneration(&mut self, id: &SessionId, cx: &mut Context<Self>) {
        self.regenerating_titles.insert(id.clone());
        cx.notify();
    }

    pub(super) fn is_session_title_generating(&self, id: &SessionId) -> bool {
        self.regenerating_titles.contains(id)
            || self.server_title_generating.contains(id)
            || self.sessions.iter().any(|s| &s.id == id && s.title_generating)
    }

    pub(super) fn is_summary_title_generating(&self, session: &SessionSummary) -> bool {
        session.title_generating
            || self.regenerating_titles.contains(&session.id)
            || self.server_title_generating.contains(&session.id)
    }

    pub(super) fn set_server_title_generating(&mut self, id: &SessionId, generating: bool) {
        if generating {
            self.server_title_generating.insert(id.clone());
        } else {
            self.server_title_generating.remove(id);
        }
        if let Some(row) = self.sessions.iter_mut().find(|row| &row.id == id) {
            row.title_generating = generating;
        }
    }

    fn apply_compact_finished(&mut self, session: SessionId, result: Result<kith_client::CompactResult, String>) {
        self.compacting.remove(&session);
        if let Some(previous) = self.compact_restore.remove(&session)
            && let Some(row) = self.sessions.iter_mut().find(|row| row.id == session)
        {
            row.status = previous;
        }
        if self.current.as_ref() != Some(&session) {
            return;
        }
        self.run_status.finish_compacting();
        self.compact_notice = Some(match result {
            Ok(outcome) if outcome.compacted => (
                t_args(
                    "session-compacted",
                    &[
                        ("before", kith_i18n::FluentValue::from(outcome.tokens_before)),
                        ("after", kith_i18n::FluentValue::from(outcome.tokens_after)),
                    ],
                )
                .to_string(),
                false,
            ),
            Ok(_) => (t("session-compact-empty").to_string(), false),
            Err(message) => (message, true),
        });
    }

    /// Repaint every second while a background shell job or subagent is running, so elapsed
    /// times stay current even when no turn is active (K-213).
    fn sync_task_ticker(&mut self, cx: &mut Context<Self>) {
        let running = self.transcript.shell_jobs.iter().any(|item| item.job.status == ShellJobStatus::Running)
            || self.transcript.subagents.iter().any(|run| run.status.is_running());
        if !running {
            self.task_ticker = None;
            return;
        }
        if self.task_ticker.is_some() {
            return;
        }
        self.task_ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
                let still = this
                    .update(cx, |view, cx| {
                        cx.notify();
                        view.transcript.shell_jobs.iter().any(|item| item.job.status == ShellJobStatus::Running)
                            || view.transcript.subagents.iter().any(|run| run.status.is_running())
                    })
                    .unwrap_or(false);
                if !still {
                    break;
                }
            }
        }));
    }

    /// Advance the live process clock while a turn runs.
    fn sync_run_ticker(&mut self, cx: &mut Context<Self>) {
        if !self.run_status.is_running() {
            self.run_ticker = None;
            return;
        }
        if self.run_ticker.is_some() {
            return;
        }
        self.run_ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
                let running = this
                    .update(cx, |view, cx| {
                        view.run_status.tick(1000);
                        view.transcript.process_timings.tick(1000);
                        cx.notify();
                        view.run_status.is_running()
                    })
                    .unwrap_or(false);
                if !running {
                    break;
                }
            }
        }));
    }

    /// Move keyboard focus to the active inline card, if one is visible.
    pub(super) fn focus_active_prompt(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() || window.has_active_dialog(cx) {
            return;
        }
        if let Some(form) = self.approval.clone() {
            form.update(cx, |form, cx| form.focus(window, cx));
        } else if let Some(form) = self.question.clone() {
            form.update(cx, |form, cx| form.focus(window, cx));
        }
    }

    pub(super) fn send_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value().trim().to_string();
        if text.is_empty() && self.attachments.is_empty() && self.file_refs.is_empty() {
            return;
        }
        self.completion.close();
        if self.attachments.is_empty()
            && self.file_refs.is_empty()
            && self.try_run_builtin_slash_command(&text, window, cx)
        {
            self.composer.update(cx, |state, cx| state.set_value("", window, cx));
            if crate::mobile::state::is_compact_viewport(f32::from(window.viewport_size().width)) {
                window.blur(cx);
                window.dismiss_virtual_keyboard();
            }
            cx.notify();
            return;
        }
        if !self.attachments.is_empty() && !self.current_model_supports_images() {
            error_ui::push_error(t("chat-images-unsupported"), window, cx);
            cx.notify();
            return;
        }
        let images = std::mem::take(&mut self.attachments);
        let refs = std::mem::take(&mut self.file_refs);
        let text = super::attachments::append_file_refs(text, &refs);
        self.send_text_with_images(text, images, window, cx);
        self.composer.update(cx, |state, cx| state.set_value("", window, cx));
        if crate::mobile::state::is_compact_viewport(f32::from(window.viewport_size().width)) {
            window.blur(cx);
            window.dismiss_virtual_keyboard();
        }
    }

    pub(super) fn send_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.send_text_with_images(text, Vec::new(), window, cx);
    }

    pub(super) fn send_text_with_images(
        &mut self,
        text: String,
        images: Vec<ImageAttachment>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if text.trim().is_empty() && images.is_empty() {
            return;
        }
        let cmd = match self.current.clone() {
            Some(id) => UiCmd::Send(id, text, images, self.ui_prefs.busy_mode),
            None => {
                self.epoch = self.epoch.saturating_add(1);
                UiCmd::StartSession {
                    epoch: self.epoch,
                    project: self.draft_project.clone(),
                    permission_mode: self.draft_permission_mode,
                    model: self.draft_model.clone(),
                    text,
                    images,
                }
            }
        };
        if self.cmd_tx.unbounded_send(cmd).is_err() {
            error_ui::push_error(t("settings-link-closed"), window, cx);
        }
        self.compact_notice = None;
        self.stick_bottom = true;
        self.scroll_to_bottom = true;
        cx.notify();
    }

    pub(super) fn prefill_composer(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.show_conversation(cx);
        self.composer.update(cx, |state, cx| state.set_value(&text, window, cx));
        self.composer.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    #[cfg(feature = "gpui")]
    fn record_service_link_status(&mut self, service: String, link: &str) {
        if link == t("link-connecting").as_ref() {
            self.service_status.remove(&service);
            return;
        }
        self.service_status.insert(
            service,
            if link.is_empty() {
                super::connection::ServiceStatus::Connected
            } else {
                super::connection::ServiceStatus::Failed(link.to_owned())
            },
        );
    }

    /// Route an update from the connection pool: the shown service updates the view, others only
    /// update their cached list state and status (K-230).
    #[cfg(feature = "gpui")]
    fn apply_service_update(
        &mut self,
        service: String,
        epoch: u64,
        update: UiUpdate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = live::service_key(&self.server);
        if let UiUpdate::SummaryChange { session, kind, stop_reason } = &update {
            self.notify_summary_change(&service, session, *kind, *stop_reason, window, cx);
            return;
        }
        if service == shown {
            match &update {
                UiUpdate::SummaryAvailable(available) => {
                    self.service_views.entry(service).or_default().summary = *available;
                    return;
                }
                UiUpdate::Sessions(sessions) => {
                    self.service_views.entry(service.clone()).or_default().sessions =
                        sessions.iter().filter(|session| session.archived_at.is_none()).cloned().collect();
                }
                UiUpdate::Projects(projects) => {
                    self.service_views.entry(service.clone()).or_default().projects = projects.clone();
                }
                UiUpdate::Link(link) => {
                    self.service_views.entry(service.clone()).or_default().link = link.clone();
                }
                UiUpdate::HostInfo { version, os_id, os } => {
                    let entry = self.service_views.entry(service).or_default();
                    entry.version = version.clone();
                    entry.os_id = os_id.clone();
                    entry.os = os.clone();
                    cx.notify();
                    return;
                }
                _ => {}
            }
            self.apply_update(epoch, update, window, cx);
            return;
        }
        if matches!(update, UiUpdate::RemoteAccess(_) | UiUpdate::Update(_)) {
            self.apply_update(epoch, update, window, cx);
            return;
        }
        if let UiUpdate::Sessions(sessions) = &update {
            let sessions: Vec<_> = sessions.iter().filter(|session| session.archived_at.is_none()).cloned().collect();
            #[cfg(feature = "gpui")]
            if !self.service_views.get(&service).is_some_and(|view| view.summary) {
                self.notify_service_status_changes(&service, &sessions, window, cx);
            }
        }
        let mut prefs_changed = false;
        let entry = self.service_views.entry(service.clone()).or_default();
        match update {
            UiUpdate::Sessions(sessions) => {
                entry.sessions = sessions.into_iter().filter(|session| session.archived_at.is_none()).collect();
                #[cfg(feature = "gpui")]
                {
                    prefs_changed = self.ui_prefs.prune_service_session_errors(&service, &entry.sessions);
                }
            }
            UiUpdate::Projects(projects) => entry.projects = projects,
            UiUpdate::Link(link) => {
                entry.link = link.clone();
                self.record_service_link_status(service, &link);
            }
            UiUpdate::SummaryAvailable(available) => entry.summary = available,
            UiUpdate::HostInfo { version, os_id, os } => {
                entry.version = version;
                entry.os_id = os_id;
                entry.os = os;
            }
            UiUpdate::CompactStarted(session) => {
                self.compacting.insert(session);
            }
            UiUpdate::CompactFinished { session, .. } => {
                self.compacting.remove(&session);
                self.compact_restore.remove(&session);
            }
            UiUpdate::TitleRegenerated { session, .. } => {
                self.regenerating_titles.remove(&session);
            }
            _ => {}
        }
        if prefs_changed {
            self.save_ui_prefs(window, cx);
        }
        cx.notify();
    }

    pub(super) fn apply_update(&mut self, epoch: u64, update: UiUpdate, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "gpui")]
        if let UiUpdate::FromService(service, update) = update {
            self.apply_service_update(service, epoch, *update, window, cx);
            return;
        }
        // Session snapshots and events belong to one open; list and config updates belong to the service.
        let service_update = matches!(
            update,
            UiUpdate::Sessions(_)
                | UiUpdate::Projects(_)
                | UiUpdate::Link(_)
                | UiUpdate::Error(_)
                | UiUpdate::Config(_)
                | UiUpdate::ProviderSettings(_)
                | UiUpdate::Rules(_)
                | UiUpdate::Devices(_)
                | UiUpdate::DevicesForbidden
                | UiUpdate::AuthMethods(_)
                | UiUpdate::PasswordAction(_)
                | UiUpdate::WebSearchSettings(_)
                | UiUpdate::McpConfig(_)
                | UiUpdate::McpSaved(_)
                | UiUpdate::Version(_)
                | UiUpdate::CompactStarted(_)
                | UiUpdate::CompactFinished { .. }
                | UiUpdate::TitleRegenerated { .. }
                | UiUpdate::ArchivedSessions(_)
        );
        let service_update = service_update || matches!(update, UiUpdate::HostInfo { .. });
        let service_update = service_update
            || matches!(
                update,
                UiUpdate::RemoteAccess(_)
                    | UiUpdate::LoginLink(..)
                    | UiUpdate::ProjectExtensions { .. }
                    | UiUpdate::MentionFiles { .. }
                    | UiUpdate::Browsed(kith_protocol::files::Browse::Folders { .. }, ..)
            );
        #[cfg(feature = "gpui")]
        let service_update = service_update || matches!(update, UiUpdate::Update(_));
        #[cfg(not(feature = "gpui"))]
        let service_update = service_update
            || matches!(
                update,
                UiUpdate::Services(_)
                    | UiUpdate::ServicesForbidden
                    | UiUpdate::ServiceSaved { .. }
                    | UiUpdate::ServiceDeleted(_)
                    | UiUpdate::ServiceTested { .. }
            );
        if epoch != self.epoch && !service_update {
            return;
        }
        match update {
            UiUpdate::Browsed(req, tool, result) => {
                self.receive_files(req, tool, result, window, cx);
                cx.notify();
                return;
            }
            UiUpdate::FileSearchResults { seq, result } => {
                // Stale replies (older keystrokes, previous session) are dropped.
                if seq == self.file_search_seq && self.file_search_query.is_some() {
                    self.file_search_results = Some(result);
                    cx.notify();
                }
                return;
            }
            UiUpdate::ApprovalResult { id, result } => match result {
                Ok(()) => self.transcript.pending.retain(|req| req.id != id),
                Err(error) => {
                    if let Some(form) = &self.approval
                        && form.read(cx).request.id == id
                    {
                        form.update(cx, |form, cx| form.failed(error, window, cx));
                    } else {
                        error_ui::push_error(error, window, cx);
                    }
                }
            },
            UiUpdate::QuestionResult { id, result } => match result {
                Ok(()) => self.transcript.pending_questions.retain(|q| q.id != id),
                Err(error) => {
                    if let Some(form) = &self.question
                        && form.read(cx).question.id == id
                    {
                        form.update(cx, |form, cx| form.failed(error, window, cx));
                    } else {
                        error_ui::push_error(error, window, cx);
                    }
                }
            },
            UiUpdate::RefreshGit => {
                self.refresh_git();
                return;
            }
            UiUpdate::GitStatus(id, status) => {
                if self.current.as_ref() == Some(&id) {
                    self.git_pending = false;
                    if self.git_status != status {
                        self.git_status = status;
                        self.git_diffs.clear();
                        if let Some(super::tabs::TabKind::GitDiff { rel_path, staged }) =
                            self.current_tabs().and_then(|tabs| tabs.active_tab()).cloned()
                        {
                            self.request_git_diff(&rel_path, staged);
                        }
                        cx.notify();
                    }
                }
                return;
            }
            UiUpdate::SessionContext(id, context) => {
                if self.current.as_ref() == Some(&id) {
                    self.current_usage = context.session_usage.clone();
                    self.session_context = Some(context);
                }
            }
            UiUpdate::RecentLogs(result) => match result {
                Ok(logs) => {
                    self.recent_log_lines = logs.lines;
                    self.recent_log_path = Some(logs.path);
                    self.recent_log_error = None;
                }
                Err(message) => {
                    self.recent_log_error = Some(message);
                }
            },
            UiUpdate::TurnFiles(id, result) => {
                if self.current.as_ref() == Some(&id) {
                    let previous = self
                        .turn_files
                        .as_ref()
                        .and_then(|value| value.as_ref().ok())
                        .and_then(|turns| turns.last())
                        .map(|turn| turn.turn);
                    let incoming = result.as_ref().ok().and_then(|turns| turns.last()).map(|turn| turn.turn);
                    if previous.is_none() || incoming.is_some_and(|turn| Some(turn) >= previous) {
                        self.turn_files = Some(result);
                        self.conversation_inputs = None;
                        self.chat_scroll.remeasure();
                        cx.notify();
                    }
                }
                return;
            }
            UiUpdate::TurnFileContent { session, turn, path, content } => {
                if self.current.as_ref() != Some(&session) {
                    return;
                }
                let (entry, inline_entry) = match content {
                    Some(content) if content.binary => (CachedGitDiff::Binary, CachedGitDiff::Binary),
                    Some(content) => {
                        let patch = diff::build_unified_diff(
                            &path,
                            content.before.as_deref(),
                            content.after.as_deref().unwrap_or(""),
                        );
                        match DiffFile::parse(&patch.patch) {
                            Ok(files) if !files.is_empty() => {
                                let mode = self.diff_mode;
                                let line_count = diff::rendered_row_count(&patch.patch);
                                let state = cx.new(|cx| {
                                    let mut state = DiffState::new(files, cx);
                                    state.set_mode(mode, cx);
                                    state
                                });
                                let tab_entry = CachedGitDiff::Ready(CachedToolDiff {
                                    state,
                                    additions: patch.additions,
                                    deletions: patch.deletions,
                                    line_count,
                                    line_numbers: true,
                                });
                                let inline_entry = match DiffFile::parse(&patch.patch) {
                                    Ok(inline_files) if !inline_files.is_empty() => {
                                        let inline_state = cx.new(|cx| {
                                            let mut state = DiffState::new(inline_files, cx);
                                            state.set_mode(DiffMode::Unified, cx);
                                            state
                                        });
                                        CachedGitDiff::Ready(CachedToolDiff {
                                            state: inline_state,
                                            additions: patch.additions,
                                            deletions: patch.deletions,
                                            line_count,
                                            line_numbers: true,
                                        })
                                    }
                                    _ => CachedGitDiff::Unavailable,
                                };
                                (tab_entry, inline_entry)
                            }
                            _ => (CachedGitDiff::Unavailable, CachedGitDiff::Unavailable),
                        }
                    }
                    None => (CachedGitDiff::Unavailable, CachedGitDiff::Unavailable),
                };
                let key = (turn, path);
                self.turn_diffs.insert(key.clone(), entry);
                self.turn_inline_diffs.insert(key, inline_entry);
                cx.notify();
                return;
            }
            UiUpdate::ProjectGitStatus(id, status) => {
                if self.current.is_none() && self.draft_project.as_ref().is_some_and(|project| project.id == id) {
                    let branch = status.and_then(|s| (!s.branch.is_empty()).then_some(s.branch));
                    if self.draft_git_branch != branch {
                        self.draft_git_branch = branch;
                        cx.notify();
                    }
                }
                return;
            }
            UiUpdate::AllArtifacts(items) => {
                self.all_artifacts = items;
                cx.notify();
                return;
            }
            UiUpdate::SessionArtifacts(id, items) => {
                if self.current.as_ref() == Some(&id) {
                    self.session_artifacts = items;
                    self.conversation_inputs = None;
                    self.chat_scroll.remeasure();
                    cx.notify();
                }
                return;
            }
            UiUpdate::ShellJobs(id, views) => {
                if self.current.as_ref() == Some(&id) {
                    // Replace outright: the server list is authoritative (in-memory ring),
                    // so a reconnected or second-window client converges instead of keeping
                    // stale jobs forever behind an `is_empty` guard.
                    self.transcript.shell_jobs = views.into_iter().map(super::tasks::ShellJobItem::from_view).collect();
                    cx.notify();
                }
                return;
            }
            UiUpdate::ShellJobStopped { session, result } => {
                if self.current.as_ref() == Some(&session)
                    && let Err(error) = result
                {
                    error_ui::push_error(error, window, cx);
                }
                return;
            }
            UiUpdate::Subagents(id, tasks) => {
                if self.current.as_ref() == Some(&id) {
                    // Merge running tasks reported by the server without dropping local history.
                    for task in tasks {
                        self.transcript.upsert_running_subagent(
                            task.child,
                            task.tool_call_id,
                            task.name,
                            task.task,
                            task.started_at,
                        );
                    }
                    cx.notify();
                }
                return;
            }
            UiUpdate::SubagentStopped { session, result } => {
                if self.current.as_ref() == Some(&session)
                    && let Err(error) = result
                {
                    error_ui::push_error(error, window, cx);
                }
                return;
            }
            UiUpdate::Subagent(detail) => {
                if self.current.as_ref() == Some(&detail.parent) {
                    self.transcript.subagent_details.insert(detail.child.clone(), *detail);
                    self.conversation_inputs = None;
                    self.chat_scroll.remeasure();
                    cx.notify();
                }
                return;
            }
            UiUpdate::Checkpoints(id, items) => {
                if self.current.as_ref() == Some(&id) {
                    self.session_checkpoints = items;
                    cx.notify();
                }
                return;
            }
            UiUpdate::ArtifactContent { id, result, download } => {
                match result {
                    Ok(content) => {
                        if download {
                            #[cfg(target_family = "wasm")]
                            super::artifacts::trigger_browser_download(
                                &content.file_name,
                                &content.media_type,
                                &content.bytes,
                            );
                            #[cfg(not(target_family = "wasm"))]
                            {
                                let path = std::env::temp_dir().join(&content.file_name);
                                if std::fs::write(&path, &content.bytes).is_ok() {
                                    cx.open_with_system(&path);
                                }
                            }
                        }
                        let state =
                            if let Some(format) = super::artifacts::image_format_for_media_type(&content.media_type) {
                                super::artifacts::ArtifactPreviewState::Image(std::sync::Arc::new(
                                    gpui_kit::Image::from_bytes(format, content.bytes),
                                ))
                            } else if content.media_type.starts_with("text/")
                                || content.media_type.starts_with("application/json")
                            {
                                super::artifacts::ArtifactPreviewState::Text(
                                    String::from_utf8_lossy(&content.bytes).into_owned(),
                                )
                            } else {
                                super::artifacts::ArtifactPreviewState::Binary {
                                    file_name: content.file_name,
                                    size: content.bytes.len(),
                                }
                            };
                        self.artifact_previews.insert(id, state);
                    }
                    Err(err) => {
                        self.artifact_previews.insert(id, super::artifacts::ArtifactPreviewState::Error(err));
                    }
                }
                cx.notify();
                return;
            }
            UiUpdate::FileDownloaded { path, result } => {
                match result {
                    Ok((file_name, bytes)) => {
                        #[cfg(not(target_family = "wasm"))]
                        {
                            let dir = std::env::temp_dir().join("kith-downloads");
                            let _ = std::fs::create_dir_all(&dir);
                            let target = dir.join(&file_name);
                            if std::fs::write(&target, &bytes).is_ok() {
                                cx.open_with_system(&target);
                            } else {
                                super::error_ui::push_error(
                                    t_args("files-open-missing", &[("path", path.into())]),
                                    window,
                                    cx,
                                );
                            }
                        }
                        #[cfg(target_family = "wasm")]
                        {
                            let _ = file_name;
                            let _ = bytes;
                            let _ = &path;
                        }
                    }
                    Err(err) => {
                        super::error_ui::push_error(err, window, cx);
                    }
                }
                cx.notify();
                return;
            }
            UiUpdate::FileUploaded { name, result } => {
                match result {
                    Ok(path) => self.receive_file_refs(vec![super::attachments::FileRef { name, path }], window, cx),
                    Err(err) => super::error_ui::push_error(err, window, cx),
                }
                return;
            }
            UiUpdate::GitDiff { session, path, staged, diff } => {
                if self.current.as_ref() != Some(&session) {
                    return;
                }
                let entry = match diff {
                    Some(diff) if diff.binary => CachedGitDiff::Binary,
                    Some(diff) if diff.patch.trim().is_empty() => CachedGitDiff::Empty,
                    Some(diff) => match DiffFile::parse(&diff.patch) {
                        Ok(files) if !files.is_empty() => {
                            let mode = self.diff_mode;
                            let line_count = diff::rendered_row_count(&diff.patch);
                            let state = cx.new(|cx| {
                                let mut state = DiffState::new(files, cx);
                                state.set_mode(mode, cx);
                                state
                            });
                            CachedGitDiff::Ready(CachedToolDiff {
                                state,
                                additions: diff.additions,
                                deletions: diff.deletions,
                                line_count,
                                line_numbers: true,
                            })
                        }
                        _ => CachedGitDiff::Unavailable,
                    },
                    None => CachedGitDiff::Unavailable,
                };
                self.git_diffs.insert((path, staged), entry);
                cx.notify();
                return;
            }
            UiUpdate::Mode(result) => {
                if let Some(row) = self.sessions.iter_mut().find(|row| row.id == result.session_id) {
                    row.permission_mode = result.permission_mode;
                }
                #[cfg(feature = "gpui")]
                self.record_service_link_status(live::service_key(&self.server), "");
                self.link.clear();
            }
            UiUpdate::Link(message) => {
                #[cfg(feature = "gpui")]
                self.record_service_link_status(live::service_key(&self.server), &message);
                self.link = message;
            }
            UiUpdate::Error(message) => {
                error_ui::push_error(message, window, cx);
            }
            UiUpdate::SessionLoading(id) => {
                if self.current.as_ref() == Some(&id) {
                    self.session_loading = Some(id);
                    self.snapshot_ready = false;
                    self.history_loading = false;
                    self.pending_history_jump = None;
                    self.history_autoload_paused = false;
                    cx.notify();
                }
                return;
            }
            UiUpdate::SessionLoadFailed(id) => {
                if self.current.as_ref() == Some(&id) && self.session_loading.as_ref() == Some(&id) {
                    self.session_loading = None;
                    cx.notify();
                }
                return;
            }
            UiUpdate::Created(id) => {
                self.snapshot_ready = false;
                self.current = Some(id);
            }
            UiUpdate::ComposerPrefill(text) => self.prefill_composer(text, window, cx),
            UiUpdate::StartFailed { text, images, error } => {
                error_ui::push_error(error, window, cx);
                if self.current.is_none() {
                    if self.composer.read(cx).value().trim().is_empty() && !text.is_empty() {
                        self.composer.update(cx, |state, cx| state.set_value(&text, window, cx));
                    }
                    if self.attachments.is_empty() && !images.is_empty() {
                        self.attachments = images;
                    }
                }
            }
            UiUpdate::Project(project) => {
                if self.draft_project.as_ref().is_some_and(|draft| draft.id == project.id) {
                    self.draft_project = Some(project.clone());
                }
                if let Some(row) = self.projects.iter_mut().find(|row| row.id == project.id) {
                    *row = project;
                }
            }
            UiUpdate::ProjectAdded(project) => {
                if self.select_added_project_for_draft {
                    self.select_added_project_for_draft = false;
                    if self.current.is_none() {
                        self.set_draft_project(Some(project), cx);
                    }
                }
            }
            UiUpdate::Plugins(plugins) => self.plugins = plugins,
            UiUpdate::Skills(skills) => {
                self.skills = skills;
                self.refresh_draft_extensions();
            }
            UiUpdate::McpConfig(result) => {
                if let Err(err) = &result {
                    error_ui::push_error(err.clone(), window, cx);
                }
                if let Some(page) = &mut self.settings {
                    page.mcp.apply(result);
                }
            }
            UiUpdate::McpSaved(result) => {
                if let Err(error) = &result {
                    if let Some(page) = &mut self.settings
                        && page.mcp.editing.is_some()
                    {
                        page.editor_failure = Some(error.clone());
                    } else {
                        error_ui::push_error(error.clone(), window, cx);
                    }
                }
                if let Some(page) = &mut self.settings
                    && page.mcp.finish_save(result)
                {
                    self.close_settings_editor(super::settings::dialogs::SettingsEditor::Mcp, window, cx);
                }
            }
            UiUpdate::Projects(projects) => {
                self.projects = projects;
                if let Some(selected) = self.draft_project.as_ref().map(|p| p.id.clone()) {
                    if let Some(updated) = self.projects.iter().find(|p| p.id == selected).cloned() {
                        self.draft_project = Some(updated);
                    } else {
                        self.draft_project = None;
                        self.draft_git_branch = None;
                        self.completion.reset();
                    }
                }
                if self.current.is_none() {
                    self.refresh_draft_extensions();
                }
                if let Some(page) = &mut self.settings
                    && let Some(selected) = page.project_id.as_ref()
                    && !self.projects.iter().any(|project| &project.id == selected)
                {
                    page.project_id = None;
                }
            }
            UiUpdate::Rules(rules) => self.rules = rules,
            UiUpdate::RuleSaved(result) => match result {
                Ok(()) => {
                    if let Some(page) = &mut self.settings
                        && page.rule_editor.as_ref().is_some_and(|editor| editor.saving)
                    {
                        page.rule_editor = None;
                        self.close_settings_editor(super::settings::dialogs::SettingsEditor::Rule, window, cx);
                    }
                }
                Err(message) => {
                    if let Some(page) = &mut self.settings
                        && let Some(editor) = &mut page.rule_editor
                    {
                        editor.saving = false;
                        page.editor_failure = Some(message);
                    } else {
                        error_ui::push_error(message, window, cx);
                    }
                }
            },
            UiUpdate::LoginLink(request, result) => {
                if let Some(page) = &mut self.settings
                    && page.login_link_pending == Some(request)
                {
                    page.login_link_pending = None;
                    match result {
                        Ok(link) => {
                            let expires_in = link.expires_in_seconds;
                            let expiring = link.clone();
                            cx.spawn_in(window, async move |this, cx| {
                                cx.background_executor().timer(std::time::Duration::from_secs(expires_in)).await;
                                let _ = this.update_in(cx, |view, window, cx| {
                                    if view
                                        .settings
                                        .as_ref()
                                        .is_some_and(|page| page.login_link.as_ref() == Some(&expiring))
                                    {
                                        view.clear_login_link(window, cx);
                                    }
                                });
                            })
                            .detach();
                            page.login_link = Some(link);
                        }
                        Err(message) => {
                            self.clear_login_link(window, cx);
                            error_ui::push_error(message, window, cx);
                        }
                    }
                }
            }
            UiUpdate::RemoteAccess(result) => {
                if let Some(page) = &mut self.settings {
                    page.tailscale_pending = false;
                }
                match result {
                    Ok(status) => {
                        self.local_remote = Some(status);
                        self.local_remote_error = None;
                    }
                    Err(err) if err.contains("HTTPS requires tls/") || err.contains("tls/cert.pem") => {
                        self.local_remote_error = Some(t("server-remote-tls-missing").to_string());
                    }
                    Err(err) => self.local_remote_error = Some(err),
                }
            }
            UiUpdate::Devices(devices) => {
                self.devices_forbidden = false;
                if let Some(page) = &mut self.settings
                    && let Some(issued) = &page.device_result
                    && devices.iter().any(|d| d.id == issued.device.id && d.revoked_at.is_some())
                {
                    page.device_result = None;
                }
                self.devices = devices;
            }
            UiUpdate::DevicesForbidden => {
                self.devices_forbidden = true;
                self.devices.clear();
                self.clear_login_link(window, cx);
                self.owner_password_enabled = None;
                if let Some(page) = &mut self.settings {
                    page.device_result = None;
                }
            }
            UiUpdate::AuthMethods(password_enabled) => {
                self.owner_password_enabled = Some(password_enabled);
            }
            UiUpdate::PasswordAction(result) => match result {
                Ok(enabled) => {
                    self.owner_password_enabled = Some(enabled);
                    if let Some(page) = &mut self.settings {
                        page.owner_password.update(cx, |state, cx| state.set_value("", window, cx));
                    }
                    let key = if enabled { "settings-password-saved" } else { "settings-password-cleared" };
                    error_ui::push_success_toast(t(key), None, window, cx);
                }
                Err(message) => {
                    error_ui::push_error(message, window, cx);
                }
            },
            UiUpdate::DeviceIssued(result) => match result {
                Ok(issued) => {
                    if let Some(page) = &mut self.settings {
                        page.device_label.update(cx, |state, cx| state.set_value("", window, cx));
                        page.device_result = Some(issued);
                    }
                }
                Err(message) => {
                    error_ui::push_error(message, window, cx);
                }
            },
            UiUpdate::PlanChanged(result) => match result {
                Ok((settings, key)) => {
                    self.providers = settings;
                    if let Some(page) = &mut self.settings
                        && let Some(option) = self.providers.providers.iter().find(|p| p.id == "openai")
                    {
                        page.models.openai_auth = if option.plan_account.is_some() {
                            super::model_settings::OpenAiAuthTab::Plan
                        } else {
                            super::model_settings::OpenAiAuthTab::ApiKey
                        };
                    }
                    if let Some(page) = &mut self.settings {
                        page.models.clear_status();
                    }
                    error_ui::push_success_toast(t(key), None, window, cx);
                }
                Err(message) => {
                    if let Some(page) = &mut self.settings {
                        page.models.clear_status();
                    }
                    error_ui::push_error(message, window, cx);
                }
            },
            UiUpdate::ProviderSettings(settings) => {
                self.providers = settings;
                if let Some(page) = &mut self.settings
                    && let super::model_settings::ModelView::Provider(ref id) = page.models.view
                    && !self.providers.providers.iter().any(|provider| provider.id == *id)
                {
                    page.models.return_to_overview();
                }
            }
            UiUpdate::ProviderModelsRefreshed(result) => match result {
                Ok(settings) => {
                    self.providers = settings;
                    if let Some(page) = &mut self.settings {
                        page.models.clear_status();
                    }
                }
                Err(message) => {
                    if let Some(page) = &mut self.settings {
                        page.models.clear_status();
                    }
                    error_ui::push_error(message, window, cx);
                }
            },
            UiUpdate::ProviderSaved(result) => match result {
                Ok(settings) => {
                    self.providers = settings;
                    let pending = self.settings.as_mut().and_then(|page| page.models.pending_open_provider.take());
                    if let Some(id) = pending
                        && let Some(option) = self.providers.providers.iter().find(|p| p.id == id).cloned()
                    {
                        self.close_settings_editor(super::settings::dialogs::SettingsEditor::Provider, window, cx);
                        let should_refresh = option.supports_discovery && option.has_key;
                        if let Some(page) = &mut self.settings {
                            page.models.open_provider_detail(&option, window, cx);
                            page.models.clear_status();
                        }
                        if should_refresh {
                            let _ = self.cmd_tx.unbounded_send(UiCmd::RefreshProviderModels(option.id));
                        }
                    } else if let Some(page) = &mut self.settings {
                        page.models.clear_status();
                        page.models.api_key.update(cx, |state, cx| state.set_value("", window, cx));
                    }
                    error_ui::push_success_toast(t("settings-provider-saved"), None, window, cx);
                }
                Err(message) => {
                    if let Some(page) = &mut self.settings {
                        page.models.clear_status();
                        if page.models.pending_open_provider.take().is_some() {
                            page.models.creation_error = Some(message);
                        } else {
                            error_ui::push_error(message, window, cx);
                        }
                    } else {
                        error_ui::push_error(message, window, cx);
                    }
                }
            },
            UiUpdate::ProviderDeleted(result) => match result {
                Ok(settings) => {
                    self.providers = settings;
                    if let Some(page) = &mut self.settings {
                        page.models.return_to_overview();
                    }
                }
                Err(message) => {
                    error_ui::push_error(message, window, cx);
                }
            },
            UiUpdate::SessionDeleted(id) => {
                self.session_cache.retain(|cached| cached.id != id);
                self.regenerating_titles.remove(&id);
                self.server_title_generating.remove(&id);
                self.tabs.remove(&id);
                self.sessions.retain(|s| s.id != id);
                if self.current.as_ref() == Some(&id) {
                    self.current = None;
                    self.session_context = None;
                    self.reset_transcript(cx);
                    self.file_tree.set_root(None);
                    if let Some(next) = self.sessions.first() {
                        self.open_session(next.id.clone(), cx);
                    }
                }
            }
            UiUpdate::ProjectDeleted(id) => {
                self.projects.retain(|project| project.id != id);
                self.collapsed_projects.remove(&id);
                if self.draft_project.as_ref().is_some_and(|project| project.id == id) {
                    self.draft_project = None;
                    self.draft_git_branch = None;
                }
                if let Some(page) = &mut self.settings
                    && page.project_id.as_ref() == Some(&id)
                {
                    page.project_id = None;
                    page.project_tab = super::settings::ProjectDetailTab::General;
                }
                self.sessions.retain(|s| s.project_id.as_ref() != Some(&id));
                self.regenerating_titles.retain(|sid| self.sessions.iter().any(|s| &s.id == sid));
                self.server_title_generating.retain(|sid| self.sessions.iter().any(|s| &s.id == sid));
                self.tabs.retain(|sid, _| self.sessions.iter().any(|s| &s.id == sid));
                if let Some(cur) = &self.current
                    && !self.sessions.iter().any(|s| &s.id == cur)
                {
                    self.current = None;
                    self.reset_transcript(cx);
                    self.file_tree.set_root(None);
                    if let Some(next) = self.sessions.first() {
                        self.open_session(next.id.clone(), cx);
                    }
                }
            }
            UiUpdate::Extensions(extensions) => {
                if self.current.is_some() {
                    self.extensions = extensions;
                }
            }
            UiUpdate::ProjectExtensions { project, extensions } => {
                if self.current.is_none() && self.draft_project.as_ref().map(|p| &p.id) == project.as_ref() {
                    self.extensions = extensions;
                }
            }
            UiUpdate::MentionFiles { seq, entries } => {
                if self.completion.mention_seq == seq {
                    self.completion.mention_loading = false;
                    self.completion.mention_files = entries;
                }
            }
            UiUpdate::ScopedMemories(memories) => {
                if let Some(id) = &self.editing_memory
                    && !memories.iter().any(|memory| &memory.id == id)
                {
                    self.editing_memory = None;
                    if let Some(page) = &mut self.settings {
                        page.memory_saving = false;
                    }
                    self.close_settings_editor(super::settings::dialogs::SettingsEditor::Memory, window, cx);
                }
                self.listed_memories = memories;
            }
            UiUpdate::Version(result) => {
                if let Ok(version) = result {
                    self.daemon_version = Some(version);
                }
            }
            #[cfg(feature = "gpui")]
            UiUpdate::Update(event) => {
                self.apply_update_event(*event, window, cx);
            }
            UiUpdate::HostInfo { version, os_id, os } => {
                #[cfg(feature = "gpui")]
                {
                    let key = live::service_key(&self.server);
                    let entry = self.service_views.entry(key).or_default();
                    entry.version = version;
                    entry.os_id = os_id;
                    entry.os = os;
                }
                #[cfg(not(feature = "gpui"))]
                {
                    if self.web_active_service.is_none() {
                        self.web_local_version = version.clone();
                        self.web_local_os_id = os_id.clone();
                        self.web_local_os = os.clone();
                    }
                    self.daemon_version = Some(version);
                    self.daemon_os_id = os_id;
                    self.daemon_os = os;
                }
            }
            UiUpdate::MemoryAction(id, result) => {
                if self.editing_memory.as_ref() == Some(&id)
                    && let Some(page) = &mut self.settings
                    && page.memory_saving
                {
                    page.memory_saving = false;
                    if result.is_ok() {
                        self.editing_memory = None;
                        self.close_settings_editor(super::settings::dialogs::SettingsEditor::Memory, window, cx);
                    } else {
                        page.editor_failure = result.err();
                    }
                } else if let Err(message) = result {
                    error_ui::push_error(message, window, cx);
                }
            }
            UiUpdate::ProviderTest(result) => {
                let failure = match result {
                    Ok(result) if result.ok => {
                        error_ui::push_success_toast(t("settings-provider-connected"), None, window, cx);
                        None
                    }
                    Ok(result) => Some(result.message),
                    Err(message) => Some(message),
                };
                let mut message = failure.map(|reason| {
                    t_args("settings-provider-failed", &[("message", kith_i18n::FluentValue::from(reason.as_str()))])
                });
                if let Some(page) = &mut self.settings {
                    let testing = page.models.message.is_some();
                    page.models.clear_status();
                    if testing && page.tab == super::settings_config::SettingsTab::Model {
                        page.models.test_error = message.take();
                    }
                }
                if let Some(message) = message {
                    error_ui::push_error(message, window, cx);
                }
            }
            UiUpdate::Config(config) => {
                self.apply_config(config, window, cx);
            }
            UiUpdate::WebSearchSettings(settings) => {
                self.web_search = settings;
                self.refresh_web_search_placeholder(window, cx);
            }
            UiUpdate::WebSearchSaved { result, cleared } => match result {
                Ok(settings) => {
                    self.web_search = settings;
                    self.refresh_web_search_placeholder(window, cx);
                    if let Some(page) = &mut self.settings {
                        page.search_api_key.update(cx, |state, cx| state.set_value("", window, cx));
                    }
                    let key = if cleared { "settings-web-search-cleared" } else { "settings-web-search-saved" };
                    error_ui::push_success_toast(t(key), None, window, cx);
                }
                Err(message) => {
                    error_ui::push_error(message, window, cx);
                }
            },
            UiUpdate::ProxySaveFailed { value, message } => {
                if let Some(page) = &mut self.settings
                    && page.tab == super::settings_config::SettingsTab::Network
                    && page.proxy_url.read(cx).value().trim() == value
                {
                    page.errors.report(&page.proxy_url, error_ui::diagnostic(&message), window, cx);
                } else {
                    error_ui::push_error(message, window, cx);
                }
            }
            UiUpdate::ConfigSaved { result, dismiss } => match result {
                Ok(config) => {
                    self.apply_config(config, window, cx);
                    if dismiss {
                        self.settings = None;
                    }
                }
                Err(message) => {
                    error_ui::push_error(message, window, cx);
                }
            },
            UiUpdate::Sessions(rows) => {
                self.initialized = true;
                let rows: Vec<_> = rows.into_iter().filter(|session| session.archived_at.is_none()).collect();
                #[cfg(feature = "gpui")]
                if !self.service_views.get(&live::service_key(&self.server)).is_some_and(|view| view.summary) {
                    self.notify_status_changes(&rows, window, cx);
                }
                self.sessions = rows;
                #[cfg(feature = "gpui")]
                {
                    let service_key = live::service_key(&self.server);
                    let mut prefs_changed = self.ui_prefs.prune_service_session_errors(&service_key, &self.sessions);
                    if let Some(current) = self.current.as_ref()
                        && let Some(session) = self.sessions.iter().find(|s| &s.id == current && s.status == "error")
                    {
                        prefs_changed |= self.ui_prefs.dismiss_session_error(
                            &service_key,
                            session.id.as_str(),
                            super::ui_prefs::SessionErrorStamp::from_summary(session),
                        );
                    }
                    if prefs_changed {
                        self.save_ui_prefs(window, cx);
                    }
                }
                self.server_title_generating = self
                    .sessions
                    .iter()
                    .filter(|session| session.title_generating)
                    .map(|session| session.id.clone())
                    .collect();
                self.sync_file_tree_from_session();
                self.refresh_session_context();
            }
            UiUpdate::Queue(id, rows) => {
                if self.current.as_ref() != Some(&id) || self.queued == rows {
                    return;
                }
                if self.queue_editor.as_ref().is_some_and(|(row, _)| !rows.iter().any(|m| m.id == *row)) {
                    self.queue_editor = None;
                }
                self.queued = rows;
                cx.notify();
                return;
            }
            UiUpdate::Snapshot(snap) => {
                if self.current.is_some() && self.current.as_ref() != Some(&snap.id) {
                    return;
                }
                self.current = Some(snap.id.clone());
                self.has_project = snap.project_id.is_some();
                if let Some(row) = self.sessions.iter_mut().find(|session| session.id == snap.id) {
                    row.model.clone_from(&snap.model);
                    row.title.clone_from(&snap.title);
                    row.title_generating = snap.title_generating;
                    row.cwd.clone_from(&snap.cwd);
                    row.permission_mode = snap.permission_mode;
                    row.status.clone_from(&snap.status);
                    row.pending_attention = !snap.pending_permissions.is_empty()
                        || !snap.pending_questions.is_empty()
                        || !snap.pending_memory_proposals.is_empty();
                }
                self.set_server_title_generating(&snap.id, snap.title_generating);
                self.current_usage = snap.usage.clone();
                self.current_project_usage = snap.project_usage.clone();
                self.refresh_session_context();
                self.set_file_tree_cwd(snap.cwd.as_deref());
                self.refresh_git();
                self.session_artifacts.clear();
                self.session_checkpoints.clear();
                self.editing_message = None;
                let _ = self.cmd_tx.unbounded_send(UiCmd::ListSessionArtifacts(snap.id.clone()));
                let _ = self.cmd_tx.unbounded_send(UiCmd::ListCheckpoints(snap.id.clone()));
                let _ = self.cmd_tx.unbounded_send(UiCmd::ListShellJobs(snap.id.clone()));
                let _ = self.cmd_tx.unbounded_send(UiCmd::ListSubagents(snap.id.clone()));
                self.refresh_turn_files();
                self.history = Default::default();
                self.queued.clear();
                self.queue_editor = None;
                self.clear_tool_diffs();
                self.session_loading = None;
                self.snapshot_ready = true;
                self.history_loading = false;
                self.history_failed = false;
                self.reset_conversation_layout();
                self.transcript.apply_snapshot(&snap);
                if self.file_tree.remote {
                    self.approval = None;
                    for line in self.transcript.tools.iter().rev().filter(|line| line.name == "write").take(8) {
                        self.load_before(&line.id);
                    }
                    self.refresh_preview();
                }
                if !(self.run_status.is_compacting() && snap.status == "running") {
                    self.run_status = super::run_status::RunStatus::from_status(&snap.status);
                }
                self.thinking_open.clear();
                self.work_groups_open.clear();
                self.work_scrolls.clear();
                self.work_scroll_detached.clear();
                self.card_scrolls.clear();
                self.thinking_ticker = None;
                self.resolved_prompts_open.clear();
                let draft = self.transcript.draft.clone();
                self.live.update(cx, |state, cx| state.set_text(&draft, cx));
            }
            UiUpdate::HistoryPage { session, cursor, result } => {
                if self.current.as_ref() != Some(&session)
                    || self.transcript.history_cursor.as_ref() != Some(&cursor)
                    || !self.snapshot_ready
                    || !self.history_loading
                {
                    return;
                }
                self.history_loading = false;
                match result {
                    Ok(page) => {
                        let added = page.messages.len();
                        self.chat_scroll.pause_following_tail();
                        self.stick_bottom = false;
                        self.transcript.prepend_history(page);
                        self.thinking_open =
                            self.thinking_open.drain().map(|index| index.saturating_add(added)).collect();
                        if let Some(target) = self.pending_history_jump {
                            let base = self.transcript.history_cursor.as_ref().map_or(0, |c| c.before);
                            if target < base && self.transcript.history_cursor.is_some() {
                                self.request_history(Some(target), window, cx);
                            }
                        }
                    }
                    Err(error) => {
                        self.pending_history_jump.take();
                        error_ui::push_error(error, window, cx);
                        self.history_failed = true;
                    }
                }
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
                if let kith_protocol::event::AgentEvent::SessionTitleGenerating { generating } = &env.event {
                    self.set_server_title_generating(&env.session_id, *generating);
                }
                if matches!(env.event, kith_protocol::event::AgentEvent::TurnStarted { .. }) {
                    self.thinking_ticker = None;
                }
                self.transcript.apply_event(&env);
                if env.event.is_durable() {
                    self.conversation_inputs = None;
                    self.chat_scroll.remeasure();
                }
                if matches!(env.event, kith_protocol::event::AgentEvent::TurnFilesReady { .. }) {
                    self.refresh_turn_files();
                }
                self.run_status.apply(&env.event);
                if matches!(env.event, kith_protocol::event::AgentEvent::TurnFinished { .. }) {
                    self.refresh_session_context();
                    self.refresh_git();
                    self.refresh_file_tree_after_activity();
                    let _ = self.cmd_tx.unbounded_send(UiCmd::ListSessionArtifacts(env.session_id.clone()));
                    let _ = self.cmd_tx.unbounded_send(UiCmd::ListCheckpoints(env.session_id.clone()));
                    if self.artifacts_page.is_some() {
                        let _ = self.cmd_tx.unbounded_send(UiCmd::ListAllArtifacts);
                    }
                }
                if let kith_protocol::event::AgentEvent::ArtifactsRecorded { artifacts } = &env.event {
                    if self.current.as_ref() == Some(&env.session_id) {
                        super::artifacts::merge_artifact_list(&mut self.session_artifacts, artifacts.clone());
                        // Artifacts decide whether a block gets a result card.
                        self.conversation_inputs = None;
                    }
                    if self.artifacts_page.is_some() {
                        super::artifacts::merge_artifact_list(&mut self.all_artifacts, artifacts.clone());
                    }
                }
                if let kith_protocol::event::AgentEvent::ItemCompleted {
                    item: kith_protocol::event::ItemDone::ToolCall { tool_call_id, status, .. },
                    ..
                } = &env.event
                    && !status.is_error()
                    && self
                        .transcript
                        .tool_by_id(tool_call_id)
                        .is_some_and(|line| matches!(line.name.as_str(), "write" | "edit" | "shell"))
                {
                    self.refresh_file_tree_after_activity();
                }
                if let kith_protocol::event::AgentEvent::ItemCompleted {
                    item: kith_protocol::event::ItemDone::Message { message, .. },
                    ..
                } = &env.event
                {
                    let thought = message
                        .content
                        .iter()
                        .any(|block| matches!(block, kith_protocol::message::ContentBlock::Thinking { .. }));
                    if thought {
                        self.thinking_ticker = None;
                    }
                    self.run_status.last_thinking_ms = None;
                    self.thinking_open.remove(&usize::MAX);
                }
                if let kith_protocol::event::AgentEvent::ItemStarted {
                    item: kith_protocol::event::ItemStart::ToolCall { tool_call_id, name, input },
                    ..
                } = &env.event
                {
                    if self.file_tree.remote && name == "write" {
                        self.load_before(tool_call_id);
                    }
                    if !self.file_tree.remote
                        && name == "write"
                        && let Some(raw_path) = input.get("path").and_then(serde_json::Value::as_str)
                        && let Some(before) = diff::read_local_file(raw_path, self.file_tree.root())
                    {
                        self.transcript.set_tool_before(tool_call_id, before);
                    }
                    self.forget_tool_diff(tool_call_id);
                }
                let draft = self.transcript.draft.clone();
                self.live.update(cx, |state, cx| state.set_text(&draft, cx));
                #[cfg(feature = "gpui")]
                self.notify_event(&env, window, cx);
            }
            UiUpdate::ArchivedSessions(rows) => self.archived_sessions = rows,
            UiUpdate::CompactStarted(session) => self.begin_session_compact(&session, cx),
            UiUpdate::TitleRegenerated { session, result } => {
                self.regenerating_titles.remove(&session);
                if let Err(error) = result {
                    error_ui::push_error(error, window, cx);
                }
            }
            UiUpdate::CompactFinished { session, result } => {
                let reload =
                    self.current.as_ref() == Some(&session) && matches!(&result, Ok(outcome) if outcome.compacted);
                if matches!(&result, Ok(outcome) if outcome.compacted) {
                    self.session_cache.retain(|cached| cached.id != session);
                }
                self.apply_compact_finished(session.clone(), result);
                if reload {
                    self.snapshot_ready = false;
                    let _ = self.cmd_tx.unbounded_send(UiCmd::Open { id: session, epoch: self.epoch, after: None });
                }
            }
            #[cfg(feature = "gpui")]
            UiUpdate::SummaryAvailable(_) | UiUpdate::SummaryChange { .. } | UiUpdate::FromService(_, _) => {}
            #[cfg(not(feature = "gpui"))]
            UiUpdate::Services(services) => {
                self.web_local_session = true;
                self.web_services = services;
            }
            #[cfg(not(feature = "gpui"))]
            UiUpdate::ServicesForbidden => {
                self.web_local_session = false;
                self.web_services.clear();
            }
            #[cfg(not(feature = "gpui"))]
            UiUpdate::ServiceSaved { revision, result } => {
                match result {
                    Ok(saved) => {
                        if self.web_active_service.as_deref() == Some(saved.id.as_str()) {
                            self.clear_session_cache();
                        }
                        self.web_service_status.insert(saved.id.clone(), super::connection::ServiceStatus::Connected);
                        if self.settings.as_ref().is_some_and(|page| {
                            page.connection.revision == revision && page.connection.dialog.is_some()
                        }) {
                            self.close_service_dialog(window, cx);
                            error_ui::push_success_toast(t("settings-provider-connected"), None, window, cx);
                        }
                    }
                    Err(error) => {
                        if let Some(page) = self.settings.as_mut()
                            && page.connection.revision == revision
                            && page.connection.dialog.is_some()
                        {
                            page.connection.busy = false;
                            page.connection.failure = Some(error);
                        }
                    }
                }
            }
            #[cfg(not(feature = "gpui"))]
            UiUpdate::ServiceDeleted(result) => match result {
                Ok(id) => {
                    self.web_service_status.remove(&id);
                    if self.web_active_service.as_deref() == Some(id.as_str()) {
                        self.switch_server(None, window, cx);
                    } else if self
                        .settings
                        .as_ref()
                        .is_some_and(|page| page.connection.editing.as_deref() == Some(id.as_str()))
                    {
                        self.close_service_dialog(window, cx);
                    }
                }
                Err(error) => {
                    error_ui::push_error(error, window, cx);
                }
            },
            #[cfg(not(feature = "gpui"))]
            UiUpdate::ServiceTested { key, result } => {
                if let Some(revision) = key.strip_prefix("__form__").and_then(|v| v.parse::<u64>().ok()) {
                    if let Some(page) = self.settings.as_mut()
                        && page.connection.revision == revision
                        && page.connection.dialog.is_some()
                    {
                        page.connection.busy = false;
                        match result {
                            Ok(()) => {
                                error_ui::push_success_toast(t("settings-provider-connected"), None, window, cx);
                            }
                            Err(err) => {
                                page.connection.failure = Some(err);
                            }
                        }
                    }
                } else {
                    let label = self
                        .web_services
                        .iter()
                        .find(|s| s.id == key)
                        .map_or_else(|| self.web_local_service_label(), |s| s.label());
                    let status = match result {
                        Ok(()) => {
                            error_ui::push_success_toast(t("server-test-success"), Some(label.into()), window, cx);
                            super::connection::ServiceStatus::Connected
                        }
                        Err(err) => {
                            if self
                                .settings
                                .as_ref()
                                .is_none_or(|page| page.tab != super::settings_config::SettingsTab::Connection)
                            {
                                error_ui::push_titled_error(
                                    format!("{}: {label}", t("server-test-failed")),
                                    err.clone(),
                                    window,
                                    cx,
                                );
                            }
                            super::connection::ServiceStatus::Failed(err)
                        }
                    };
                    self.web_service_status.insert(key, status);
                }
            }
        }
        self.sync_approval(window, cx);
        self.sync_question(window, cx);
        self.sync_run_ticker(cx);
        self.sync_task_ticker(cx);
        cx.notify();
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        #[cfg(target_family = "wasm")]
        sync_web_page_background(theme.background);
        let radii = gpui_kit::component::window_corner_radii(window, cx);
        let has_wallpaper = self.has_wallpaper();
        let transparent_chrome = has_wallpaper || self.sidebar_blur_active();
        let sidebar_bg = self.sidebar_surface_color(&theme);
        let workspace_bg = self.workspace_surface_color(&theme);
        let root_bg = if transparent_chrome { gpui_kit::transparent_black() } else { theme.background };
        let mut root = v_flex()
            .id("app-root")
            .relative()
            .size_full()
            .rounded_tl(radii.top_left)
            .rounded_tr(radii.top_right)
            .rounded_bl(radii.bottom_left)
            .rounded_br(radii.bottom_right)
            .bg(root_bg)
            .text_sm()
            .text_color(theme.foreground);
        if let Some(wallpaper) = self.wallpaper_image.clone() {
            let scrim_opacity = f32::from(self.ui_prefs.background_overlay_opacity) / 100.;
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .overflow_hidden()
                    .rounded_tl(radii.top_left)
                    .rounded_tr(radii.top_right)
                    .rounded_bl(radii.bottom_left)
                    .rounded_br(radii.bottom_right)
                    .child(
                        div()
                            .id("app-wallpaper-image")
                            .test_support()
                            .absolute()
                            .inset_0()
                            .child(img(wallpaper).size_full().object_fit(ObjectFit::Cover)),
                    )
                    .child(
                        div()
                            .id("app-wallpaper-scrim")
                            .test_support()
                            .absolute()
                            .inset_0()
                            .bg(theme.background.opacity(scrim_opacity)),
                    ),
            );
        }
        #[cfg(feature = "gpui")]
        if super::chrome::SEPARATE_BAR {
            let bar_root_bg = if transparent_chrome { gpui_kit::transparent_black() } else { theme.sidebar };
            root = root.bg(bar_root_bg).child(self.window_bar(window, cx));
        }
        let viewport_width = window.viewport_size().width.as_f32();
        if super::mobile::state::is_compact_viewport(viewport_width) {
            root = root.child(self.render_mobile_shell(window, cx));
            #[cfg(target_family = "wasm")]
            {
                root = root.child(web_ime_anchor());
            }
            return root;
        }
        if let Some(page) = self.settings.as_ref() {
            root = root.child(div().flex_1().min_h_0().child(self.render_settings_page(page, window, cx)));
            #[cfg(target_family = "wasm")]
            {
                root = root.child(web_ime_anchor());
            }
            return root;
        }
        let drawer_open = self.drawer_open;
        let split_preview = self.split_preview();
        let artifacts_main = self.artifacts_page.as_ref().map(|page| self.render_artifacts_page(page, window, cx));
        let navigation = self.navigation_bar(window, cx);
        let toolbar = (artifacts_main.is_none() && !split_preview).then(|| self.workspace_bar(window, drawer_open, cx));
        let center = artifacts_main.unwrap_or_else(|| self.render_main(window, cx).into_any_element());
        let workspace_min_width =
            tokens::CONVERSATION_SPLIT_MIN_WIDTH + if split_preview { tokens::PREVIEW_MIN_WIDTH } else { 0. };
        let content_min_width = workspace_min_width + if drawer_open { tokens::DRAWER_MIN_WIDTH } else { 0. };
        let available_width = window.viewport_size().width.as_f32();
        let sidebar_max_width =
            (available_width - content_min_width).clamp(tokens::SIDEBAR_MIN_WIDTH, tokens::SIDEBAR_MAX_WIDTH);
        let sidebar_width = if self.sidebar_open { self.sidebar_width.min(sidebar_max_width) } else { 0. };
        let drawer_max_width = (available_width - sidebar_width - workspace_min_width)
            .clamp(tokens::DRAWER_MIN_WIDTH, tokens::DRAWER_MAX_WIDTH);
        let mut workspace = v_flex().size_full().min_w_0();
        if !self.sidebar_open {
            workspace = workspace.rounded_bl(radii.bottom_left);
        }
        if !drawer_open {
            workspace = workspace.rounded_br(radii.bottom_right);
        }
        if let Some(toolbar) = toolbar {
            workspace = workspace.child(toolbar);
        }
        let workspace = workspace.child(div().flex_1().min_h_0().min_w_0().child(center));
        let drawer_view = cx.weak_entity();
        let workspace_split = h_resizable("workspace-split")
            .on_resize(move |state, _, cx| {
                let Some(width) = state.read(cx).sizes().get(1).copied() else { return };
                let width = width.as_f32();
                if !width.is_finite() || width <= 0. {
                    return;
                }
                let _ = drawer_view.update(cx, |view, _| {
                    if !view.drawer_open {
                        return;
                    }
                    view.drawer_width = width.clamp(tokens::DRAWER_MIN_WIDTH, tokens::DRAWER_MAX_WIDTH);
                    view.persist_panel_state();
                });
            })
            .child(resizable_panel().size_range(px(workspace_min_width)..px(4000.)).child(workspace))
            .child(
                resizable_panel()
                    .size(px(self.drawer_width))
                    .size_range(px(tokens::DRAWER_MIN_WIDTH)..px(drawer_max_width))
                    .fixed()
                    .visible(drawer_open)
                    .child(self.render_drawer(window, cx)),
            );
        let mut content = div().size_full().min_w_0();
        if !self.sidebar_open {
            content = content.rounded_bl(radii.bottom_left);
        }
        content = content.rounded_br(radii.bottom_right);
        if super::chrome::SEPARATE_BAR {
            content = content.bg(workspace_bg);
            if self.sidebar_open {
                content = content.rounded_tl(px(tokens::WORKSPACE_RADIUS)).overflow_hidden();
            }
        } else if self.sidebar_blur_active() {
            content = content.bg(workspace_bg);
        }
        let sidebar_view = cx.weak_entity();
        let mut main_split = h_resizable("main-split").on_resize(move |state, _, cx| {
            let Some(width) = state.read(cx).sizes().first().copied() else { return };
            let width = width.as_f32();
            if !width.is_finite() || width <= 0. {
                return;
            }
            let _ = sidebar_view.update(cx, |view, _| {
                if !view.sidebar_open {
                    return;
                }
                view.sidebar_width = width.clamp(tokens::SIDEBAR_MIN_WIDTH, tokens::SIDEBAR_MAX_WIDTH);
                view.persist_panel_state();
            });
        });
        main_split = main_split.with_handle_appearance(borderless_resize_handle_appearance());
        root = root.child(
            div().flex_1().min_h_0().child(
                main_split
                    .child(
                        resizable_panel()
                            .size(px(self.sidebar_width))
                            .size_range(px(tokens::SIDEBAR_MIN_WIDTH)..px(sidebar_max_width))
                            .fixed()
                            .visible(self.sidebar_open)
                            .child(
                                v_flex()
                                    .size_full()
                                    .rounded_bl(radii.bottom_left)
                                    .bg(sidebar_bg)
                                    .when_some(navigation, |el, navigation| el.child(navigation))
                                    .child(div().flex_1().min_h_0().child(self.render_sidebar(window, cx))),
                            ),
                    )
                    .child(
                        resizable_panel()
                            .size_range(px(content_min_width)..px(4000.))
                            .child(content.child(workspace_split)),
                    ),
            ),
        );
        #[cfg(target_family = "wasm")]
        {
            root = root.child(web_ime_anchor());
        }
        root
    }
}

const HANDLE_INDICATOR_THICKNESS: Pixels = px(3.);

/// Matches gpui-kit's resize handle hover/drag pill without painting a resting hairline.
fn borderless_resize_handle_appearance() -> ResizeHandleRenderer {
    Rc::new(|handle: &ResizeHandleContext, window: &mut Window, cx: &mut App| {
        let axis = handle.axis();
        let (target_length, target_opacity) = match handle.state() {
            ResizeHandleState::Idle => (px(0.), 0.),
            ResizeHandleState::Hovered => (px(20.), 0.35),
            ResizeHandleState::Pressed => (px(28.), 0.6),
            ResizeHandleState::Dragging => (px(44.), 0.9),
        };
        let motion = cx.theme().motion_tokens();
        let policy = Transition::new(motion.duration_fast).easing(motion.easing_move.clone());
        let length = transition("resizable-handle-indicator-length", target_length, policy.clone(), window, cx);
        let opacity =
            transition("resizable-handle-indicator-opacity", target_opacity, policy, window, cx).clamp(0., 1.);

        Some(
            div()
                .flex_none()
                .flex()
                .map(|line| match axis {
                    Axis::Horizontal => line.w(px(1.)).h_full().items_center(),
                    Axis::Vertical => line.h(px(1.)).w_full().items_start().justify_center(),
                })
                .when(length > px(0.5), |line| {
                    let pill = div()
                        .flex_none()
                        .rounded(cx.theme().radius_full())
                        .bg(cx.theme().kit().text_muted)
                        .opacity(opacity)
                        .map(|pill| match axis {
                            Axis::Horizontal => pill
                                .w(HANDLE_INDICATOR_THICKNESS)
                                .h(length)
                                .ml((HANDLE_INDICATOR_THICKNESS - px(1.)) * -0.5),
                            Axis::Vertical => pill
                                .h(HANDLE_INDICATOR_THICKNESS)
                                .w(length)
                                .mt((HANDLE_INDICATOR_THICKNESS - px(1.)) * -0.5),
                        });
                    line.child(match handle.edge() {
                        Some(_) => deferred(pill).into_any_element(),
                        None => pill.into_any_element(),
                    })
                })
                .into_any_element(),
        )
    })
}

#[cfg(target_family = "wasm")]
fn web_ime_anchor() -> Deferred {
    deferred(canvas(|_, window, cx| sync_web_ime_position(window, cx), |_, (), _, _| {}).absolute().size_0())
        .with_priority(100)
}

#[cfg(target_family = "wasm")]
fn sync_web_ime_position(window: &mut Window, cx: &mut App) {
    use gpui_kit::component::input::{AnyInputState, PrepaintCaretGeometry};
    use std::cell::Cell;
    use wasm_bindgen::JsCast as _;

    thread_local! {
        static LAST_IME_RECT: Cell<Option<(i32, i32, i32)>> = const { Cell::new(None) };
    }

    fn caret_rect(geometry: Option<PrepaintCaretGeometry>, input_bounds: Bounds<Pixels>) -> Option<(i32, i32, i32)> {
        if let Some(geo) = geometry {
            let cursor = geo.cursor_bounds();
            let box_bounds = geo.input_bounds();
            let left = f32::from(box_bounds.left());
            let right = f32::from(box_bounds.right()).max(left);
            let top = f32::from(box_bounds.top());
            let bottom = f32::from(box_bounds.bottom()).max(top);
            let raw_x = f32::from(cursor.origin.x);
            let raw_y = f32::from(cursor.origin.y + geo.scroll_offset().y);
            let raw_h = f32::from(geo.line_height());
            if [left, right, top, bottom, raw_x, raw_y, raw_h].into_iter().all(f32::is_finite) {
                let x = raw_x.clamp(left, right);
                let y = raw_y.clamp(top, bottom);
                let h = raw_h.clamp(16.0, 48.0);
                return Some((x.round().max(0.0) as i32, y.round().max(0.0) as i32, h.round() as i32));
            }
        }
        let x = f32::from(input_bounds.origin.x);
        let y = f32::from(input_bounds.origin.y);
        if x.is_finite() && y.is_finite() {
            Some((x.round().max(0.0) as i32, y.round().max(0.0) as i32, 20))
        } else {
            None
        }
    }

    let Some(focused) = window.focused_input(cx) else {
        return;
    };
    let rect = match &focused {
        AnyInputState::Input(state) => {
            let state = state.read(cx);
            caret_rect(state.prepaint_caret_geometry(), state.input_bounds())
        }
        AnyInputState::Textarea(state) => {
            let state = state.read(cx);
            caret_rect(state.prepaint_caret_geometry(), state.input_bounds())
        }
        AnyInputState::Editor(state) => {
            let state = state.read(cx);
            caret_rect(state.prepaint_caret_geometry(), state.input_bounds())
        }
        AnyInputState::Otp(_) => None,
    };
    let Some(rect) = rect else {
        return;
    };

    if LAST_IME_RECT.with(|cell| cell.get() == Some(rect)) {
        return;
    }
    let Some(element) = web_sys::window()
        .and_then(|win| win.document())
        .and_then(|doc| doc.query_selector("body > textarea").ok().flatten())
        .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        return;
    };
    let (x, y, h) = rect;
    let style = element.style();
    let _ = style.set_property("left", &format!("{x}px"));
    let _ = style.set_property("top", &format!("{y}px"));
    let _ = style.set_property("height", &format!("{h}px"));
    let _ = style.set_property("pointer-events", "none");
    LAST_IME_RECT.with(|cell| cell.set(Some(rect)));
}

/// Local service name based on the daemon's OS.
pub(super) fn local_service_name(os_id: &str) -> String {
    #[cfg(feature = "gpui")]
    let os_id = if os_id.is_empty() { client_os_id() } else { os_id };
    match os_id {
        "macos" | "darwin" | "apple" => t("server-this-mac").to_string(),
        "windows" => t("server-this-pc").to_string(),
        _ => t("server-this-computer").to_string(),
    }
}

#[cfg(feature = "gpui")]
fn client_os_id() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "macos"
    }
    #[cfg(target_os = "windows")]
    {
        "windows"
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        ""
    }
}

/// Keep the page chrome outside the canvas (status bar strip, overscroll background, browser
/// theme color) on the same color as the app background, including after theme switches.
#[cfg(target_family = "wasm")]
fn sync_web_page_background(background: Hsla) {
    use std::cell::RefCell;
    use wasm_bindgen::JsCast as _;

    thread_local! {
        static LAST: RefCell<Option<String>> = const { RefCell::new(None) };
    }
    let rgba = Rgba::from(background);
    let channel = |value: f32| (value.clamp(0., 1.) * 255.).round() as u8;
    let hex = format!("#{:02x}{:02x}{:02x}", channel(rgba.r), channel(rgba.g), channel(rgba.b));
    let unchanged = LAST.with(|last| {
        let mut last = last.borrow_mut();
        if last.as_deref() == Some(hex.as_str()) {
            true
        } else {
            *last = Some(hex.clone());
            false
        }
    });
    if unchanged {
        return;
    }
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    if let Some(root) = document.document_element().and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok()) {
        let _ = root.style().set_property("background", &hex);
    }
    if let Some(body) = document.body() {
        let _ = body.style().set_property("background", &hex);
    }
    if let Some(cap) =
        document.get_element_by_id("status-bar-cap").and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
    {
        let _ = cap.style().set_property("background", &hex);
    }
    if let Ok(metas) = document.query_selector_all("meta[name=\"theme-color\"]") {
        for index in 0..metas.length() {
            let Some(meta) = metas.item(index).and_then(|node| node.dyn_into::<web_sys::Element>().ok()) else {
                continue;
            };
            // Drop the media query so the in-app theme wins over the system color scheme.
            let _ = meta.remove_attribute("media");
            let _ = meta.set_attribute("content", &hex);
        }
    }
}

#[cfg(target_family = "wasm")]
fn web_wallpaper_picker() -> Result<futures::channel::oneshot::Receiver<Option<web_sys::File>>, String> {
    use wasm_bindgen::JsCast as _;
    use wasm_bindgen::closure::Closure;
    use web_sys::HtmlInputElement;

    let document =
        web_sys::window().and_then(|window| window.document()).ok_or_else(|| "document unavailable".to_string())?;
    let input = document
        .create_element("input")
        .map_err(|err| format!("{err:?}"))?
        .dyn_into::<HtmlInputElement>()
        .map_err(|err| format!("{err:?}"))?;
    input.set_type("file");
    input.set_accept("image/png,image/jpeg,image/gif,image/webp");
    input.set_multiple(false);
    input.set_attribute("style", "display:none").map_err(|err| format!("{err:?}"))?;
    document
        .body()
        .ok_or_else(|| "body unavailable".to_string())?
        .append_child(&input)
        .map_err(|err| format!("{err:?}"))?;

    let (tx, rx) = futures::channel::oneshot::channel();
    let input_for_handler = input.clone();
    let tx = std::rc::Rc::new(std::cell::RefCell::new(Some(tx)));
    let handler = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
        let file = input_for_handler.files().and_then(|list| list.get(0));
        if let Some(tx) = tx.borrow_mut().take() {
            let _ = tx.send(file);
        }
    });
    input
        .add_event_listener_with_callback("change", handler.as_ref().unchecked_ref())
        .map_err(|err| format!("{err:?}"))?;
    handler.forget();
    input.click();
    Ok(rx)
}

#[cfg(target_family = "wasm")]
async fn read_web_wallpaper(file: web_sys::File) -> Result<(String, Arc<gpui_kit::Image>), String> {
    use js_sys::Uint8Array;
    use wasm_bindgen_futures::JsFuture;
    use web_sys::Blob;

    let buffer = JsFuture::from(Blob::array_buffer(&file)).await.map_err(|err| format!("{err:?}"))?;
    let bytes = Uint8Array::new(&buffer).to_vec();
    super::wallpaper::save(&bytes)
}
