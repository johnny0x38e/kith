use super::app::AppView;
use super::i18n::t;
use super::live::session_label;
use gpui_kit::component::bubble::{Bubble, BubbleVariant};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{Diff, DiffMode};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::message::{Message as ChatBubble, MessageAlignment, MessageContent};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme as _, IconName, Selectable as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::ids::ToolCallId;
use kith_protocol::message::{ContentBlock, Role};
use kith_protocol::permission::PermissionMode;

impl AppView {
    pub(super) fn render_main(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let link = self.link.clone();
        let show_link = !link.is_empty();
        let mut column = v_flex().size_full().min_w_0();
        if show_link {
            let color = if self.link_is_error() { cx.theme().danger } else { cx.theme().muted_foreground };
            column = column.child(div().flex_none().px_4().py_1().text_xs().text_color(color).child(link));
        }
        if self.current.is_some() {
            column = column.child(div().flex_none().px_2().child(self.render_tab_bar(cx)));
        }
        match self.current_tabs().and_then(|tabs| tabs.active_tab()).cloned() {
            Some(kind) => column.child(div().flex_1().min_h_0().child(self.render_tab_content(&kind, window, cx))),
            None => column.child(self.render_conversation(cx)).child(self.render_composer(cx)),
        }
    }

    /// Edit and write calls show a collapsible diff under their card in the conversation (K-172).
    fn inline_tool_card(&mut self, tool_ix: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let line = self.transcript.tools.get(tool_ix)?.clone();
        if line.name != "edit" && line.name != "write" {
            return None;
        }
        let theme = cx.theme().clone();
        let diff = self.tool_diff(&line.id, cx);
        let open = self.inline_open.contains(&line.id);
        let status = if line.output.is_none() {
            t("tool-status-running")
        } else if line.error {
            t("tool-status-error")
        } else {
            t("tool-status-done")
        };
        let toggle_id = line.id.clone();
        let tab_id = line.id.clone();
        let mut header = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap_2()
            .child(
                Button::new(("inline-diff-toggle", tool_ix))
                    .ghost()
                    .xsmall()
                    .icon(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                    .tooltip(if open { t("tool-collapse") } else { t("tool-expand") })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.inline_open.remove(&toggle_id) {
                            this.inline_open.insert(toggle_id.clone());
                        }
                        cx.notify();
                    })),
            )
            .child(div().flex_none().text_sm().font_semibold().child(line.name.clone()))
            .child(div().flex_1().min_w_0().truncate().text_xs().text_color(theme.muted_foreground).child(line.detail));
        if let Some(diff) = &diff {
            header = header
                .child(div().text_xs().text_color(theme.success).child(format!("+{}", diff.additions)))
                .child(div().text_xs().text_color(theme.danger).child(format!("-{}", diff.deletions)))
                .child(
                    Button::new(("inline-diff-tab", tool_ix))
                        .ghost()
                        .xsmall()
                        .icon(IconName::ExternalLink)
                        .tooltip(t("tab-open-diff"))
                        .on_click(cx.listener(move |this, _, _, cx| this.open_diff_tab(&tab_id, cx))),
                );
        }
        header = header.child(div().flex_none().text_xs().text_color(theme.muted_foreground).child(status));
        let mut card =
            v_flex().w_full().gap_1().p_2().rounded(theme.radius).border_1().border_color(theme.border).child(header);
        if open && let Some(diff) = diff {
            let mode = diff.state.read(cx).mode();
            let unified = diff.state.clone();
            let split = diff.state.clone();
            let height = (diff.line_count as f32 * 22.0 + 48.0).clamp(120.0, 420.0);
            card = card
                .child(
                    h_flex()
                        .gap_1()
                        .justify_end()
                        .child(
                            Button::new(("inline-diff-unified", tool_ix))
                                .ghost()
                                .xsmall()
                                .selected(mode == DiffMode::Unified)
                                .label(t("diff-mode-unified"))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    unified.update(cx, |s, cx| s.set_mode(DiffMode::Unified, cx));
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
                                    split.update(cx, |s, cx| s.set_mode(DiffMode::Split, cx));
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
        Some(card.into_any_element())
    }

    pub(super) fn render_toolbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let title = if self.settings.is_some() {
            t("sidebar-settings").to_string()
        } else {
            self.current_session().map(session_label).unwrap_or_else(|| t("app-name").to_string())
        };
        let mode = self.current_session().map(|session| session.permission_mode).unwrap_or(PermissionMode::Manual);
        let drawer_open = self.drawer_open;
        let dark = theme.is_dark();

        h_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .px_2()
            .gap_2()
            .items_center()
            .child(
                Button::new("sidebar-toggle")
                    .ghost()
                    .small()
                    .selected(self.sidebar_open)
                    .icon(if self.sidebar_open { IconName::PanelLeftClose } else { IconName::PanelLeftOpen })
                    .tooltip(if self.sidebar_open { t("toolbar-sidebar-hide") } else { t("toolbar-sidebar-show") })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))),
            )
            .child(div().flex_1().min_w_0().truncate().text_sm().font_semibold().child(title))
            .when(self.settings.is_none(), |bar| bar.child(Tag::secondary().small().child(t(mode_key(mode)))))
            .when_some(self.current_session().map(|s| s.work_mode).filter(|_| self.settings.is_none()), |bar, work| {
                bar.child(
                    Button::new("work-mode")
                        .ghost()
                        .small()
                        .label(t(work_mode_key(work)))
                        .tooltip(t("toolbar-work-mode"))
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_work_mode(cx))),
                )
            })
            .when(self.settings.is_none() && self.current.is_some(), |bar| {
                bar.child(
                    Button::new("session-actions")
                        .ghost()
                        .small()
                        .label("…")
                        .tooltip(t("session-actions"))
                        .on_click(cx.listener(|this, _, window, cx| this.show_session_actions(window, cx))),
                )
            })
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(
                        Button::new("palette")
                            .ghost()
                            .small()
                            .icon(IconName::Search)
                            .tooltip(t("toolbar-search"))
                            .on_click(cx.listener(|this, _, window, cx| this.open_palette(window, cx))),
                    )
                    .when_some(Keystroke::parse(super::palette::SHORTCUT).ok(), |el, ks| el.child(Kbd::new(ks))),
            )
            .child(
                Button::new("theme")
                    .ghost()
                    .small()
                    .icon(if dark { IconName::Sun } else { IconName::Moon })
                    .tooltip(if dark { t("toolbar-theme-light") } else { t("toolbar-theme-dark") })
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_theme(window, cx))),
            )
            .when(self.settings.is_none(), |bar| {
                bar.child(
                    Button::new("drawer")
                        .ghost()
                        .small()
                        .selected(drawer_open)
                        .icon(if drawer_open { IconName::PanelRightClose } else { IconName::PanelRightOpen })
                        .tooltip(if drawer_open { t("toolbar-drawer-hide") } else { t("toolbar-drawer-show") })
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_drawer(cx))),
                )
            })
    }

    fn render_conversation(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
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
        let mut column = v_flex().w_full().max_w(px(768.)).mx_auto().px_6().py_6().gap_6();

        for (index, (role, thought, text, calls)) in rows.into_iter().enumerate() {
            if !thought.trim().is_empty() {
                let secs = self.thinking_secs.get(&index).copied();
                column = column.child(self.render_thinking(index, thought, false, secs, cx));
            }
            if !text.is_empty() {
                column = match role {
                    Role::User => column.child(user_message(&text)),
                    Role::Assistant => column.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_sm()
                            .child(TextView::markdown(SharedString::from(format!("msg-{index}")), text)),
                    ),
                };
            }
            for call in calls {
                if let Some(tool_ix) = self.transcript.tools.iter().rposition(|line| line.id == call)
                    && shown.insert(tool_ix)
                    && let Some(card) = self.inline_tool_card(tool_ix, cx)
                {
                    column = column.child(card);
                }
            }
            for (card_ix, anchor) in anchors.iter().enumerate() {
                if *anchor == Some(index)
                    && let Some(card) = self.render_prompt_card(card_ix, cx)
                {
                    column = column.child(card);
                }
            }
        }
        // Calls that started live before their assistant message landed.
        for tool_ix in 0..self.transcript.tools.len() {
            if !shown.contains(&tool_ix)
                && let Some(card) = self.inline_tool_card(tool_ix, cx)
            {
                column = column.child(card);
            }
        }
        for (card_ix, anchor) in anchors.iter().enumerate() {
            if anchor.is_none()
                && let Some(card) = self.render_prompt_card(card_ix, cx)
            {
                column = column.child(card);
            }
        }
        for text in outgoing {
            column = column.child(user_message(&text));
        }
        if !self.transcript.thinking.trim().is_empty() {
            let live = self.run_status.phase == Some(super::run_status::Phase::Thinking);
            let secs = self.run_status.last_thinking_ms.map(|ms| ms / 1000);
            let thought = self.transcript.thinking.clone();
            column = column.child(self.render_thinking(super::prompt_cards::LIVE_THINKING, thought, live, secs, cx));
        }
        if show_draft {
            column =
                column.child(div().w_full().min_w_0().text_sm().child(TextView::new(&self.live).stream_fade(true)));
        }
        if !notice.is_empty() {
            column = column.child(div().text_sm().text_color(cx.theme().danger).child(notice));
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

    fn model_controls(&self, spec: &str, cx: &mut Context<Self>) -> impl IntoElement {
        use kith_protocol::reasoning::{Reasoning, ThinkingMode};
        let (provider, model) = spec.split_once('/').unwrap_or(("", spec));
        let prefs = &self.owner_config.model;
        let mut row = h_flex().flex_wrap().gap_1();
        let mut list = v_flex().gap_1();
        let mut index = 0usize;
        if self.providers.providers.iter().any(|p| p.id == provider && p.plan_account.is_some()) {
            row = row.child(t("plan-using"));
            #[cfg(not(target_family = "wasm"))]
            {
                row = row.child(Button::new("plan-usage").small().label(t("plan-usage")).on_click(|_, _, _| {
                    let _ = open::that("https://chatgpt.com/#settings/Usage");
                }));
            }
        }
        for option in &self.providers.providers {
            for item in &option.models {
                if !prefs.enabled(&option.id, &item.id, option.kind != "aggregator") {
                    continue;
                }
                if option.id == provider
                    && item.id == model
                    && let Some(desc) = item.capabilities.reasoning.value()
                {
                    let selected = prefs.choice(provider, model, Some(desc));
                    let mut choices = vec![(ThinkingMode::ProviderDefault, t("model-default").to_string())];
                    match desc {
                        Reasoning::Toggle { .. } => choices.extend([
                            (ThinkingMode::Off, t("model-off").to_string()),
                            (ThinkingMode::On, t("model-on").to_string()),
                        ]),
                        Reasoning::Effort { levels, .. } => choices.extend(
                            levels
                                .choices()
                                .iter()
                                .map(|level| (ThinkingMode::Effort(*level), format!("{level:?}").to_lowercase())),
                        ),
                        Reasoning::Budget { min, max, default } => {
                            choices.push((ThinkingMode::Off, t("model-off").to_string()));
                            let mut values = vec![*min, *default, *max, 2048, 4096, 8192, 16384];
                            if let ThinkingMode::Budget(n) = selected {
                                values.push(n);
                            }
                            values.sort_unstable();
                            values.dedup();
                            choices.extend(
                                values
                                    .into_iter()
                                    .filter(|n| (*min..=*max).contains(n))
                                    .map(|n| (ThinkingMode::Budget(n), n.to_string())),
                            );
                        }
                    }
                    for (i, (choice, label)) in choices.into_iter().enumerate() {
                        let key = (provider.to_owned(), model.to_owned());
                        row = row.child(
                            Button::new(("effort", i)).small().selected(choice == selected).label(label).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.owner_config
                                        .model
                                        .thinking
                                        .entry(key.0.clone())
                                        .or_default()
                                        .insert(key.1.clone(), choice);
                                    this.save_owner_config(false, cx);
                                    cx.notify();
                                }),
                            ),
                        );
                    }
                }
                if self.models_open
                    && (option.has_key || option.plan_account.is_some())
                    && let Some(session) = self.current_session()
                {
                    let id = session.id.clone();
                    let key = (option.id.clone(), item.id.clone());
                    list = list.child(
                        Button::new(("session-model", index))
                            .small()
                            .selected(option.id == provider && item.id == model)
                            .label(model_label(item.display_name.as_ref().unwrap_or(&item.id), &option.id))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.models_open = false;
                                let _ = this.cmd_tx.unbounded_send(super::live::UiCmd::SelectModel {
                                    id: id.clone(),
                                    provider: key.0.clone(),
                                    model: key.1.clone(),
                                });
                                cx.notify();
                            })),
                    );
                    index += 1;
                }
            }
        }
        v_flex()
            .gap_1()
            .when(self.models_open, |el| {
                el.child(div().id("session-models").max_h(px(210.)).overflow_y_scroll().child(list))
            })
            .child(row)
    }

    fn render_composer(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let model = self.current_session().and_then(|session| session.model.clone()).unwrap_or_default();
        let status = self.render_run_status(cx);
        let hint = self.render_pending_hint(cx);
        let above = (status.is_some() || hint.is_some()).then(|| {
            h_flex()
                .w_full()
                .max_w(px(768.))
                .mx_auto()
                .px_2()
                .pb_1()
                .gap_2()
                .items_center()
                .children(status)
                .child(div().flex_1())
                .children(hint)
        });
        div().w_full().flex_none().px_6().pb_5().children(above).child(
            v_flex()
                .w_full()
                .max_w(px(768.))
                .mx_auto()
                .gap_1()
                .p_2()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .shadow_sm()
                .child(self.model_controls(&model, cx))
                .child(Textarea::new(&self.composer).bordered(false).appearance(false))
                .child(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .child(Button::new("attach").ghost().small().icon(IconName::Plus).tooltip(t("chat-attach")))
                        .child(div().flex_1())
                        .when(!model.is_empty(), |row| {
                            let (provider, id) = model.split_once('/').unwrap_or(("", &model));
                            row.child(
                                Button::new("choose-model").ghost().small().label(model_label(id, provider)).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.models_open = !this.models_open;
                                        cx.notify();
                                    }),
                                ),
                            )
                        })
                        .child(
                            Button::new("send")
                                .primary()
                                .small()
                                .icon(IconName::ArrowUp)
                                .tooltip(t("chat-send"))
                                .on_click(cx.listener(|this, _, window, cx| this.send_message(window, cx))),
                        ),
                ),
        )
    }
}

fn model_label(model: &str, provider: &str) -> String {
    let name = match provider {
        "openai" => "OpenAI",
        "commandcode" => "Command Code",
        "deepseek" => "DeepSeek",
        "anthropic" => "Anthropic",
        other => other,
    };
    format!("{model} · {name}")
}

fn user_message(text: &str) -> impl IntoElement {
    ChatBubble::new().alignment(MessageAlignment::End).content(
        MessageContent::new().bubble(Bubble::new().with_variant(BubbleVariant::Secondary).child(text.to_string())),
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
