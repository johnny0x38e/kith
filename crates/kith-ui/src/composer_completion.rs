//! Inline `/` command and `@` reference completion for the desktop and mobile composer.

use super::app::AppView;
use super::error_ui;
use super::i18n::t;
use super::live::UiCmd;
use super::session_actions::DetailRequest;
use super::tabs::TabKind;
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use gpui_kit::assets::IconName;
use gpui_kit::base::{InteractiveElementExt as _, ScrollBounce, TestSupportExt as _};
use gpui_kit::component::input::{
    Enter, Escape, IndentInline, MoveDown, MoveEnd, MoveHome, MoveLeft, MoveRight, MoveUp,
};
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::extensions::ExtensionScope;
use kith_protocol::files::FileEntry;
use kith_protocol::permission::PermissionMode;
use std::collections::HashSet;
use std::ops::Range;
use std::time::Duration;

const MENTION_SEARCH_DEBOUNCE: Duration = Duration::from_millis(120);
const MAX_MENTION_FILE_ITEMS: usize = 25;
const POPUP_MAX_HEIGHT_DESKTOP: f32 = 260.;
const POPUP_MAX_HEIGHT_MOBILE: f32 = 220.;

/// Active inline completion mode triggered by the text left of the composer cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CompletionKind {
    Slash,
    SlashModeArg,
    Mention,
}

/// Detected `/` or `@` trigger along with the UTF-8 byte range to replace on confirm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CompletionTrigger {
    pub kind: CompletionKind,
    /// Byte range in the composer text that includes the leading `/` or `@`.
    pub range: Range<usize>,
    pub query: String,
}

/// Mutable state owned by `AppView` for composer inline completion.
pub(super) struct ComposerCompletion {
    pub trigger: Option<CompletionTrigger>,
    /// Suppressed trigger anchor after the user presses `Esc` until the cursor leaves it.
    pub dismissed_at: Option<(CompletionKind, usize)>,
    pub selected: usize,
    pub scroll: ScrollHandle,
    pub scroll_to_selected: bool,
    pub mention_seq: u64,
    pub mention_loading: bool,
    pub mention_last_query: Option<String>,
    pub mention_files: Vec<FileEntry>,
    pub mention_scope: Option<(Option<kith_protocol::ids::SessionId>, Option<kith_protocol::ids::ProjectId>)>,
}

impl Default for ComposerCompletion {
    fn default() -> Self {
        Self {
            trigger: None,
            dismissed_at: None,
            selected: 0,
            scroll: ScrollHandle::new(),
            scroll_to_selected: false,
            mention_seq: 0,
            mention_loading: false,
            mention_last_query: None,
            mention_files: Vec::new(),
            mention_scope: None,
        }
    }
}

impl ComposerCompletion {
    /// Reset trigger, selection, and cached search results (used on session/project/service switch).
    pub(super) fn reset(&mut self) {
        self.trigger = None;
        self.dismissed_at = None;
        self.selected = 0;
        self.scroll_to_selected = false;
        self.mention_seq += 1;
        self.mention_loading = false;
        self.mention_last_query = None;
        self.mention_files.clear();
        self.mention_scope = None;
    }

    /// Clear only the active popup state while keeping cached mention results valid.
    pub(super) fn close(&mut self) {
        self.trigger = None;
        self.dismissed_at = None;
        self.selected = 0;
        self.scroll_to_selected = false;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BuiltinSlash {
    New,
    Mode,
    Compact,
    Fork,
    Rewind,
    Settings,
}

impl BuiltinSlash {
    fn name(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Mode => "mode",
            Self::Compact => "compact",
            Self::Fork => "fork",
            Self::Rewind => "rewind",
            Self::Settings => "settings",
        }
    }

    fn description_key(self) -> &'static str {
        match self {
            Self::New => "slash-desc-new",
            Self::Mode => "slash-desc-mode",
            Self::Compact => "slash-desc-compact",
            Self::Fork => "slash-desc-fork",
            Self::Rewind => "slash-desc-rewind",
            Self::Settings => "slash-desc-settings",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::New => IconName::Plus,
            Self::Mode => IconName::ShieldCheck,
            Self::Compact => IconName::Minimize2,
            Self::Fork => IconName::GitFork,
            Self::Rewind => IconName::RotateCcw,
            Self::Settings => IconName::Settings,
        }
    }

    fn requires_session(self) -> bool {
        matches!(self, Self::Compact | Self::Fork | Self::Rewind)
    }
}

const BUILTIN_SLASH_COMMANDS: &[BuiltinSlash] = &[
    BuiltinSlash::New,
    BuiltinSlash::Mode,
    BuiltinSlash::Compact,
    BuiltinSlash::Fork,
    BuiltinSlash::Rewind,
    BuiltinSlash::Settings,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CompletionGroup {
    Builtin,
    Commands,
    Skills,
    Modes,
    Agents,
    Files,
}

impl CompletionGroup {
    fn label_key(self) -> &'static str {
        match self {
            Self::Builtin => "completion-group-builtin",
            Self::Commands => "completion-group-commands",
            Self::Skills => "completion-group-skills",
            Self::Modes => "completion-group-modes",
            Self::Agents => "completion-group-agents",
            Self::Files => "completion-group-files",
        }
    }
}

#[derive(Debug, Clone)]
enum CompletionAction {
    Builtin(BuiltinSlash),
    Mode(PermissionMode),
    CustomCommand { name: String, accepts_arguments: bool },
    Skill { name: String },
    Agent { name: String },
    File { rel_path: String, is_dir: bool },
}

#[derive(Debug, Clone)]
struct CompletionEntry {
    group: CompletionGroup,
    icon: IconName,
    title: String,
    subtitle: Option<String>,
    badge: Option<SharedString>,
    action: CompletionAction,
}

fn mode_icon_name(mode: PermissionMode) -> IconName {
    match mode {
        PermissionMode::Ask => IconName::ShieldQuestionMark,
        PermissionMode::Auto => IconName::ShieldCheck,
        PermissionMode::Beast => IconName::Zap,
    }
}

fn is_mention_boundary(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(
            ch,
            '(' | '['
                | '{'
                | '<'
                | '（'
                | '【'
                | '「'
                | '『'
                | '《'
                | '，'
                | '。'
                | '、'
                | '：'
                | '；'
                | '！'
                | '？'
                | ','
                | ';'
                | ':'
        )
}

/// Detect whether the text before `cursor` activates `/` command, `/mode <arg>`, or `@` mention completion.
pub(super) fn detect_trigger(text: &str, cursor: usize) -> Option<CompletionTrigger> {
    let cursor = text.floor_char_boundary(cursor.min(text.len()));
    let before = &text[..cursor];

    // Slash commands only trigger at the start of the message (ignoring leading whitespace).
    if let Some((start, _)) = before.char_indices().find(|(_, ch)| !ch.is_whitespace())
        && let Some(rest) = before[start..].strip_prefix('/')
    {
        if !rest.contains(char::is_whitespace) {
            return Some(CompletionTrigger { kind: CompletionKind::Slash, range: start..cursor, query: rest.into() });
        }
        if let Some(ws_idx) = rest.find(char::is_whitespace) {
            let cmd = &rest[..ws_idx];
            if cmd.eq_ignore_ascii_case("mode") {
                let after_cmd = &rest[ws_idx..];
                let arg = after_cmd.trim_start();
                if !arg.contains(char::is_whitespace) {
                    return Some(CompletionTrigger {
                        kind: CompletionKind::SlashModeArg,
                        range: start..cursor,
                        query: arg.into(),
                    });
                }
            }
        }
    }

    // Mention triggers scan backward from the cursor to the nearest `@` without crossing whitespace.
    for (idx, ch) in before.char_indices().rev() {
        if ch.is_whitespace() {
            break;
        }
        if ch == '@' {
            let valid_prev = before[..idx].chars().next_back().is_none_or(is_mention_boundary);
            if valid_prev {
                return Some(CompletionTrigger {
                    kind: CompletionKind::Mention,
                    range: idx..cursor,
                    query: before[idx + 1..].into(),
                });
            }
            break;
        }
    }

    None
}

fn is_subsequence(haystack: &str, needle: &str) -> bool {
    let mut chars = needle.chars();
    let Some(mut wanted) = chars.next() else {
        return true;
    };
    for ch in haystack.chars() {
        if ch == wanted {
            let Some(next) = chars.next() else {
                return true;
            };
            wanted = next;
        }
    }
    false
}

fn matches_query(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    let lower = haystack.to_lowercase();
    lower.contains(needle_lower) || is_subsequence(&lower, needle_lower)
}

fn format_mention_snippet(after: &str, target: &str) -> String {
    let normalized = target.replace('\\', "/");
    let mention = if normalized.chars().any(|ch| ch.is_whitespace() || ch == '"') {
        let escaped = normalized.replace('"', "\\\"");
        format!("@\"{escaped}\"")
    } else {
        format!("@{normalized}")
    };
    if after.starts_with(char::is_whitespace) { mention } else { format!("{mention} ") }
}

fn split_rel_path(rel_path: &str) -> (String, Option<String>) {
    match rel_path.rsplit_once('/') {
        Some((dir, name)) => (name.to_owned(), Some(dir.to_owned())),
        None => (rel_path.to_owned(), None),
    }
}

fn scope_badge(scope: ExtensionScope) -> SharedString {
    match scope {
        ExtensionScope::Global => t("completion-badge-global"),
        ExtensionScope::Project => t("completion-badge-project"),
    }
}

fn keycap(text: &'static str, cx: &App) -> impl IntoElement {
    let kit = cx.theme().kit();
    div()
        .px(px(tokens::SPACE_1_5))
        .py(px(1.))
        .rounded(px(tokens::BADGE_RADIUS))
        .bg(kit.layer_02)
        .border_1()
        .border_color(kit.border_muted)
        .text_caption()
        .text_color(kit.text_muted)
        .child(text)
}

impl AppView {
    pub(super) fn completion_is_open(&self) -> bool {
        let Some(trigger) = &self.completion.trigger else {
            return false;
        };
        self.completion.dismissed_at != Some((trigger.kind, trigger.range.start))
    }

    pub(super) fn close_completion(&mut self, cx: &mut Context<Self>) {
        if self.completion.trigger.is_some() || self.completion.dismissed_at.is_some() {
            self.completion.close();
            cx.notify();
        }
    }

    pub(super) fn dismiss_completion(&mut self, cx: &mut Context<Self>) {
        if let Some(trigger) = &self.completion.trigger {
            self.completion.dismissed_at = Some((trigger.kind, trigger.range.start));
            self.completion.selected = 0;
            cx.notify();
        }
    }

    pub(super) fn refresh_draft_extensions(&mut self) {
        if self.current.is_some() {
            return;
        }
        let project = self.draft_project.as_ref().map(|p| p.id.clone());
        let _ = self.cmd_tx.unbounded_send(UiCmd::ListProjectExtensions(project));
    }

    fn current_mention_scope(&self) -> (Option<kith_protocol::ids::SessionId>, Option<kith_protocol::ids::ProjectId>) {
        match &self.current {
            Some(session) => (Some(session.clone()), None),
            None => (None, self.draft_project.as_ref().map(|p| p.id.clone())),
        }
    }

    pub(super) fn sync_composer_completion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (text, cursor, composing) = {
            let state = self.composer.read(cx);
            (state.value(), state.cursor(), state.is_composing())
        };
        if composing {
            return;
        }
        let Some(trigger) = detect_trigger(&text, cursor) else {
            if self.completion.trigger.is_some() || self.completion.dismissed_at.is_some() {
                self.completion.close();
                self.completion.mention_loading = false;
                cx.notify();
            }
            return;
        };

        if self.completion.dismissed_at == Some((trigger.kind, trigger.range.start)) {
            self.completion.trigger = Some(trigger);
            return;
        }
        self.completion.dismissed_at = None;

        let changed = self
            .completion
            .trigger
            .as_ref()
            .is_none_or(|prev| prev.kind != trigger.kind || prev.query != trigger.query);
        if changed {
            self.completion.selected = 0;
            self.completion.scroll.set_offset(point(px(0.), px(0.)));
        }
        self.completion.trigger = Some(trigger.clone());

        if trigger.kind == CompletionKind::Mention {
            self.schedule_mention_search(trigger.query, window, cx);
        } else {
            self.completion.mention_loading = false;
        }
    }

    fn schedule_mention_search(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        let scope = self.current_mention_scope();
        if self.completion.mention_scope.as_ref() != Some(&scope) {
            self.completion.mention_scope = Some(scope.clone());
            self.completion.mention_files.clear();
            self.completion.mention_last_query = None;
        }
        if self.completion.mention_last_query.as_deref() == Some(query.as_str()) {
            return;
        }
        self.completion.mention_seq += 1;
        let seq = self.completion.mention_seq;
        self.completion.mention_last_query = Some(query.clone());
        self.completion.mention_loading = true;
        let cmd_tx = self.cmd_tx.clone();
        let (session, project) = scope;

        if query.trim().is_empty() {
            let _ = cmd_tx.unbounded_send(UiCmd::SearchMentionFiles { session, project, query, seq });
            return;
        }

        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(MENTION_SEARCH_DEBOUNCE).await;
            let _ = this.update_in(cx, |this, _, _| {
                if this.completion.mention_seq != seq
                    || this.completion.mention_last_query.as_deref() != Some(query.as_str())
                {
                    return;
                }
                let _ = cmd_tx.unbounded_send(UiCmd::SearchMentionFiles {
                    session: session.clone(),
                    project: project.clone(),
                    query: query.clone(),
                    seq,
                });
            });
        })
        .detach();
    }

    fn completion_entries(&self) -> Vec<CompletionEntry> {
        let Some(trigger) = &self.completion.trigger else {
            return Vec::new();
        };
        let needle = trigger.query.trim().to_lowercase();
        let mut entries = Vec::new();

        match trigger.kind {
            CompletionKind::Slash => {
                let has_session = self.current.is_some();
                for cmd in BUILTIN_SLASH_COMMANDS {
                    if cmd.requires_session() && !has_session {
                        continue;
                    }
                    let desc = t(cmd.description_key());
                    if matches_query(cmd.name(), &needle) || (!needle.is_empty() && matches_query(&desc, &needle)) {
                        entries.push(CompletionEntry {
                            group: CompletionGroup::Builtin,
                            icon: cmd.icon(),
                            title: format!("/{}", cmd.name()),
                            subtitle: Some(desc.to_string()),
                            badge: None,
                            action: CompletionAction::Builtin(*cmd),
                        });
                    }
                }
                for cmd in &self.extensions.commands {
                    if matches_query(&cmd.name, &needle)
                        || (!needle.is_empty() && matches_query(&cmd.description, &needle))
                    {
                        entries.push(CompletionEntry {
                            group: CompletionGroup::Commands,
                            icon: IconName::FileText,
                            title: format!("/{}", cmd.name),
                            subtitle: (!cmd.description.is_empty()).then(|| cmd.description.clone()),
                            badge: Some(scope_badge(cmd.scope)),
                            action: CompletionAction::CustomCommand {
                                name: cmd.name.clone(),
                                accepts_arguments: cmd.accepts_arguments,
                            },
                        });
                    }
                }
                for skill in &self.extensions.skills {
                    if matches_query(&skill.name, &needle)
                        || (!needle.is_empty() && matches_query(&skill.description, &needle))
                    {
                        entries.push(CompletionEntry {
                            group: CompletionGroup::Skills,
                            icon: IconName::Sparkles,
                            title: format!("/{}", skill.name),
                            subtitle: (!skill.description.is_empty()).then(|| skill.description.clone()),
                            badge: Some(t("completion-badge-skill")),
                            action: CompletionAction::Skill { name: skill.name.clone() },
                        });
                    }
                }
            }
            CompletionKind::SlashModeArg => {
                for (mode, name) in
                    [(PermissionMode::Ask, "ask"), (PermissionMode::Auto, "auto"), (PermissionMode::Beast, "beast")]
                {
                    if matches_query(name, &needle) {
                        entries.push(CompletionEntry {
                            group: CompletionGroup::Modes,
                            icon: mode_icon_name(mode),
                            title: format!("/mode {name}"),
                            subtitle: Some(t(super::chat::mode_desc_key(mode)).to_string()),
                            badge: None,
                            action: CompletionAction::Mode(mode),
                        });
                    }
                }
            }
            CompletionKind::Mention => {
                let mut seen_agents = HashSet::new();
                for (name, desc_key) in [("explore", "mention-agent-explore"), ("general", "mention-agent-general")] {
                    seen_agents.insert(name.to_owned());
                    let desc = t(desc_key);
                    if matches_query(name, &needle) || (!needle.is_empty() && matches_query(&desc, &needle)) {
                        entries.push(CompletionEntry {
                            group: CompletionGroup::Agents,
                            icon: IconName::Bot,
                            title: format!("@{name}"),
                            subtitle: Some(desc.to_string()),
                            badge: Some(t("completion-badge-agent")),
                            action: CompletionAction::Agent { name: name.to_owned() },
                        });
                    }
                }
                for agent in &self.extensions.agents {
                    let key = agent.name.to_ascii_lowercase();
                    if !seen_agents.insert(key) {
                        continue;
                    }
                    if matches_query(&agent.name, &needle)
                        || (!needle.is_empty() && matches_query(&agent.description, &needle))
                    {
                        entries.push(CompletionEntry {
                            group: CompletionGroup::Agents,
                            icon: IconName::Bot,
                            title: format!("@{}", agent.name),
                            subtitle: (!agent.description.is_empty()).then(|| agent.description.clone()),
                            badge: Some(scope_badge(agent.scope)),
                            action: CompletionAction::Agent { name: agent.name.clone() },
                        });
                    }
                }

                let mut seen_files = HashSet::new();
                let mut file_count = 0usize;
                let mut push_file = |rel_path: String, is_dir: bool| {
                    if file_count >= MAX_MENTION_FILE_ITEMS || rel_path.is_empty() {
                        return;
                    }
                    let normalized = rel_path.replace('\\', "/");
                    if !seen_files.insert(normalized.clone()) {
                        return;
                    }
                    if !matches_query(&normalized, &needle) {
                        return;
                    }
                    let (name, parent) = split_rel_path(&normalized);
                    let display = if is_dir { format!("{name}/") } else { name };
                    entries.push(CompletionEntry {
                        group: CompletionGroup::Files,
                        icon: if is_dir { IconName::FolderClosed } else { IconName::FileText },
                        title: display,
                        subtitle: parent,
                        badge: None,
                        action: CompletionAction::File { rel_path: normalized, is_dir },
                    });
                    file_count += 1;
                };

                // Local instant hits: open preview tabs, Git changes, and latest turn files.
                if let Some(session) = &self.current
                    && let Some(tabs) = self.tabs.get(session)
                {
                    for tab in &tabs.tabs {
                        if let TabKind::File { rel_path } = tab {
                            push_file(rel_path.clone(), false);
                        }
                    }
                }
                if let Some(status) = &self.git_status {
                    for change in &status.changes {
                        push_file(change.path.clone(), false);
                    }
                }
                if let Some(Ok(turns)) = &self.turn_files
                    && let Some(last) = turns.last()
                {
                    for file in &last.files {
                        push_file(file.path.clone(), false);
                    }
                }
                // Server search results (or top-level workspace entries for empty query).
                for entry in &self.completion.mention_files {
                    push_file(entry.rel_path.clone(), entry.is_dir);
                }
            }
        }

        entries
    }

    pub(super) fn completion_move(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.completion_entries().len();
        if len == 0 {
            return;
        }
        let current = self.completion.selected.min(len - 1) as isize;
        let next = (current + delta).rem_euclid(len as isize) as usize;
        self.completion.selected = next;
        self.completion.scroll_to_selected = true;
        cx.notify();
    }

    fn can_handle_completion_item_key(&self, cx: &App) -> bool {
        self.completion_is_open() && !self.composer.read(cx).is_composing() && !self.completion_entries().is_empty()
    }

    /// Intercept composer input actions during completion navigation before `TextareaState` consumes them.
    pub(super) fn attach_completion_keys<E: InteractiveElement>(el: E, cx: &mut Context<Self>) -> E {
        let schedule_sync = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            if this.composer.focus_handle(cx).is_focused(window) {
                cx.defer_in(window, |this, window, cx| {
                    this.sync_composer_completion(window, cx);
                });
            }
        };
        el.capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
            if this.can_handle_completion_item_key(cx) {
                this.completion_move(1, cx);
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
            if this.can_handle_completion_item_key(cx) {
                this.completion_move(-1, cx);
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(|this, action: &Enter, window, cx| {
            if !action.secondary && !action.shift && this.can_handle_completion_item_key(cx) {
                this.confirm_completion(window, cx);
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
            if this.can_handle_completion_item_key(cx) {
                this.confirm_completion(window, cx);
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(|this, _: &Escape, _, cx| {
            if this.completion_is_open() && !this.composer.read(cx).is_composing() {
                this.dismiss_completion(cx);
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(move |this, _: &MoveLeft, window, cx| schedule_sync(this, window, cx)))
        .capture_action(cx.listener(move |this, _: &MoveRight, window, cx| schedule_sync(this, window, cx)))
        .capture_action(cx.listener(move |this, _: &MoveHome, window, cx| schedule_sync(this, window, cx)))
        .capture_action(cx.listener(move |this, _: &MoveEnd, window, cx| schedule_sync(this, window, cx)))
        .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            if this.handle_completion_key_down(event, window, cx) {
                cx.stop_propagation();
            }
        }))
    }

    pub(super) fn handle_completion_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let plain = !mods.control && !mods.alt && !mods.platform && !mods.function && !mods.shift;
        if plain && self.completion_is_open() && !self.composer.read(cx).is_composing() {
            match key {
                "down" => {
                    if !self.completion_entries().is_empty() {
                        self.completion_move(1, cx);
                        return true;
                    }
                }
                "up" => {
                    if !self.completion_entries().is_empty() {
                        self.completion_move(-1, cx);
                        return true;
                    }
                }
                "enter" | "tab" => {
                    if !self.completion_entries().is_empty() {
                        self.confirm_completion(window, cx);
                        return true;
                    }
                }
                "escape" => {
                    self.dismiss_completion(cx);
                    return true;
                }
                _ => {}
            }
        }
        if matches!(key, "left" | "right" | "home" | "end") && self.composer.focus_handle(cx).is_focused(window) {
            cx.defer_in(window, |this, window, cx| {
                this.sync_composer_completion(window, cx);
            });
        }
        false
    }

    pub(super) fn confirm_completion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entries = self.completion_entries();
        if entries.is_empty() {
            return;
        }
        let idx = self.completion.selected.min(entries.len() - 1);
        self.confirm_completion_index(idx, window, cx);
    }

    pub(super) fn confirm_completion_index(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let entries = self.completion_entries();
        let Some(entry) = entries.get(index).cloned() else {
            return;
        };
        let Some(trigger) = self.completion.trigger.clone() else {
            return;
        };
        let text = self.composer.read(cx).value();
        let start = text.floor_char_boundary(trigger.range.start.min(text.len()));
        let end = text.floor_char_boundary(trigger.range.end.min(text.len()));
        let range = start..end;
        let after = &text[end..];
        let only_trigger = text[..start].trim().is_empty() && after.trim().is_empty();

        match entry.action {
            CompletionAction::Builtin(BuiltinSlash::Mode) => {
                self.replace_composer_range(range, "/mode ", window, cx);
                self.sync_composer_completion(window, cx);
            }
            CompletionAction::Builtin(cmd) => {
                self.composer.update(cx, |state, cx| state.set_value("", window, cx));
                self.completion.close();
                self.execute_builtin_slash(cmd, window, cx);
            }
            CompletionAction::Mode(mode) => {
                self.composer.update(cx, |state, cx| state.set_value("", window, cx));
                self.completion.close();
                self.apply_permission_mode(mode, window, cx);
            }
            CompletionAction::CustomCommand { name, accepts_arguments } => {
                if accepts_arguments || !only_trigger {
                    let snippet =
                        if after.starts_with(char::is_whitespace) { format!("/{name}") } else { format!("/{name} ") };
                    self.replace_composer_range(range, &snippet, window, cx);
                    self.completion.close();
                } else {
                    self.completion.close();
                    self.composer.update(cx, |state, cx| state.set_value("", window, cx));
                    self.send_text(format!("/{name}"), window, cx);
                }
            }
            CompletionAction::Skill { name } => {
                let snippet =
                    if after.starts_with(char::is_whitespace) { format!("/{name}") } else { format!("/{name} ") };
                self.replace_composer_range(range, &snippet, window, cx);
                self.completion.close();
            }
            CompletionAction::Agent { name } => {
                let snippet = format_mention_snippet(after, &name);
                self.replace_composer_range(range, &snippet, window, cx);
                self.completion.close();
            }
            CompletionAction::File { rel_path, is_dir } => {
                let target = if is_dir { format!("{rel_path}/") } else { rel_path };
                let snippet = format_mention_snippet(after, &target);
                self.replace_composer_range(range, &snippet, window, cx);
                self.completion.close();
            }
        }
        cx.notify();
    }

    fn replace_composer_range(
        &mut self,
        range: Range<usize>,
        snippet: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composer.update(cx, |state, cx| {
            state.set_selected_range(range, cx);
            state.replace(snippet.to_owned(), window, cx);
            state.focus(window, cx);
        });
    }

    fn apply_permission_mode(&mut self, mode: PermissionMode, window: &mut Window, cx: &mut Context<Self>) {
        match self.current.clone() {
            Some(id) => {
                if self.cmd_tx.unbounded_send(UiCmd::SetMode { id, mode }).is_err() {
                    error_ui::push_error(t("settings-link-closed"), window, cx);
                }
            }
            None => self.set_draft_permission_mode(mode, cx),
        }
    }

    fn execute_builtin_slash(&mut self, cmd: BuiltinSlash, window: &mut Window, cx: &mut Context<Self>) {
        match cmd {
            BuiltinSlash::New => self.new_session(cx),
            BuiltinSlash::Mode => {
                self.composer.update(cx, |state, cx| {
                    state.set_value("/mode ", window, cx);
                    state.set_selected_range(6..6, cx);
                    state.focus(window, cx);
                });
                self.sync_composer_completion(window, cx);
            }
            BuiltinSlash::Compact => {
                if let Some(id) = self.current.clone() {
                    if self.cmd_tx.unbounded_send(UiCmd::CompactSession(id.clone())).is_err() {
                        error_ui::push_error(t("settings-link-closed"), window, cx);
                    } else {
                        self.begin_session_compact(&id, cx);
                    }
                }
            }
            BuiltinSlash::Fork => {
                if let Some(session) = self.current_session().cloned() {
                    self.show_session_details(&session, DetailRequest::Entries, window, cx);
                }
            }
            BuiltinSlash::Rewind => {
                if let Some(session) = self.current_session().cloned() {
                    self.show_session_details(&session, DetailRequest::Checkpoints, window, cx);
                }
            }
            BuiltinSlash::Settings => self.show_settings(window, cx),
        }
    }

    /// Intercept built-in slash commands typed manually and submitted with Enter.
    /// Returns `true` when the command was handled locally and should not be sent to the model.
    pub(super) fn try_run_builtin_slash_command(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let trimmed = text.trim();
        let Some(rest) = trimmed.strip_prefix('/') else {
            return false;
        };
        let lower = rest.to_ascii_lowercase();
        match lower.as_str() {
            "new" => {
                self.execute_builtin_slash(BuiltinSlash::New, window, cx);
                true
            }
            "settings" => {
                self.execute_builtin_slash(BuiltinSlash::Settings, window, cx);
                true
            }
            "compact" if self.current.is_some() => {
                self.execute_builtin_slash(BuiltinSlash::Compact, window, cx);
                true
            }
            "fork" if self.current.is_some() => {
                self.execute_builtin_slash(BuiltinSlash::Fork, window, cx);
                true
            }
            "rewind" | "undo" if self.current.is_some() => {
                self.execute_builtin_slash(BuiltinSlash::Rewind, window, cx);
                true
            }
            "mode ask" => {
                self.apply_permission_mode(PermissionMode::Ask, window, cx);
                true
            }
            "mode auto" => {
                self.apply_permission_mode(PermissionMode::Auto, window, cx);
                true
            }
            "mode beast" => {
                self.apply_permission_mode(PermissionMode::Beast, window, cx);
                true
            }
            _ => false,
        }
    }

    pub(super) fn render_composer_completion(
        &mut self,
        compact: bool,
        _window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.completion_is_open() {
            return None;
        }
        let trigger = self.completion.trigger.as_ref()?;
        let entries = self.completion_entries();
        let loading = trigger.kind == CompletionKind::Mention && self.completion.mention_loading;
        if entries.is_empty() && !loading && trigger.query.trim().is_empty() {
            return None;
        }

        let theme = cx.theme().clone();
        let kit = theme.kit();
        let selected = if entries.is_empty() { 0 } else { self.completion.selected.min(entries.len() - 1) };
        let row_height =
            if compact { tokens::MOBILE_COMPOSER_TRIGGER_HEIGHT } else { tokens::COMPOSER_TRAY_ROW_HEIGHT };
        let max_height = if compact { POPUP_MAX_HEIGHT_MOBILE } else { POPUP_MAX_HEIGHT_DESKTOP };
        let scroll = self.completion.scroll.clone();

        let mut scroll_area = v_flex()
            .id("composer-completion-scroll")
            .w_full()
            .min_w_0()
            .min_h_0()
            .max_h(px(max_height))
            .gap(px(2.))
            .track_scroll(&scroll)
            .overflow_y_scroll()
            .lock_scroll_axis();
        let mut child_ix = 0usize;
        let mut selected_child_ix = None;
        if entries.is_empty() {
            let label = if loading { t("completion-searching") } else { t("completion-empty") };
            scroll_area = scroll_area.child(
                div()
                    .flex_none()
                    .w_full()
                    .px(px(tokens::SPACE_2))
                    .py(px(tokens::SPACE_2))
                    .text_ui_small()
                    .text_color(kit.text_muted)
                    .child(label),
            );
        } else {
            let mut last_group = None;
            for (index, entry) in entries.iter().enumerate() {
                if last_group != Some(entry.group) {
                    last_group = Some(entry.group);
                    scroll_area = scroll_area.child(
                        div()
                            .flex_none()
                            .w_full()
                            .px(px(tokens::SPACE_2))
                            .pt(px(if index == 0 { tokens::SPACE_1 } else { tokens::SPACE_2 }))
                            .pb(px(tokens::SPACE_0_5))
                            .text_caption()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(kit.text_faint)
                            .child(t(entry.group.label_key())),
                    );
                    child_ix += 1;
                }
                let is_selected = index == selected;
                if is_selected {
                    selected_child_ix = Some(child_ix);
                }
                // Keep rows and headers rigid so Taffy scrolls instead of compressing them inside `max_h`.
                let row = h_flex()
                    .id(("completion-item", index))
                    .test_support()
                    .flex_none()
                    .w_full()
                    .min_w_0()
                    .h(px(row_height))
                    .px(px(tokens::SPACE_2))
                    .gap(px(tokens::SPACE_2))
                    .items_center()
                    .rounded(px(tokens::CONTROL_RADIUS))
                    .cursor_pointer()
                    .when(is_selected, |el| el.bg(kit.row_active))
                    .when(!is_selected, |el| el.hover(|s| s.bg(kit.overlay_hover)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.confirm_completion_index(index, window, cx);
                        }),
                    )
                    .child(
                        Icon::new(entry.icon)
                            .size(px(tokens::ICON_SIZE_SMALL))
                            .text_color(if is_selected { theme.foreground } else { kit.text_muted })
                            .flex_none(),
                    )
                    .child(
                        div()
                            .flex_none()
                            .max_w(px(260.))
                            .truncate()
                            .text_ui_small()
                            .font_weight(if is_selected { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                            .text_color(theme.foreground)
                            .child(entry.title.clone()),
                    )
                    .when_some(entry.subtitle.clone(), |el, subtitle| {
                        el.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_caption()
                                .text_color(kit.text_muted)
                                .child(subtitle),
                        )
                    })
                    .when(entry.subtitle.is_none(), |el| el.child(div().flex_1()))
                    .when_some(entry.badge.clone(), |el, badge| {
                        el.child(
                            div()
                                .flex_none()
                                .px(px(tokens::SPACE_1_5))
                                .py(px(1.))
                                .rounded(px(tokens::BADGE_RADIUS))
                                .bg(kit.layer_02)
                                .text_caption()
                                .text_color(kit.text_muted)
                                .child(badge),
                        )
                    });
                scroll_area = scroll_area.child(row);
                child_ix += 1;
            }
        }
        if self.completion.scroll_to_selected {
            self.completion.scroll_to_selected = false;
            if let Some(ix) = selected_child_ix {
                scroll.scroll_to_item(ix);
            }
        }

        let footer = (!compact).then(|| {
            let hint = |keys: &'static str, label_key: &'static str, cx: &App| {
                h_flex()
                    .items_center()
                    .gap(px(tokens::SPACE_1))
                    .child(keycap(keys, cx))
                    .child(div().text_caption().text_color(kit.text_faint).child(t(label_key)))
            };
            h_flex()
                .w_full()
                .items_center()
                .gap(px(tokens::SPACE_3))
                .px(px(tokens::SPACE_2))
                .pt(px(tokens::SPACE_1_5))
                .pb(px(tokens::SPACE_0_5))
                .mt(px(tokens::SPACE_1))
                .border_t_1()
                .border_color(kit.border_muted)
                .child(hint("↑↓", "palette-hint-navigate", cx))
                .child(hint("↵ Tab", "completion-hint-confirm", cx))
                .child(hint("Esc", "palette-hint-close", cx))
        });

        Some(
            v_flex()
                .id("composer-completion")
                .test_support()
                .w_full()
                .min_w_0()
                .p(px(tokens::SPACE_1))
                .mb(px(tokens::SPACE_1_5))
                .rounded(px(tokens::CARD_RADIUS))
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(ScrollBounce::new("composer-completion-bounce", &scroll, scroll_area))
                .children(footer)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{CompletionKind, detect_trigger, format_mention_snippet};

    #[test]
    fn detect_trigger_handles_slash_mode_and_mentions() {
        let slash = detect_trigger("/co", 3).unwrap();
        assert_eq!(slash.kind, CompletionKind::Slash);
        assert_eq!(slash.range, 0..3);
        assert_eq!(slash.query, "co");

        // Leading whitespace before `/` is allowed.
        let slash_ws = detect_trigger("  /rev", 6).unwrap();
        assert_eq!(slash_ws.kind, CompletionKind::Slash);
        assert_eq!(slash_ws.range, 2..6);
        assert_eq!(slash_ws.query, "rev");

        // Mid-sentence paths must not trigger slash commands.
        assert!(detect_trigger("open /usr/local/bin", 19).is_none());
        assert!(detect_trigger("see src/app.rs", 14).is_none());

        // `/mode <arg>` triggers mode argument completion.
        let mode = detect_trigger("/mode au", 8).unwrap();
        assert_eq!(mode.kind, CompletionKind::SlashModeArg);
        assert_eq!(mode.range, 0..8);
        assert_eq!(mode.query, "au");

        // `@` triggers at start, after whitespace, or after CJK punctuation.
        let at_start = detect_trigger("@ex", 3).unwrap();
        assert_eq!(at_start.kind, CompletionKind::Mention);
        assert_eq!(at_start.range, 0..3);
        assert_eq!(at_start.query, "ex");

        let text = "看看，@app";
        let at_cjk = detect_trigger(text, text.len()).unwrap();
        assert_eq!(at_cjk.kind, CompletionKind::Mention);
        assert_eq!(at_cjk.query, "app");

        // Emails do not trigger mention completion.
        assert!(detect_trigger("user@example.com", 16).is_none());
        assert!(detect_trigger("mail user@example", 17).is_none());

        // Non-boundary byte offset clamps safely on UTF-8 text.
        let clamped = detect_trigger("中文@a", 1).is_none();
        assert!(clamped);
    }

    #[test]
    fn format_mention_snippet_quotes_spaces_and_respects_trailing_space() {
        assert_eq!(format_mention_snippet("", "src/app.rs"), "@src/app.rs ");
        assert_eq!(format_mention_snippet(" next", "src/app.rs"), "@src/app.rs");
        assert_eq!(format_mention_snippet("", "crates/kith-ui/"), "@crates/kith-ui/ ");
        assert_eq!(format_mention_snippet("", "docs/my notes.md"), "@\"docs/my notes.md\" ");
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod ui_tests {
    use crate::app::AppView;
    use crate::live::UiCmd;
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::{AppContext as _, TestAppContext};
    use kith_client::SessionSummary;
    use kith_protocol::extensions::{
        CustomAgentSummary, ExtensionScope, SessionExtensions, SkillSummary, SlashCommandSummary,
    };
    use kith_protocol::files::FileEntry;
    use kith_protocol::ids::{ProjectId, SessionId};
    use kith_protocol::model::Project;
    use kith_protocol::permission::PermissionMode;

    fn test_session(id: &str) -> SessionSummary {
        SessionSummary {
            id: SessionId::new(id),
            project_id: None,
            title: Some("Test".into()),
            title_generating: false,
            archived_at: None,
            pinned_at: None,
            cwd: Some("/tmp/kith".into()),
            model: Some("fake-model".into()),
            permission_mode: PermissionMode::Ask,
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[gpui::test]
    fn slash_completion_lists_builtin_commands_and_enabled_skills(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (cmd_tx, mut cmd_rx) = unbounded();
        let (_upd_tx, upd_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, upd_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let session = test_session("s1");
        cx.update(|window, cx| {
            app.update(cx, |view, cx| {
                view.sessions = vec![session.clone()];
                view.current = Some(session.id.clone());
                view.extensions = SessionExtensions {
                    skills: vec![SkillSummary {
                        name: "release".into(),
                        description: "Release checklist".into(),
                        scope: ExtensionScope::Global,
                        source: "global".into(),
                    }],
                    agents: vec![],
                    commands: vec![SlashCommandSummary {
                        name: "review".into(),
                        description: "Review diff".into(),
                        scope: ExtensionScope::Project,
                        accepts_arguments: true,
                        source: ".kith/commands".into(),
                    }],
                };
                view.composer.update(cx, |state, cx| {
                    state.set_value("/", window, cx);
                    state.set_selected_range(1..1, cx);
                });
                view.sync_composer_completion(window, cx);
                let entries = view.completion_entries();
                assert!(entries.iter().any(|e| e.title == "/compact"));
                assert!(entries.iter().any(|e| e.title == "/review"));
                assert!(entries.iter().any(|e| e.title == "/release"));

                // Confirming a skill inserts `/release ` for optional arguments.
                let skill_idx = entries.iter().position(|e| e.title == "/release").unwrap();
                view.confirm_completion_index(skill_idx, window, cx);
                assert_eq!(view.composer.read(cx).value().as_ref(), "/release ");

                // `/mode auto` switches permission mode on the active session.
                view.composer.update(cx, |state, cx| {
                    state.set_value("/mode auto", window, cx);
                    state.set_selected_range(10..10, cx);
                });
                view.sync_composer_completion(window, cx);
                view.confirm_completion(window, cx);
                assert_eq!(view.composer.read(cx).value().as_ref(), "");
            });
        });
        assert!(matches!(cmd_rx.try_recv(), Ok(UiCmd::SetMode { mode: PermissionMode::Auto, .. })));
    }

    #[gpui::test]
    fn mention_completion_inserts_agents_files_dirs_and_supports_draft_project(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (cmd_tx, mut cmd_rx) = unbounded();
        let (_upd_tx, upd_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, upd_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let project = Project {
            id: ProjectId::new("p1"),
            name: "kith".into(),
            root_path: "/tmp/kith".into(),
            sandbox: None,
            memory_enabled: true,
            use_global_memory: None,
            pinned_at: None,
            created_at: 0,
            last_used_at: 0,
        };
        cx.update(|window, cx| {
            app.update(cx, |view, cx| {
                view.set_draft_project(Some(project.clone()), cx);
                view.extensions = SessionExtensions {
                    skills: vec![],
                    agents: vec![CustomAgentSummary {
                        name: "auditor".into(),
                        description: "Security auditor".into(),
                        scope: ExtensionScope::Project,
                        mode: None,
                        tools: None,
                        model: None,
                        source: ".kith/agents".into(),
                    }],
                    commands: vec![],
                };
                view.composer.update(cx, |state, cx| {
                    state.set_value("@", window, cx);
                    state.set_selected_range(1..1, cx);
                });
                view.sync_composer_completion(window, cx);
                // Simulate server response arriving for the draft project search.
                view.completion.mention_files = vec![
                    FileEntry {
                        rel_path: "crates/kith-ui".into(),
                        name: "kith-ui".into(),
                        is_dir: true,
                        is_hidden: false,
                        ignored: false,
                    },
                    FileEntry {
                        rel_path: "src/app.rs".into(),
                        name: "app.rs".into(),
                        is_dir: false,
                        is_hidden: false,
                        ignored: false,
                    },
                ];
                let entries = view.completion_entries();
                assert!(entries.iter().any(|e| e.title == "@explore"));
                assert!(entries.iter().any(|e| e.title == "@auditor"));
                assert!(entries.iter().any(|e| e.title == "kith-ui/"));
                assert!(entries.iter().any(|e| e.title == "app.rs"));

                let dir_idx = entries.iter().position(|e| e.title == "kith-ui/").unwrap();
                view.confirm_completion_index(dir_idx, window, cx);
                assert_eq!(view.composer.read(cx).value().as_ref(), "@crates/kith-ui/ ");

                // Dismissing via Esc keeps focus and suppresses popup until leaving anchor.
                view.composer.update(cx, |state, cx| {
                    state.set_value("@ex", window, cx);
                    state.set_selected_range(3..3, cx);
                });
                view.sync_composer_completion(window, cx);
                assert!(view.completion_is_open());
                view.dismiss_completion(cx);
                assert!(!view.completion_is_open());
                view.sync_composer_completion(window, cx);
                assert!(!view.completion_is_open());
            });
        });

        let mut saw_project_ext = false;
        let mut saw_draft_search = false;
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                UiCmd::ListProjectExtensions(Some(pid)) if pid == project.id => saw_project_ext = true,
                UiCmd::SearchMentionFiles { session: None, project: Some(pid), .. } if pid == project.id => {
                    saw_draft_search = true;
                }
                _ => {}
            }
        }
        assert!(saw_project_ext);
        assert!(saw_draft_search);
    }

    #[gpui::test]
    fn keyboard_arrows_and_tab_navigate_and_confirm_slash_completion(cx: &mut TestAppContext) {
        use gpui_kit::Focusable as _;

        cx.update(gpui_kit::init);
        let (cmd_tx, mut cmd_rx) = unbounded();
        let (_upd_tx, upd_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, upd_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let session = test_session("s1");
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.sessions = vec![session.clone()];
                view.current = Some(session.id.clone());
                view.composer.focus_handle(cx).focus(window, cx);
                view.composer.update(cx, |state, cx| {
                    state.set_value("/", window, cx);
                    state.set_selected_range(1..1, cx);
                });
                view.sync_composer_completion(window, cx);
                assert!(view.completion_is_open());
                assert_eq!(view.completion.selected, 0);
            });
        });

        cx.simulate_keystrokes("down");
        app.read_with(cx, |view, _| {
            assert_eq!(view.completion.selected, 1);
        });

        cx.simulate_keystrokes("up");
        app.read_with(cx, |view, _| {
            assert_eq!(view.completion.selected, 0);
        });

        cx.simulate_keystrokes("escape");
        cx.update(|window, cx| {
            app.read_with(cx, |view, cx| {
                assert!(!view.completion_is_open());
                assert!(view.composer.focus_handle(cx).is_focused(window));
            });
        });

        // Re-open on `/mode ` and confirm the first mode option with Tab.
        cx.update(|window, cx| {
            app.update(cx, |view, cx| {
                view.composer.update(cx, |state, cx| {
                    state.set_value("/mode ", window, cx);
                    state.set_selected_range(6..6, cx);
                });
                view.sync_composer_completion(window, cx);
                assert!(view.completion_is_open());
            });
        });
        cx.simulate_keystrokes("tab");
        assert!(matches!(cmd_rx.try_recv(), Ok(UiCmd::SetMode { mode: PermissionMode::Ask, .. })));
    }
}
