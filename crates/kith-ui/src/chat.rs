use super::app::AppView;
use super::i18n::t;
use crate::theme::{KithTextStyle as _, KithTheme as _, KithTokens, tokens};
use gpui_kit::InteractiveElement as _;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::diff::{Diff, DiffMode};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::shimmer::ShimmerText;
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _, Theme, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::ids::ToolCallId;
use kith_protocol::message::{ContentBlock, Role};
use kith_protocol::owner::PreviewLayout;
use kith_protocol::permission::PermissionMode;
use kith_protocol::reasoning::{Reasoning, ThinkingMode};

impl AppView {
    fn link_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.link.is_empty() {
            return None;
        }
        let color = if self.link_is_error() { cx.theme().danger_foreground } else { cx.theme().muted_foreground };
        Some(
            div()
                .flex_none()
                .px(px(tokens::SPACE_4))
                .py(px(tokens::SPACE_1))
                .text_ui_small()
                .text_color(color)
                .child(self.link.clone())
                .into_any_element(),
        )
    }

    pub(super) fn render_main(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut column = v_flex().size_full().min_w_0();
        if self.current.is_none() {
            if let Some(link) = self.link_notice(cx) {
                column = column.child(link);
            }
            let empty = self.projects.is_empty();
            return column.child(
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(div().text_color(cx.theme().muted_foreground).child(t(work_mode_key(self.workspace))))
                    .child(
                        Button::new("workspace-start")
                            .ghost()
                            .icon(IconName::Plus)
                            .label(t(if empty { "sidebar-add-project" } else { "sidebar-new-session" }))
                            .on_click(cx.listener(|this, _, window, cx| this.start_session(window, cx))),
                    ),
            );
        }

        let Some(kind) = self.current_tabs().and_then(|tabs| tabs.active_tab()).cloned() else {
            if let Some(link) = self.link_notice(cx) {
                column = column.child(link);
            }
            return column.child(
                v_flex()
                    .id("conversation-pane")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .child(self.render_chat_content(window, cx)),
            );
        };
        let preview = self.render_tab_content(&kind, window, cx);
        if !self.split_preview() {
            if let Some(link) = self.link_notice(cx) {
                column = column.child(link);
            }
            return column.child(preview);
        }

        let drawer_open = self.drawer_open;
        let mut conversation = v_flex()
            .id("conversation-pane")
            .test_support()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(self.conversation_bar(window, cx));
        if let Some(link) = self.link_notice(cx) {
            conversation = conversation.child(link);
        }
        conversation =
            conversation.child(div().flex_1().min_h_0().min_w_0().child(self.render_chat_content(window, cx)));
        let theme = cx.theme().clone();
        let preview = v_flex()
            .id("preview-pane")
            .test_support()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .bg(theme.background)
            .child(self.preview_bar(window, drawer_open, cx))
            .child(div().flex_1().min_h_0().min_w_0().child(preview));
        column.child(
            div().flex_1().min_h_0().child(
                h_resizable("conversation-preview")
                    .child(
                        resizable_panel()
                            .size_range(px(tokens::CONVERSATION_SPLIT_MIN_WIDTH)..px(4000.))
                            .child(conversation),
                    )
                    .child(resizable_panel().size_range(px(180.)..px(4000.)).child(preview)),
            ),
        )
    }

    fn render_chat_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(self.render_conversation(window, cx))
            .child(self.render_composer(window, cx))
    }

    pub(super) fn split_preview(&self) -> bool {
        self.preview_layout() == PreviewLayout::Split && self.current_tabs().is_some_and(|tabs| tabs.visible)
    }

    /// Every tool call in the conversation: a 28 pt trigger row, with edit and write drawn as a
    /// file card with the inline diff.
    fn render_tool_row(&mut self, tool_ix: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let line = self.transcript.tools.get(tool_ix)?.clone();
        if line.name == "edit" || line.name == "write" {
            self.render_file_card(tool_ix, &line, cx)
        } else {
            Some(self.render_generic_tool(tool_ix, &line, cx))
        }
    }

    fn toggle_tool_row(&mut self, tool_ix: usize, cx: &mut Context<Self>) {
        if let Some(line) = self.transcript.tools.get_mut(tool_ix) {
            line.expanded = !line.expanded;
            cx.notify();
        }
    }

    fn render_generic_tool(
        &mut self,
        tool_ix: usize,
        line: &super::transcript::ToolLine,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let open = line.expanded;
        let running = line.output.is_none();
        let group: SharedString = format!("tool-{}", line.id).into();
        let chevron =
            div().opacity(if open { 1. } else { 0. }).group_hover(group.clone(), |this| this.opacity(1.)).child(
                Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size(px(tokens::SPACE_4)),
            );
        let title: AnyElement = if running {
            ShimmerText::new(line.name.clone()).text_ui().text_color(theme.muted_foreground).into_any_element()
        } else {
            div()
                .text_ui()
                .text_color(if line.error { theme.danger_foreground } else { theme.muted_foreground })
                .child(line.name.clone())
                .into_any_element()
        };
        let header = h_flex()
            .id(("tool-row", tool_ix))
            .test_support()
            .group(group)
            .h(px(tokens::TOOL_ROW_HEIGHT))
            .w_full()
            .min_w_0()
            .items_center()
            .gap(px(tokens::SPACE_2))
            .px(px(tokens::SPACE_1))
            .rounded(px(tokens::TOOL_ROW_RADIUS))
            .cursor_pointer()
            .hover(|this| this.bg(kit.overlay_hover))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_tool_row(tool_ix, cx)))
            .child(title)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_ui_small()
                    .text_color(kit.text_faint)
                    .child(line.detail.clone()),
            )
            .child(chevron);
        let mut row = v_flex().w_full().min_w_0().gap(px(tokens::SPACE_1)).child(header);
        if open {
            let mut body = v_flex()
                .w_full()
                .min_w_0()
                .gap(px(tokens::SPACE_1))
                .pl(px(tokens::TOOL_DETAIL_INDENT))
                .border_l_1()
                .border_color(theme.border)
                .child(div().text_ui_small().text_color(kit.text_faint).child(t("tool-input")))
                .child(div().text_code(&theme).text_color(theme.muted_foreground).child(format!("{:#}", line.input)));
            if let Some(output) = &line.output {
                body = body.child(div().text_ui_small().text_color(kit.text_faint).child(t("tool-output"))).child(
                    div()
                        .id(("tool-output", tool_ix))
                        .max_h(px(tokens::TOOL_DETAIL_MAX_HEIGHT))
                        .overflow_y_scroll()
                        .text_code(&theme)
                        .text_color(if line.error { theme.danger_foreground } else { theme.muted_foreground })
                        .child(output.clone()),
                );
            }
            row = row.child(body);
        }
        row.into_any_element()
    }

    fn render_file_card(
        &mut self,
        tool_ix: usize,
        line: &super::transcript::ToolLine,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let path = line.input.get("path").and_then(serde_json::Value::as_str).unwrap_or(&line.detail).to_string();
        let name = path.rsplit(['/', '\\']).next().filter(|name| !name.is_empty()).unwrap_or(&path).to_string();
        let diff = self.tool_diff(&line.id, cx);
        let open = line.expanded;
        let group: SharedString = format!("file-{}", line.id).into();
        let toggle_id = line.id.clone();
        let tab_id = line.id.clone();
        let mut header = h_flex()
            .id(("file-card-header", tool_ix))
            .test_support()
            .group(group.clone())
            .h(px(tokens::TOOL_ROW_HEIGHT))
            .w_full()
            .min_w_0()
            .items_center()
            .gap(px(tokens::SPACE_2))
            .px(px(tokens::SPACE_2))
            .cursor_pointer()
            .hover(|this| this.bg(kit.overlay_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(line) = this.transcript.tools.iter_mut().rev().find(|line| line.id == toggle_id) {
                    line.expanded = !line.expanded;
                }
                cx.notify();
            }))
            .child(Icon::new(IconName::File).size(px(tokens::SPACE_4)).text_color(theme.muted_foreground))
            .child(div().text_ui().text_color(theme.foreground).child(name));
        if let Some(diff) = &diff {
            header = header
                .child(div().text_ui_small().text_color(theme.success_foreground).child(format!("+{}", diff.additions)))
                .child(div().text_ui_small().text_color(theme.danger_foreground).child(format!("-{}", diff.deletions)));
        }
        header = header
            .child(div().flex_1())
            .child(
                div().opacity(if open { 1. } else { 0. }).group_hover(group, |this| this.opacity(1.)).child(
                    Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                        .size(px(tokens::SPACE_4))
                        .text_color(theme.muted_foreground),
                ),
            )
            .child(
                Button::new(("file-card-tab", tool_ix))
                    .ghost()
                    .h(px(tokens::SPACE_6))
                    .w(px(tokens::SPACE_6))
                    .rounded(px(tokens::TOOL_ROW_RADIUS))
                    .icon(IconName::ExternalLink)
                    .tooltip(t("tab-open-diff"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.open_diff_tab(&tab_id, cx);
                    })),
            );
        let mut card = v_flex()
            .w_full()
            .min_w_0()
            .rounded(px(tokens::RADIUS_LG))
            .border_1()
            .border_color(kit.border_muted)
            .bg(kit.layer_01)
            .overflow_hidden()
            .child(header);
        if open {
            match diff {
                Some(diff) => {
                    let mode = diff.state.read(cx).mode();
                    let unified = diff.state.clone();
                    let split = diff.state.clone();
                    let height = (diff.line_count as f32 * tokens::INLINE_DIFF_LINE_HEIGHT
                        + tokens::INLINE_DIFF_CHROME)
                        .clamp(tokens::INLINE_DIFF_MIN_HEIGHT, tokens::INLINE_DIFF_MAX_HEIGHT);
                    card = card
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .gap(px(tokens::SPACE_1))
                                .justify_end()
                                .px(px(tokens::SPACE_2))
                                .child(
                                    Button::new(("inline-diff-unified", tool_ix))
                                        .ghost()
                                        .xsmall()
                                        .selected(mode == DiffMode::Unified)
                                        .label(t("diff-mode-unified"))
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            unified.update(cx, |state, cx| state.set_mode(DiffMode::Unified, cx));
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new(("inline-diff-split", tool_ix))
                                        .ghost()
                                        .xsmall()
                                        .selected(mode == DiffMode::Split)
                                        .label(t("diff-mode-split"))
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            split.update(cx, |state, cx| state.set_mode(DiffMode::Split, cx));
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .id(("inline-diff-view", tool_ix))
                                .w_full()
                                .h(px(height))
                                .overflow_hidden()
                                .child(Diff::new(&diff.state).soft_wrap(true).size_full()),
                        );
                }
                None => {
                    card = card.child(div().px(px(tokens::SPACE_2)).pb(px(tokens::SPACE_2)).child(
                        div().text_code(&theme).text_color(theme.muted_foreground).child(format!("{:#}", line.input)),
                    ));
                }
            }
        }
        Some(card.into_any_element())
    }

    fn render_conversation(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let rows: Vec<(Role, String, String, Vec<ToolCallId>)> = self
            .transcript
            .messages
            .iter()
            .map(|message| {
                let calls = message
                    .content
                    .iter()
                    .filter_map(|block| match block {
                        ContentBlock::ToolUse { id, .. } => Some(id.clone()),
                        _ => None,
                    })
                    .collect();
                let thought = message
                    .content
                    .iter()
                    .filter_map(|block| match block {
                        ContentBlock::Thinking { text, .. } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n");
                (message.role, thought, message.text(), calls)
            })
            .collect();
        let anchors = super::transcript::prompt_anchors(&self.transcript.messages, &self.transcript.prompts);
        let mut shown = std::collections::HashSet::new();
        let outgoing = self.outgoing.clone();
        let show_draft = !self.transcript.draft.is_empty();
        let notice = self.transcript.notice.clone();
        let narrow = self.split_preview() || window.viewport_size().width < px(tokens::CONVERSATION_NARROW_BREAKPOINT);
        let side = if narrow { tokens::CONVERSATION_PAD_X_NARROW } else { tokens::CONVERSATION_PAD_X };
        let mut column = v_flex()
            .w_full()
            .min_w_0()
            .pt(px(tokens::CONVERSATION_TOP_PAD))
            .pb(px(tokens::SPACE_8))
            .gap(px(tokens::RHYTHM_S));
        if self.conversation_full() {
            column = column.px(px(side));
        } else {
            column = column.max_w(px(tokens::CONVERSATION_CONTENT_WIDTH)).mx_auto().px(px(side));
        }

        for (index, (role, thought, text, calls)) in rows.into_iter().enumerate() {
            if !thought.trim().is_empty() {
                let secs = self.thinking_secs.get(&index).copied();
                column = column.child(
                    div().w_full().pt(px(tokens::SPACE_1)).child(self.render_thinking(index, thought, false, secs, cx)),
                );
            }
            if !text.is_empty() {
                column = match role {
                    Role::User => column
                        .child(div().w_full().py(px(tokens::RHYTHM_S)).child(user_message(&text, false, &theme, &kit))),
                    Role::Assistant => column.child(div().w_full().min_w_0().child(reply_text(
                        format!("msg-{index}"),
                        text,
                        &theme,
                        &kit,
                    ))),
                };
            }
            for call in calls {
                if let Some(tool_ix) = self.transcript.tools.iter().rposition(|line| line.id == call)
                    && shown.insert(tool_ix)
                    && let Some(card) = self.render_tool_row(tool_ix, cx)
                {
                    column = column.child(div().w_full().pt(px(tokens::SPACE_1)).child(card));
                }
            }
            for (card_ix, anchor) in anchors.iter().enumerate() {
                if *anchor == Some(index)
                    && let Some(card) = self.render_prompt_card(card_ix, cx)
                {
                    column = column.child(div().w_full().pt(px(tokens::RHYTHM_S)).child(card));
                }
            }
        }
        // Calls that started live before their assistant message landed.
        for tool_ix in 0..self.transcript.tools.len() {
            if !shown.contains(&tool_ix)
                && let Some(card) = self.render_tool_row(tool_ix, cx)
            {
                column = column.child(div().w_full().pt(px(tokens::SPACE_1)).child(card));
            }
        }
        for (card_ix, anchor) in anchors.iter().enumerate() {
            if anchor.is_none()
                && let Some(card) = self.render_prompt_card(card_ix, cx)
            {
                column = column.child(div().w_full().pt(px(tokens::RHYTHM_S)).child(card));
            }
        }
        for text in outgoing {
            column =
                column.child(div().w_full().py(px(tokens::RHYTHM_S)).child(user_message(&text, true, &theme, &kit)));
        }
        if !self.transcript.thinking.trim().is_empty() {
            let live = self.run_status.phase == Some(super::run_status::Phase::Thinking);
            let secs = self.run_status.last_thinking_ms.map(|ms| ms / 1000);
            let thought = self.transcript.thinking.clone();
            column = column.child(div().w_full().pt(px(tokens::SPACE_1)).child(self.render_thinking(
                super::prompt_cards::LIVE_THINKING,
                thought,
                live,
                secs,
                cx,
            )));
        }
        if show_draft {
            column = column.child(
                div().w_full().min_w_0().child(
                    TextView::new(&self.live)
                        .text_body()
                        .text_color(theme.foreground)
                        .style(reply_style(&kit))
                        .stream_fade(true),
                ),
            );
        }
        if !notice.is_empty() {
            column = column.child(div().text_ui().text_color(theme.danger_foreground).child(notice));
        }

        if self.transcript.messages.is_empty()
            && self.outgoing.is_empty()
            && !show_draft
            && self.transcript.notice.is_empty()
            && self.transcript.prompts.is_empty()
            && self.transcript.thinking.is_empty()
            && !self.run_status.is_running()
        {
            let key = match self.workspace {
                kith_client::WorkMode::Coding => "workspace-welcome-coding",
                kith_client::WorkMode::Office => "workspace-welcome-office",
            };
            column = column.child(
                v_flex()
                    .items_center()
                    .gap_2()
                    .pt(px(88.))
                    .child(div().text_ui_medium().text_color(theme.muted_foreground).child(t("app-name")))
                    .child(div().text_heading_1().child(t(key))),
            );
        }
        if std::mem::take(&mut self.stick_bottom) {
            self.chat_scroll.scroll_to_bottom();
            cx.notify();
        }
        div()
            .id("chat-scroll")
            .track_scroll(&self.chat_scroll)
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .child(column)
    }

    /// Open the searchable model picker. Models are grouped by provider and limited to what the
    /// composer can actually switch to.
    fn open_model_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session_id) = self.current.clone() else { return };
        let current = self.current_session().and_then(|session| session.model.clone()).unwrap_or_default();
        let prefs = &self.owner_config.model;
        let mut groups = Vec::new();
        let mut targets: Vec<Vec<(String, String)>> = Vec::new();
        for option in &self.providers.providers {
            if !(option.has_key || option.plan_account.is_some()) {
                continue;
            }
            let mut items = Vec::new();
            let mut section = Vec::new();
            for item in &option.models {
                if !prefs.enabled(&option.id, &item.id, option.kind != "aggregator") {
                    continue;
                }
                let label = item.display_name.as_ref().unwrap_or(&item.id).to_string();
                let selected = current == format!("{}/{}", option.id, item.id);
                items.push(CommandItem::new().label(label).checked(selected));
                section.push((option.id.clone(), item.id.clone()));
            }
            if !items.is_empty() {
                groups.push(CommandGroup::new().label(provider_label(&option.id)).items(items));
                targets.push(section);
            }
        }
        let targets = std::rc::Rc::new(targets);
        let state = cx.new(|cx| CommandState::new(window, cx));
        let focus = state.focus_handle(cx);
        let view = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let targets = targets.clone();
            let view = view.clone();
            let session_id = session_id.clone();
            let mut command = Command::new(&state)
                .placeholder(t("model-search"))
                .aria_label(t("settings-model-picker"))
                .empty(|_, _, _| div().p(px(tokens::SPACE_3)).child(t("model-empty")));
            for group in groups.clone() {
                command = command.group(group);
            }
            let command = command.on_confirm(move |path, window, cx| {
                let Some((provider, model)) = targets.get(path.section).and_then(|section| section.get(path.row))
                else {
                    return;
                };
                let provider = provider.clone();
                let model = model.clone();
                let session_id = session_id.clone();
                let _ = view.update(cx, |view, cx| {
                    window.close_dialog(cx);
                    if view
                        .cmd_tx
                        .unbounded_send(super::live::UiCmd::SelectModel { id: session_id, provider, model })
                        .is_err()
                    {
                        view.link = t("settings-link-closed").to_string();
                    }
                    cx.notify();
                });
            });
            dialog.title(t("settings-model-picker")).child(command)
        });
        focus.focus(window, cx);
    }

    /// The selected model's reasoning choices, or `None` when the model does not support them.
    fn effort_choices(&self, spec: &str) -> Option<EffortChoices> {
        let (provider, model) = spec.split_once('/')?;
        let option = self.providers.providers.iter().find(|option| option.id == provider)?;
        let item = option.models.iter().find(|item| item.id == model)?;
        let desc = item.capabilities.reasoning.value()?;
        let selected = self.owner_config.model.choice(provider, model, Some(desc));
        let mut choices = vec![(ThinkingMode::ProviderDefault, t("model-default"))];
        match desc {
            Reasoning::Toggle { .. } => {
                choices.extend([(ThinkingMode::Off, t("model-off")), (ThinkingMode::On, t("model-on"))])
            }
            Reasoning::Effort { levels, .. } => {
                choices.extend(
                    levels
                        .choices()
                        .iter()
                        .map(|level| (ThinkingMode::Effort(*level), reasoning_label(ThinkingMode::Effort(*level)))),
                );
            }
        }
        Some(EffortChoices { selected, label: reasoning_label(selected), choices })
    }

    fn permission_trigger(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.current_session()?;
        let session_id = session.id.clone();
        let current = session.permission_mode;
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let dot = match current {
            PermissionMode::Manual => kit.text_faint,
            PermissionMode::Plan => theme.info_foreground,
            PermissionMode::AcceptEdits => theme.primary,
            PermissionMode::Auto => theme.success_foreground,
            PermissionMode::DontAsk => theme.warning_foreground,
        };
        let view = cx.entity().downgrade();
        Some(
            Button::new("composer-mode")
                .ghost()
                .h(px(tokens::COMPOSER_TRIGGER_HEIGHT))
                .pl(px(tokens::COMPOSER_TRIGGER_PAD_START))
                .pr(px(tokens::COMPOSER_TRIGGER_PAD_END_CHEVRON))
                .rounded(px(tokens::RADIUS_PILL))
                .bg(kit.layer_02)
                .tooltip(t("settings-current-mode"))
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(tokens::SPACE_1_5))
                        .text_ui_small()
                        .text_color(theme.foreground.opacity(0.86))
                        .child(div().size(px(tokens::SIDEBAR_STATUS_DOT)).rounded_full().bg(dot))
                        .child(t(mode_key(current)))
                        .child(
                            Icon::new(IconName::ChevronDown)
                                .size(px(tokens::ICON_SIZE_SMALL))
                                .text_color(theme.muted_foreground),
                        ),
                )
                .dropdown_menu(move |menu, _, _| {
                    let mut menu = menu;
                    for mode in [
                        PermissionMode::Manual,
                        PermissionMode::Plan,
                        PermissionMode::AcceptEdits,
                        PermissionMode::Auto,
                        PermissionMode::DontAsk,
                    ] {
                        let view = view.clone();
                        let id = session_id.clone();
                        menu = menu.item(PopupMenuItem::new(t(mode_key(mode))).checked(mode == current).on_click(
                            move |_, _, cx| {
                                let id = id.clone();
                                let _ = view.update(cx, |view, cx| {
                                    if view.cmd_tx.unbounded_send(super::live::UiCmd::SetMode { id, mode }).is_err() {
                                        view.link = t("settings-link-closed").to_string();
                                        cx.notify();
                                    }
                                });
                            },
                        ));
                    }
                    menu
                })
                .into_any_element(),
        )
    }

    fn model_trigger(&self, spec: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (provider, model) = spec.split_once('/')?;
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let display = self
            .providers
            .providers
            .iter()
            .find(|option| option.id == provider)
            .and_then(|option| option.models.iter().find(|item| item.id == model))
            .and_then(|item| item.display_name.clone())
            .unwrap_or_else(|| model.to_string());
        let compact = self.split_preview() || self.owner_config.display.ui_font_size > 16;
        let label = h_flex()
            .min_w_0()
            .items_center()
            .gap(px(tokens::SPACE_1))
            .text_ui_small()
            .when(!compact, |row| {
                row.child(div().flex_none().text_color(kit.text_faint).child(provider_label(provider)))
                    .child(div().flex_none().text_color(kit.text_faint).child("/"))
            })
            .child(
                div()
                    .min_w_0()
                    .max_w(px(if compact { 132. } else { 280. }))
                    .truncate()
                    .text_color(theme.foreground.opacity(0.86))
                    .child(display),
            )
            .child(
                Icon::new(IconName::ChevronDown).size(px(tokens::ICON_SIZE_SMALL)).text_color(theme.muted_foreground),
            );
        Some(
            div()
                .min_w_0()
                .flex_shrink_1()
                .child(
                    Button::new("choose-model")
                        .ghost()
                        .h(px(tokens::COMPOSER_TRIGGER_HEIGHT))
                        .pl(px(tokens::COMPOSER_TRIGGER_PAD_START))
                        .pr(px(tokens::COMPOSER_TRIGGER_PAD_END_CHEVRON))
                        .gap(px(tokens::COMPOSER_TRIGGER_GAP))
                        .rounded(px(tokens::RADIUS_PILL))
                        .tooltip(t("settings-model-picker"))
                        .child(label)
                        .on_click(cx.listener(|this, _, window, cx| this.open_model_picker(window, cx))),
                )
                .into_any_element(),
        )
    }

    fn effort_trigger(&self, spec: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let effort = self.effort_choices(spec)?;
        let theme = cx.theme().clone();
        let shown =
            !matches!(effort.selected, ThinkingMode::ProviderDefault) || self.composer_hovered || self.effort_menu_open;
        let view = cx.entity().downgrade();
        let key = spec.to_string();
        let selected = effort.selected;
        let choices = effort.choices.clone();
        let label = effort.label.clone();
        Some(
            Button::new("effort")
                .ghost()
                .h(px(tokens::COMPOSER_TRIGGER_HEIGHT))
                .pl(px(tokens::COMPOSER_TRIGGER_PAD_START))
                .pr(px(tokens::COMPOSER_TRIGGER_PAD_END_CHEVRON))
                .gap(px(tokens::COMPOSER_TRIGGER_GAP))
                .rounded(px(tokens::RADIUS_PILL))
                .opacity(if shown { 1. } else { 0. })
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(tokens::COMPOSER_TRIGGER_GAP))
                        .text_ui_small()
                        .text_color(theme.muted_foreground)
                        .child(label)
                        .child(
                            Icon::new(IconName::ChevronDown)
                                .size(px(tokens::ICON_SIZE_SMALL))
                                .text_color(theme.muted_foreground),
                        ),
                )
                .dropdown_menu(move |menu, _, _| {
                    let mut menu = menu;
                    for (mode, label) in choices.iter().cloned() {
                        let view = view.clone();
                        let key = key.clone();
                        menu =
                            menu.item(PopupMenuItem::new(label).checked(mode == selected).on_click(move |_, _, cx| {
                                let key = key.clone();
                                let _ = view.update(cx, |view, cx| {
                                    let Some((provider, model)) = key.split_once('/') else { return };
                                    view.owner_config
                                        .model
                                        .thinking
                                        .entry(provider.to_string())
                                        .or_default()
                                        .insert(model.to_string(), mode);
                                    view.save_owner_config(false, cx);
                                    cx.notify();
                                });
                            }));
                    }
                    menu
                })
                .on_open_change(cx.listener(|this, open, _, cx| {
                    this.effort_menu_open = *open;
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    fn send_or_stop(&self, cx: &mut Context<Self>) -> AnyElement {
        let running = self.run_status.is_running();
        if running {
            let id = self.current.clone();
            Button::new("stop")
                .danger()
                .small()
                .h(px(tokens::COMPOSER_SEND_SIZE))
                .w(px(tokens::COMPOSER_SEND_SIZE))
                .rounded(px(tokens::RADIUS_PILL))
                .icon(IconName::Square)
                .tooltip(t("chat-interrupt"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let Some(id) = id.clone() else { return };
                    if this.cmd_tx.unbounded_send(super::live::UiCmd::Interrupt { id }).is_err() {
                        this.link = t("settings-link-closed").to_string();
                        cx.notify();
                    }
                }))
                .into_any_element()
        } else {
            Button::new("send")
                .primary()
                .small()
                .h(px(tokens::COMPOSER_SEND_SIZE))
                .w(px(tokens::COMPOSER_SEND_SIZE))
                .rounded(px(tokens::RADIUS_PILL))
                .icon(IconName::ArrowUp)
                .tooltip(t("chat-send"))
                .on_click(cx.listener(|this, _, window, cx| this.send_message(window, cx)))
                .into_any_element()
        }
    }

    fn render_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let full = self.conversation_full();
        let narrow = self.split_preview() || window.viewport_size().width < px(tokens::CONVERSATION_NARROW_BREAKPOINT);
        let side = if narrow { tokens::CONVERSATION_PAD_X_NARROW } else { tokens::CONVERSATION_PAD_X };
        let model = self.current_session().and_then(|session| session.model.clone()).unwrap_or_default();
        let status = self.render_run_status(cx);
        let hint = self.render_pending_hint(cx);
        let focused = self.composer.focus_handle(cx).is_focused(window);
        let above = (status.is_some() || hint.is_some()).then(|| {
            let mut row = h_flex()
                .w_full()
                .pb(px(tokens::SPACE_2))
                .gap(px(tokens::SPACE_2))
                .flex_wrap()
                .items_center()
                .children(status)
                .child(div().flex_1())
                .children(hint);
            if !full {
                row = row.max_w(px(tokens::COMPOSER_STANDARD_WIDTH)).mx_auto();
            }
            row
        });
        let editor = div().w_full().min_w_0().px(px(tokens::SPACE_1)).child(
            Textarea::new(&self.composer).bordered(false).appearance(false).max_h(px(tokens::COMPOSER_MAX_HEIGHT)),
        );
        let toolbar = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap(px(tokens::SPACE_1_5))
            .pt(px(tokens::SPACE_1))
            .child(
                Button::new("attach")
                    .ghost()
                    .h(px(tokens::COMPOSER_TRIGGER_HEIGHT))
                    .w(px(tokens::COMPOSER_TRIGGER_HEIGHT))
                    .rounded(px(tokens::RADIUS_PILL))
                    .icon(IconName::Plus)
                    .tooltip(t("chat-attach")),
            )
            .children(self.permission_trigger(cx))
            .child(div().flex_1().min_w(px(tokens::SPACE_1)))
            .children(self.model_trigger(&model, cx))
            .children(self.effort_trigger(&model, cx))
            .child(self.send_or_stop(cx));
        let mut input = v_flex()
            .w_full()
            .gap(px(tokens::SPACE_1))
            .child(editor)
            .child(toolbar)
            .px(px(tokens::SPACE_2 + tokens::SPACE_1))
            .pt(px(tokens::SPACE_2))
            .pb(px(tokens::SPACE_2))
            .rounded(px(tokens::COMPOSER_RADIUS))
            .border_1()
            .border_color(if focused { theme.ring } else { theme.border })
            .bg(kit.composer_fill)
            .shadow_sm();
        if !full {
            input = input.max_w(px(tokens::COMPOSER_STANDARD_WIDTH)).mx_auto();
        }
        let mut frame = div()
            .id("composer")
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .pt(px(tokens::SPACE_2))
            .pb(px(tokens::COMPOSER_DOCK_SIDE))
            .on_hover(cx.listener(|this, hovered, _, cx| {
                if this.composer_hovered != *hovered {
                    this.composer_hovered = *hovered;
                    cx.notify();
                }
            }))
            .children(above)
            .child(input);
        if full || narrow {
            frame = frame.px(px(side - tokens::COMPOSER_DOCK_SIDE));
        }
        frame
    }
}

fn provider_label(provider: &str) -> String {
    match provider {
        "openai" => "OpenAI".into(),
        "commandcode" => "Command Code".into(),
        "deepseek" => "DeepSeek".into(),
        "anthropic" => "Anthropic".into(),
        "opencode" => "OpenCode Zen".into(),
        "openrouter" => "OpenRouter".into(),
        other => other.to_string(),
    }
}

fn reasoning_label(mode: ThinkingMode) -> SharedString {
    match mode {
        ThinkingMode::ProviderDefault => t("model-default"),
        ThinkingMode::Off => t("model-off"),
        ThinkingMode::On => t("model-on"),
        ThinkingMode::Effort(level) => format!("{level:?}").into(),
    }
}

struct EffortChoices {
    selected: ThinkingMode,
    label: SharedString,
    choices: Vec<(ThinkingMode, SharedString)>,
}

fn reply_style(kit: &KithTokens) -> TextViewStyle {
    let scale = kit.ui_scale;
    TextViewStyle::default()
        .code_block(StyleRefinement::default().text_size(kit.code_size).line_height(kit.code_size * 1.55))
        .heading_font_size(move |level, _| match level {
            1 => px(tokens::HEADING_1_SIZE * scale),
            2 => px(tokens::HEADING_2_SIZE * scale),
            3 => px(tokens::HEADING_3_SIZE * scale),
            _ => px(tokens::BODY_SIZE * scale),
        })
        .inline_code(HighlightStyle { background_color: Some(kit.inline_code_background), ..Default::default() })
}

fn reply_text(id: String, text: String, theme: &Theme, kit: &KithTokens) -> TextView {
    TextView::markdown(SharedString::from(id), text).text_body().text_color(theme.foreground).style(reply_style(kit))
}

fn user_message(text: &str, sending: bool, theme: &Theme, kit: &KithTokens) -> impl IntoElement {
    h_flex().w_full().justify_end().child(
        div()
            .max_w(px(tokens::USER_BUBBLE_MAX_WIDTH))
            .px(px(tokens::USER_BUBBLE_PAD_X))
            .py(px(tokens::USER_BUBBLE_PAD_Y))
            .rounded(px(tokens::USER_BUBBLE_RADIUS))
            .text_bubble()
            .text_color(theme.foreground)
            .bg(if sending { kit.layer_01 } else { kit.layer_02 })
            .child(text.to_string()),
    )
}

pub(super) fn work_mode_key(mode: kith_client::WorkMode) -> &'static str {
    match mode {
        kith_client::WorkMode::Coding => "work-mode-coding",
        kith_client::WorkMode::Office => "work-mode-office",
    }
}

pub(super) fn mode_key(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Manual => "mode-manual",
        PermissionMode::AcceptEdits => "mode-accept-edits",
        PermissionMode::Auto => "mode-auto",
        PermissionMode::Plan => "mode-plan",
        PermissionMode::DontAsk => "mode-dont-ask",
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::AppView;
    use crate::live::UiUpdate;
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, TestAppContext};
    use kith_client::{SessionSnapshot, SessionSummary};
    use kith_protocol::ids::{ProjectId, SessionId, ToolCallId};
    use kith_protocol::message::{ContentBlock, Message, Role};

    #[gpui::test]
    fn every_tool_call_renders_as_a_row_in_the_conversation(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.expect("app view");
        let call = ToolCallId::new("call-bash");
        let summary = SessionSummary {
            id: SessionId::new("s1"),
            project_id: ProjectId::new("p1"),
            title: None,
            archived_at: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            work_mode: Default::default(),
            status: "idle".into(),
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        };
        let snapshot = SessionSnapshot {
            id: SessionId::new("s1"),
            project_id: ProjectId::new("p1"),
            title: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            work_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 2,
            messages: vec![
                Message::assistant(vec![ContentBlock::ToolUse {
                    id: call.clone(),
                    name: "bash".into(),
                    input: serde_json::json!({"command": "echo hi"}),
                }]),
                Message {
                    role: Role::User,
                    content: vec![ContentBlock::ToolResult {
                        tool_use_id: call,
                        content: "hi".into(),
                        is_error: false,
                    }],
                },
            ],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            resolved_prompts: vec![],
        };
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![summary]))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::Snapshot(snapshot))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            assert!(window.try_find(("tool-row", 0usize)).is_some());
            assert!(app.read(cx).transcript.tools.iter().any(|line| line.output.is_some()));
        });
    }
}
