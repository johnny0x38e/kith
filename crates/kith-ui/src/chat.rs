use super::app::AppView;
use super::conversation::{
    ConversationInputs, ConversationLayout, ConversationRow, RowBody, RowKey, WorkPart, WorkRow,
};
use super::i18n::{t, t_args};
use super::model_picker::ModelPickerPopover;
use super::prompt_cards::process_elapsed;
use super::run_status::Phase;
use super::tasks::TaskStatus;
use super::tooltip::CaptionTooltipExt as _;
use super::transcript::{stop_notice_key, tool_outcome_key};
use crate::theme::{KithTextStyle as _, KithTheme as _, KithTokens, tokens};
use gpui_kit::InteractiveElement as _;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::shimmer::ShimmerText;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::text::{TextView, TextViewState, TextViewStyle};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, Theme, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::command::{QueueAction, QueuedKind};
use kith_protocol::config::PreviewLayout;
use kith_protocol::event::ShellJobStatus;
use kith_protocol::event::TodoStatus;
use kith_protocol::event::timing::ProcessSpan;
use kith_protocol::message::ContentBlock;
use kith_protocol::permission::PermissionMode;
use kith_protocol::reasoning::{Reasoning, ThinkingMode};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TrayTab {
    Messages,
    Todos,
    Tasks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TrayView {
    tabs: [Option<TrayTab>; 3],
    tab_count: usize,
    active: TrayTab,
    expanded: bool,
}

fn resolve_tray(
    has_messages: bool,
    has_todos: bool,
    has_tasks: bool,
    selected: Option<TrayTab>,
    expanded: Option<bool>,
) -> Option<TrayView> {
    let mut tabs = [None; 3];
    let mut tab_count = 0;
    if has_messages {
        tabs[tab_count] = Some(TrayTab::Messages);
        tab_count += 1;
    }
    if has_todos {
        tabs[tab_count] = Some(TrayTab::Todos);
        tab_count += 1;
    }
    if has_tasks {
        tabs[tab_count] = Some(TrayTab::Tasks);
        tab_count += 1;
    }
    if tab_count == 0 {
        return None;
    }
    let active = selected
        .filter(|tab| match tab {
            TrayTab::Messages => has_messages,
            TrayTab::Todos => has_todos,
            TrayTab::Tasks => has_tasks,
        })
        .or(tabs[0])?;
    let default_expanded = !matches!(active, TrayTab::Todos);
    Some(TrayView { tabs, tab_count, active, expanded: expanded.unwrap_or(default_expanded) })
}

/// Height of the permission / model / effort trigger buttons: taller on compact viewports.
pub(super) fn composer_trigger_height(window: &Window) -> f32 {
    if crate::mobile::state::is_compact_viewport(f32::from(window.viewport_size().width)) {
        tokens::MOBILE_COMPOSER_TRIGGER_HEIGHT
    } else {
        tokens::COMPOSER_TRIGGER_HEIGHT
    }
}

impl AppView {
    pub(super) fn link_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.link.is_empty() {
            return None;
        }
        let content = if self.link_is_error() {
            let manage = self.can_manage_services().then(|| {
                Button::new("link-manage")
                    .ghost()
                    .small()
                    .label(t("server-manage"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_settings_at(super::settings_config::SettingsTab::Connection, None, window, cx);
                    }))
                    .into_any_element()
            });
            super::error_ui::error_card("link-notice", None, self.link.clone().into(), cx.theme(), manage)
        } else {
            div().text_ui_small().text_color(cx.theme().kit().text_muted).child(self.link.clone()).into_any_element()
        };
        Some(
            div()
                .flex_none()
                .w_full()
                .min_w_0()
                .px(px(tokens::SPACE_4))
                .py(px(tokens::SPACE_1_5))
                .child(content)
                .into_any_element(),
        )
    }

    pub(super) fn render_main(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut column = v_flex().size_full().min_w_0();
        if self.current.is_none() {
            if let Some(link) = self.link_notice(cx) {
                column = column.child(link);
            }
            let welcome = v_flex()
                .items_center()
                .gap(px(tokens::SPACE_3))
                .child(super::app_icon::mark(self.ui_prefs.app_icon, cx.theme().is_dark(), 48.))
                .child(div().text_heading_1().child(t("workspace-welcome")))
                .when(self.link_is_error(), |welcome| {
                    welcome.child(
                        Button::new("workspace-model-settings").outline().label(t("settings-default-model")).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.open_settings_at(super::settings_config::SettingsTab::Model, None, window, cx);
                            }),
                        ),
                    )
                });
            return column.child(
                v_flex()
                    .id("draft-landing")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_center()
                    .justify_center()
                    .gap(px(tokens::SPACE_5))
                    .pb(px(tokens::SPACE_8))
                    .child(welcome)
                    .child(self.render_composer(window, cx)),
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
        let radii = gpui_kit::component::window_corner_radii(window, cx);
        let preview = v_flex()
            .id("preview-pane")
            .test_support()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .when(!drawer_open, |el| el.rounded_br(radii.bottom_right))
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
                    .child(resizable_panel().size_range(px(tokens::PREVIEW_MIN_WIDTH)..px(4000.)).child(preview)),
            ),
        )
    }

    fn render_chat_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let task_detail = self.render_expanded_task(cx);
        v_flex()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(self.render_conversation(true, window, cx))
            .children(task_detail)
            .child(self.render_composer(window, cx))
    }

    /// The collapsible task detail block shown in the conversation area when a tray item is
    /// opened (K-213). Clicking the header again collapses it.
    fn render_expanded_task(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let task = self.expanded_task.clone()?;
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let side = tokens::CONVERSATION_PAD_X;
        let (icon, title, status, elapsed, can_stop, body): (
            gpui_kit::assets::IconName,
            String,
            super::tasks::TaskStatus,
            Option<u64>,
            bool,
            AnyElement,
        ) = match &task {
            super::tasks::TaskRef::Shell(id) => {
                let Some(item) = self.transcript.shell_jobs.iter().find(|item| &item.job.id == id).cloned() else {
                    self.expanded_task = None;
                    return None;
                };
                let status = item.status();
                let elapsed = status
                    .is_running()
                    .then(|| super::tasks::elapsed_secs(item.job.started_at, crate::time_fmt::now_ms()));
                let body = v_flex()
                    .gap(px(tokens::SPACE_1))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_code(&theme)
                            .text_color(kit.text_muted)
                            .whitespace_normal()
                            .child(item.job.command.clone()),
                    )
                    .when(status.is_running(), |col| {
                        col.child(div().text_ui_small().text_color(kit.text_muted).child(t("task-subagent-waiting")))
                    })
                    .child(
                        div()
                            .id(SharedString::from(format!("inline-task-output-{id}")))
                            .w_full()
                            .min_w_0()
                            .max_h(px(tokens::TOOL_DETAIL_MAX_HEIGHT))
                            .overflow_y_scroll()
                            .text_code(&theme)
                            .text_color(kit.text_muted)
                            .whitespace_normal()
                            .child(if item.output.trim().is_empty() {
                                t("task-no-output").to_string()
                            } else {
                                item.output.clone()
                            }),
                    )
                    .into_any_element();
                (
                    gpui_kit::assets::IconName::SquareTerminal,
                    item.job.command.split_whitespace().collect::<Vec<_>>().join(" "),
                    status,
                    elapsed,
                    status.is_running(),
                    body,
                )
            }
            super::tasks::TaskRef::Subagent(child) => {
                let Some(run) = self.transcript.subagents.iter().find(|run| &run.child == child).cloned() else {
                    self.expanded_task = None;
                    return None;
                };
                let status = run.status;
                let elapsed =
                    status.is_running().then(|| super::tasks::elapsed_secs(run.started_at, crate::time_fmt::now_ms()));
                let detail = self.transcript.subagent_details.get(child).cloned();
                let mut col = v_flex().w_full().min_w_0().gap(px(tokens::SPACE_1));
                if !run.task.trim().is_empty() {
                    col = col.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_ui_small()
                            .text_color(kit.text_muted)
                            .whitespace_normal()
                            .child(run.task.clone()),
                    );
                }
                if let Some(detail) = &detail {
                    for message in &detail.messages {
                        for block in &message.content {
                            match block {
                                kith_protocol::message::ContentBlock::Text { text } if !text.trim().is_empty() => {
                                    col =
                                        col.child(
                                            div().w_full().min_w_0().text_ui_small().whitespace_normal().child(
                                                super::error_ui::selectable("inline-subagent-text", text.clone()),
                                            ),
                                        );
                                }
                                kith_protocol::message::ContentBlock::ToolUse { name, input, .. } => {
                                    let text: String = input.to_string().chars().take(80).collect();
                                    col = col.child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .truncate()
                                            .text_ui_small()
                                            .text_color(kit.text_faint)
                                            .child(format!("{name} {text}")),
                                    );
                                }
                                _ => {}
                            }
                        }
                    }
                } else if status.is_running() {
                    col = col.child(div().text_ui_small().text_color(kit.text_muted).child(t("task-subagent-waiting")));
                }
                let summary = detail.as_ref().and_then(|d| d.summary.clone()).or(run.summary.clone());
                if let Some(summary) = summary {
                    col = col.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_ui_small()
                            .whitespace_normal()
                            .child(super::error_ui::selectable("inline-subagent-summary", summary)),
                    );
                }
                let label = if run.task.trim().is_empty() { run.name.clone() } else { run.task.clone() };
                let can_stop = status.is_running() && !child.as_str().starts_with("pending:");
                (
                    gpui_kit::assets::IconName::Bot,
                    label.split_whitespace().collect::<Vec<_>>().join(" "),
                    status,
                    elapsed,
                    can_stop,
                    col.into_any_element(),
                )
            }
            super::tasks::TaskRef::Todo(id) => {
                let Some(item) = self.transcript.todos.iter().find(|item| &item.id == id).cloned() else {
                    self.expanded_task = None;
                    return None;
                };
                let status = match item.status {
                    TodoStatus::Pending => super::tasks::TaskStatus::Running,
                    TodoStatus::InProgress => super::tasks::TaskStatus::Running,
                    TodoStatus::Completed => super::tasks::TaskStatus::Completed,
                };
                let status_key = match item.status {
                    TodoStatus::Pending => "drawer-pending",
                    TodoStatus::InProgress => "drawer-running",
                    TodoStatus::Completed => "drawer-done",
                };
                (
                    gpui_kit::assets::IconName::CircleCheck,
                    item.content.clone(),
                    status,
                    None,
                    false,
                    div().text_ui_small().text_color(kit.text_muted).child(t(status_key)).into_any_element(),
                )
            }
        };
        let status_color = match status {
            super::tasks::TaskStatus::Running => theme.primary,
            super::tasks::TaskStatus::Completed => theme.success_foreground,
            super::tasks::TaskStatus::Failed => theme.danger,
            super::tasks::TaskStatus::Stopped => kit.text_muted,
        };
        let close_task = task.clone();
        let stop_task = task.clone();
        let header = h_flex()
            .id("inline-task-header")
            .test_support()
            .w_full()
            .min_w_0()
            .items_center()
            .gap(px(tokens::SPACE_2))
            .child(Icon::new(icon).size(px(14.)).text_color(kit.text_muted))
            .child(div().flex_1().min_w_0().truncate().text_ui_small().text_color(theme.foreground).child(title))
            .when_some(elapsed, |row, elapsed| {
                row.child(super::prompt_cards::process_elapsed("inline-task-elapsed", elapsed, &theme))
            })
            .child(div().flex_none().text_ui_small().text_color(status_color).child(t(status.key())))
            .when(can_stop, |row| {
                row.child(
                    Button::new("inline-task-stop")
                        .ghost()
                        .small()
                        .icon(IconName::Square)
                        .caption_tooltip(t("task-stop"))
                        .on_click(cx.listener(move |this, _, _, cx| match &stop_task {
                            super::tasks::TaskRef::Shell(id) => this.stop_shell_job(id.clone(), cx),
                            super::tasks::TaskRef::Subagent(child) => this.stop_subagent(child.clone(), cx),
                            super::tasks::TaskRef::Todo(_) => {}
                        })),
                )
            })
            .child(
                Button::new("inline-task-close")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronDown)
                    .caption_tooltip(t("tray-collapse"))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_task_detail(close_task.clone(), cx))),
            );
        Some(
            div()
                .w_full()
                .flex_none()
                .px(px(side))
                .pb(px(tokens::SPACE_1))
                .child(
                    div()
                        .id("inline-task-detail")
                        .test_support()
                        .w_full()
                        .min_w_0()
                        .when(!self.conversation_full(), |el| {
                            el.max_w(px(tokens::CONVERSATION_CONTENT_WIDTH + 2. * side)).mx_auto()
                        })
                        .rounded(px(tokens::CARD_RADIUS))
                        .border_1()
                        .border_color(kit.border_muted)
                        .bg(kit.layer_02)
                        .p(px(tokens::SPACE_2))
                        .gap(px(tokens::SPACE_1))
                        .child(header)
                        .child(body),
                )
                .into_any_element(),
        )
    }

    pub(super) fn split_preview(&self) -> bool {
        self.preview_layout() == PreviewLayout::Split && self.current_tabs().is_some_and(|tabs| tabs.visible)
    }

    /// Render a non-file tool call and its expandable details.
    fn render_tool_row(&mut self, tool_ix: usize, hover_only: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let line = self.transcript.tools.get(tool_ix)?.clone();
        Some(self.render_generic_tool(tool_ix, &line, hover_only, cx))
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
        hover_only: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let open = line.expanded;
        let running = line.output.is_none();
        let group: SharedString = format!("tool-{}", line.id).into();
        let chevron = div()
            .opacity(if open || !hover_only { 1. } else { 0. })
            .group_hover(group.clone(), |this| this.opacity(1.))
            .child(
                Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                    .size(px(tokens::ICON_SIZE_SMALL))
                    .text_color(kit.text_muted),
            );
        // Inner rows show the raw tool name, not a localized verb; the running
        // state is conveyed by the shimmer and the header title.
        let object = super::transcript::tool_object(&line.name, &line.input, &line.detail);
        let title: AnyElement = if running {
            tool_shimmer(("tool-shimmer", tool_ix), line.name.clone(), kit.text_muted, theme.foreground)
        } else {
            div()
                .text_ui()
                .text_color(tool_outcome_color(line, &theme, kit.text_muted))
                .child(line.name.clone())
                .into_any_element()
        };
        use gpui_kit::assets::IconName as ToolIcon;

        let icon = match line.name.as_str() {
            "read" => ToolIcon::FileText,
            "edit" => ToolIcon::FilePen,
            "write" => ToolIcon::FilePlus,
            "glob" => ToolIcon::Folder,
            "grep" => ToolIcon::Search,
            "shell" => ToolIcon::SquareTerminal,
            "web_fetch" | "web_search" => ToolIcon::Globe,
            "task" => ToolIcon::Bot,
            _ => ToolIcon::Wrench,
        };
        let status = tool_row_status(line);
        let header = h_flex()
            .id(("tool-row", tool_ix))
            .test_support()
            .group(group)
            .h(px(row_height(hover_only)))
            .w_full()
            .min_w_0()
            .items_center()
            .gap(px(tokens::SPACE_2))
            .rounded(px(tokens::CONTROL_RADIUS))
            .cursor_pointer()
            .px(px(tokens::SPACE_2))
            .hover(|this| this.bg(kit.overlay_hover))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_tool_row(tool_ix, cx)))
            .child(Icon::new(icon).size(px(tokens::ICON_SIZE_SMALL)).text_color(theme.kit().text_muted))
            .child(title)
            .when(!running, |row| {
                row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_ui_small()
                        .when(matches!(line.name.as_str(), "shell" | "grep" | "glob"), |this| {
                            this.font_family("JetBrains Mono")
                        })
                        .text_color(kit.text_faint)
                        .child(object),
                )
            })
            .when_some(status, |row, status| {
                row.child(
                    div()
                        .flex_none()
                        .text_ui_small()
                        .text_color(tool_outcome_color(line, &theme, kit.text_faint))
                        .child(status),
                )
            })
            .when(line.classifier == Some(false), |row| row.child(classifier_badge(tool_ix, &theme)))
            .when_some(self.tool_row_elapsed_secs(tool_ix), |row, secs| {
                row.child(process_elapsed(("tool-elapsed", tool_ix), secs, &theme))
            })
            .when(running, |row| row.child(div().flex_1()))
            .when(
                line.name == "read"
                    && line.input.get("path").and_then(serde_json::Value::as_str).is_some_and(|path| !path.is_empty()),
                |row| {
                    let path =
                        line.input.get("path").and_then(serde_json::Value::as_str).unwrap_or_default().to_owned();
                    row.child(
                        Button::new(("tool-open-file", tool_ix))
                            .ghost()
                            .small()
                            .icon(gpui_kit::assets::IconName::ExternalLink)
                            .accessibility_label(t("tool-open-file"))
                            .caption_tooltip(t("tool-open-file"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.open_file_tab(&path, cx);
                            })),
                    )
                },
            )
            .child(chevron);
        let mut row = v_flex().w_full().min_w_0().gap(px(tokens::SPACE_1)).child(header);
        if open {
            row = row.child(self.render_tool_detail(tool_ix, line, cx));
        }
        row.into_any_element()
    }

    fn render_tool_detail(
        &mut self,
        tool_ix: usize,
        line: &super::transcript::ToolLine,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let raw_key = format!("raw:{}", line.id);
        let raw_open = self.stream_groups_open.contains(&raw_key);
        let toggle_raw = raw_key.clone();
        let mut body = v_flex()
            .w_full()
            .min_w_0()
            .gap(px(tokens::SPACE_1))
            .pl(px(tokens::TOOL_DETAIL_INDENT))
            .border_l_1()
            .border_color(theme.border);
        if line.name == "shell"
            && let Some(command) = line.input.get("command").and_then(serde_json::Value::as_str)
        {
            body = body.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_code(&theme)
                    .text_color(kit.text_muted)
                    .whitespace_normal()
                    .child(command.to_owned()),
            );
        }
        if let Some(output) = &line.output {
            let shown =
                if line.name == "shell" { super::transcript::shell_output_body(output) } else { output.clone() };
            let shown = if line.error() { super::error_ui::diagnostic(&shown).to_string() } else { shown };
            if !shown.trim().is_empty() {
                let output_scroll = self.card_scrolls.entry(format!("tool-output:{tool_ix}")).or_default().clone();
                let copy_output = line.error().then(|| {
                    let copy_text = shown.clone();
                    h_flex().w_full().justify_end().child(crate::tooltip::clipboard_caption_tooltip(
                        Clipboard::new(("tool-error-copy", tool_ix)).xsmall().value(copy_text),
                        ("copy-tool-error-tip", tool_ix),
                        t("error-copy"),
                    ))
                });
                body = body.when_some(copy_output, |body, copy| body.child(copy)).child(
                    gpui_kit::base::ScrollBounce::new(
                        ("tool-output-bounce", tool_ix),
                        &output_scroll,
                        div()
                            .id(("tool-output", tool_ix))
                            .track_scroll(&output_scroll)
                            .w_full()
                            .min_w_0()
                            .max_h(px(tokens::TOOL_DETAIL_MAX_HEIGHT))
                            .overflow_y_scroll()
                            .text_code(&theme)
                            .text_color(tool_outcome_color(line, &theme, theme.kit().text_muted))
                            .whitespace_normal()
                            .child(super::error_ui::selectable("tool-text", shown)),
                    ),
                );
            }
        }
        body = body.child(
            h_flex()
                .id(("tool-raw", tool_ix))
                .test_support()
                .items_center()
                .gap(px(tokens::SPACE_1))
                .px(px(tokens::SPACE_1))
                .py(px(tokens::SPACE_1))
                .rounded(px(tokens::CONTROL_RADIUS))
                .cursor_pointer()
                .hover(|this| this.bg(kit.overlay_hover))
                .child(
                    Icon::new(if raw_open { IconName::ChevronDown } else { IconName::ChevronRight })
                        .size(px(tokens::ICON_SIZE_SMALL))
                        .text_color(kit.text_faint),
                )
                .child(div().text_ui_small().text_color(kit.text_faint).child(t("tool-raw")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if !this.stream_groups_open.remove(&toggle_raw) {
                        this.stream_groups_open.insert(toggle_raw.clone());
                    }
                    cx.notify();
                })),
        );
        if raw_open {
            body = body.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_code(&theme)
                    .text_color(kit.text_muted)
                    .whitespace_normal()
                    .child(format!("{:#}", line.input)),
            );
        }
        body.into_any_element()
    }

    fn render_file_card(
        &self,
        tool_ix: usize,
        line: &super::transcript::ToolLine,
        diff: Option<&super::app::CachedToolDiff>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let mut card = v_flex().w_full().min_w_0();
        if let Some(diff) = diff {
            card = card.child(render_inline_diff_box(
                ("inline-diff-view", tool_ix).into(),
                diff,
                self.ui_prefs.display.diff_changes,
            ));
        } else if let Some(key) = tool_outcome_key(line.status) {
            let color = if line.error() { theme.danger } else { theme.kit().text_muted };
            let copy_btn =
                (line.error() && line.output.as_deref().is_some_and(|out| !out.trim().is_empty())).then(|| {
                    let copy_text = super::error_ui::diagnostic(line.output.as_deref().unwrap_or_default());
                    crate::tooltip::clipboard_caption_tooltip(
                        Clipboard::new(("file-card-error-copy", tool_ix)).xsmall().value(copy_text),
                        ("file-card-error-copy-tip", tool_ix),
                        t("error-copy"),
                    )
                });
            card = card.child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .justify_between()
                    .gap(px(tokens::SPACE_2))
                    .px(px(tokens::SPACE_3))
                    .py(px(tokens::SPACE_2))
                    .child(div().flex_1().min_w_0().text_ui_small().text_color(color).whitespace_normal().child(t(key)))
                    .when_some(copy_btn, |row, btn| row.child(div().flex_none().child(btn))),
            );
            if let Some(output) = &line.output {
                card = card.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .px(px(tokens::SPACE_3))
                        .pb(px(tokens::SPACE_2))
                        .text_code(&theme)
                        .text_color(color)
                        .whitespace_normal()
                        .child(super::error_ui::selectable(
                            "file-output",
                            if line.error() {
                                super::error_ui::diagnostic(output)
                            } else {
                                SharedString::from(output.clone())
                            },
                        )),
                );
            }
        } else if line.output.is_none() {
            card = card.child(
                div()
                    .w_full()
                    .min_w_0()
                    .px(px(tokens::SPACE_3))
                    .py(px(tokens::SPACE_2))
                    .text_ui_small()
                    .text_color(theme.kit().text_muted)
                    .whitespace_normal()
                    .child(t("stream-running")),
            );
        } else {
            card = card.child(
                div()
                    .w_full()
                    .min_w_0()
                    .px(px(tokens::SPACE_3))
                    .py(px(tokens::SPACE_2))
                    .text_ui_small()
                    .text_color(theme.kit().text_muted)
                    .whitespace_normal()
                    .child(t("chat-diff-unavailable")),
            );
        }
        card.into_any_element()
    }

    fn render_stream_group(
        &mut self,
        rows: &mut Vec<AnyElement>,
        indices: &[usize],
        hover_only: bool,
        cx: &mut Context<Self>,
    ) {
        // Tools render flat as one row each; there is no consult sub-group inside
        // the work block (`read` / `glob` / `grep` stay individual rows).
        for &ix in indices {
            if let Some(card) = self.render_tool_row(ix, hover_only, cx) {
                rows.push(card);
            }
        }
    }

    fn render_file_batch(&mut self, indices: &[usize], hover_only: bool, cx: &mut Context<Self>) -> AnyElement {
        struct BatchFileEntry {
            calls: Vec<usize>,
            filename: String,
            directory: Option<String>,
            changes: Vec<(usize, super::transcript::ToolLine, Option<super::app::CachedToolDiff>)>,
            additions: usize,
            deletions: usize,
            incomplete: bool,
            running: usize,
            failed: usize,
            stopped: usize,
        }

        let theme = cx.theme().clone();
        let kit = theme.kit();
        // The card covers the whole work block that just ended: file tools
        // become file rows, other calls contribute their artifacts as rows.
        let file_indices: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|&ix| super::transcript::is_file_tool(&self.transcript.tools[ix].name))
            .collect();
        let artifact_calls: Vec<kith_protocol::ids::ToolCallId> = indices
            .iter()
            .filter(|&&ix| !super::transcript::is_file_tool(&self.transcript.tools[ix].name))
            .filter_map(|&ix| self.transcript.tools.get(ix).map(|line| line.id.clone()))
            .collect();
        let artifacts: Vec<kith_protocol::artifact::Artifact> = if artifact_calls.is_empty()
            || self.session_artifacts.is_empty()
        {
            Vec::new()
        } else {
            let refs: Vec<&kith_protocol::ids::ToolCallId> = artifact_calls.iter().collect();
            super::artifacts::artifacts_for_tool_calls(&self.session_artifacts, &refs).into_iter().cloned().collect()
        };
        let card_id = file_indices.first().copied().unwrap_or(indices[0]);
        let mut files: Vec<(String, Vec<usize>)> = Vec::new();
        for &ix in &file_indices {
            let line = &self.transcript.tools[ix];
            let path = line.input.get("path").and_then(serde_json::Value::as_str).unwrap_or("").to_owned();
            if !path.is_empty()
                && let Some((_, calls)) = files.iter_mut().find(|(candidate, _)| *candidate == path)
            {
                calls.push(ix);
            } else {
                files.push((path, vec![ix]));
            }
        }

        let mut entries = Vec::with_capacity(files.len());
        let mut review_tools = Vec::new();
        for (path, calls) in files {
            let label = if path.is_empty() { self.transcript.tools[calls[0]].detail.clone() } else { path };
            let (directory, filename) = match label.rfind(['/', '\\']) {
                Some(index) => (Some(label[..index].to_owned()), label[index + 1..].to_owned()),
                None => (None, label),
            };
            let mut changes = Vec::new();
            let mut additions = 0;
            let mut deletions = 0;
            let mut incomplete = false;
            let mut running = 0;
            let mut failed = 0;
            let mut stopped = 0;
            for &ix in &calls {
                let line = self.transcript.tools[ix].clone();
                let snippet = line.edit_is_snippet();
                let stopped_line = line.stopped();
                let diff = if !line.error()
                    && !stopped_line
                    && line.output.is_some()
                    && (line.name == "edit" || line.before.is_some() || line.new_file)
                {
                    self.inline_diff(&line.id, cx)
                } else {
                    None
                };
                if line.error() {
                    failed += 1;
                } else if stopped_line {
                    stopped += 1;
                } else if line.output.is_none() {
                    running += 1;
                } else if let Some(diff) = &diff {
                    let replace_all =
                        line.input.get("replace_all").and_then(serde_json::Value::as_bool).unwrap_or(false);
                    if snippet && replace_all {
                        incomplete = true;
                    } else {
                        additions += diff.additions;
                        deletions += diff.deletions;
                    }
                } else {
                    incomplete = true;
                }
                changes.push((ix, line, diff));
            }
            if changes.len() == 1 && changes[0].2.is_some() {
                review_tools.push(changes[0].1.id.clone());
            }
            entries.push(BatchFileEntry {
                calls,
                filename,
                directory,
                changes,
                additions,
                deletions,
                incomplete,
                running,
                failed,
                stopped,
            });
        }

        let file_count = entries.len();
        let secs = self.process_seconds(indices.iter().filter_map(|&index| self.tool_process_span(index)));
        let mut card = v_flex()
            .id(("stream-file-card", card_id))
            .test_support()
            .w_full()
            .min_w_0()
            .rounded(px(tokens::CARD_RADIUS))
            .border_1()
            .border_color(kit.border_muted)
            .bg(kit.layer_01)
            .overflow_hidden();
        let mut header = h_flex()
            .w_full()
            .items_center()
            .gap(px(tokens::SPACE_2))
            .px(px(tokens::SPACE_3))
            .h(px(tokens::TOOL_ROW_HEIGHT + tokens::SPACE_2))
            .child(
                h_flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(tokens::SPACE_3))
                    .child(
                        h_flex()
                            .min_w_0()
                            .items_center()
                            .gap(px(tokens::SPACE_1))
                            .text_ui()
                            .text_color(kit.text_muted)
                            .when(file_count > 0, |row| {
                                row.child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .child(t_args("turn-files-changed", &[("count", (file_count as u32).into())])),
                                )
                            })
                            .when(!artifacts.is_empty(), |row| {
                                row.child(div().min_w_0().truncate().child(t_args(
                                    "turn-artifacts-count",
                                    &[("count", (artifacts.len() as u32).into())],
                                )))
                            }),
                    )
                    .when_some(secs, |row, secs| {
                        row.child(process_elapsed(("file-batch-elapsed", card_id), secs, &theme))
                    }),
            )
            .child(div().flex_1().min_w_0());
        if !review_tools.is_empty() {
            header = header.child(
                review_icon_button(("stream-file-diff", card_id), hover_only)
                    .on_click(cx.listener(move |this, _, _, cx| this.open_batch_review(&review_tools, cx))),
            );
        }
        card = card.child(header);

        for (file_idx, entry) in entries.into_iter().enumerate() {
            let is_last = file_idx + 1 == file_count && artifacts.is_empty();
            let file_key = format!("file:{}", self.transcript.tools[entry.calls[0]].id);
            let file_open = self.stream_groups_open.contains(&file_key);
            let toggle = file_key.clone();
            let row = h_flex()
                .id(("stream-file", entry.calls[0]))
                .test_support()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(px(tokens::SPACE_2))
                .px(px(tokens::SPACE_3))
                .h(px(row_height(hover_only)))
                .cursor_pointer()
                .when(is_last && !file_open, |row| {
                    row.rounded_bl(px(tokens::CARD_RADIUS)).rounded_br(px(tokens::CARD_RADIUS))
                })
                .when(file_open, |row| row.bg(kit.overlay_hover))
                .hover(|row| row.bg(kit.overlay_hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.stream_groups_open.remove(&toggle) {
                        this.stream_groups_open.insert(toggle.clone());
                    }
                    cx.notify();
                }))
                .child(
                    Icon::new(gpui_kit::assets::IconName::FileText)
                        .size(px(tokens::ICON_SIZE_SMALL))
                        .text_color(kit.text_muted),
                )
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(tokens::SPACE_2))
                        .child(if entry.running > 0 {
                            tool_shimmer(
                                ("file-shimmer", entry.calls[0]),
                                entry.filename.clone(),
                                kit.text_muted,
                                theme.foreground,
                            )
                        } else {
                            div()
                                .min_w_0()
                                .truncate()
                                .text_ui()
                                .text_color(theme.foreground)
                                .child(entry.filename)
                                .into_any_element()
                        })
                        .when_some(entry.directory.filter(|directory| !directory.is_empty()), |row, directory| {
                            row.child(
                                div().min_w_0().truncate().text_ui_small().text_color(kit.text_muted).child(directory),
                            )
                        }),
                )
                .when(entry.incomplete, |row| {
                    row.child(
                        div()
                            .flex_none()
                            .text_ui_small()
                            .text_color(kit.text_muted)
                            .child(t("chat-change-stats-incomplete")),
                    )
                })
                .when(entry.running > 0, |row| {
                    row.child(tool_shimmer(
                        ("file-running", entry.calls[0]),
                        t("stream-running"),
                        kit.text_muted,
                        theme.foreground,
                    ))
                })
                .when(entry.failed > 0, |row| {
                    row.child(
                        div()
                            .flex_none()
                            .text_ui_small()
                            .text_color(theme.danger)
                            .child(t_args("tool-failed-count", &[("count", (entry.failed as u32).into())])),
                    )
                })
                .when(entry.stopped > 0, |row| {
                    row.child(
                        div()
                            .flex_none()
                            .text_ui_small()
                            .text_color(kit.text_muted)
                            .child(t_args("tool-stopped-count", &[("count", (entry.stopped as u32).into())])),
                    )
                })
                .child(
                    div()
                        .flex_none()
                        .text_ui_small()
                        .text_color(theme.success_foreground)
                        .child(format!("+{}", entry.additions)),
                )
                .child(
                    div().flex_none().text_ui_small().text_color(theme.danger).child(format!("-{}", entry.deletions)),
                );
            card = card.child(row);
            if file_open {
                let mut body = v_flex()
                    .w_full()
                    .min_w_0()
                    .border_t_1()
                    .border_color(kit.border_muted)
                    .when(!is_last, |b| b.border_b_1());
                for (ix, line, diff) in entry.changes {
                    body = body.child(self.render_file_card(ix, &line, diff.as_ref(), cx));
                }
                card = card.child(body);
            }
        }
        let artifact_count = artifacts.len();
        for (artifact_idx, artifact) in artifacts.into_iter().enumerate() {
            let is_last = artifact_idx + 1 == artifact_count;
            let item = artifact.clone();
            let directory = artifact
                .target
                .rfind(['/', '\\'])
                .map(|index| artifact.target[..index].to_owned())
                .filter(|directory| !directory.is_empty());
            let row = h_flex()
                .id(("stream-artifact", artifact_idx))
                .test_support()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(px(tokens::SPACE_2))
                .px(px(tokens::SPACE_3))
                .h(px(row_height(hover_only)))
                .cursor_pointer()
                .when(is_last, |row| row.rounded_bl(px(tokens::CARD_RADIUS)).rounded_br(px(tokens::CARD_RADIUS)))
                .hover(|row| row.bg(kit.overlay_hover))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.open_artifact(&item, window, cx);
                }))
                .child(
                    Icon::new(super::artifacts::artifact_kind_icon(artifact.kind))
                        .size(px(tokens::ICON_SIZE_SMALL))
                        .text_color(kit.text_muted),
                )
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(tokens::SPACE_2))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_ui()
                                .text_color(theme.foreground)
                                .child(artifact.title.clone()),
                        )
                        .when_some(directory, |row, directory| {
                            row.child(
                                div().min_w_0().truncate().text_ui_small().text_color(kit.text_muted).child(directory),
                            )
                        }),
                );
            card = card.child(row);
        }
        card.into_any_element()
    }

    fn message_process_span(&self, index: usize) -> Option<ProcessSpan> {
        let entry = self.conversation_layout.assistant_entries.get(&index)?;
        self.transcript.process_timings.messages.get(entry).copied()
    }

    fn tool_process_span(&self, index: usize) -> Option<ProcessSpan> {
        let tool = self.transcript.tools.get(index)?;
        self.transcript.process_timings.tools.get(&tool.id).copied()
    }

    /// This row's own elapsed seconds, shown next to its label: live while
    /// running, frozen once finished. Completed rows under one second stay
    /// empty so fast calls do not fill the expanded block with `00s` noise.
    fn tool_row_elapsed_secs(&self, index: usize) -> Option<u64> {
        let line = self.transcript.tools.get(index)?;
        let running = line.output.is_none();
        let secs = self.process_seconds(self.tool_process_span(index))?;
        if running || secs >= 1 { Some(secs) } else { None }
    }

    fn process_seconds(&self, spans: impl IntoIterator<Item = ProcessSpan>) -> Option<u64> {
        let now = self.transcript.process_timings.now_ms;
        let mut bounds: Option<(i64, i64)> = None;
        for span in spans {
            if span.end_ms.is_none() && !self.run_status.is_running() {
                continue;
            }
            let (start, end) = span.bounds(now);
            bounds = Some(bounds.map_or((start, end), |(first, last)| (first.min(start), last.max(end))));
        }
        bounds.map(|(start, end)| end.saturating_sub(start) as u64 / 1000)
    }

    fn work_process_seconds(&self, work: &WorkRow) -> Option<u64> {
        let spans = work
            .parts
            .iter()
            .filter_map(|part| match part {
                WorkPart::Thinking { message, .. } => self.message_process_span(*message),
                _ => None,
            })
            .chain(work.calls.iter().filter_map(|&index| self.tool_process_span(index)))
            .chain(work.calls.iter().filter_map(|&index| {
                self.transcript.process_timings.trailing_waits.get(&self.transcript.tools[index].id).copied()
            }))
            .chain(work.following_model.and_then(|index| self.message_process_span(index)))
            .chain(work.live_model.then_some(self.transcript.process_timings.model).flatten());
        self.process_seconds(spans)
    }

    fn render_work_parts(&mut self, work: &WorkRow, hover_only: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        for part in &work.parts {
            match part {
                WorkPart::Tools(indices) => self.render_stream_group(&mut rows, indices, hover_only, cx),
                WorkPart::Thinking { message, block, key } => {
                    // Completed thinking inside a work block is always a folded row: its
                    // text shows only when the owner opened that row, and only inside the
                    // expanded work block. Detail level changes the block's default
                    // openness, never this row's structure.
                    let text = match &self.transcript.messages[*message].content[*block] {
                        ContentBlock::Thinking { text, .. } if self.thinking_open.contains(key) => text.clone(),
                        _ => String::new(),
                    };
                    let secs = self.process_seconds(self.message_process_span(*message));
                    rows.push(self.render_thinking(*key, text, false, secs, hover_only, cx));
                }
                WorkPart::LiveThinking => {
                    let live = self.run_status.phase == Some(Phase::Thinking);
                    let secs = if live && !work.calls.is_empty() {
                        None
                    } else {
                        self.process_seconds(self.transcript.process_timings.model).or_else(|| {
                            if live {
                                Some(self.run_status.elapsed_secs())
                            } else {
                                self.run_status.last_thinking_ms.map(|ms| ms / 1000)
                            }
                        })
                    };
                    rows.push(self.render_thinking(
                        super::prompt_cards::LIVE_THINKING,
                        self.transcript.thinking.clone(),
                        live,
                        secs,
                        hover_only,
                        cx,
                    ));
                }
            }
        }
        rows
    }

    fn render_work_row(
        &mut self,
        work: &WorkRow,
        viewport_height: f32,
        hover_only: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let group_key = &work.key;
        let indices = &work.calls;
        let failed = indices.iter().filter(|&&ix| self.transcript.tools[ix].error()).count();
        let live_title = work.live && self.run_status.is_running() && !self.run_status.is_compacting();
        let secs = self.work_process_seconds(work).or_else(|| live_title.then(|| self.run_status.elapsed_secs()));
        let title = if live_title {
            // The header names whatever in this block is running now: the newest
            // tool still awaiting output wins over the run phase, so a tool that
            // just started never falls through to the generic working label.
            if let Some(line) =
                indices.iter().rev().find_map(|&ix| self.transcript.tools.get(ix).filter(|line| line.output.is_none()))
            {
                live_tool_label(line)
            } else if self.run_status.phase == Some(Phase::Retrying) {
                t("run-retrying").to_string()
            } else if !self.transcript.thinking.trim().is_empty() {
                t("run-thinking").to_string()
            } else {
                t("run-working").to_string()
            }
        } else {
            work_summary(&self.transcript.tools, indices, failed)
        };
        let default_open =
            live_title && self.ui_prefs.conversation_detail == super::ui_prefs::ConversationDetail::Detailed;
        let open = self.work_groups_open.get(group_key).copied().unwrap_or(default_open);
        let toggle = group_key.clone();
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let group_id: SharedString = format!("work-group-{group_key}").into();
        let header = h_flex()
            .id(SharedString::from(group_key.clone()))
            .test_support()
            .group(group_id.clone())
            .h(px(row_height(hover_only)))
            .w_full()
            .min_w_0()
            .items_center()
            .gap(px(tokens::SPACE_2))
            .px(px(tokens::SPACE_2))
            .rounded(px(tokens::CONTROL_RADIUS))
            .cursor_pointer()
            .text_ui()
            .text_color(kit.text_muted)
            .hover(|this| this.bg(kit.overlay_hover))
            .child(
                h_flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(tokens::SPACE_3))
                    .child(
                        div()
                            .id(SharedString::from(format!("work-title-{group_key}")))
                            .test_support()
                            .min_w_0()
                            .truncate()
                            .child(if live_title {
                                tool_shimmer(
                                    SharedString::from(format!("work-shimmer-{group_key}")),
                                    title,
                                    kit.text_muted,
                                    theme.foreground,
                                )
                            } else {
                                title.into_any_element()
                            }),
                    )
                    .when_some(secs, |row, secs| {
                        row.child(process_elapsed(
                            SharedString::from(format!("work-elapsed-{group_key}")),
                            secs,
                            &theme,
                        ))
                    }),
            )
            .child(div().flex_1().min_w_0())
            .child(
                div()
                    .opacity(if open || !hover_only { 1. } else { 0. })
                    .group_hover(group_id, |this| this.opacity(1.))
                    .child(
                        Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                            .size(px(tokens::ICON_SIZE_SMALL))
                            .text_color(kit.text_muted),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.work_groups_open.insert(toggle.clone(), !open);
                cx.notify();
            }));
        let mut group = v_flex().w_full().min_w_0().gap(px(tokens::SPACE_1)).child(header);
        if open {
            let max_height = work_block_max_height(viewport_height, hover_only);
            let rows = self.render_work_parts(work, hover_only, cx);
            let scroll = self.work_scrolls.entry(group_key.clone()).or_default().clone();
            if live_title && !self.work_scroll_detached.contains(group_key) {
                scroll.scroll_to_bottom();
            }
            let fades = concise_work_fades(f32::from(scroll.offset().y), f32::from(scroll.max_offset().y));
            let (show_top_fade, show_bottom_fade) = fades;
            let scroll_check = scroll.clone();
            let scroll_view = cx.entity().downgrade();
            let scroll_key = group_key.clone();
            let scroll_handle = scroll.clone();
            let fade_color = theme.background;
            let fade_h = px(tokens::CONCISE_WORK_FADE_HEIGHT);
            let mut body = div()
                .relative()
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .pl(px(tokens::TOOL_DETAIL_INDENT))
                .border_l_1()
                .border_color(theme.border)
                .child(
                    gpui_kit::base::ScrollBounce::new(
                        SharedString::from(format!("work-bounce-{group_key}")),
                        &scroll,
                        // Wrap the inner `v_flex()` in a block `div()` so Taffy scrolls overflowing
                        // rows instead of shrinking flex children or painting past `max_h`.
                        div()
                            .id(SharedString::from(format!("work-body-{group_key}")))
                            .test_support()
                            .track_scroll(&scroll)
                            .w_full()
                            .min_w_0()
                            .max_h(px(max_height))
                            .overflow_y_scroll()
                            .child(
                                v_flex()
                                    .w_full()
                                    .min_w_0()
                                    .py(px(tokens::SPACE_1))
                                    .gap(px(tokens::SPACE_1))
                                    .children(rows),
                            ),
                    )
                    .on_scroll(move |_, cx| {
                        let offset_y = f32::from(scroll_handle.offset().y);
                        let max_y = f32::from(scroll_handle.max_offset().y);
                        let _ = scroll_view.update(cx, |this, cx| {
                            if super::transcript::near_bottom(offset_y, max_y) {
                                this.work_scroll_detached.remove(&scroll_key);
                            } else {
                                this.work_scroll_detached.insert(scroll_key.clone());
                            }
                            cx.notify();
                        });
                    }),
                )
                .on_children_prepainted(move |_, window, cx| {
                    let next =
                        concise_work_fades(f32::from(scroll_check.offset().y), f32::from(scroll_check.max_offset().y));
                    if next != fades {
                        window.defer(cx, |window, _| window.refresh());
                    }
                });
            if show_top_fade && !self.has_wallpaper() {
                body =
                    body.child(div().absolute().top_0().left(px(tokens::TOOL_DETAIL_INDENT)).right_0().h(fade_h).bg(
                        linear_gradient(
                            180.,
                            linear_color_stop(fade_color, 0.),
                            linear_color_stop(fade_color.opacity(0.), 1.),
                        ),
                    ));
            }
            if show_bottom_fade && !self.has_wallpaper() {
                body = body.child(
                    div().absolute().bottom_0().left(px(tokens::TOOL_DETAIL_INDENT)).right_0().h(fade_h).bg(
                        linear_gradient(
                            180.,
                            linear_color_stop(fade_color.opacity(0.), 0.),
                            linear_color_stop(fade_color, 1.),
                        ),
                    ),
                );
            }
            group = group.child(body);
        }
        group.into_any_element()
    }

    fn render_message_time(id: impl Into<ElementId>, ts: i64, theme: &Theme) -> AnyElement {
        let hm = super::time_fmt::format_clock_hm(ts);
        let full: SharedString = super::time_fmt::format_datetime_hms(ts).into();
        div()
            .id(id)
            .test_support()
            .flex_none()
            .text_ui_small()
            .text_color(theme.kit().text_muted)
            .font_features(super::time_fmt::tabular_numerals())
            .tooltip(move |window, cx| super::tooltip::caption_tooltip(full.clone(), window, cx))
            .child(hm)
            .into_any_element()
    }

    fn render_date_divider(ts: i64, theme: &Theme) -> AnyElement {
        let label = super::time_fmt::format_day_label(ts);
        let day = super::time_fmt::local_day_key(ts, super::time_fmt::local_offset()).unwrap_or((0, 0, 0));
        let key = format!("date-divider-{:04}-{:02}-{:02}", day.0, day.1, day.2);
        h_flex()
            .id(SharedString::from(key))
            .test_support()
            .w_full()
            .items_center()
            .gap(px(tokens::SPACE_3))
            .py(px(tokens::SPACE_1))
            .child(div().flex_1().h(px(1.)).bg(theme.kit().border_muted))
            .child(
                div()
                    .flex_none()
                    .text_caption()
                    .text_color(theme.kit().text_faint)
                    .font_features(super::time_fmt::tabular_numerals())
                    .child(label),
            )
            .child(div().flex_1().h(px(1.)).bg(theme.kit().border_muted))
            .into_any_element()
    }

    fn render_turn_metadata(
        &mut self,
        result: &kith_protocol::files::TurnFileResult,
        action: Option<(usize, String)>,
        ts: Option<i64>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let mut stats = format!("{} {:.1}s", t("turn-duration"), result.duration_ms as f64 / 1000.0);
        if let Some(tokens) = result.output_tokens
            && result.model_ms > 0
        {
            stats.push_str(&format!(" · {:.1} tok/s", tokens as f64 * 1000.0 / result.model_ms as f64));
        }
        let mut metadata = h_flex()
            .id(("turn-result-meta", result.turn as usize))
            .test_support()
            .w_full()
            .min_w_0()
            .items_center()
            .gap_2();
        if let Some((index, text)) = action {
            metadata = metadata.child(self.message_actions(index, text, cx));
            if let Some(ts) = ts {
                metadata = metadata.child(Self::render_message_time(("message-time", index), ts, &theme));
                metadata = metadata.child(div().text_ui_small().text_color(theme.kit().text_muted).child("·"));
            }
        } else if let Some(ts) = ts {
            metadata =
                metadata.child(Self::render_message_time(("message-time-turn", result.turn as usize), ts, &theme));
            metadata = metadata.child(div().text_ui_small().text_color(theme.kit().text_muted).child("·"));
        }
        metadata = metadata.child(
            div()
                .id(("turn-stats", result.turn as usize))
                .test_support()
                .text_ui_small()
                .text_color(theme.kit().text_muted)
                .child(stats),
        );
        metadata.into_any_element()
    }

    fn render_turn_result(
        &mut self,
        result: &kith_protocol::files::TurnFileResult,
        hover_only: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if result.files.is_empty() {
            return None;
        }
        Some(self.turn_files_card(result, hover_only, cx))
    }

    fn turn_files_card(
        &mut self,
        result: &kith_protocol::files::TurnFileResult,
        hover_only: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let turn = result.turn;
        let mut card = v_flex()
            .id(("turn-files-card", turn as usize))
            .test_support()
            .w_full()
            .min_w_0()
            .rounded(px(tokens::CARD_RADIUS))
            .border_1()
            .border_color(kit.border_muted)
            .bg(kit.layer_01)
            .overflow_hidden();
        let mut header = h_flex()
            .w_full()
            .items_center()
            .gap(px(tokens::SPACE_2))
            .px(px(tokens::SPACE_3))
            .h(px(tokens::TOOL_ROW_HEIGHT + tokens::SPACE_2))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_ui()
                    .text_color(kit.text_muted)
                    .child(t_args("turn-files-changed", &[("count", (result.files.len() as u32).into())])),
            );
        if !result.files.is_empty() {
            let paths: Vec<String> = result.files.iter().map(|file| file.path.clone()).collect();
            header = header.child(
                review_icon_button(("turn-files-review", turn as usize), hover_only)
                    .on_click(cx.listener(move |this, _, _, cx| this.open_turn_review(turn, &paths, cx))),
            );
        }
        card = card.child(header);
        if !result.complete {
            card = card.child(
                div()
                    .px(px(tokens::SPACE_3))
                    .pb(px(tokens::SPACE_2))
                    .text_ui_small()
                    .text_color(kit.text_muted)
                    .child(t("drawer-turn-incomplete")),
            );
        }
        const PREVIEW_LIMIT: usize = 5;
        let expanded = self.turn_files_expanded.contains(&turn);
        let visible = if expanded { result.files.len() } else { result.files.len().min(PREVIEW_LIMIT) };
        let show_more = result.files.len() > PREVIEW_LIMIT;
        for (index, file) in result.files.iter().take(visible).enumerate() {
            let path = file.path.clone();
            let toggle_path = path.clone();
            let row_key = format!("turn-file:{turn}:{path}");
            let file_open = self.stream_groups_open.contains(&row_key);
            let toggle_key = row_key.clone();
            let name = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_owned();
            let additions = file.additions;
            let deletions = file.deletions;
            let last = !show_more && index + 1 == visible;
            card = card.child(
                h_flex()
                    .id(("turn-result-file", turn as usize * 1000 + index))
                    .test_support()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(px(tokens::SPACE_2))
                    .px(px(tokens::SPACE_3))
                    .h(px(row_height(hover_only)))
                    .cursor_pointer()
                    .when(last && !file_open, |row| {
                        row.rounded_bl(px(tokens::CARD_RADIUS)).rounded_br(px(tokens::CARD_RADIUS))
                    })
                    .when(file_open, |row| row.bg(kit.overlay_hover))
                    .hover(|row| row.bg(kit.overlay_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.stream_groups_open.remove(&toggle_key) {
                            this.stream_groups_open.insert(toggle_key.clone());
                            this.request_turn_diff(turn, &toggle_path);
                        }
                        cx.notify();
                    }))
                    .child(
                        Icon::new(gpui_kit::assets::IconName::FileText)
                            .size(px(tokens::ICON_SIZE_SMALL))
                            .text_color(kit.text_muted),
                    )
                    .child(div().flex_1().min_w_0().truncate().text_ui().text_color(theme.foreground).child(name))
                    .when_some(additions, |row, additions| {
                        row.child(
                            div()
                                .flex_none()
                                .text_ui_small()
                                .text_color(theme.success_foreground)
                                .child(format!("+{additions}")),
                        )
                    })
                    .when_some(deletions, |row, deletions| {
                        row.child(
                            div().flex_none().text_ui_small().text_color(theme.danger).child(format!("-{deletions}")),
                        )
                    }),
            );
            if file_open {
                let status_row = |key: &'static str| {
                    div()
                        .w_full()
                        .min_w_0()
                        .px(px(tokens::SPACE_3))
                        .py(px(tokens::SPACE_2))
                        .text_ui_small()
                        .text_color(kit.text_muted)
                        .whitespace_normal()
                        .child(t(key))
                        .into_any_element()
                };
                let body_content = match self.turn_inline_diffs.get(&(turn, path)) {
                    Some(super::app::CachedGitDiff::Ready(diff)) => render_inline_diff_box(
                        ("turn-inline-diff-view", turn as usize * 1000 + index).into(),
                        diff,
                        self.ui_prefs.display.diff_changes,
                    ),
                    Some(super::app::CachedGitDiff::Loading) | None => status_row("diff-loading"),
                    Some(super::app::CachedGitDiff::Binary) => status_row("diff-binary"),
                    Some(super::app::CachedGitDiff::Empty) => status_row("diff-empty"),
                    Some(super::app::CachedGitDiff::Unavailable) => status_row("chat-diff-unavailable"),
                };
                card = card.child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .border_t_1()
                        .border_color(kit.border_muted)
                        .when(!last, |b| b.border_b_1())
                        .child(body_content),
                );
            }
        }
        if show_more {
            let remaining = result.files.len() - PREVIEW_LIMIT;
            let label = if expanded {
                t("turn-files-show-less").to_string()
            } else {
                t_args("turn-files-show-more", &[("count", (remaining as u32).into())]).to_string()
            };
            card = card.child(
                h_flex()
                    .id(("turn-files-more", turn as usize))
                    .test_support()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(px(tokens::SPACE_2))
                    .px(px(tokens::SPACE_3))
                    .h(px(row_height(hover_only)))
                    .cursor_pointer()
                    .rounded_bl(px(tokens::CARD_RADIUS))
                    .rounded_br(px(tokens::CARD_RADIUS))
                    .hover(|row| row.bg(kit.overlay_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.turn_files_expanded.remove(&turn) {
                            this.turn_files_expanded.insert(turn);
                        }
                        cx.notify();
                    }))
                    .child(div().flex_none().text_ui().text_color(kit.text_muted).child("···"))
                    .child(div().text_ui().text_color(kit.text_muted).child(label)),
            );
        }
        card.into_any_element()
    }

    pub(super) fn reset_conversation_layout(&mut self) {
        self.chat_scroll.reset(0);
        self.chat_scroll.set_follow_mode(FollowMode::Tail);
        self.conversation_layout = ConversationLayout::default();
        self.conversation_inputs = None;
        self.conversation_metrics = None;
        self.conversation_focus = None;
        self.markdown_cache.clear();
        self.markdown_recency.clear();
        self.stick_bottom = true;
        self.scroll_to_bottom = true;
    }

    fn sync_conversation_layout(&mut self, next: ConversationLayout, cx: &App) {
        let old = &self.conversation_layout;
        let prefix = old.rows.iter().zip(&next.rows).take_while(|(a, b)| a.key == b.key).count();
        let suffix = old.rows[prefix..]
            .iter()
            .rev()
            .zip(next.rows[prefix..].iter().rev())
            .take_while(|(a, b)| a.key == b.key)
            .count();
        let old_end = old.rows.len() - suffix;
        let new_end = next.rows.len() - suffix;
        let reset = self.chat_scroll.item_count() != old.rows.len() || old.rows.is_empty();
        let changed = reset || prefix != old_end || prefix != new_end;
        let jump = if let Some(target) = self.pending_history_jump.filter(|&target| target >= next.base) {
            self.pending_history_jump = None;
            next.history.iter().find_map(|&(local, item_ix)| {
                (next.base + local == target).then_some(ListOffset { item_ix, offset_in_item: px(0.) })
            })
        } else {
            None
        };
        if reset {
            self.chat_scroll.reset_with_uniform_height(next.rows.len(), px(100.));
        } else if prefix != old_end || prefix != new_end {
            let top = self.chat_scroll.logical_scroll_top();
            let anchor = if jump.is_none() && !self.chat_scroll.is_following_tail() && !self.scroll_to_bottom {
                let mut offset = top.offset_in_item;
                let mut index = top.item_ix;
                // The load button moves to the new beginning when a page is prepended.
                if next.base < old.base && old.rows.get(index).is_some_and(|row| matches!(row.body, RowBody::History)) {
                    index += 1;
                    offset = px(0.);
                }
                old.rows
                    .get(index)
                    .and_then(|row| next.rows.iter().position(|next_row| next_row.key == row.key))
                    .map(|item_ix| ListOffset { item_ix, offset_in_item: offset })
            } else {
                None
            };
            self.chat_scroll.splice(prefix..old_end, new_end - prefix);
            if new_end - prefix > old_end - prefix
                && (!self.chat_scroll.is_following_tail() || next.base < old.base || new_end - old_end > 8)
            {
                let _ = self.chat_scroll.clone().with_uniform_item_height(px(100.));
            }
            // First and last rows have different padding from rows in the middle.
            for index in [prefix.saturating_sub(1), new_end, next.rows.len().saturating_sub(1)] {
                if index < next.rows.len() {
                    self.chat_scroll.remeasure_items(index..index + 1);
                }
            }
            if let Some(anchor) = anchor {
                self.chat_scroll.scroll_to(anchor);
            }
        }
        if let Some(offset) = jump {
            self.chat_scroll.pause_following_tail();
            self.stick_bottom = false;
            self.scroll_to_bottom = false;
            self.chat_scroll.scroll_to(offset);
            if offset.item_ix <= 1 {
                self.history_autoload_paused = true;
            }
        }
        // Existing rows can grow when a live tool stretch acquires more calls or a reply completes.
        // The indices alone shift when older history is prepended; the existing measurements still apply.
        if old.base == next.base {
            for index in 0..prefix {
                if old.rows[index].body != next.rows[index].body {
                    self.chat_scroll.remeasure_items(index..index + 1);
                }
            }
            for offset in 0..suffix {
                if old.rows[old_end + offset].body != next.rows[new_end + offset].body {
                    let index = new_end + offset;
                    self.chat_scroll.remeasure_items(index..index + 1);
                }
            }
        }
        self.conversation_layout = next;
        self.sync_conversation_focus(changed, cx);
    }

    fn sync_conversation_focus(&mut self, changed: bool, cx: &App) {
        // GPUI can keep a focused inline form mounted even when its row is outside the viewport.
        let focus = self
            .approval
            .as_ref()
            .map(|form| {
                let form = form.read(cx);
                (RowKey::Prompt(format!("p:{}", form.request.id)), form.conversation_focus())
            })
            .or_else(|| {
                self.question.as_ref().map(|form| {
                    let form = form.read(cx);
                    (RowKey::Prompt(format!("q:{}", form.question.id)), form.conversation_focus(cx))
                })
            });
        if changed || focus != self.conversation_focus {
            let top = self.chat_scroll.logical_scroll_top();
            let following = self.chat_scroll.is_following_tail();
            if let Some((key, _)) = &self.conversation_focus
                && focus.as_ref().is_none_or(|(next_key, _)| next_key != key)
                && let Some(index) = self.conversation_layout.rows.iter().position(|row| &row.key == key)
            {
                self.chat_scroll.splice_focusable(index..index + 1, [None]);
            }
            if let Some((key, handle)) = &focus
                && let Some(index) = self.conversation_layout.rows.iter().position(|row| &row.key == key)
            {
                self.chat_scroll.splice_focusable(index..index + 1, [Some(handle.clone())]);
            }
            if !following && self.chat_scroll.logical_scroll_top() != top {
                self.chat_scroll.scroll_to(top);
            }
            self.conversation_focus = focus;
        }
    }

    fn conversation_notice(&self) -> Option<(SharedString, bool)> {
        if let Some((text, error)) = &self.compact_notice {
            Some((text.clone().into(), *error))
        } else if !self.transcript.notice.is_empty() {
            Some((self.transcript.notice.clone().into(), true))
        } else {
            self.transcript.stop_reason.and_then(stop_notice_key).map(|key| (t(key), true))
        }
    }

    fn turn_result_at(&self, index: usize) -> Option<&kith_protocol::files::TurnFileResult> {
        self.turn_files.as_ref()?.as_ref().ok()?.get(index)
    }

    fn render_reply_row(
        &mut self,
        index: usize,
        block_index: usize,
        last: bool,
        result: Option<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let message = &self.transcript.messages[index];
        let ContentBlock::Text { text } = &message.content[block_index] else { return div().into_any_element() };
        let key = (self.conversation_layout.base + index, block_index);
        let state = if let Some(state) = self.markdown_cache.get(&key) {
            state.clone()
        } else {
            let state = cx.new(|cx| TextViewState::markdown(text, cx));
            self.markdown_cache.insert(key, state.clone());
            state
        };
        // Keep recently seen parsed documents, with a bounded number of retained entities.
        self.markdown_recency.retain(|cached| *cached != key);
        self.markdown_recency.push_back(key);
        if self.markdown_recency.len() > 128
            && let Some(evicted) = self.markdown_recency.pop_front()
        {
            self.markdown_cache.remove(&evicted);
        }
        let reply = div().w_full().min_w_0().child(reply_with_code_actions(
            TextView::new(&state).text_body().text_color(theme.foreground).style(reply_style(&kit)),
        ));
        if last {
            let message_text = message.text();
            let ts = self.transcript.message_timestamp(index);
            let mut message_row = v_flex()
                .id(("assistant-reply", index))
                .test_support()
                .w_full()
                .min_w_0()
                .gap(px(tokens::SPACE_3))
                .child(div().id(("assistant-reply-body", index)).test_support().w_full().child(reply));
            if let Some(result) = result.and_then(|index| self.turn_result_at(index)).cloned() {
                message_row =
                    message_row.child(self.render_turn_metadata(&result, Some((index, message_text)), ts, cx));
            } else {
                let actions = self.message_actions(index, message_text, cx);
                message_row = message_row.child(
                    h_flex()
                        .id(("message-toolbar", index))
                        .test_support()
                        .items_center()
                        .gap_2()
                        .child(actions)
                        .when_some(ts, |row, ts| {
                            row.child(Self::render_message_time(("message-time", index), ts, &theme))
                        }),
                );
            }
            message_row.into_any_element()
        } else {
            v_flex().w_full().min_w_0().gap(px(tokens::RHYTHM_S)).child(reply).into_any_element()
        }
    }

    fn render_conversation_row(
        &mut self,
        row: &ConversationRow,
        viewport_height: f32,
        hover_only: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        match &row.body {
            RowBody::History => {
                let mut row = h_flex()
                    .id("conversation-history-page")
                    .test_support()
                    .w_full()
                    .justify_center()
                    .gap(px(tokens::SPACE_2));
                if self.history_loading {
                    row = row.h(px(tokens::COMPOSER_TRIGGER_HEIGHT));
                } else {
                    let label = if self.history_failed {
                        t("conversation-history-retry")
                    } else {
                        t("conversation-history-load")
                    };
                    row = row.child(
                        Button::new("load-older-history")
                            .ghost()
                            .small()
                            .label(label)
                            .on_click(cx.listener(|this, _, window, cx| this.load_older_history(window, cx))),
                    );
                }
                row.text_ui_small().text_color(kit.text_muted).into_any_element()
            }
            RowBody::DateDivider(ts) => Self::render_date_divider(*ts, &theme),
            RowBody::User(index) => {
                let message = &self.transcript.messages[*index];
                let text = message.text();
                let images: Vec<_> = message
                    .content
                    .iter()
                    .enumerate()
                    .filter_map(|(index, block)| matches!(block, ContentBlock::Image { .. }).then_some(index))
                    .collect();
                let content = self.user_message(*index, &text, &images, hover_only, cx);
                div()
                    .w_full()
                    .child(div().id(("history-message", *index)).test_support().w_full().child(content))
                    .into_any_element()
            }
            RowBody::Reply { message, block, last, result } => {
                self.render_reply_row(*message, *block, *last, *result, cx)
            }
            RowBody::Work(work) => self.render_work_row(work, viewport_height, hover_only, cx),
            RowBody::Files(indices) => self.render_file_batch(indices, hover_only, cx),
            RowBody::Prompt(index) => {
                div().w_full().children(self.render_prompt_card(*index, hover_only, cx)).into_any_element()
            }
            RowBody::Turn(index) => {
                let result = self.turn_result_at(*index).cloned();
                div()
                    .w_full()
                    .children(result.as_ref().and_then(|result| self.render_turn_result(result, hover_only, cx)))
                    .into_any_element()
            }
            RowBody::Draft => div()
                .w_full()
                .min_w_0()
                .child(reply_with_code_actions(
                    TextView::new(&self.live)
                        .text_body()
                        .text_color(theme.foreground)
                        .style(reply_style(&kit))
                        .stream_fade(true),
                ))
                .into_any_element(),
            RowBody::Activity => {
                div().w_full().children(self.render_process_activity(hover_only, cx)).into_any_element()
            }
            RowBody::Notice => {
                let (notice, error) = self.conversation_notice().unwrap_or_default();
                let danger =
                    error && self.transcript.stop_reason != Some(kith_protocol::event::StopReason::Interrupted);
                if danger {
                    let title = if self.compact_notice.is_some() {
                        t("error-compact-failed")
                    } else {
                        t("notification-turn-error")
                    };
                    let action = (super::error_ui::request_hint(&notice) == Some("error-auth-hint")).then(|| {
                        Button::new("error-model-settings")
                            .ghost()
                            .small()
                            .label(t("error-open-models"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_settings_at(super::settings_config::SettingsTab::Model, None, window, cx);
                            }))
                            .into_any_element()
                    });
                    super::error_ui::error_card("conversation-notice", Some(title), notice, &theme, action)
                } else {
                    div()
                        .id("conversation-notice")
                        .test_support()
                        .w_full()
                        .min_w_0()
                        .text_ui()
                        .text_color(kit.text_muted)
                        .whitespace_normal()
                        .child(notice)
                        .into_any_element()
                }
            }
        }
    }

    pub(super) fn render_conversation(
        &mut self,
        hover_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let side = tokens::CONVERSATION_PAD_X;
        if self.transcript.messages.is_empty()
            && self.queued.is_empty()
            && self.transcript.draft.is_empty()
            && self.conversation_notice().is_none()
            && self.transcript.prompts.is_empty()
            && self.transcript.thinking.is_empty()
            && !self.run_status.is_running()
        {
            if self.current.is_some() && self.session_loading == self.current {
                return div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .px(px(side))
                    .gap(px(tokens::SPACE_2))
                    .child(Spinner::new().small().color(theme.kit().text_muted))
                    .child(
                        div()
                            .id("conversation-loading")
                            .test_support()
                            .text_ui_small()
                            .text_color(theme.kit().text_muted)
                            .child(t("conversation-loading")),
                    );
            }
            return div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .px(px(side))
                .pb(px(tokens::SPACE_8))
                .gap(px(tokens::SPACE_3))
                .child(super::app_icon::mark(self.ui_prefs.app_icon, theme.is_dark(), 48.))
                .child(div().text_heading_1().child(t("workspace-welcome")));
        }
        let turns = self.turn_files.as_ref().and_then(|result| result.as_ref().ok()).map_or(&[][..], Vec::as_slice);
        let notice = self.conversation_notice().is_some();
        let artifact_calls: Vec<kith_protocol::ids::ToolCallId> =
            self.session_artifacts.iter().filter_map(|artifact| artifact.tool_call_id.clone()).collect();
        let inputs = ConversationInputs::new(
            &self.transcript,
            turns.len(),
            notice,
            self.run_status.phase.as_ref(),
            &artifact_calls,
        );
        if self.conversation_inputs.as_ref() != Some(&inputs) {
            let next = ConversationLayout::build(
                &self.transcript,
                turns,
                notice,
                self.run_status.phase.as_ref(),
                &artifact_calls,
            );
            self.sync_conversation_layout(next, cx);
            self.conversation_inputs = Some(inputs);
        } else {
            self.sync_conversation_focus(false, cx);
        }
        if let Some(target) = self.pending_history_jump.filter(|&target| target >= self.conversation_layout.base) {
            self.pending_history_jump = None;
            let base = self.conversation_layout.base;
            if let Some(item_ix) = self
                .conversation_layout
                .history
                .iter()
                .find_map(|&(local, row)| (base + local == target).then_some(row))
            {
                self.chat_scroll.pause_following_tail();
                self.stick_bottom = false;
                self.scroll_to_bottom = false;
                self.chat_scroll.scroll_to(ListOffset { item_ix, offset_in_item: px(0.) });
                if item_ix <= 1 {
                    self.history_autoload_paused = true;
                }
            }
        }
        let full = self.conversation_full();
        let metrics = (theme.kit().ui_scale, hover_only, full);
        if self.conversation_metrics.replace(metrics).is_some_and(|previous| previous != metrics) {
            self.chat_scroll.remeasure();
        }
        if std::mem::take(&mut self.scroll_to_bottom)
            || (!self.chat_scroll.is_following_tail()
                && self.chat_scroll.is_scrolled_to_end().is_some()
                && super::transcript::near_bottom(
                    f32::from(self.chat_scroll.scroll_px_offset_for_scrollbar().y),
                    f32::from(self.chat_scroll.max_offset_for_scrollbar().y),
                ))
        {
            self.chat_scroll.set_follow_mode(FollowMode::Tail);
        }
        self.stick_bottom = self.chat_scroll.is_following_tail();
        let top = self.chat_scroll.logical_scroll_top();
        if !self.stick_bottom
            && !self.history_autoload_paused
            && top.item_ix <= 1
            && top.offset_in_item <= px(80.)
            && self.transcript.history_cursor.is_some()
            && !self.history_failed
        {
            self.load_older_history(window, cx);
        }
        let scrolled_up = !self.stick_bottom && self.chat_scroll.max_offset_for_scrollbar().y > px(0.);
        let chat_fades = conversation_fades(&self.chat_scroll);
        let (show_top_fade, show_bottom_fade) = chat_fades;
        let viewport = self.chat_scroll.viewport_bounds();
        let viewport_height = f32::from(viewport.size.height);
        let view = cx.weak_entity();
        let list = list(self.chat_scroll.clone(), move |index, _, cx| {
            view.update(cx, |this, cx| {
                let Some(row) = this.conversation_layout.rows.get(index).cloned() else {
                    return div().into_any_element();
                };
                let next = this.conversation_layout.rows.get(index + 1).map(|next| &next.body);
                let padding = conversation_bottom_padding(&row.body, next);
                let content = this.render_conversation_row(&row, viewport_height, hover_only, cx);
                div()
                    .w_full()
                    .when(index == 0, |row| row.pt(px(tokens::CONVERSATION_TOP_PAD)))
                    .pb(px(padding))
                    .child(div().w_full().min_w_0().px(px(side)).child(content))
                    .into_any_element()
            })
            .unwrap_or_else(|_| div().into_any_element())
        })
        .size_full()
        .min_h_0();
        let chat_view = cx.weak_entity();
        let chat_scroll_check = self.chat_scroll.clone();
        let column = div()
            .id("conversation-column")
            .test_support()
            .size_full()
            .min_h_0()
            .when(!full, |column| column.max_w(px(tokens::CONVERSATION_CONTENT_WIDTH + 2. * side)).mx_auto())
            .child(list);
        let mut root = div().relative().flex_1().min_h_0().w_full().child(
            gpui_kit::base::ScrollBounce::new(
                "chat-bounce",
                &self.chat_scroll,
                div().id("chat-scroll").size_full().min_h_0().child(column),
            )
            .on_scroll(move |_, cx| {
                let _ = chat_view.update(cx, |this, cx| {
                    this.history_autoload_paused = false;
                    this.stick_bottom = this.chat_scroll.is_following_tail();
                    cx.notify();
                });
            }),
        );
        let history = self.conversation_layout.history.clone();
        let rail = self.render_history(&history, cx);
        let has_history = self.transcript.history_outline.len() + history.len() >= 2;
        let visible = rail.is_some();
        let following = self.stick_bottom;
        root = root.on_children_prepainted(move |bounds, window, cx| {
            let rail_changed = has_history
                && bounds.first().is_some_and(|pane| (pane.size.width >= px(tokens::HISTORY_MIN_WIDTH)) != visible);
            if chat_scroll_check.viewport_bounds().size.width != viewport.size.width {
                // GPUI discards previous height estimates when the list width changes.
                let _ = chat_scroll_check.clone().with_uniform_item_height(px(100.));
            }
            if rail_changed
                || conversation_fades(&chat_scroll_check) != chat_fades
                || chat_scroll_check.is_following_tail() != following
                || chat_scroll_check.viewport_bounds().size != viewport.size
            {
                window.defer(cx, |window, _| window.refresh());
            }
        });
        let fade_color = theme.background;
        let has_wallpaper = self.has_wallpaper();
        if show_top_fade && !has_wallpaper {
            root = root.child(
                div()
                    .id("chat-top-fade")
                    .test_support()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(tokens::CONVERSATION_TOP_FADE_HEIGHT))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(fade_color, 0.),
                        linear_color_stop(fade_color.opacity(0.), 1.),
                    )),
            );
        }
        if show_bottom_fade && !has_wallpaper {
            root = root.child(
                v_flex()
                    .id("chat-bottom-fade")
                    .test_support()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .child(div().w_full().h(px(tokens::CONVERSATION_BOTTOM_FADE_UPPER)).bg(linear_gradient(
                        180.,
                        linear_color_stop(fade_color.opacity(0.), 0.),
                        linear_color_stop(fade_color.opacity(0.62), 1.),
                    )))
                    .child(div().w_full().h(px(tokens::CONVERSATION_BOTTOM_FADE_LOWER)).bg(linear_gradient(
                        180.,
                        linear_color_stop(fade_color.opacity(0.62), 0.),
                        linear_color_stop(fade_color, 1.),
                    ))),
            );
        }
        root = root.children(rail);
        if self.history_loading {
            let kit = theme.kit();
            root = root.child(
                h_flex().absolute().left_0().w_full().justify_center().top(px(tokens::SPACE_3)).child(
                    h_flex()
                        .id("history-jump-loading")
                        .test_support()
                        .h(px(tokens::COMPOSER_TRIGGER_HEIGHT))
                        .px(px(tokens::SPACE_3))
                        .gap(px(tokens::SPACE_2))
                        .items_center()
                        .rounded(px(tokens::RADIUS_PILL))
                        .border_1()
                        .border_color(kit.border_muted)
                        .bg(kit.composer_fill)
                        .shadow_sm()
                        .text_ui_small()
                        .text_color(theme.foreground)
                        .child(Spinner::new().small().color(kit.text_muted))
                        .child(t("conversation-history-loading")),
                ),
            );
        }
        if let Some(indicator) = self.render_chat_indicator(scrolled_up, cx) {
            root = root.child(
                h_flex().absolute().left_0().w_full().justify_center().bottom_0().child(
                    div()
                        .id("chat-indicator-clearance")
                        .test_support()
                        .max_w_full()
                        .pt(px(tokens::SPACE_3))
                        .px(px(tokens::SPACE_2))
                        .pb(px(tokens::SPACE_2))
                        .block_mouse_except_scroll()
                        .child(indicator),
                ),
            );
        }
        root
    }

    /// The selected model's reasoning choices, or `None` when the model does not support them.
    fn effort_choices(&self, spec: &str) -> Option<EffortChoices> {
        let (provider, model) = spec.split_once('/')?;
        let option = self.providers.providers.iter().find(|option| option.id == provider)?;
        let item = option.models.iter().find(|item| item.id == model)?;
        let desc = item.capabilities.reasoning.value()?;
        let selected = self.config.model.choice(provider, model, Some(desc));
        let choices: Vec<(ThinkingMode, SharedString)> = match desc {
            Reasoning::Toggle { .. } => vec![(ThinkingMode::Off, t("model-off")), (ThinkingMode::On, t("model-on"))],
            Reasoning::Effort { levels, .. } => levels
                .choices()
                .iter()
                .map(|level| (ThinkingMode::Effort(*level), reasoning_label(ThinkingMode::Effort(*level))))
                .collect(),
        };
        if choices.is_empty() {
            return None;
        }
        Some(EffortChoices { selected, label: reasoning_label(selected), choices })
    }

    pub(super) fn permission_trigger(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session_id = self.current.clone();
        let current = self.active_permission_mode();
        let theme = cx.theme().clone();
        let view = cx.entity().downgrade();
        Some(
            Button::new("composer-mode")
                .ghost()
                .accessibility_label(format!("{} · {}", t("mode-permission-label"), t(mode_key(current))))
                .h(px(composer_trigger_height(window)))
                .pl(px(tokens::COMPOSER_TRIGGER_PAD_START))
                .pr(px(tokens::COMPOSER_TRIGGER_PAD_END_CHEVRON))
                .rounded(px(tokens::CONTROL_RADIUS))
                .caption_tooltip(t("mode-permission-label"))
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(tokens::SPACE_1_5))
                        .text_ui_small()
                        .text_color(theme.foreground.opacity(0.86))
                        .child(mode_icon(current))
                        .child(t(mode_key(current)))
                        .child(
                            Icon::new(IconName::ChevronDown)
                                .size(px(tokens::ICON_SIZE_SMALL))
                                .text_color(theme.kit().text_muted),
                        ),
                )
                .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
                    let view = view.clone();
                    let id = session_id.clone();
                    let on_select: PermissionModeSelectHandler = Rc::new(move |mode, _, window, cx| {
                        let id = id.clone();
                        let _ = view.update(cx, |view, cx| match id {
                            Some(id) => {
                                if view.cmd_tx.unbounded_send(super::live::UiCmd::SetMode { id, mode }).is_err() {
                                    super::error_ui::push_error(t("settings-link-closed"), window, cx);
                                    cx.notify();
                                }
                            }
                            None => view.set_draft_permission_mode(mode, cx),
                        });
                    });
                    permission_mode_menu(menu, current, on_select)
                })
                .into_any_element(),
        )
    }

    pub(super) fn model_trigger(&self, spec: &str, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (provider, model) = spec.split_once('/')?;
        let theme = cx.theme().clone();
        let display = self
            .providers
            .providers
            .iter()
            .find(|option| option.id == provider)
            .and_then(|option| option.models.iter().find(|item| item.id == model))
            .and_then(|item| item.display_name.clone())
            .unwrap_or_else(|| model.to_string());
        let provider_name = provider_label(provider);
        let effort = self.effort_choices(spec);
        let full_model_label = match &effort {
            Some(effort) => format!("{provider_name} / {display} · {}", effort.label),
            None => format!("{provider_name} / {display}"),
        };
        let compact = self.split_preview() || self.ui_prefs.display.ui_font_size > 16;
        let title = match &effort {
            Some(effort) => format!("{display} · {}", effort.label),
            None => display,
        };
        let label = h_flex()
            .min_w_0()
            .items_center()
            .gap(px(tokens::SPACE_1))
            .text_ui_small()
            .child(
                super::provider_icon::provider_icon(provider, tokens::ICON_SIZE_SMALL)
                    .flex_none()
                    .mr(px(tokens::SPACE_0_5))
                    .text_color(theme.kit().text_muted),
            )
            .child(
                div()
                    .min_w_0()
                    .max_w(px(if compact { 168. } else { 320. }))
                    .truncate()
                    .text_color(theme.foreground.opacity(0.86))
                    .child(title),
            )
            .child(
                Icon::new(IconName::ChevronDown).size(px(tokens::ICON_SIZE_SMALL)).text_color(theme.kit().text_muted),
            );
        let session_id = self.current.clone();
        let groups = self.model_picker_groups(Some(spec), false);
        let view = cx.weak_entity();
        let effort_view = view.clone();
        let trigger = Button::new("choose-model")
            .ghost()
            .h(px(composer_trigger_height(window)))
            .pl(px(tokens::COMPOSER_TRIGGER_PAD_START))
            .pr(px(tokens::COMPOSER_TRIGGER_PAD_END_CHEVRON))
            .gap(px(tokens::COMPOSER_TRIGGER_GAP))
            .rounded(px(tokens::CONTROL_RADIUS))
            .caption_tooltip(full_model_label)
            .child(label);
        Some(
            div()
                .min_w_0()
                .flex_shrink_1()
                .child(
                    ModelPickerPopover::new(
                        "choose-model",
                        Anchor::BottomRight,
                        trigger,
                        groups,
                        move |chosen, window, cx| {
                            let Some((provider, model)) = chosen else { return };
                            let session_id = session_id.clone();
                            let _ = view.update(cx, |view, cx| {
                                match session_id {
                                    Some(id) => {
                                        if view
                                            .cmd_tx
                                            .unbounded_send(super::live::UiCmd::SelectModel { id, provider, model })
                                            .is_err()
                                        {
                                            super::error_ui::push_error(t("settings-link-closed"), window, cx);
                                        }
                                    }
                                    None => {
                                        view.draft_model = Some(format!("{provider}/{model}"));
                                    }
                                }
                                cx.notify();
                            });
                        },
                    )
                    .with_composer_effort(effort_view),
                )
                .into_any_element(),
        )
    }

    pub(super) fn send_or_stop(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let running = self.run_status.is_running() && !self.run_status.is_compacting();
        let compact = crate::mobile::state::is_compact_viewport(f32::from(window.viewport_size().width));
        let send_size = if compact { tokens::MOBILE_COMPOSER_SEND_SIZE } else { tokens::COMPOSER_SEND_SIZE };
        if running && self.composer.read(cx).value().trim().is_empty() {
            let id = self.current.clone();
            let button = Button::new("stop")
                .danger()
                .h(px(send_size))
                .w(px(send_size))
                .rounded(px(tokens::RADIUS_PILL))
                .caption_tooltip(t("chat-interrupt"));
            let button = if compact {
                button
                    .p_0()
                    .accessibility_label(t("chat-interrupt"))
                    .child(Icon::new(IconName::Square).size(px(tokens::MOBILE_SEND_ICON_SIZE - 2.)))
            } else {
                button.small().icon(IconName::Square)
            };
            button
                .on_click(cx.listener(move |this, _, window, cx| {
                    let Some(id) = id.clone() else { return };
                    if this.cmd_tx.unbounded_send(super::live::UiCmd::Interrupt { id }).is_err() {
                        super::error_ui::push_error(t("settings-link-closed"), window, cx);
                        cx.notify();
                    }
                }))
                .into_any_element()
        } else {
            let button = Button::new("send")
                .primary()
                .h(px(send_size))
                .w(px(send_size))
                .rounded(px(tokens::RADIUS_PILL))
                .caption_tooltip(t("chat-send"));
            let button = if compact {
                button
                    .p_0()
                    .accessibility_label(t("chat-send"))
                    .child(Icon::new(IconName::ArrowUp).size(px(tokens::MOBILE_SEND_ICON_SIZE)))
            } else {
                button.small().icon(IconName::ArrowUp)
            };
            button.on_click(cx.listener(|this, _, window, cx| this.send_message(window, cx))).into_any_element()
        }
    }

    fn queue_action(&mut self, row: i64, action: QueueAction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.current.clone() else { return };
        if self.cmd_tx.unbounded_send(super::live::UiCmd::Queue(id, row, action)).is_err() {
            super::error_ui::push_error(t("settings-link-closed"), window, cx);
        } else if self.queue_editor.as_ref().is_some_and(|(key, _)| *key == row) {
            self.queue_editor = None;
        }
        cx.notify();
    }

    fn render_queue_rows(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let compact = crate::mobile::state::is_compact_viewport(f32::from(window.viewport_size().width));
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let mut rows = v_flex().w_full().min_w_0();
        for (ix, msg) in self.queued.iter().enumerate() {
            let id = msg.id;
            let key = id as usize;
            let (label, hint, target) = match msg.kind {
                QueuedKind::Steer => ("queue-steer", "queue-to-follow", QueuedKind::FollowUp),
                QueuedKind::FollowUp => ("queue-follow", "queue-to-steer", QueuedKind::Steer),
            };
            let mut row = h_flex()
                .id(("composer-message-row", key))
                .test_support()
                .w_full()
                .min_w_0()
                .flex_none()
                .min_h(px(tokens::COMPOSER_TRAY_ROW_HEIGHT))
                .items_center()
                .gap(px(tokens::SPACE_1))
                .px(px(tokens::SPACE_2))
                .py(px(3.))
                .when(ix > 0, |row| row.border_t_1().border_color(kit.border_muted))
                .text_ui_small()
                .child(
                    Button::new(("queue-kind", key))
                        .small()
                        .when(compact, |button| {
                            button.h(px(tokens::MOBILE_SMALL_BUTTON)).min_w(px(tokens::MOBILE_SMALL_BUTTON))
                        })
                        .ghost()
                        .text_color(kit.text_faint)
                        .label(t(label))
                        .caption_tooltip(t(hint))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.queue_action(id, QueueAction::SetKind { kind: target }, window, cx);
                        })),
                );
            if let Some((_, editor)) = self.queue_editor.as_ref().filter(|(row, _)| *row == id) {
                let input = editor.clone();
                row = row
                    .child(
                        crate::focus::attach_outside_blur(div().flex_1().min_w_0(), editor)
                            .child(Textarea::new(editor).rounded(px(tokens::CARD_RADIUS)).max_h(px(100.))),
                    )
                    .child(
                        Button::new(("queue-save", key))
                            .small()
                            .when(compact, |button| {
                                button.h(px(tokens::MOBILE_SMALL_BUTTON)).min_w(px(tokens::MOBILE_SMALL_BUTTON))
                            })
                            .primary()
                            .icon(IconName::Check)
                            .caption_tooltip(t("queue-save"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let text = input.read(cx).value().trim().to_string();
                                let has_images =
                                    this.queued.iter().any(|message| message.id == id && !message.images.is_empty());
                                if !text.is_empty() || has_images {
                                    this.queue_action(id, QueueAction::Edit { text }, window, cx);
                                }
                            })),
                    )
                    .child(
                        Button::new(("queue-cancel", key))
                            .small()
                            .when(compact, |button| {
                                button.h(px(tokens::MOBILE_SMALL_BUTTON)).min_w(px(tokens::MOBILE_SMALL_BUTTON))
                            })
                            .ghost()
                            .icon(IconName::Close)
                            .caption_tooltip(t("queue-cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.queue_editor = None;
                                cx.notify();
                            })),
                    );
            } else {
                let text = if msg.text.is_empty() && !msg.images.is_empty() {
                    t("queue-image").to_string()
                } else {
                    msg.text.clone()
                };
                row = row
                    .child(div().flex_1().min_w_0().truncate().text_color(theme.foreground).child(text))
                    .child(
                        Button::new(("queue-edit", key))
                            .small()
                            .when(compact, |button| {
                                button.h(px(tokens::MOBILE_SMALL_BUTTON)).min_w(px(tokens::MOBILE_SMALL_BUTTON))
                            })
                            .ghost()
                            .icon(
                                Icon::new(gpui_kit::assets::IconName::Pencil)
                                    .transform(gpui::Transformation::scale(gpui::size(0.85, 0.85))),
                            )
                            .caption_tooltip(t("queue-edit"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let Some(message) = this.queued.iter().find(|m| m.id == id) else { return };
                                let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 4));
                                input.update(cx, |state, cx| state.set_value(&message.text, window, cx));
                                input.focus_handle(cx).focus(window, cx);
                                this.queue_editor = Some((id, input));
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new(("queue-now", key))
                            .small()
                            .when(compact, |button| {
                                button.h(px(tokens::MOBILE_SMALL_BUTTON)).min_w(px(tokens::MOBILE_SMALL_BUTTON))
                            })
                            .ghost()
                            .icon(IconName::ArrowUp)
                            .caption_tooltip(t("queue-now-hint"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.queue_action(id, QueueAction::SendNow, window, cx)
                            })),
                    )
                    .child(
                        Button::new(("queue-withdraw", key))
                            .small()
                            .when(compact, |button| {
                                button.h(px(tokens::MOBILE_SMALL_BUTTON)).min_w(px(tokens::MOBILE_SMALL_BUTTON))
                            })
                            .ghost()
                            .icon(IconName::Close)
                            .caption_tooltip(t("queue-withdraw"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.queue_action(id, QueueAction::Withdraw, window, cx)
                            })),
                    );
            }
            rows = rows.child(row);
        }
        div()
            .id("pending-messages")
            .test_support()
            .w_full()
            .max_h(px(tokens::COMPOSER_TRAY_MAX_HEIGHT))
            .overflow_y_scroll()
            .child(rows)
            .into_any_element()
    }

    fn render_todo_rows(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let compact = crate::mobile::state::is_compact_viewport(f32::from(window.viewport_size().width));
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let mut rows = v_flex().w_full().min_w_0();
        for (ix, item) in self.transcript.todos.iter().enumerate() {
            let todo_id = item.id.clone();
            let indicator: AnyElement = match item.status {
                TodoStatus::Completed => Icon::new(IconName::Check)
                    .size(px(tokens::ICON_SIZE_SMALL))
                    .text_color(theme.success_foreground)
                    .into_any_element(),
                TodoStatus::InProgress => Spinner::new().xsmall().color(theme.primary).into_any_element(),
                TodoStatus::Pending => div()
                    .flex_none()
                    .size(px(6.))
                    .mx(px(4.))
                    .rounded_full()
                    .bg(theme.kit().text_muted.opacity(0.5))
                    .into_any_element(),
            };
            let label = div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_ui_small()
                .text_color(match item.status {
                    TodoStatus::Completed => kit.text_faint,
                    TodoStatus::InProgress => theme.foreground,
                    TodoStatus::Pending => theme.kit().text_muted,
                })
                .when(item.status == TodoStatus::Completed, |el| el.line_through())
                .child(item.content.clone());
            rows = rows.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex_none()
                    .px(px(tokens::SPACE_1))
                    .when(ix > 0, |row| row.border_t_1().border_color(kit.border_muted))
                    .child(
                        h_flex()
                            .id(("composer-todo-row", ix))
                            .test_support()
                            .w_full()
                            .min_w_0()
                            .flex_none()
                            .cursor_pointer()
                            .when(
                                self.expanded_task.as_ref() == Some(&super::tasks::TaskRef::Todo(todo_id.clone())),
                                |row| row.bg(kit.overlay_hover),
                            )
                            .on_click({
                                let toggle_id = todo_id.clone();
                                cx.listener(move |this, _, _, cx| {
                                    this.toggle_task_detail(super::tasks::TaskRef::Todo(toggle_id.clone()), cx)
                                })
                            })
                            .min_h(px(tokens::COMPOSER_TRAY_ROW_HEIGHT))
                            .items_center()
                            .gap(px(tokens::SPACE_2))
                            .px(px(tokens::SPACE_2))
                            .py(px(3.))
                            .child(indicator)
                            .child(label)
                            .child(
                                Button::new(("composer-todo-open", ix))
                                    .small()
                                    .when(compact, |button| {
                                        button.h(px(tokens::MOBILE_SMALL_BUTTON)).min_w(px(tokens::MOBILE_SMALL_BUTTON))
                                    })
                                    .ghost()
                                    .icon(gpui_kit::assets::IconName::ArrowUpRight)
                                    .caption_tooltip(t("tab-open-diff"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_content(super::tabs::TabKind::Todo(todo_id.clone()), cx);
                                    })),
                            ),
                    ),
            );
        }
        div()
            .id("composer-tray-todos")
            .test_support()
            .w_full()
            .max_h(px(tokens::COMPOSER_TRAY_MAX_HEIGHT))
            .overflow_y_scroll()
            .child(rows)
            .into_any_element()
    }

    /// Rows for the tray's 「任务」 tab: running background shell jobs and running subagents.
    /// Finished items leave the tray and stay in the right 「任务」 panel (K-213).
    fn render_task_rows(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let compact = crate::mobile::state::is_compact_viewport(f32::from(window.viewport_size().width));
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let mut rows = v_flex().w_full().min_w_0();
        let mut index = 0usize;
        for job in self.transcript.shell_jobs.iter().rev().filter(|item| item.job.status == ShellJobStatus::Running) {
            let job_id = job.job.id.clone();
            let label = job.job.command.split_whitespace().collect::<Vec<_>>().join(" ");
            let elapsed = super::tasks::elapsed_secs(job.job.started_at, crate::time_fmt::now_ms());
            let stop_id = job_id.clone();
            rows = rows.child(
                self.tray_task_row(
                    index,
                    "composer-shell-task",
                    gpui_kit::assets::IconName::SquareTerminal,
                    label,
                    elapsed,
                    true,
                    super::tasks::TaskRef::Shell(job_id.clone()),
                    Button::new(("composer-task-stop", index))
                        .small()
                        .when(compact, |button| button.h(px(tokens::MOBILE_SMALL_BUTTON)))
                        .ghost()
                        .icon(IconName::Square)
                        .caption_tooltip(t("task-stop"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.stop_shell_job(stop_id.clone(), cx);
                        })),
                    Button::new(("composer-task-open", index))
                        .small()
                        .when(compact, |button| button.h(px(tokens::MOBILE_SMALL_BUTTON)))
                        .ghost()
                        .icon(gpui_kit::assets::IconName::ArrowUpRight)
                        .caption_tooltip(t("tab-open-diff"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_content(super::tabs::TabKind::ShellJob(job_id.clone()), cx);
                        })),
                    &theme,
                    &kit,
                    window,
                    cx,
                ),
            );
            index += 1;
        }
        for run in self.transcript.subagents.iter().rev().filter(|run| run.status == TaskStatus::Running) {
            let child = run.child.clone();
            let label = if run.task.trim().is_empty() { run.name.clone() } else { run.task.clone() };
            let elapsed = super::tasks::elapsed_secs(run.started_at, crate::time_fmt::now_ms());
            let stop_child = child.clone();
            let can_stop = !child.as_str().starts_with("pending:");
            rows = rows.child(
                self.tray_task_row(
                    index,
                    "composer-subagent-task",
                    gpui_kit::assets::IconName::Bot,
                    label,
                    elapsed,
                    true,
                    super::tasks::TaskRef::Subagent(child.clone()),
                    Button::new(("composer-task-stop", index))
                        .small()
                        .when(compact, |button| button.h(px(tokens::MOBILE_SMALL_BUTTON)))
                        .ghost()
                        .icon(IconName::Square)
                        .caption_tooltip(t("task-stop"))
                        .when(can_stop, |button| {
                            button.on_click(cx.listener(move |this, _, _, cx| {
                                this.stop_subagent(stop_child.clone(), cx);
                            }))
                        }),
                    Button::new(("composer-task-open", index))
                        .small()
                        .when(compact, |button| button.h(px(tokens::MOBILE_SMALL_BUTTON)))
                        .ghost()
                        .icon(gpui_kit::assets::IconName::ArrowUpRight)
                        .caption_tooltip(t("tab-open-diff"))
                        .when(can_stop, |button| {
                            button.on_click(cx.listener(move |this, _, _, cx| {
                                this.open_content(super::tabs::TabKind::Subagent(child.clone()), cx);
                            }))
                        }),
                    &theme,
                    &kit,
                    window,
                    cx,
                ),
            );
            index += 1;
        }
        div()
            .id("composer-tray-tasks")
            .test_support()
            .w_full()
            .max_h(px(tokens::COMPOSER_TRAY_MAX_HEIGHT))
            .overflow_y_scroll()
            .child(rows)
            .into_any_element()
    }

    #[expect(clippy::too_many_arguments, reason = "row layout shares theme, icons, and three actions")]
    fn tray_task_row(
        &self,
        ix: usize,
        row_prefix: &'static str,
        icon: gpui_kit::assets::IconName,
        title: String,
        elapsed: u64,
        running: bool,
        task: super::tasks::TaskRef,
        stop: Button,
        open: Button,
        theme: &Theme,
        kit: &KithTokens,
        _window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let expanded = self.expanded_task.as_ref() == Some(&task);
        let click_task = task.clone();
        h_flex()
            .id((row_prefix, ix))
            .test_support()
            .w_full()
            .min_w_0()
            .flex_none()
            .min_h(px(tokens::COMPOSER_TRAY_ROW_HEIGHT))
            .items_center()
            .gap(px(tokens::SPACE_2))
            .px(px(tokens::SPACE_2))
            .py(px(3.))
            .when(ix > 0, |row| row.border_t_1().border_color(kit.border_muted))
            .when(expanded, |row| row.bg(kit.overlay_hover))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_task_detail(click_task.clone(), cx)))
            .child(Icon::new(icon).size(px(14.)).text_color(kit.text_muted))
            .child(div().flex_1().min_w_0().truncate().text_ui_small().text_color(theme.foreground).child(title))
            .when(running, |row| {
                row.child(super::prompt_cards::process_elapsed(
                    SharedString::from(format!("{row_prefix}-elapsed-{ix}")),
                    elapsed,
                    theme,
                ))
            })
            .child(stop)
            .child(open)
            .into_any_element()
    }

    pub(super) fn render_composer_tray(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.current.as_ref()?;
        let running_tasks =
            self.transcript.shell_jobs.iter().filter(|item| item.job.status == ShellJobStatus::Running).count()
                + self.transcript.subagents.iter().filter(|run| run.status == TaskStatus::Running).count();
        let Some(view) = resolve_tray(
            !self.queued.is_empty(),
            !self.transcript.todos.is_empty(),
            running_tasks > 0,
            self.tray_tab,
            self.tray_expanded,
        ) else {
            self.tray_tab = None;
            self.tray_expanded = None;
            return None;
        };
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let todo_done = self.transcript.todos.iter().filter(|item| item.status == TodoStatus::Completed).count();
        let todo_total = self.transcript.todos.len();
        let todo_progress = format!("{todo_done}/{todo_total}");
        let expanded = view.expanded;
        let compact = crate::mobile::state::is_compact_viewport(f32::from(window.viewport_size().width));
        let tray_tab_height = if compact { tokens::MOBILE_SMALL_BUTTON } else { tokens::COMPOSER_TRAY_TAB_HEIGHT };
        let mut tray = v_flex().id("composer-tray").test_support().w_full().min_w_0();

        if view.tab_count > 1 {
            let mut bar = h_flex()
                .id("composer-tray-tabs")
                .test_support()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(px(tokens::SPACE_1_5))
                .px(px(tokens::SPACE_2))
                .pt(px(tokens::SPACE_1))
                .pb(px(tokens::SPACE_1_5));
            for tab in view.tabs.into_iter().flatten() {
                let selected = tab == view.active;
                let (tab_id, label) = match tab {
                    TrayTab::Messages => {
                        ("composer-tray-tab-messages", format!("{} {}", t("tray-messages"), self.queued.len()))
                    }
                    TrayTab::Todos => ("composer-tray-tab-todos", format!("{} {todo_progress}", t("tray-todos"))),
                    TrayTab::Tasks => ("composer-tray-tab-tasks", format!("{} {running_tasks}", t("tray-tasks"))),
                };
                bar = bar.child(
                    h_flex()
                        .id(tab_id)
                        .test_support()
                        .flex_none()
                        .h(px(tray_tab_height))
                        .px(px(tokens::SPACE_2 + tokens::SPACE_0_5))
                        .items_center()
                        .relative()
                        .min_w(px(tokens::SPACE_8 + tokens::SPACE_4))
                        .justify_center()
                        .cursor_pointer()
                        .text_caption()
                        .when(selected, |el| {
                            el.text_color(theme.foreground).font_weight(FontWeight::MEDIUM).child(
                                div()
                                    .absolute()
                                    .bottom_0()
                                    .left(px(tokens::SPACE_2))
                                    .right(px(tokens::SPACE_2))
                                    .h(px(2.))
                                    .rounded_full()
                                    .bg(theme.foreground.opacity(0.5)),
                            )
                        })
                        .when(!selected, |el| {
                            el.text_color(theme.kit().text_muted).hover(|style| style.text_color(theme.foreground))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.tray_tab = Some(tab);
                            this.tray_expanded = Some(true);
                            cx.notify();
                        }))
                        .child(label),
                );
            }
            bar = bar.child(div().flex_1()).child(
                Button::new("composer-tray-collapse")
                    .ghost()
                    .h(px(tray_tab_height))
                    .w(px(tray_tab_height))
                    .rounded(px(tokens::CONTROL_RADIUS))
                    .icon(if expanded { IconName::ChevronDown } else { IconName::ChevronUp })
                    .caption_tooltip(if expanded { t("tray-collapse") } else { t("tray-expand") })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tray_expanded = Some(!expanded);
                        cx.notify();
                    })),
            );
            tray = tray.child(bar);
            if expanded {
                let body = match view.active {
                    TrayTab::Messages => self.render_queue_rows(window, cx),
                    TrayTab::Todos => self.render_todo_rows(window, cx),
                    TrayTab::Tasks => self.render_task_rows(window, cx),
                };
                tray = tray.child(div().w_full().border_t_1().border_color(kit.border_muted).child(body));
            }
        } else if view.active == TrayTab::Todos {
            let current_text = self
                .transcript
                .todos
                .iter()
                .find(|item| item.status == TodoStatus::InProgress)
                .or_else(|| self.transcript.todos.iter().find(|item| item.status == TodoStatus::Pending))
                .map(|item| item.content.clone());
            let summary = h_flex()
                .id("composer-tray-toggle")
                .test_support()
                .w_full()
                .min_w_0()
                .h(px(if compact { tokens::MOBILE_SMALL_BUTTON } else { tokens::COMPOSER_TRAY_ROW_HEIGHT }))
                .px(px(tokens::SPACE_2))
                .items_center()
                .gap(px(tokens::SPACE_2))
                .child(
                    Icon::new(IconName::CircleCheck)
                        .size(px(tokens::ICON_SIZE_SMALL))
                        .text_color(theme.kit().text_muted),
                )
                .child(
                    div()
                        .flex_none()
                        .text_ui_small()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.foreground)
                        .child(format!("{} {todo_progress}", t("tray-todos"))),
                )
                .map(|row| match current_text {
                    Some(text) if !expanded => row.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_ui_small()
                            .text_color(theme.kit().text_muted)
                            .child(text),
                    ),
                    _ => row.child(div().flex_1()),
                })
                .child(
                    Button::new("composer-tray-toggle-button")
                        .ghost()
                        .icon(if expanded { IconName::ChevronDown } else { IconName::ChevronUp })
                        .caption_tooltip(if expanded { t("tray-collapse") } else { t("tray-expand") })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.tray_expanded = Some(!expanded);
                            cx.notify();
                        }))
                        .size(px(tokens::ICON_SIZE_SMALL))
                        .text_color(theme.kit().text_muted)
                        .h(px(tokens::COMPOSER_TRAY_TAB_HEIGHT))
                        .w(px(tokens::COMPOSER_TRAY_TAB_HEIGHT))
                        .when(compact, |button| {
                            button.h(px(tokens::MOBILE_SMALL_BUTTON)).w(px(tokens::MOBILE_SMALL_BUTTON))
                        }),
                );
            tray = tray.child(div().w_full().flex_none().px(px(tokens::SPACE_1)).child(summary));
            if expanded {
                tray = tray.child(
                    div().w_full().border_t_1().border_color(kit.border_muted).child(self.render_todo_rows(window, cx)),
                );
            }
        } else {
            let body = match view.active {
                TrayTab::Messages => self.render_queue_rows(window, cx),
                TrayTab::Tasks => self.render_task_rows(window, cx),
                TrayTab::Todos => self.render_todo_rows(window, cx),
            };
            tray = tray.child(body);
        }

        Some(tray.pb(px(tokens::SPACE_1)).into_any_element())
    }

    fn kith_space_dir(&self) -> String {
        #[cfg(not(target_family = "wasm"))]
        if !self.server.remote {
            return kith_paths::home().join("workspace").display().to_string();
        }
        "~/.kith/workspace".into()
    }

    pub(super) fn render_draft_context_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let view = cx.entity().downgrade();
        let projects = self.projects.clone();
        let selected_id = self.draft_project.as_ref().map(|project| project.id.clone());
        let space_dir: SharedString = self.kith_space_dir().into();
        let project_label: SharedString = self
            .draft_project
            .as_ref()
            .map(|project| project.name.clone().into())
            .unwrap_or_else(|| t("draft-no-project"));
        let project_button = Button::new("draft-project-picker")
            .ghost()
            .h(px(tokens::COMPOSER_FOOTER_HEIGHT))
            .pl(px(tokens::SPACE_2))
            .pr(px(tokens::SPACE_1_5))
            .rounded(px(tokens::CONTROL_RADIUS))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(tokens::SPACE_1_5))
                    .text_ui_small()
                    .text_color(if self.draft_project.is_some() { theme.foreground } else { theme.kit().text_muted })
                    .child(
                        if self.draft_project.is_some() {
                            Icon::new(IconName::Folder)
                        } else {
                            Icon::new(gpui_kit::assets::IconName::House)
                        }
                        .size(px(tokens::ICON_SIZE_SMALL))
                        .text_color(theme.kit().text_muted),
                    )
                    .child(div().max_w(px(180.)).truncate().child(project_label))
                    .child(
                        Icon::new(IconName::ChevronDown).size(px(tokens::ICON_SIZE_SMALL)).text_color(kit.text_faint),
                    ),
            )
            .dropdown_menu_with_anchor(Anchor::TopLeft, move |mut menu, _, _| {
                let none_view = view.clone();
                let space_label = t("draft-no-project");
                let space_tip = space_dir.clone();
                let space_render_label = space_label.clone();
                menu = menu.check_side(gpui_kit::component::Side::Right).item(
                    PopupMenuItem::element(move |_, _| {
                        let tip = space_tip.clone();
                        div()
                            .id("draft-project-kith-space")
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .tooltip(move |window, cx| crate::tooltip::caption_tooltip(tip.clone(), window, cx))
                            .child(space_render_label.clone())
                    })
                    .accessibility_label(space_label)
                    .icon(Icon::new(gpui_kit::assets::IconName::House).size(px(tokens::ICON_SIZE_SMALL)))
                    .checked(selected_id.is_none())
                    .on_click(move |_, _, cx| {
                        let _ = none_view.update(cx, |this, cx| this.set_draft_project(None, cx));
                    }),
                );
                for (ix, project) in projects.iter().enumerate() {
                    let item_view = view.clone();
                    let item_project = project.clone();
                    let checked = selected_id.as_ref() == Some(&project.id);
                    let item_label: SharedString = project.name.clone().into();
                    let item_tip: SharedString = project.root_path.clone().into();
                    let item_render_label = item_label.clone();
                    menu = menu.item(
                        PopupMenuItem::element(move |_, _| {
                            let tip = item_tip.clone();
                            div()
                                .id(("draft-project-item", ix))
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .tooltip(move |window, cx| crate::tooltip::caption_tooltip(tip.clone(), window, cx))
                                .child(item_render_label.clone())
                        })
                        .accessibility_label(item_label)
                        .icon(Icon::new(IconName::Folder).size(px(tokens::ICON_SIZE_SMALL)))
                        .checked(checked)
                        .on_click(move |_, _, cx| {
                            let _ =
                                item_view.update(cx, |this, cx| this.set_draft_project(Some(item_project.clone()), cx));
                        }),
                    );
                }
                let add_view = view.clone();
                menu.separator().item(
                    PopupMenuItem::new(t("sidebar-add-project"))
                        .icon(Icon::new(IconName::Plus).size(px(tokens::ICON_SIZE_SMALL)))
                        .on_click(move |_, window, cx| {
                            let _ = add_view.update(cx, |this, cx| {
                                this.select_added_project_for_draft = true;
                                this.add_project(window, cx);
                            });
                        }),
                )
            });
        let branch = self.draft_project.as_ref().and(self.draft_git_branch.as_deref());
        h_flex()
            .id("draft-context-bar")
            .test_support()
            .w_full()
            .min_w_0()
            .items_center()
            .gap(px(tokens::SPACE_2))
            .px(px(tokens::SPACE_3 + tokens::SPACE_0_5))
            .pt(px(tokens::SPACE_1))
            .child(project_button)
            .when_some(branch, |row, branch| {
                row.child(
                    h_flex()
                        .id("draft-git-branch")
                        .test_support()
                        .h(px(tokens::COMPOSER_FOOTER_HEIGHT))
                        .px(px(tokens::SPACE_2))
                        .items_center()
                        .gap(px(tokens::SPACE_1))
                        .text_ui_small()
                        .text_color(theme.kit().text_muted)
                        .child(
                            Icon::new(gpui_kit::assets::IconName::GitBranch)
                                .size(px(tokens::ICON_SIZE_SMALL))
                                .text_color(kit.text_faint),
                        )
                        .child(div().max_w(px(160.)).truncate().child(branch.to_owned())),
                )
            })
            .into_any_element()
    }

    fn render_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let side = tokens::CONVERSATION_PAD_X;
        let model = self.active_model_spec().unwrap_or_default();
        let focused = self.composer.focus_handle(cx).is_focused(window);
        let paste_view = cx.weak_entity();
        let view = cx.entity().downgrade();
        let editor = div().w_full().min_w_0().px(px(tokens::SPACE_1)).child(
            Textarea::new(&self.composer)
                .bordered(false)
                .appearance(false)
                .max_h(px(tokens::COMPOSER_MAX_HEIGHT))
                .on_paste(move |item, window, cx| {
                    paste_view.update(cx, |this, cx| this.paste_images(item, window, cx)).unwrap_or(false)
                }),
        );
        let toolbar = h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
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
                    .caption_tooltip(t("chat-attach"))
                    .dropdown_menu_with_anchor(Anchor::TopLeft, move |menu, _, _| {
                        let view_image = view.clone();
                        let view_file = view.clone();
                        menu.item(
                            PopupMenuItem::new(t("chat-attach-image"))
                                .icon(Icon::new(gpui_kit::assets::IconName::Image).size(px(tokens::ICON_SIZE_SMALL)))
                                .on_click(move |_, window, cx| {
                                    let _ = view_image.update(cx, |this, cx| this.pick_images(window, cx));
                                }),
                        )
                        .item(
                            PopupMenuItem::new(t("chat-attach-file"))
                                .icon(Icon::new(gpui_kit::assets::IconName::FileText).size(px(tokens::ICON_SIZE_SMALL)))
                                .on_click(move |_, window, cx| {
                                    let _ = view_file.update(cx, |this, cx| this.pick_file_refs(window, cx));
                                }),
                        )
                    }),
            )
            .children(self.permission_trigger(window, cx))
            .child(div().flex_1().min_w(px(tokens::SPACE_1)))
            .children(self.model_trigger(&model, window, cx))
            .children(self.context_usage_trigger(window, cx))
            .child(
                div()
                    .when(self.current.is_some(), |el| el.ml(px(tokens::SPACE_2)))
                    .child(self.send_or_stop(window, cx)),
            );
        let dark = theme.is_dark();
        let composer_border = if focused {
            theme.ring
        } else if dark {
            theme.border
        } else {
            kit.border_muted
        };
        let top_tray = self.render_composer_tray(window, cx);
        let bottom_bar = self.current.is_none().then(|| self.render_draft_context_bar(cx));
        let nested = top_tray.is_some() || bottom_bar.is_some();
        let blur_view = cx.weak_entity();
        let input = crate::focus::attach_outside_blur_with(
            v_flex().id("composer-input-frame"),
            &self.composer,
            move |window, cx| {
                let _ = blur_view.update(cx, |this, cx| {
                    this.focus_active_prompt(window, cx);
                    cx.notify();
                });
            },
        )
        .test_support()
        .w_full()
        .gap(px(tokens::SPACE_1))
        .children(self.render_attachment_strip(&theme, &kit, cx))
        .child(editor)
        .child(toolbar)
        .px(px(tokens::SPACE_3 + tokens::SPACE_0_5))
        .pt(px(tokens::SPACE_3))
        .pb(px(tokens::SPACE_2))
        .rounded(px(tokens::COMPOSER_RADIUS))
        .border_1()
        .border_color(composer_border)
        .bg(if nested && dark { theme.background } else { kit.composer_fill });
        let content: AnyElement = if nested {
            v_flex()
                .id("composer-shell")
                .test_support()
                .w_full()
                .p(px(tokens::COMPOSER_SHELL_INSET))
                .rounded(px(tokens::COMPOSER_SHELL_RADIUS))
                .border_1()
                .border_color(kit.border_muted)
                .bg(kit.layer_02)
                .children(top_tray)
                .child(input)
                .children(bottom_bar)
                .into_any_element()
        } else {
            input.into_any_element()
        };
        let mut frame = div()
            .id("composer")
            .test_support()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .px(px(side))
            .pt(px(tokens::SPACE_2))
            .pb(px(tokens::COMPOSER_DOCK_SIDE))
            .child(content);
        if !self.conversation_full() {
            frame = frame.max_w(px(tokens::CONVERSATION_CONTENT_WIDTH + 2. * side)).mx_auto();
        }
        frame
    }

    pub(super) fn render_attachment_strip(
        &mut self,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.attachments.is_empty() && self.file_refs.is_empty() {
            return None;
        }
        let mut row = h_flex().w_full().min_w_0().flex_wrap().items_center().gap(px(tokens::SPACE_2));
        {
            let attachments = &self.attachments;
            let cache = &mut self.image_cache;
            for (index, image) in attachments.iter().enumerate() {
                let source = super::attachments::cached_source(cache, image);
                row = row.child(
                    div()
                        .relative()
                        .flex_none()
                        .child(image_preview(
                            source,
                            tokens::ATTACHMENT_THUMB_SIZE,
                            Some(tokens::ATTACHMENT_THUMB_SIZE),
                            theme,
                            kit,
                        ))
                        .child(
                            Button::new(("remove-attachment", index))
                                .ghost()
                                .h(px(18.))
                                .w(px(18.))
                                .rounded(px(tokens::RADIUS_PILL))
                                .icon(IconName::Close)
                                .caption_tooltip(t("chat-image-remove"))
                                .on_click(cx.listener(move |this, _, _, cx| this.remove_attachment(index, cx)))
                                .absolute()
                                .top(px(2.))
                                .right(px(2.)),
                        ),
                );
            }
        }
        for (index, item) in self.file_refs.iter().enumerate() {
            let tip: SharedString = item.path.clone().into();
            row = row.child(
                h_flex()
                    .id(("file-ref", index))
                    .test_support()
                    .items_center()
                    .gap(px(tokens::SPACE_1))
                    .pl(px(tokens::SPACE_2))
                    .pr(px(tokens::SPACE_1))
                    .py(px(tokens::SPACE_1))
                    .rounded(px(tokens::CONTROL_RADIUS))
                    .border_1()
                    .border_color(kit.border_muted)
                    .bg(kit.layer_01)
                    .hover(|style| style.bg(kit.overlay_hover))
                    .tooltip(move |window, cx| crate::tooltip::caption_tooltip(tip.clone(), window, cx))
                    .child(
                        Icon::new(gpui_kit::assets::IconName::FileText)
                            .size(px(tokens::ICON_SIZE_SMALL))
                            .text_color(kit.text_muted),
                    )
                    .child(
                        div()
                            .max_w(px(160.))
                            .truncate()
                            .text_ui_small()
                            .text_color(theme.foreground)
                            .child(item.name.clone()),
                    )
                    .child(
                        Button::new(("remove-file-ref", index))
                            .ghost()
                            .h(px(18.))
                            .w(px(18.))
                            .rounded(px(tokens::SPACE_1_5))
                            .icon(IconName::Close)
                            .caption_tooltip(t("chat-file-remove"))
                            .on_click(cx.listener(move |this, _, _, cx| this.remove_file_ref(index, cx))),
                    ),
            );
        }
        let strip = v_flex().w_full().min_w_0().gap(px(tokens::SPACE_1_5)).child(row);
        Some(strip.into_any_element())
    }

    fn user_message(
        &mut self,
        index: usize,
        text: &str,
        image_blocks: &[usize],
        hover_only: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let mut content = v_flex().w_full().min_w_0().gap(px(tokens::SPACE_2));
        {
            let message = &self.transcript.messages[index];
            let cache = &mut self.image_cache;
            for block_index in image_blocks {
                if let Some(ContentBlock::Image { media_type, data, .. }) = message.content.get(*block_index) {
                    let source = super::attachments::cached_source_parts(cache, media_type, data);
                    content = content.child(image_preview(source, tokens::USER_IMAGE_MAX_WIDTH, None, &theme, &kit));
                }
            }
        }
        if !text.is_empty() {
            // Long words, URLs and code wrap inside the bubble instead of widening it past the
            // conversation width (K-262).
            content = content.child(div().w_full().min_w_0().whitespace_normal().child(text.to_string()));
        }
        let bubble = div()
            .id(("user-bubble", index))
            .test_support()
            .min_w_0()
            .max_w(px(tokens::USER_BUBBLE_MAX_WIDTH))
            .px(px(tokens::USER_BUBBLE_PAD_X))
            .py(px(tokens::USER_BUBBLE_PAD_Y))
            .rounded(px(tokens::CARD_RADIUS))
            .overflow_hidden()
            .text_bubble()
            .text_color(theme.foreground)
            .bg(kit.layer_02)
            .child(content);
        let group: SharedString = format!("message-hover-{index}").into();
        let mut row = v_flex()
            .min_w_0()
            .max_w(px(tokens::USER_BUBBLE_MAX_WIDTH))
            .group(group.clone())
            .gap(px(tokens::SPACE_2))
            .child(bubble);
        if let Some(edit) = self.editing_message.as_ref().filter(|edit| edit.index == index) {
            let input = edit.input.clone();
            let draft_text = input.read(cx).value().to_string();
            let can_submit = self.edit_message_can_submit(index, &draft_text);
            let has_checkpoint = edit.checkpoint_id.is_some();
            let running = self.run_status.is_running();
            let mut edit_content = v_flex().w_full().min_w_0().gap(px(tokens::SPACE_2));
            {
                let message = &self.transcript.messages[index];
                let cache = &mut self.image_cache;
                for block_index in image_blocks {
                    if let Some(ContentBlock::Image { media_type, data, .. }) = message.content.get(*block_index) {
                        let source = super::attachments::cached_source_parts(cache, media_type, data);
                        edit_content =
                            edit_content.child(image_preview(source, tokens::USER_IMAGE_MAX_WIDTH, None, &theme, &kit));
                    }
                }
            }
            let editor = v_flex()
                .id(("user-edit-box", index))
                .test_support()
                .w_full()
                .max_w(px(tokens::USER_BUBBLE_MAX_WIDTH))
                .p(px(tokens::SPACE_3))
                .gap(px(tokens::SPACE_2))
                .rounded(px(tokens::CARD_RADIUS))
                .border_1()
                .border_color(theme.ring)
                .bg(kit.composer_fill)
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        this.cancel_edit_message(cx);
                        cx.stop_propagation();
                    }
                }))
                .child(edit_content.child(crate::focus::blur_on_outside_press(
                    &input,
                    Textarea::new(&input).bordered(false).appearance(false),
                )))
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(tokens::SPACE_2))
                        .child(div().flex_none().when(has_checkpoint, |slot| {
                            slot.child(
                                Button::new("edit-message-rewind-send")
                                    .ghost()
                                    .small()
                                    .rounded(px(tokens::CONTROL_RADIUS))
                                    .icon(
                                        Icon::new(gpui_kit::assets::IconName::RotateCcw)
                                            .size(px(tokens::ICON_SIZE_SMALL))
                                            .text_color(kit.text_muted),
                                    )
                                    .label(t("chat-edit-rewind-send"))
                                    .disabled(!can_submit || running)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.submit_edit_message_with_rewind(window, cx);
                                    })),
                            )
                        }))
                        .child(
                            h_flex()
                                .flex_none()
                                .items_center()
                                .gap(px(tokens::SPACE_1_5))
                                .child(
                                    Button::new("edit-message-cancel")
                                        .ghost()
                                        .small()
                                        .rounded(px(tokens::CONTROL_RADIUS))
                                        .label(t("session-checkpoint-cancel"))
                                        .on_click(cx.listener(|this, _, _, cx| this.cancel_edit_message(cx))),
                                )
                                .child(
                                    Button::new("edit-message-submit")
                                        .primary()
                                        .small()
                                        .rounded(px(tokens::CONTROL_RADIUS))
                                        .label(t("chat-edit-send"))
                                        .disabled(!can_submit)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.submit_edit_message(window, cx);
                                        })),
                                ),
                        ),
                );
            return h_flex().w_full().min_w_0().justify_end().child(editor).into_any_element();
        }
        let user_entry = self.conversation_layout.user_entries.get(&index).cloned();
        let checkpoint_id =
            user_entry.as_ref().and_then(|entry| self.checkpoint_for_entry(entry)).map(|cp| cp.id.clone());
        let ts = self.transcript.message_timestamp(index);
        let has_actions = !text.is_empty() || user_entry.is_some();
        if has_actions || ts.is_some() {
            let hover_toolbar = hover_only && ts.is_none();
            let hover_actions = hover_only && ts.is_some();
            row = row.child(
                h_flex()
                    .id(("message-toolbar", index))
                    .test_support()
                    .w_full()
                    .items_center()
                    .justify_end()
                    .gap(px(tokens::SPACE_2))
                    .when(hover_toolbar, |row| row.opacity(0.).group_hover(group.clone(), |style| style.opacity(1.)))
                    .when(has_actions, |row| {
                        row.child(
                            div()
                                .when(hover_actions, |el| el.opacity(0.).group_hover(group, |style| style.opacity(1.)))
                                .child(self.user_message_actions(
                                    index,
                                    text.to_owned(),
                                    user_entry,
                                    checkpoint_id,
                                    cx,
                                )),
                        )
                    })
                    .when_some(ts, |row, ts| row.child(Self::render_message_time(("message-time", index), ts, &theme))),
            );
        }
        h_flex().w_full().min_w_0().justify_end().child(row).into_any_element()
    }

    fn user_message_actions(
        &mut self,
        index: usize,
        text: String,
        entry_id: Option<kith_protocol::ids::EntryId>,
        checkpoint_id: Option<kith_protocol::ids::CheckpointId>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let muted = cx.theme().kit().text_muted;
        let running = self.run_status.is_running();
        let has_text = !text.is_empty();
        let edit_text = text.clone();
        let fork_text = text.clone();
        let quote = text.clone();
        let edit_entry = entry_id.clone();
        let fork_entry = entry_id;
        h_flex()
            .id(("message-actions", index))
            .test_support()
            .gap_1()
            .when(has_text, |row| {
                row.child(MutedCopyButton {
                    id: SharedString::from(format!("copy-message-{index}")).into(),
                    value: text.into(),
                    tooltip: t("chat-copy-message"),
                })
                .child(
                    Button::new(SharedString::from(format!("quote-message-{index}")))
                        .ghost()
                        .small()
                        .icon(Icon::new(gpui_kit::assets::IconName::TextQuote).text_color(muted))
                        .caption_tooltip(t("chat-quote-message"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let draft = this.composer.read(cx).value().to_string();
                            let text = super::transcript::quote_message(&draft, &quote);
                            this.prefill_composer(text, window, cx);
                        })),
                )
            })
            .when_some(edit_entry, |row, entry| {
                row.child(
                    Button::new(SharedString::from(format!("edit-message-{index}")))
                        .ghost()
                        .small()
                        .disabled(running)
                        .icon(Icon::new(gpui_kit::assets::IconName::Pencil).text_color(muted))
                        .caption_tooltip(t("chat-edit-message"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.begin_edit_message(index, entry.clone(), edit_text.clone(), window, cx);
                        })),
                )
            })
            .when_some(fork_entry, |row, entry| {
                row.child(
                    Button::new(SharedString::from(format!("fork-message-{index}")))
                        .ghost()
                        .small()
                        .icon(Icon::new(gpui_kit::assets::IconName::GitFork).text_color(muted))
                        .caption_tooltip(t("chat-fork-from-here"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.fork_from_entry(entry.clone(), true, Some(fork_text.clone()), window, cx);
                        })),
                )
            })
            .when_some(checkpoint_id, |row, cp_id| {
                row.child(
                    Button::new(SharedString::from(format!("rewind-message-{index}")))
                        .ghost()
                        .small()
                        .disabled(running)
                        .icon(Icon::new(gpui_kit::assets::IconName::RotateCcw).text_color(muted))
                        .caption_tooltip(t("session-checkpoint-rewind"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_checkpoint_rewind_dialog(cp_id.clone(), None, window, cx);
                        })),
                )
            })
    }

    fn message_actions(&mut self, index: usize, text: String, cx: &mut Context<Self>) -> impl IntoElement {
        let quote = text.clone();
        let muted = cx.theme().kit().text_muted;
        let assistant_entry = self.conversation_layout.assistant_entries.get(&index).cloned();
        h_flex()
            .id(("message-actions", index))
            .test_support()
            .gap_1()
            .child(MutedCopyButton {
                id: SharedString::from(format!("copy-message-{index}")).into(),
                value: text.into(),
                tooltip: t("chat-copy-message"),
            })
            .child(
                Button::new(SharedString::from(format!("quote-message-{index}")))
                    .ghost()
                    .small()
                    .icon(Icon::new(gpui_kit::assets::IconName::TextQuote).text_color(muted))
                    .caption_tooltip(t("chat-quote-message"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let draft = this.composer.read(cx).value().to_string();
                        let text = super::transcript::quote_message(&draft, &quote);
                        this.prefill_composer(text, window, cx);
                    })),
            )
            .when_some(assistant_entry, |row, entry| {
                row.child(
                    Button::new(SharedString::from(format!("fork-message-{index}")))
                        .ghost()
                        .small()
                        .icon(Icon::new(gpui_kit::assets::IconName::GitFork).text_color(muted))
                        .caption_tooltip(t("chat-fork-from-here"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.fork_from_entry(entry.clone(), false, None, window, cx);
                        })),
                )
            })
    }
}

/// Ghost copy button whose icon uses `text_muted` to match message metadata rows.
#[derive(IntoElement)]
struct MutedCopyButton {
    id: ElementId,
    value: SharedString,
    tooltip: SharedString,
}

impl RenderOnce for MutedCopyButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| false);
        let copied = *state.read(cx);
        let muted = cx.theme().kit().text_muted;
        let icon = if copied { gpui_kit::component::IconName::Check } else { gpui_kit::component::IconName::Copy };
        let value = self.value;
        Button::new(self.id).ghost().small().icon(Icon::new(icon).text_color(muted)).caption_tooltip(self.tooltip).when(
            !copied,
            |button| {
                button.on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    cx.write_to_clipboard(ClipboardItem::new_string(value.to_string()));
                    state.update(cx, |copied, cx| {
                        *copied = true;
                        cx.notify();
                    });
                    let state = state.clone();
                    cx.spawn(async move |cx| {
                        cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
                        state.update(cx, |copied, cx| {
                            *copied = false;
                            cx.notify();
                        });
                    })
                    .detach();
                })
            },
        )
    }
}

fn row_height(hover_only: bool) -> f32 {
    if hover_only { tokens::TOOL_ROW_HEIGHT } else { tokens::MOBILE_SMALL_BUTTON }
}

fn review_icon_button(id: impl Into<ElementId>, hover_only: bool) -> Button {
    let button = Button::new(id)
        .ghost()
        .icon(gpui_kit::assets::IconName::FileDiff)
        .accessibility_label(t("turn-files-review"))
        .caption_tooltip(t("turn-files-review"));
    if hover_only {
        button.small()
    } else {
        button.h(px(tokens::MOBILE_SMALL_BUTTON)).w(px(tokens::MOBILE_SMALL_BUTTON)).p_0()
    }
}

/// Dynamic height cap for an expanded work block: leaves top clearance so the collapsible header
/// stays easy to click, and bottom clearance so the block stops above the floating status island.
fn work_block_max_height(viewport_height: f32, hover_only: bool) -> f32 {
    let fallback = if hover_only { tokens::CONCISE_WORK_MAX_HEIGHT } else { tokens::MOBILE_CONCISE_WORK_MAX_HEIGHT };
    if viewport_height <= 0. {
        return fallback;
    }
    let top_clearance =
        if hover_only { tokens::WORK_BLOCK_TOP_CLEARANCE } else { tokens::MOBILE_WORK_BLOCK_TOP_CLEARANCE };
    let header_and_gap = row_height(hover_only) + tokens::SPACE_1;
    let min_h = if hover_only { tokens::WORK_BLOCK_MIN_HEIGHT } else { tokens::MOBILE_WORK_BLOCK_MIN_HEIGHT };
    (viewport_height - top_clearance - header_and_gap - tokens::CONVERSATION_BOTTOM_PAD).max(min_h)
}

/// Returns `(top_fade, bottom_fade)` for a scrollable concise-mode work group.
fn concise_work_fades(offset_y: f32, max_y: f32) -> (bool, bool) {
    if max_y <= 1. {
        return (false, false);
    }
    let scrolled = -offset_y;
    (scrolled > 1., scrolled < max_y - 1.)
}

fn conversation_bottom_padding(current: &RowBody, next: Option<&RowBody>) -> f32 {
    let Some(next) = next else { return tokens::CONVERSATION_BOTTOM_PAD };
    let ((RowBody::User(_), reply) | (reply, RowBody::User(_))) = (current, next) else {
        return tokens::CONVERSATION_ROW_GAP;
    };
    match reply {
        RowBody::Reply { .. }
        | RowBody::Work(_)
        | RowBody::Files(_)
        | RowBody::Prompt(_)
        | RowBody::Turn(_)
        | RowBody::Draft
        | RowBody::Activity => tokens::CONVERSATION_SPEAKER_GAP,
        _ => tokens::CONVERSATION_ROW_GAP,
    }
}

fn conversation_fades(scroll: &ListState) -> (bool, bool) {
    let top = scroll.logical_scroll_top();
    let top_fade = top.item_ix > 0 || top.offset_in_item > px(1.);
    let bottom_fade = !scroll.is_following_tail() && scroll.max_offset_for_scrollbar().y > px(1.);
    (top_fade, bottom_fade)
}

/// Shared inline diff box used by both edit/write file cards and turn summary cards.
fn render_inline_diff_box(
    id: ElementId,
    diff: &super::app::CachedToolDiff,
    diff_changes: kith_protocol::config::DiffChangeStyle,
) -> AnyElement {
    let height = (diff.line_count as f32 * tokens::INLINE_DIFF_LINE_HEIGHT)
        .clamp(tokens::INLINE_DIFF_MIN_HEIGHT, tokens::INLINE_DIFF_MAX_HEIGHT);
    div()
        .px(px(tokens::SPACE_1_5))
        .pb(px(tokens::SPACE_1_5))
        .child(
            div().id(id).test_support().w_full().h(px(height)).overflow_hidden().child(
                super::main_tabs::styled_diff(&diff.state, diff_changes)
                    .header_visible(false)
                    .line_number(diff.line_numbers)
                    .border_0()
                    .soft_wrap(false)
                    .size_full(),
            ),
        )
        .into_any_element()
}

fn image_preview(
    source: Option<Arc<gpui_kit::Image>>,
    width: f32,
    height: Option<f32>,
    theme: &Theme,
    kit: &KithTokens,
) -> AnyElement {
    match source {
        Some(source) => {
            let mut image = img(source).w(px(width));
            if let Some(height) = height {
                image = image.h(px(height)).object_fit(ObjectFit::Cover);
            }
            image.rounded(px(tokens::CONTROL_RADIUS)).into_any_element()
        }
        None => div()
            .w(px(width))
            .when_some(height, |placeholder, height| placeholder.h(px(height)))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(tokens::CONTROL_RADIUS))
            .bg(kit.layer_02)
            .text_caption()
            .text_color(theme.kit().text_muted)
            .child(t("chat-image-broken"))
            .into_any_element(),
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

struct EffortSliderSlot {
    slider: Entity<SliderState>,
    _subscription: Subscription,
}

fn apply_thinking_choice(
    view: &WeakEntity<AppView>,
    spec: &str,
    mode: ThinkingMode,
    save: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let Some((provider, model)) = spec.split_once('/') else { return };
    let provider = provider.to_string();
    let model = model.to_string();
    let _ = view.update(cx, |view, cx| {
        let entry = view.config.model.thinking.entry(provider).or_default();
        let changed = entry.get(&model).copied() != Some(mode);
        if changed {
            entry.insert(model, mode);
        }
        if save {
            view.save_config(false, window, cx);
        }
        if changed || save {
            cx.notify();
        }
    });
}

pub(super) fn composer_effort_panel(
    view: gpui_kit::Entity<AppView>,
    spec: &str,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let effort = view.read(cx).effort_choices(spec)?;
    Some(effort_slider_panel(view.downgrade(), spec, effort, window, cx))
}

fn effort_slider_panel(
    view: WeakEntity<AppView>,
    spec: &str,
    effort: EffortChoices,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let max_index = effort.choices.len().saturating_sub(1);
    let selected_ix = effort.choices.iter().position(|(mode, _)| *mode == effort.selected).unwrap_or(0);
    let slot_key: ElementId = SharedString::from(format!("effort-slider:{spec}:{}", effort.choices.len())).into();
    let choices_for_sub = effort.choices.clone();
    let spec_for_sub = spec.to_string();
    let view_for_sub = view.clone();
    let slot = window.use_keyed_state(slot_key, cx, |window, cx| {
        let slider =
            cx.new(|_| SliderState::new().min(0.).max(max_index as f32).step(1.).default_value(selected_ix as f32));
        let _subscription = window.subscribe(&slider, cx, move |_, event: &SliderEvent, window, cx| {
            let (val, save) = match event {
                SliderEvent::Change(value) => (value.end(), false),
                SliderEvent::Release(value) => (value.end(), true),
            };
            let ix = (val.round().max(0.) as usize).min(choices_for_sub.len().saturating_sub(1));
            if let Some((mode, _)) = choices_for_sub.get(ix) {
                apply_thinking_choice(&view_for_sub, &spec_for_sub, *mode, save, window, cx);
            }
        });
        EffortSliderSlot { slider, _subscription }
    });
    let slider = slot.read(cx).slider.clone();
    if (slider.read(cx).value().end().round().max(0.) as usize) != selected_ix {
        slider.update(cx, |state, cx| state.set_value(selected_ix as f32, window, cx));
    }

    let theme = cx.theme().clone();
    let kit = theme.kit();
    let mut stops = h_flex().w_full().items_center().justify_between();
    for (ix, (mode, stop_label)) in effort.choices.iter().enumerate() {
        let active = ix == selected_ix;
        let reached = ix <= selected_ix;
        let mode = *mode;
        let view = view.clone();
        let spec = spec.to_string();
        let slider = slider.clone();
        stops = stops.child(
            v_flex()
                .id(("effort-stop", ix))
                .test_support()
                .items_center()
                .gap(px(tokens::SPACE_1))
                .cursor_pointer()
                .on_click(move |_, window, cx| {
                    slider.update(cx, |state, cx| state.set_value(ix as f32, window, cx));
                    apply_thinking_choice(&view, &spec, mode, true, window, cx);
                })
                .child(div().size(px(if active { 6. } else { 4. })).rounded_full().bg(if reached {
                    theme.primary
                } else {
                    theme.border
                }))
                .child(
                    div()
                        .text_caption()
                        .text_color(if active { theme.foreground } else { kit.text_faint })
                        .when(active, |el| el.font_weight(FontWeight::MEDIUM))
                        .child(stop_label.clone()),
                ),
        );
    }

    v_flex()
        .id("effort-slider-panel")
        .test_support()
        .w_full()
        .gap(px(tokens::SPACE_2 + tokens::SPACE_0_5))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_caption()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.kit().text_muted)
                        .child(t("model-thinking-effort")),
                )
                .child(
                    div()
                        .text_ui_small()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.foreground)
                        .child(effort.label),
                ),
        )
        .child(div().w_full().px(px(tokens::SPACE_1)).child(Slider::new(&slider)))
        .child(stops)
        .into_any_element()
}

pub(super) fn reply_style(kit: &KithTokens) -> TextViewStyle {
    let scale = kit.ui_scale;
    TextViewStyle::default()
        .code_block(
            StyleRefinement::default()
                .rounded(px(tokens::CARD_RADIUS))
                .pt(px(44.))
                .text_size(kit.code_size)
                .line_height(kit.code_size * 1.55),
        )
        .heading_font_size(move |level, _| match level {
            1 => px(tokens::HEADING_1_SIZE * scale),
            2 => px(tokens::HEADING_2_SIZE * scale),
            3 => px(tokens::HEADING_3_SIZE * scale),
            _ => px(tokens::BODY_SIZE * scale),
        })
        .inline_code(HighlightStyle { background_color: Some(kit.inline_code_background), ..Default::default() })
}

pub(super) fn reply_with_code_actions(view: TextView) -> TextView {
    view.code_block_actions(|block, _, cx| {
        let copy = t("chat-copy-code");
        h_flex()
            .gap_1()
            .text_ui_small()
            .text_color(cx.theme().kit().text_muted)
            .when_some(block.lang().filter(|lang| !lang.is_empty()), |this, lang| this.child(lang))
            .child(crate::tooltip::clipboard_caption_tooltip(
                Clipboard::new("copy-code").small().value(block.code()),
                "copy-code-tip",
                copy,
            ))
    })
}

pub(super) const PERMISSION_MODES: [PermissionMode; 3] =
    [PermissionMode::Ask, PermissionMode::Auto, PermissionMode::Beast];

pub(super) fn mode_icon(mode: PermissionMode) -> Icon {
    use gpui_kit::assets::IconName;
    Icon::new(match mode {
        PermissionMode::Ask => IconName::ShieldQuestionMark,
        PermissionMode::Auto => IconName::ShieldCheck,
        PermissionMode::Beast => IconName::Zap,
    })
    .size(px(tokens::ICON_SIZE_SMALL))
}

pub(super) fn mode_key(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Ask => "mode-ask",
        PermissionMode::Auto => "mode-auto",
        PermissionMode::Beast => "mode-beast",
    }
}

pub(super) fn mode_desc_key(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Ask => "mode-ask-desc",
        PermissionMode::Auto => "mode-auto-desc",
        PermissionMode::Beast => "mode-beast-desc",
    }
}

/// Callback invoked when a permission mode item is selected from the dropdown menu.
pub(super) type PermissionModeSelectHandler = Rc<dyn Fn(PermissionMode, &ClickEvent, &mut Window, &mut App)>;

/// Standard permission-mode dropdown shared by the composer and settings.
pub(super) fn permission_mode_menu(
    mut menu: PopupMenu,
    current: PermissionMode,
    on_select: PermissionModeSelectHandler,
) -> PopupMenu {
    menu = menu.min_w(px(tokens::PERMISSION_MENU_WIDTH)).check_side(gpui_kit::component::Side::Right);
    for mode in PERMISSION_MODES {
        let on_select = Rc::clone(&on_select);
        menu =
            menu.item(PopupMenuItem::new(t(mode_key(mode))).icon(mode_icon(mode)).checked(mode == current).on_click(
                move |event, window, cx| {
                    on_select(mode, event, window, cx);
                },
            ));
    }
    menu
}

/// Text color for a tool row: only a real error is red; a stop, cancel or denial is muted.
fn tool_outcome_color(line: &super::transcript::ToolLine, theme: &Theme, fallback: Hsla) -> Hsla {
    if line.error() { theme.danger } else { fallback }
}

fn tool_row_status(line: &super::transcript::ToolLine) -> Option<String> {
    line.output.as_ref()?;
    if let Some(key) = tool_outcome_key(line.status) {
        return Some(t(key).to_string());
    }
    if line.name == "shell" {
        let code = super::transcript::shell_exit_code(line.output.as_deref().unwrap_or(""));
        if let Some(code) = code
            && code != 0
        {
            return Some(t_args("tool-exit", &[("code", code.into())]).to_string());
        }
        return None;
    }
    match line.name.as_str() {
        "shell" => None,
        "grep" => Some(
            t_args(
                "tool-match-count",
                &[("count", (super::transcript::grep_match_count(line.output.as_deref().unwrap_or("")) as u32).into())],
            )
            .to_string(),
        ),
        "glob" => Some(
            t_args(
                "tool-item-count",
                &[("count", (super::transcript::glob_item_count(line.output.as_deref().unwrap_or("")) as u32).into())],
            )
            .to_string(),
        ),
        "todo" => line
            .input
            .get("items")
            .and_then(serde_json::Value::as_array)
            .map(|items| t_args("tool-item-count", &[("count", (items.len() as u32).into())]).to_string()),
        "task" => Some(t("stream-done").to_string()),
        _ => None,
    }
}

fn tool_shimmer(id: impl Into<ElementId>, text: impl Into<SharedString>, color: Hsla, highlight: Hsla) -> AnyElement {
    ShimmerText::new(text).id(id).spread(0.55).highlight_color(highlight).text_ui().text_color(color).into_any_element()
}

fn live_tool_label(line: &super::transcript::ToolLine) -> String {
    let object = super::transcript::tool_object(&line.name, &line.input, &line.detail);
    let object = if object.is_empty() { line.name.clone() } else { object };
    t_args(super::transcript::tool_running_key(&line.name), &[("object", object.into())]).to_string()
}

fn work_summary(tools: &[super::transcript::ToolLine], indices: &[usize], failed: usize) -> String {
    let mut consult_files = std::collections::BTreeSet::new();
    let mut consult_calls = 0usize;
    let mut consult_only_reads = true;
    let mut runs = 0usize;
    let mut changed_files = std::collections::BTreeSet::new();
    let mut other_calls = 0usize;
    for &ix in indices {
        let Some(line) = tools.get(ix) else { continue };
        if super::transcript::is_consult_tool(&line.name) {
            consult_calls += 1;
            consult_only_reads &= line.name == "read";
            if let Some(path) =
                line.input.get("path").and_then(serde_json::Value::as_str).filter(|path| !path.is_empty())
            {
                consult_files.insert(path.to_owned());
            } else {
                consult_files.insert(super::transcript::tool_object(&line.name, &line.input, &line.detail));
            }
        } else if super::transcript::is_file_tool(&line.name) {
            let path = line.input.get("path").and_then(serde_json::Value::as_str).unwrap_or("").to_owned();
            if path.is_empty() {
                changed_files.insert(super::transcript::tool_object(&line.name, &line.input, &line.detail));
            } else {
                changed_files.insert(path);
            }
        } else if line.name == "shell" {
            runs += 1;
        } else {
            other_calls += 1;
        }
    }
    let mut parts = Vec::new();
    if consult_calls > 0 {
        let count = if consult_files.is_empty() { consult_calls } else { consult_files.len() };
        let key = if consult_only_reads { "tool-consult-count" } else { "tool-consult-items" };
        parts.push(t_args(key, &[("count", (count as u32).into())]).to_string());
    }
    if !changed_files.is_empty() {
        parts.push(t_args("tool-changed-count", &[("count", (changed_files.len() as u32).into())]).to_string());
    }
    if runs > 0 {
        parts.push(t_args("tool-run-count", &[("count", (runs as u32).into())]).to_string());
    }
    if other_calls > 0 {
        parts.push(t_args("tool-call-count", &[("count", (other_calls as u32).into())]).to_string());
    }
    if failed > 0 {
        parts.push(t_args("tool-failed-count", &[("count", (failed as u32).into())]).to_string());
    }
    let stopped = indices.iter().filter(|&&ix| tools.get(ix).is_some_and(|line| line.stopped())).count();
    if stopped > 0 {
        parts.push(t_args("tool-stopped-count", &[("count", (stopped as u32).into())]).to_string());
    }
    if parts.is_empty() { t("thinking-done-short").to_string() } else { parts.join(" · ") }
}

fn classifier_badge(tool_ix: usize, theme: &Theme) -> AnyElement {
    let kit = theme.kit();
    h_flex()
        .id(("tool-classifier", tool_ix))
        .test_support()
        .flex_none()
        .items_center()
        .gap(px(tokens::SPACE_1))
        .px(px(tokens::SPACE_1_5))
        .rounded(px(tokens::BADGE_RADIUS))
        .bg(kit.layer_01)
        .text_caption()
        .text_color(theme.danger)
        .child(
            Icon::new(gpui_kit::assets::IconName::ShieldCheck)
                .size(px(tokens::UI_CAPTION_SIZE))
                .text_color(theme.danger),
        )
        .child(t("prompt-denied-classifier"))
        .into_any_element()
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::AppView;
    use crate::live::UiUpdate;
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, Focusable as _, TestAppContext};
    use kith_client::{SessionSnapshot, SessionSummary};
    use kith_protocol::ids::{ProjectId, SessionId, ToolCallId};
    use kith_protocol::message::{ContentBlock, Message, Role};

    #[test]
    fn conversation_spacing_separates_speakers_without_splitting_a_reply() {
        use super::{RowBody, conversation_bottom_padding as padding, tokens};
        let user = RowBody::User(0);
        let reply = RowBody::Reply { message: 1, block: 0, last: true, result: None };
        for body in [reply, RowBody::Draft, RowBody::Work(Default::default()), RowBody::Turn(0)] {
            assert_eq!(padding(&user, Some(&body)), tokens::CONVERSATION_SPEAKER_GAP);
            assert_eq!(padding(&body, Some(&user)), tokens::CONVERSATION_SPEAKER_GAP);
            assert_eq!(padding(&body, Some(&RowBody::Activity)), tokens::CONVERSATION_ROW_GAP);
        }
        assert_eq!(padding(&user, Some(&RowBody::User(1))), tokens::CONVERSATION_ROW_GAP);
        assert_eq!(padding(&RowBody::DateDivider(0), Some(&user)), tokens::CONVERSATION_ROW_GAP);
        assert_eq!(padding(&user, None), tokens::CONVERSATION_BOTTOM_PAD);
    }

    #[gpui::test]
    fn reply_links_do_not_render_duplicate_artifact_chips(cx: &mut TestAppContext) {
        use kith_protocol::artifact::{Artifact, ArtifactKind, ArtifactSource};
        use kith_protocol::ids::ArtifactId;

        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (_update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                let sid = SessionId::new("s-links");
                view.current = Some(sid.clone());
                view.transcript.messages = vec![
                    Message::user_text("Show sources"),
                    Message::assistant(vec![
                        ContentBlock::Text { text: "See [first](https://example.com/first).".into() },
                        ContentBlock::Text { text: "See [second](https://example.com/second).".into() },
                    ]),
                ];
                view.session_artifacts = ["first", "second"]
                    .into_iter()
                    .map(|name| Artifact {
                        id: ArtifactId::new(name),
                        session_id: sid.clone(),
                        project_id: None,
                        kind: ArtifactKind::Link,
                        source: ArtifactSource::Message,
                        target: format!("https://example.com/{name}"),
                        title: name.into(),
                        absolute_path: None,
                        tool_call_id: None,
                        entry_id: None,
                        size_bytes: None,
                        created_at: 1,
                        updated_at: 1,
                    })
                    .collect();
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find(("assistant-reply-body", 1usize)).is_some());
            assert!(window.try_find("chat-artifact-first").is_none());
            assert!(window.try_find("chat-artifact-second").is_none());
            assert_eq!(app.read(cx).session_artifacts.len(), 2);
        });
    }

    #[gpui::test]
    fn turn_metadata_shares_row_with_actions_and_user_actions_clear_bubble(cx: &mut TestAppContext) {
        use kith_client::EntrySummary;
        use kith_protocol::files::TurnFileResult;
        use kith_protocol::ids::EntryId;

        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (_update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.current = Some(SessionId::new("s1"));
                view.transcript.messages = vec![
                    Message::user_text("question"),
                    Message::assistant(vec![ContentBlock::Text { text: "answer".into() }]),
                ];
                view.transcript.entries = vec![EntrySummary {
                    id: EntryId::new("prompt"),
                    kind: "user".into(),
                    preview: "question".into(),
                    text: "question".into(),
                    created_at: 0,
                }];
                view.turn_files = Some(Ok(vec![TurnFileResult {
                    turn: 1,
                    complete: true,
                    duration_ms: 2000,
                    model_ms: 1000,
                    output_tokens: Some(10),
                    prompt_entry: Some(EntryId::new("prompt")),
                    files: vec![],
                }]));
                cx.notify();
            });
            window.render_frame(cx);
            window.hover("composer", cx);
            window.render_frame(cx);
            assert!(!window.find(("message-toolbar", 0usize)).visible());
            assert!(window.find(("turn-result-meta", 1usize)).visible());
            window.hover(("user-bubble", 0usize), cx);
            window.render_frame(cx);
            assert!(window.find(("message-toolbar", 0usize)).visible());
            let bubble = window.find(("user-bubble", 0usize)).bounds();
            let user_actions = window.find(("message-actions", 0usize)).bounds();
            assert!(bubble.origin.y + bubble.size.height < user_actions.origin.y);
            window.hover(("assistant-reply", 1usize), cx);
            window.render_frame(cx);
            assert!(window.find(("turn-result-meta", 1usize)).visible());
            let reply = window.find(("assistant-reply-body", 1usize)).bounds();
            let metadata = window.find(("turn-result-meta", 1usize)).bounds();
            assert!(reply.origin.y + reply.size.height < metadata.origin.y);
            let actions = window.find(("message-actions", 1usize)).bounds();
            let stats = window.find(("turn-stats", 1usize)).bounds();
            assert_eq!(actions.center().y, stats.center().y);
            window.click("quote-message-1", cx);
            assert_eq!(app.read(cx).composer.read(cx).value().as_ref(), "> answer\n\n");
        });
    }

    #[gpui::test]
    fn pending_messages_use_row_ids_and_leave_the_composer_draft_alone(cx: &mut TestAppContext) {
        use crate::live::UiCmd;
        use kith_protocol::command::{BusyMode, QueueAction, QueuedKind, QueuedMessage};
        cx.update(gpui_kit::init);
        let (tx, mut commands) = unbounded();
        let (_updates, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let id = SessionId::new("queued");
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.current = Some(id.clone());
                view.run_status = crate::run_status::RunStatus::from_status("running");
                view.send_text("same".into(), window, cx);
                assert!(matches!(commands.try_recv(), Ok(UiCmd::Send(_, _, _, BusyMode::Steer))));
                view.ui_prefs.busy_mode = BusyMode::FollowUp;
                view.send_text("same".into(), window, cx);
                assert!(matches!(commands.try_recv(), Ok(UiCmd::Send(_, _, _, BusyMode::FollowUp))));
                view.ui_prefs.busy_mode = BusyMode::SendNow;
                view.send_text("urgent".into(), window, cx);
                assert!(matches!(commands.try_recv(), Ok(UiCmd::Send(_, _, _, BusyMode::SendNow))));
                view.composer.update(cx, |state, cx| state.set_value("draft", window, cx));
                view.apply_update(
                    0,
                    UiUpdate::Queue(
                        id.clone(),
                        vec![
                            QueuedMessage { id: 4, text: "same".into(), kind: QueuedKind::Steer, images: Vec::new() },
                            QueuedMessage {
                                id: 5,
                                text: "same".into(),
                                kind: QueuedKind::FollowUp,
                                images: Vec::new(),
                            },
                        ],
                    ),
                    window,
                    cx,
                );
                assert!(view.transcript.messages.is_empty());
            });
            window.render_frame(cx);
            window.click(("queue-edit", 5usize), cx);
            window.render_frame(cx);
            let (_, editor) = app.read(cx).queue_editor.clone().unwrap();
            assert!(editor.focus_handle(cx).is_focused(window));
            editor.update(cx, |input, cx| input.set_value("changed", window, cx));
            window.render_frame(cx);
            window.click("conversation-pane", cx);
            window.render_frame(cx);
            assert!(!editor.focus_handle(cx).is_focused(window));
            assert_eq!(editor.read(cx).value().as_ref(), "changed");
            window.click(("queue-save", 5usize), cx);
            assert!(
                matches!(commands.try_recv(), Ok(UiCmd::Queue(_, 5, QueueAction::Edit { text })) if text == "changed")
            );
            assert_eq!(app.read(cx).composer.read(cx).value().as_ref(), "draft");
            window.render_frame(cx);
            window.click(("queue-kind", 4usize), cx);
            assert!(matches!(
                commands.try_recv(),
                Ok(UiCmd::Queue(_, 4, QueueAction::SetKind { kind: QueuedKind::FollowUp }))
            ));
            app.update(cx, |view, cx| view.apply_update(0, UiUpdate::Queue(id, vec![]), window, cx));
            window.render_frame(cx);
            assert!(window.try_find(("queue-edit", 5usize)).is_none());
        });
    }

    #[gpui::test]
    fn every_tool_call_renders_as_a_row_in_the_conversation(cx: &mut TestAppContext) {
        use crate::ui_prefs::ConversationDetail;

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
        let call = ToolCallId::new("call-shell");
        let summary = SessionSummary {
            id: SessionId::new("s1"),
            project_id: Some(ProjectId::new("p1")),
            title: None,
            title_generating: false,
            archived_at: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        };
        let snapshot = SessionSnapshot {
            id: SessionId::new("s1"),
            project_id: Some(ProjectId::new("p1")),
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 2,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![
                Message::assistant(vec![ContentBlock::ToolUse {
                    id: call.clone(),
                    name: "shell".into(),
                    input: serde_json::json!({"command": "echo hi"}),
                }]),
                Message {
                    role: Role::User,
                    content: vec![ContentBlock::tool_result(call, "hi", kith_protocol::message::ToolResultStatus::Ok)],
                },
            ],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![summary]))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            assert!(app.read(cx).transcript.tools.iter().any(|line| line.output.is_some()));
            for detail in [ConversationDetail::Detailed, ConversationDetail::Concise] {
                app.update(cx, |view, cx| {
                    view.ui_prefs.conversation_detail = detail;
                    view.work_groups_open.clear();
                    cx.notify();
                });
                window.render_frame(cx);
                assert!(window.try_find(("tool-row", 0usize)).is_none());
                window.click("work:0:0", cx);
                window.render_frame(cx);
                assert!(window.try_find(("tool-row", 0usize)).is_some());
                window.click("work:0:0", cx);
                window.render_frame(cx);
                assert!(window.try_find(("tool-row", 0usize)).is_none());
            }
        });
    }

    #[gpui::test]
    fn consecutive_consult_tools_render_flat_without_a_consult_group(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let _app = app.expect("app view");
        let first = ToolCallId::new("call-read-1");
        let second = ToolCallId::new("call-read-2");
        let summary = SessionSummary {
            id: SessionId::new("s-consult"),
            project_id: Some(ProjectId::new("p1")),
            title: None,
            title_generating: false,
            archived_at: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        };
        let snapshot = SessionSnapshot {
            id: SessionId::new("s-consult"),
            project_id: Some(ProjectId::new("p1")),
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 4,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![
                Message::assistant(vec![
                    ContentBlock::ToolUse {
                        id: first.clone(),
                        name: "read".into(),
                        input: serde_json::json!({"path": "chat.rs"}),
                    },
                    ContentBlock::ToolUse {
                        id: second.clone(),
                        name: "grep".into(),
                        input: serde_json::json!({"pattern": "brief_input"}),
                    },
                ]),
                Message {
                    role: Role::User,
                    content: vec![
                        ContentBlock::tool_result(first, "fn main() {}", kith_protocol::message::ToolResultStatus::Ok),
                        ContentBlock::tool_result(
                            second,
                            "chat.rs:1:brief_input",
                            kith_protocol::message::ToolResultStatus::Ok,
                        ),
                    ],
                },
            ],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![summary]))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            assert!(window.try_find(("consult-group", 0usize)).is_none());
            assert!(window.try_find(("tool-row", 0usize)).is_none());
            window.click("work:0:0", cx);
            window.render_frame(cx);
            // Flat: no consult group header, each consult tool is its own row.
            assert!(window.try_find(("consult-group", 0usize)).is_none());
            assert!(window.try_find(("tool-row", 0usize)).is_some());
            assert!(window.try_find(("tool-row", 1usize)).is_some());
        });
    }

    #[gpui::test]
    fn composer_shift_enter_inserts_newline_and_enter_sends(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (cmd_tx, mut cmd_rx) = unbounded();
        let (_update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        cx.update(|window, cx| {
            window.activate_window();
            app.read(cx).composer.focus_handle(cx).focus(window, cx);
            window.render_frame(cx);
        });
        cx.simulate_input("first");
        cx.simulate_keystrokes("shift-enter");
        cx.simulate_input("second");
        cx.update(|_, cx| assert_eq!(app.read(cx).composer.read(cx).value(), "first\nsecond"));
        assert!(cmd_rx.try_recv().is_err());
        cx.simulate_keystrokes("enter");
        assert!(
            matches!(cmd_rx.try_recv(), Ok(crate::live::UiCmd::StartSession { text, .. }) if text == "first\nsecond")
        );
        cx.update(|_, cx| assert!(app.read(cx).composer.read(cx).value().is_empty()));
    }

    #[gpui::test]
    fn composer_placeholder_shows_only_while_focused_and_outside_click_blurs(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let summary = SessionSummary {
            id: SessionId::new("s-placeholder"),
            project_id: Some(ProjectId::new("p-placeholder")),
            title: None,
            title_generating: false,
            archived_at: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        };
        let snapshot = SessionSnapshot {
            id: SessionId::new("s-placeholder"),
            project_id: Some(ProjectId::new("p-placeholder")),
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 0,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![summary]))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            assert!(app.read(cx).composer.read(cx).presentation().placeholder().is_empty());
            app.update(cx, |view, cx| view.composer.focus_handle(cx).focus(window, cx));
            window.render_frame(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(app.read(cx).composer.focus_handle(cx).is_focused(window));
            assert_eq!(
                app.read(cx).composer.read(cx).presentation().placeholder().as_ref(),
                crate::i18n::t("chat-placeholder").as_ref()
            );
            window.click("conversation-pane", cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(!app.read(cx).composer.focus_handle(cx).is_focused(window));
            assert!(app.read(cx).composer.read(cx).presentation().placeholder().is_empty());
        });
    }

    #[gpui::test]
    fn effort_slider_popover_updates_thinking_mode(cx: &mut TestAppContext) {
        use crate::live::UiCmd;
        use kith_protocol::provider::{ProviderModelInfo, ProviderOption, ProviderSettings};
        use kith_protocol::reasoning::{
            Capabilities, Capability, Efforts, Reasoning, ReasoningEffort, Source, ThinkingMode,
        };

        cx.update(gpui_kit::init);
        let (cmd_tx, mut commands) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let session_id = SessionId::new("s-effort");
        let project_id = ProjectId::new("p-effort");
        let summary = SessionSummary {
            id: session_id.clone(),
            project_id: Some(project_id.clone()),
            title: Some("Effort".into()),
            title_generating: false,
            archived_at: None,
            cwd: None,
            model: Some("deepseek/r1".into()),
            permission_mode: Default::default(),
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        };
        let snapshot = SessionSnapshot {
            id: session_id,
            project_id: Some(project_id),
            title: Some("Effort".into()),
            title_generating: false,
            cwd: None,
            model: Some("deepseek/r1".into()),
            permission_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 0,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![summary]))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.providers = ProviderSettings {
                    default: Some("deepseek/r1".into()),
                    providers: vec![ProviderOption {
                        plan_account: None,
                        id: "deepseek".into(),
                        kind: "deepseek".into(),
                        base_url: "https://api.deepseek.com/v1".into(),
                        api_key_env: "DEEPSEEK_API_KEY".into(),
                        models: vec![ProviderModelInfo {
                            display_name: Some("R1".into()),
                            id: "r1".into(),
                            protocol: Some("chat".into()),
                            context_window: 128_000,
                            max_output: 8192,
                            capabilities: Capabilities {
                                reasoning: Capability::Supported {
                                    source: Source::Catalog,
                                    value: Reasoning::Effort {
                                        levels: Efforts::List(vec![
                                            ReasoningEffort::Low,
                                            ReasoningEffort::Medium,
                                            ReasoningEffort::High,
                                        ]),
                                        default: Some(ReasoningEffort::Medium),
                                    },
                                },
                                ..Default::default()
                            },
                            custom: false,
                            default_context_window: 128_000,
                            default_max_output: 8192,
                            detected_capabilities: Default::default(),
                        }],
                        has_key: true,
                        selected: true,
                        current_model: "r1".into(),
                        custom: false,
                        editable: false,
                        require_api_key: true,
                        has_stored_key: true,
                        key_from_env: false,
                        supports_discovery: false,
                    }],
                };
                cx.notify();
            });
            window.render_frame(cx);

            while commands.try_recv().is_ok() {}
            window.click("choose-model", cx);
            window.render_frame(cx);
            assert!(window.try_find("effort-slider-panel").is_some());

            // Choices: 0=Low, 1=Medium (default), 2=High
            window.click(("effort-stop", 2usize), cx);
            window.render_frame(cx);
            assert_eq!(
                app.read(cx).config.model.thinking.get("deepseek").and_then(|m| m.get("r1")).copied(),
                Some(ThinkingMode::Effort(ReasoningEffort::High))
            );
            let saved = std::iter::from_fn(|| commands.try_recv().ok())
                .any(|cmd| matches!(cmd, UiCmd::SaveConfig { dismiss: false, .. }));
            assert!(saved);
        });
    }

    #[gpui::test]
    fn image_attachment_is_sent_with_an_empty_composer(cx: &mut TestAppContext) {
        use crate::live::UiCmd;
        use kith_protocol::provider::{ProviderModelInfo, ProviderOption, ProviderSettings};
        use kith_protocol::reasoning::{Capabilities, Capability, Source};

        cx.update(gpui_kit::init);
        let (cmd_tx, mut commands) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let session_id = SessionId::new("s-image");
        let project_id = ProjectId::new("p-image");
        let summary = SessionSummary {
            id: session_id.clone(),
            project_id: Some(project_id.clone()),
            title: Some("Image".into()),
            title_generating: false,
            archived_at: None,
            cwd: None,
            model: Some("deepseek/vision".into()),
            permission_mode: Default::default(),
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        };
        let snapshot = SessionSnapshot {
            id: session_id.clone(),
            project_id: Some(project_id),
            title: Some("Image".into()),
            title_generating: false,
            cwd: None,
            model: Some("deepseek/vision".into()),
            permission_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 0,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![summary]))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        cx.run_until_parked();

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pixel.png");
        const PNG: &[u8] = &[
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00,
            0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53, 0xde, 0x00, 0x00, 0x00,
            0x0c, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0xc9,
            0xfe, 0x92, 0xef, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
        ];
        std::fs::write(&path, PNG).unwrap();

        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.providers = ProviderSettings {
                    default: Some("deepseek/vision".into()),
                    providers: vec![ProviderOption {
                        plan_account: None,
                        id: "deepseek".into(),
                        kind: "deepseek".into(),
                        base_url: "https://api.deepseek.com/v1".into(),
                        api_key_env: "DEEPSEEK_API_KEY".into(),
                        models: vec![ProviderModelInfo {
                            display_name: Some("Vision".into()),
                            id: "vision".into(),
                            protocol: Some("chat".into()),
                            context_window: 128_000,
                            max_output: 8192,
                            capabilities: Capabilities {
                                images: Capability::Supported { source: Source::Catalog, value: true },
                                ..Default::default()
                            },
                            custom: false,
                            default_context_window: 128_000,
                            default_max_output: 8192,
                            detected_capabilities: Default::default(),
                        }],
                        has_key: true,
                        selected: true,
                        current_model: "vision".into(),
                        custom: false,
                        editable: false,
                        require_api_key: true,
                        has_stored_key: true,
                        key_from_env: false,
                        supports_discovery: false,
                    }],
                };
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("composer-mode").is_some());
            window.click("attach", cx);
            window.render_frame(cx);
            window.within("popup-menu").click(0usize, cx);
        });
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(move |_| Some(vec![path]));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            app.update(cx, |view, cx| {
                assert_eq!(view.attachments.len(), 1);
                while commands.try_recv().is_ok() {}
                view.send_message(window, cx);
                assert!(view.attachments.is_empty());
            });
            assert!(window.notifications(cx).is_empty());
        });
        match commands.try_recv().unwrap() {
            UiCmd::Send(id, text, images, _) => {
                assert_eq!(id, session_id);
                assert!(text.is_empty());
                assert_eq!(images.len(), 1);
                assert_eq!(images[0].media_type, "image/png");
            }
            other => panic!("expected Send, got {other:?}"),
        }

        // A model without the image capability blocks the picker and shows an error toast.
        cx.update(|window, cx| {
            app.update(cx, |view, cx| {
                view.sessions[0].model = Some("deepseek/missing".into());
                cx.notify();
            });
            window.render_frame(cx);
            window.click("attach", cx);
            window.render_frame(cx);
            window.within("popup-menu").click(0usize, cx);
        });
        assert!(!cx.did_prompt_for_paths());
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(!window.notifications(cx).is_empty());
        });
    }

    #[gpui::test]
    fn file_reference_chip_inserts_at_path_into_the_sent_message(cx: &mut TestAppContext) {
        use crate::live::UiCmd;

        cx.update(gpui_kit::init);
        let dir = tempfile::tempdir().unwrap();
        let docs = dir.path().join("docs");
        std::fs::create_dir_all(&docs).unwrap();
        let doc = docs.join("spec.md");
        std::fs::write(&doc, "# spec\n").unwrap();
        let (cmd_tx, mut commands) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let session_id = SessionId::new("s-file-ref");
        let summary = SessionSummary {
            id: session_id.clone(),
            project_id: None,
            title: None,
            title_generating: false,
            archived_at: None,
            cwd: Some(dir.path().to_string_lossy().into_owned()),
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        };
        let snapshot = SessionSnapshot {
            id: session_id.clone(),
            project_id: None,
            title: None,
            title_generating: false,
            cwd: summary.cwd.clone(),
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 0,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![summary]))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        cx.run_until_parked();

        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            // The + button opens a menu; its second item picks a file reference.
            window.click("attach", cx);
            window.render_frame(cx);
            assert!(window.try_find("popup-menu").is_some());
            window.within("popup-menu").click(1usize, cx);
        });
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(move |_| Some(vec![doc]));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            app.update(cx, |view, cx| {
                assert_eq!(view.file_refs.len(), 1);
                assert_eq!(view.file_refs[0].path, "docs/spec.md");
                assert!(window.try_find(("file-ref", 0usize)).is_some());
                assert!(view.attachments.is_empty());
                while commands.try_recv().is_ok() {}
                view.send_message(window, cx);
                assert!(view.file_refs.is_empty());
            });
            assert!(window.notifications(cx).is_empty());
        });
        match commands.try_recv().unwrap() {
            UiCmd::Send(id, text, images, _) => {
                assert_eq!(id, session_id);
                assert_eq!(text, "@docs/spec.md");
                assert!(images.is_empty());
            }
            other => panic!("expected Send, got {other:?}"),
        }
    }

    #[gpui::test]
    fn pasting_a_clipboard_image_attaches_it_to_the_composer(cx: &mut TestAppContext) {
        use kith_protocol::provider::{ProviderModelInfo, ProviderOption, ProviderSettings};
        use kith_protocol::reasoning::{Capabilities, Capability, Source};

        cx.update(gpui_kit::init);
        let (cmd_tx, _commands) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let session_id = SessionId::new("s-paste");
        let project_id = ProjectId::new("p-paste");
        let summary = SessionSummary {
            id: session_id.clone(),
            project_id: Some(project_id.clone()),
            title: Some("Paste".into()),
            title_generating: false,
            archived_at: None,
            cwd: None,
            model: Some("deepseek/vision".into()),
            permission_mode: Default::default(),
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        };
        let snapshot = SessionSnapshot {
            id: session_id,
            project_id: Some(project_id),
            title: Some("Paste".into()),
            title_generating: false,
            cwd: None,
            model: Some("deepseek/vision".into()),
            permission_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 0,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![summary]))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.providers = ProviderSettings {
                    default: Some("deepseek/vision".into()),
                    providers: vec![ProviderOption {
                        plan_account: None,
                        id: "deepseek".into(),
                        kind: "deepseek".into(),
                        base_url: "https://api.deepseek.com/v1".into(),
                        api_key_env: "DEEPSEEK_API_KEY".into(),
                        models: vec![ProviderModelInfo {
                            display_name: Some("Vision".into()),
                            id: "vision".into(),
                            protocol: Some("chat".into()),
                            context_window: 128_000,
                            max_output: 8192,
                            capabilities: Capabilities {
                                images: Capability::Supported { source: Source::Catalog, value: true },
                                ..Default::default()
                            },
                            custom: false,
                            default_context_window: 128_000,
                            default_max_output: 8192,
                            detected_capabilities: Default::default(),
                        }],
                        has_key: true,
                        selected: true,
                        current_model: "vision".into(),
                        custom: false,
                        editable: false,
                        require_api_key: true,
                        has_stored_key: true,
                        key_from_env: false,
                        supports_discovery: false,
                    }],
                };
                view.composer.focus_handle(cx).focus(window, cx);
                cx.notify();
            });
            window.render_frame(cx);
        });
        const PNG: &[u8] = &[
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00,
            0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53, 0xde, 0x00, 0x00, 0x00,
            0x0c, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0xc9,
            0xfe, 0x92, 0xef, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
        ];
        let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, PNG.to_vec());

        cx.update(|window, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
            window.dispatch_action(Box::new(gpui::base::input::Paste), cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            app.update(cx, |view, cx| {
                assert_eq!(view.attachments.len(), 1);
                assert_eq!(view.attachments[0].media_type, "image/png");
                assert!(view.composer.read(cx).value().is_empty());
            });
            assert!(window.notifications(cx).is_empty());
        });

        // Plain text pastes still go into the composer.
        cx.update(|window, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("hello".into()));
            window.dispatch_action(Box::new(gpui::base::input::Paste), cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            app.update(cx, |view, cx| {
                assert_eq!(view.composer.read(cx).value(), "hello");
                assert_eq!(view.attachments.len(), 1);
                view.composer.update(cx, |state, cx| state.set_value("", window, cx));
            });
        });

        // A model without image support shows the notice and keeps the paste out of the composer.
        cx.update(|window, cx| {
            app.update(cx, |view, cx| {
                view.sessions[0].model = Some("deepseek/missing".into());
                cx.notify();
            });
            window.render_frame(cx);
            cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
            window.dispatch_action(Box::new(gpui::base::input::Paste), cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            app.update(cx, |view, cx| {
                assert_eq!(view.attachments.len(), 1);
                assert!(view.composer.read(cx).value().is_empty());
            });
            assert!(!window.notifications(cx).is_empty());
        });
    }

    #[gpui::test]
    fn tool_row_renders_lightweight_classifier_badge_from_snapshot_and_live_event(cx: &mut TestAppContext) {
        use kith_protocol::event::{AgentEvent, EventEnvelope, ResolvedBy};
        use kith_protocol::ids::PermissionRequestId;
        use std::collections::BTreeMap;

        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let _app = app.unwrap();
        let call_a = ToolCallId::new("call-a");
        let call_b = ToolCallId::new("call-b");
        let summary = SessionSummary {
            id: SessionId::new("s-clf"),
            project_id: Some(ProjectId::new("p1")),
            title: None,
            title_generating: false,
            archived_at: None,
            cwd: None,
            model: None,
            permission_mode: kith_protocol::permission::PermissionMode::Auto,
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 2,
            created_at: 0,
            updated_at: 0,
        };
        let snapshot = SessionSnapshot {
            id: SessionId::new("s-clf"),
            project_id: Some(ProjectId::new("p1")),
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: kith_protocol::permission::PermissionMode::Auto,
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 2,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![
                Message::assistant(vec![
                    ContentBlock::ToolUse {
                        id: call_a.clone(),
                        name: "web_fetch".into(),
                        input: serde_json::json!({"url": "https://example.com"}),
                    },
                    ContentBlock::ToolUse {
                        id: call_b.clone(),
                        name: "shell".into(),
                        input: serde_json::json!({"command": "echo hi"}),
                    },
                ]),
                Message {
                    role: Role::User,
                    content: vec![
                        ContentBlock::tool_result(call_a.clone(), "ok", kith_protocol::message::ToolResultStatus::Ok),
                        ContentBlock::tool_result(call_b.clone(), "hi", kith_protocol::message::ToolResultStatus::Ok),
                    ],
                },
            ],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: BTreeMap::from([(call_a, true)]),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![summary]))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            window.click("work:0:0", cx);
            window.render_frame(cx);
            assert!(window.try_find(("tool-row", 0usize)).is_some());
            assert!(window.try_find(("tool-row", 1usize)).is_some());
            assert!(window.try_find(("tool-classifier", 0usize)).is_none());
            assert!(window.try_find(("tool-classifier", 1usize)).is_none());
        });

        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(EventEnvelope {
                    session_id: SessionId::new("s-clf"),
                    seq: 3,
                    ts: 0,
                    event: AgentEvent::PermissionResolved {
                        request_id: PermissionRequestId::new("p-b"),
                        tool_call_id: Some(call_b),
                        allowed: false,
                        by: ResolvedBy::Classifier,
                        reply: None,
                    },
                }),
            ))
            .unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(("tool-classifier", 1usize)).is_some());
        });

        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(EventEnvelope {
                    session_id: SessionId::new("s-clf"),
                    seq: 4,
                    ts: 0,
                    event: AgentEvent::TurnFinished { reason: kith_protocol::event::StopReason::MaxTokens },
                }),
            ))
            .unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("conversation-notice").is_some());
        });
    }

    #[test]
    fn resolve_tray_handles_defaults_selection_and_fallbacks() {
        use super::{TrayTab, resolve_tray};

        assert!(resolve_tray(false, false, false, None, None).is_none());

        let only_todos = resolve_tray(false, true, false, None, None).unwrap();
        assert_eq!(only_todos.tab_count, 1);
        assert_eq!(only_todos.active, TrayTab::Todos);
        assert!(!only_todos.expanded);

        let only_messages = resolve_tray(true, false, false, None, None).unwrap();
        assert_eq!(only_messages.tab_count, 1);
        assert_eq!(only_messages.active, TrayTab::Messages);
        assert!(only_messages.expanded);

        let multi = resolve_tray(true, true, true, Some(TrayTab::Tasks), Some(true)).unwrap();
        assert_eq!(multi.tab_count, 3);
        assert_eq!(multi.active, TrayTab::Tasks);
        assert!(multi.expanded);

        // Falls back to the first remaining category when the chosen tab empties.
        let fallback = resolve_tray(false, true, false, Some(TrayTab::Tasks), None).unwrap();
        assert_eq!(fallback.active, TrayTab::Todos);
        assert!(!fallback.expanded);
    }

    #[gpui::test]
    fn draft_startup_page_switches_project_shows_branch_and_starts_session(cx: &mut TestAppContext) {
        use crate::live::UiCmd;
        use kith_protocol::files::GitStatus;
        use kith_protocol::model::Project;
        use kith_protocol::permission::PermissionMode;
        use kith_protocol::provider::{ProviderModelInfo, ProviderOption, ProviderSettings};

        cx.update(gpui_kit::init);
        let (cmd_tx, mut commands) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let project = Project {
            id: ProjectId::new("proj-git"),
            root_path: "/repo/kith".into(),
            name: "kith".into(),
            sandbox: None,
            memory_enabled: true,
            use_global_memory: None,
            created_at: 0,
            last_used_at: 0,
        };

        update_tx
            .unbounded_send((
                0,
                UiUpdate::ProviderSettings(ProviderSettings {
                    default: None,
                    providers: vec![ProviderOption {
                        plan_account: None,
                        id: "deepseek".into(),
                        kind: "deepseek".into(),
                        base_url: "https://api.deepseek.com/v1".into(),
                        api_key_env: "DEEPSEEK_API_KEY".into(),
                        models: vec![ProviderModelInfo {
                            display_name: Some("R1".into()),
                            id: "r1".into(),
                            protocol: Some("chat".into()),
                            context_window: 128_000,
                            max_output: 8192,
                            capabilities: Default::default(),
                            custom: false,
                            default_context_window: 128_000,
                            default_max_output: 8192,
                            detected_capabilities: Default::default(),
                        }],
                        has_key: true,
                        selected: true,
                        current_model: "r1".into(),
                        custom: false,
                        editable: false,
                        require_api_key: true,
                        has_stored_key: true,
                        key_from_env: false,
                        supports_discovery: false,
                    }],
                }),
            ))
            .unwrap();
        update_tx.unbounded_send((0, UiUpdate::Projects(vec![project.clone()]))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![]))).unwrap();
        cx.run_until_parked();

        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            assert!(window.try_find("draft-landing").is_some());
            assert!(window.try_find("composer-shell").is_some());
            assert!(window.try_find("draft-context-bar").is_some());
            assert!(window.try_find("choose-model").is_some());
            window.click("composer-mode", cx);
            window.render_frame(cx);
            window.within("popup-menu").click(0usize, cx);
            window.render_frame(cx);
            assert_eq!(app.read(cx).active_permission_mode(), PermissionMode::Ask);
            assert!(window.try_find("draft-git-branch").is_none());

            app.update(cx, |view, cx| {
                view.set_draft_project(Some(project.clone()), cx);
                view.set_draft_permission_mode(PermissionMode::Beast, cx);
                view.draft_model = Some("deepseek/r1".into());
            });
            window.render_frame(cx);
        });
        assert!(matches!(commands.try_recv(), Ok(UiCmd::ProjectGitStatus(id)) if id == project.id));

        update_tx
            .unbounded_send((
                0,
                UiUpdate::ProjectGitStatus(
                    project.id.clone(),
                    Some(GitStatus { branch: "main".into(), changes: vec![] }),
                ),
            ))
            .unwrap();
        cx.run_until_parked();

        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("draft-git-branch").is_some());

            app.update(cx, |view, cx| {
                view.composer.update(cx, |state, cx| state.set_value("hello kith", window, cx));
                view.send_message(window, cx);
            });
        });

        match commands.try_recv().unwrap() {
            UiCmd::StartSession { project: chosen, permission_mode, model, text, .. } => {
                assert_eq!(chosen, Some(project));
                assert_eq!(permission_mode, PermissionMode::Beast);
                assert_eq!(model.as_deref(), Some("deepseek/r1"));
                assert_eq!(text, "hello kith");
            }
            other => panic!("expected StartSession, got {other:?}"),
        }

        // Once the session starts, the draft context bar disappears.
        cx.update(|window, cx| {
            app.update(cx, |view, cx| {
                view.apply_update(1, UiUpdate::Created(SessionId::new("s-started")), window, cx);
            });
            window.render_frame(cx);
            assert!(window.try_find("draft-landing").is_none());
            assert!(window.try_find("draft-context-bar").is_none());
            assert!(window.try_find("composer-shell").is_none());
        });
    }

    #[gpui::test]
    fn composer_tray_folds_todos_by_default_and_switches_multi_category_tabs(cx: &mut TestAppContext) {
        use kith_protocol::command::{QueuedKind, QueuedMessage};
        use kith_protocol::event::{TodoItem, TodoStatus};

        cx.update(gpui_kit::init);
        let (cmd_tx, _commands) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let sid = SessionId::new("s-tray");
        let summary = SessionSummary {
            id: sid.clone(),
            project_id: None,
            title: Some("Tray".into()),
            title_generating: false,
            archived_at: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "running".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        };
        let snapshot = SessionSnapshot {
            id: sid.clone(),
            project_id: None,
            title: Some("Tray".into()),
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "running".into(),
            leaf_entry_id: None,
            last_event_seq: 0,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![summary]))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        cx.run_until_parked();

        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.transcript.todos = vec![
                    TodoItem { id: "1".into(), content: "Done step".into(), status: TodoStatus::Completed },
                    TodoItem { id: "2".into(), content: "Current step".into(), status: TodoStatus::InProgress },
                ];
                cx.notify();
            });
            window.render_frame(cx);
            // Only todos: no tab bar, folded by default.
            assert!(window.try_find("composer-shell").is_some());
            assert!(window.try_find("composer-tray-tabs").is_none());
            assert!(window.try_find("composer-tray-toggle").is_some());
            assert!(window.try_find("composer-tray-todos").is_none());

            // The chevron button expands the todo list.
            window.click("composer-tray-toggle-button", cx);
            window.render_frame(cx);
            assert!(window.try_find("composer-tray-todos").is_some());

            // Adding a queued message and a running subagent task shows all three tabs.
            app.update(cx, |view, cx| {
                view.queued =
                    vec![QueuedMessage { id: 1, text: "next".into(), kind: QueuedKind::FollowUp, images: vec![] }];
                view.transcript.subagents.push(crate::tasks::SubagentRun {
                    child: SessionId::new("sub-1"),
                    tool_call_id: Some(ToolCallId::new("task-1")),
                    name: "explore".into(),
                    task: "Inspect routes".into(),
                    started_at: 1,
                    status: crate::tasks::TaskStatus::Running,
                    summary: None,
                });
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("composer-tray-tabs").is_some());
            assert!(window.try_find("composer-tray-tab-messages").is_some());
            assert!(window.try_find("composer-tray-tab-todos").is_some());
            assert!(window.try_find("composer-tray-tab-tasks").is_some());
            assert!(window.try_find("pending-messages").is_some());
            let message_height = window.find(("composer-message-row", 1usize)).bounds().size.height;

            // Switching to tasks shows running task rows, and collapse hides the body.
            window.click("composer-tray-tab-tasks", cx);
            window.render_frame(cx);
            assert!(window.try_find("composer-tray-tasks").is_some());
            assert!(window.find(("composer-subagent-task", 0usize)).bounds().size.height >= message_height);
            window.click("composer-tray-collapse", cx);
            window.render_frame(cx);
            assert!(window.try_find("composer-tray-tasks").is_none());

            // Clicking another tab expands the body again.
            window.click("composer-tray-tab-todos", cx);
            window.render_frame(cx);
            assert!(window.try_find("composer-tray-todos").is_some());
            assert_eq!(window.find(("composer-todo-row", 0usize)).bounds().size.height, message_height);
        });
    }

    /// K-213: tray task rows open the collapsible detail block in the conversation area and
    /// clicking again collapses it; the stop button sends the stop command.
    #[gpui::test]
    fn tray_task_row_toggles_inline_detail_and_stops_the_job(cx: &mut TestAppContext) {
        use super::super::live::UiCmd;
        use kith_protocol::event::{ShellJob, ShellJobStatus};

        cx.update(gpui_kit::init);
        let (cmd_tx, mut commands) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let sid = SessionId::new("s-task-tray");
        let summary = SessionSummary {
            id: sid.clone(),
            project_id: None,
            title: Some("Tasks".into()),
            title_generating: false,
            archived_at: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        };
        let snapshot = SessionSnapshot {
            id: sid.clone(),
            project_id: None,
            title: Some("Tasks".into()),
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 0,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![summary]))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.transcript.shell_jobs = vec![crate::tasks::ShellJobItem {
                    job: ShellJob {
                        id: "job-1".into(),
                        command: "cargo watch -x check".into(),
                        status: ShellJobStatus::Running,
                        exit_code: None,
                        started_at: 1,
                        finished_at: None,
                        backgrounded: true,
                    },
                    output: "watching\n".into(),
                }];
                cx.notify();
            });
            window.render_frame(cx);
            // Only running tasks: no tab bar, the row shows up with a stop button.
            assert!(window.try_find("composer-tray-tasks").is_some());
            assert!(window.try_find(("composer-shell-task", 0usize)).is_some());
            assert!(window.try_find("inline-task-detail").is_none());

            // Clicking the row opens the inline detail block; clicking it again collapses it.
            window.click(("composer-shell-task", 0usize), cx);
            window.render_frame(cx);
            assert!(window.try_find("inline-task-detail").is_some());
            assert!(app.read(cx).expanded_task.is_some());
            window.click(("composer-shell-task", 0usize), cx);
            window.render_frame(cx);
            assert!(window.try_find("inline-task-detail").is_none());
            assert!(app.read(cx).expanded_task.is_none());

            // The stop button asks the service to stop the job.
            window.click(("composer-task-stop", 0usize), cx);
            window.render_frame(cx);
        });
        let stopped = loop {
            match commands.try_recv() {
                Ok(UiCmd::StopShellJob { session, job }) => break (session, job),
                Ok(_) => continue,
                Err(_) => panic!("expected StopShellJob"),
            }
        };
        assert_eq!(stopped, (sid, "job-1".to_owned()));
    }

    /// K-213: finishing a job moves it out of the tray but keeps it in the right 任务 panel.
    #[gpui::test]
    fn finished_jobs_leave_the_tray_and_stay_in_the_task_panel(cx: &mut TestAppContext) {
        use kith_protocol::event::{ShellJob, ShellJobStatus};

        cx.update(gpui_kit::init);
        let (cmd_tx, _commands) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let sid = SessionId::new("s-task-panel");
        let summary = SessionSummary {
            id: sid.clone(),
            project_id: None,
            title: Some("Tasks".into()),
            title_generating: false,
            archived_at: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        };
        let snapshot = SessionSnapshot {
            id: sid.clone(),
            project_id: None,
            title: Some("Tasks".into()),
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 0,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![summary]))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.transcript.shell_jobs = vec![crate::tasks::ShellJobItem {
                    job: ShellJob {
                        id: "job-1".into(),
                        command: "just desktop".into(),
                        status: ShellJobStatus::Completed,
                        exit_code: Some(0),
                        started_at: 1,
                        finished_at: Some(2),
                        backgrounded: false,
                    },
                    output: String::new(),
                }];
                view.drawer_open = true;
                view.drawer_tab = 2;
                cx.notify();
            });
            window.render_frame(cx);
            // Finished jobs leave the tray but stay in the right 任务 panel.
            assert!(window.try_find("composer-tray-tasks").is_none());
            assert!(window.try_find("drawer-tasks-header").is_some(), "tasks header");
            assert!(window.try_find("panel-group-shell").is_some(), "group header");
            assert!(window.try_find(("panel-task", 0usize)).is_some());
            assert!(window.try_find(("panel-task-stop", 0usize)).is_none());
        });
    }

    /// A long unbroken word or URL must wrap inside the user bubble instead of pushing it past the
    /// conversation column (K-262).
    #[gpui::test]
    fn long_user_messages_wrap_inside_the_conversation_column(cx: &mut TestAppContext) {
        use gpui_kit::{px, size};

        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let sid = SessionId::new("s-long");
        let summary = SessionSummary {
            id: sid.clone(),
            project_id: None,
            title: None,
            title_generating: false,
            archived_at: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        };
        let long_text = format!("{} https://example.com/{}", "x".repeat(400), "y".repeat(300));
        let snapshot = SessionSnapshot {
            id: sid.clone(),
            project_id: None,
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 1,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![Message::user_text(long_text)],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![summary]))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        cx.run_until_parked();

        // Desktop width and a narrow phone-width viewport both keep the bubble inside the column.
        for width in [1400., 390.] {
            cx.simulate_resize(size(px(width), px(900.)));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.activate_window();
                app.update(cx, |view, cx| {
                    view.sidebar_open = false;
                    cx.notify();
                });
                window.render_frame(cx);
                let column = window.find("conversation-column").bounds();
                let bubble = window.find(("user-bubble", 0usize)).bounds();
                assert!(
                    bubble.left() >= column.left() - px(0.5),
                    "bubble left {} is outside column left {} at width {width}",
                    f32::from(bubble.left()),
                    f32::from(column.left()),
                );
                assert!(
                    bubble.right() <= column.right() + px(0.5),
                    "bubble right {} is outside column right {} at width {width}",
                    f32::from(bubble.right()),
                    f32::from(column.right()),
                );
            });
        }
    }

    #[gpui::test]
    fn file_edit_group_uses_unified_card_and_skips_duplicate_artifact_chips(cx: &mut TestAppContext) {
        use kith_protocol::artifact::{Artifact, ArtifactKind, ArtifactSource};
        use kith_protocol::ids::ArtifactId;
        use kith_protocol::message::ToolResultStatus;

        cx.update(gpui_kit::init);
        let dir = tempfile::tempdir().unwrap();
        let docs = dir.path().join("docs");
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::write(docs.join("design.md"), "before design\n").unwrap();
        std::fs::write(docs.join("web.md"), "before web\n").unwrap();

        let (cmd_tx, _cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let sid = SessionId::new("s-file-batch");
        let summary = SessionSummary {
            id: sid.clone(),
            project_id: None,
            title: None,
            title_generating: false,
            archived_at: None,
            cwd: Some(dir.path().to_string_lossy().into_owned()),
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        };
        let edit_1 = ToolCallId::new("edit-1");
        let edit_2 = ToolCallId::new("edit-2");
        let shell_1 = ToolCallId::new("shell-1");
        let snapshot = SessionSnapshot {
            id: sid.clone(),
            project_id: None,
            title: None,
            title_generating: false,
            cwd: summary.cwd.clone(),
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 1,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![
                Message::user_text("update docs"),
                Message::assistant(vec![
                    ContentBlock::ToolUse {
                        id: edit_1.clone(),
                        name: "edit".into(),
                        input: serde_json::json!({
                            "path": "docs/design.md",
                            "old_string": "before design",
                            "new_string": "after design",
                        }),
                    },
                    ContentBlock::ToolUse {
                        id: edit_2.clone(),
                        name: "edit".into(),
                        input: serde_json::json!({
                            "path": "docs/web.md",
                            "old_string": "before web",
                            "new_string": "after web",
                        }),
                    },
                    ContentBlock::ToolUse {
                        id: shell_1.clone(),
                        name: "shell".into(),
                        input: serde_json::json!({ "command": "echo out > report.txt" }),
                    },
                ]),
                Message {
                    role: Role::User,
                    content: vec![
                        ContentBlock::tool_result(edit_1.clone(), "ok", ToolResultStatus::Ok),
                        ContentBlock::tool_result(edit_2.clone(), "ok", ToolResultStatus::Ok),
                        ContentBlock::tool_result(shell_1.clone(), "exit 0", ToolResultStatus::Ok),
                    ],
                },
            ],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        let make_artifact = |id: &str, call: &ToolCallId, source: ArtifactSource, target: &str, title: &str| Artifact {
            id: ArtifactId::new(id),
            session_id: sid.clone(),
            project_id: None,
            kind: ArtifactKind::Document,
            source,
            target: target.into(),
            title: title.into(),
            absolute_path: None,
            tool_call_id: Some(call.clone()),
            entry_id: None,
            size_bytes: Some(12),
            created_at: 1,
            updated_at: 1,
        };
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![summary]))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        update_tx
            .unbounded_send((
                0,
                UiUpdate::SessionArtifacts(
                    sid.clone(),
                    vec![
                        make_artifact("edit-1", &edit_1, ArtifactSource::Write, "docs/design.md", "design.md"),
                        make_artifact("edit-2", &edit_2, ArtifactSource::Write, "docs/web.md", "web.md"),
                        make_artifact("shell-1", &shell_1, ArtifactSource::Shell, "report.txt", "report.txt"),
                    ],
                ),
            ))
            .unwrap();
        cx.run_until_parked();

        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            // The block ended, so the card appears after it: two file rows plus
            // the shell artifact row, with no duplicate rows for edit/write.
            assert!(window.try_find(("stream-file-card", 0usize)).is_some());
            assert!(window.try_find(("stream-file", 0usize)).is_some());
            assert!(window.try_find(("stream-file", 1usize)).is_some());
            assert!(window.try_find(("stream-artifact", 0usize)).is_some());
            assert!(window.try_find(("stream-artifact", 1usize)).is_none());
            assert!(window.try_find("chat-artifact-edit-1").is_none());
            assert!(window.try_find("chat-artifact-edit-2").is_none());
            assert!(window.try_find("chat-artifact-shell-1").is_none());

            // edit/write run inside the work block as tool rows.
            window.click("work:1:0", cx);
            window.render_frame(cx);
            assert!(window.try_find(("tool-row", 0usize)).is_some());
            assert!(window.try_find(("tool-row", 1usize)).is_some());
            assert!(window.try_find(("tool-row", 2usize)).is_some());
            window.click("work:1:0", cx);
            window.render_frame(cx);

            // The card stays visible when the work block is collapsed in concise mode.
            app.update(cx, |view, cx| {
                view.ui_prefs.conversation_detail = crate::ui_prefs::ConversationDetail::Concise;
                view.work_groups_open.clear();
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find(("stream-file-card", 0usize)).is_some());
            assert!(window.try_find(("stream-file", 0usize)).is_some());
            assert!(window.try_find(("stream-artifact", 0usize)).is_some());
            assert!(window.try_find(("tool-row", 2usize)).is_none());

            // Clicking a file row expands its inline diff and does not open a preview tab.
            window.click(("stream-file", 0usize), cx);
            window.render_frame(cx);
            assert!(window.try_find(("inline-diff-view", 0usize)).is_some());
            assert!(app.read(cx).inline_diffs.get(&edit_1).is_some_and(|diff| !diff.line_numbers));
            assert!(app.read(cx).current_tabs().is_none_or(|tabs| !tabs.visible));

            // Only the top-right review button opens diff tabs.
            window.click(("stream-file-diff", 0usize), cx);
            window.render_frame(cx);
            let tabs = app.read(cx).current_tabs().unwrap();
            assert!(tabs.visible);
            assert_eq!(
                tabs.tabs,
                vec![
                    crate::tabs::TabKind::Diff { tool: edit_1.clone(), path: "docs/design.md".into() },
                    crate::tabs::TabKind::Diff { tool: edit_2.clone(), path: "docs/web.md".into() },
                ],
            );
            assert!(app.read(cx).tool_diffs.get(&edit_1).is_some_and(|diff| !diff.line_numbers));
        });
    }

    #[gpui::test]
    fn incomplete_turn_without_files_shows_no_card_in_conversation(cx: &mut TestAppContext) {
        use kith_client::EntrySummary;
        use kith_protocol::files::TurnFileResult;
        use kith_protocol::ids::EntryId;

        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let sid = SessionId::new("s-incomplete-turn");
        let snapshot = SessionSnapshot {
            id: sid.clone(),
            project_id: None,
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 1,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![
                Message::user_text("hello"),
                Message::assistant(vec![ContentBlock::Text { text: "done".into() }]),
            ],
            entries: vec![EntrySummary {
                id: EntryId::new("p1"),
                kind: "user".into(),
                preview: "hello".into(),
                text: "hello".into(),
                created_at: 0,
            }],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        // A capture that could not be completed stores complete=false with no
        // files. It must not render a "0 files changed" card in the conversation.
        let incomplete = TurnFileResult {
            turn: 1,
            complete: false,
            duration_ms: 1000,
            model_ms: 500,
            output_tokens: None,
            prompt_entry: Some(EntryId::new("p1")),
            files: vec![],
        };
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::TurnFiles(sid, Ok(vec![incomplete])))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            assert!(
                window.try_find(("turn-files-card", 1usize)).is_none(),
                "incomplete turn without files must not show a card"
            );
        });
        let _ = app;
    }

    #[gpui::test]
    fn turn_files_card_row_expands_inline_and_review_button_opens_tabs(cx: &mut TestAppContext) {
        use crate::live::UiCmd;
        use kith_client::EntrySummary;
        use kith_protocol::files::{TurnFileContent, TurnFileResult, TurnFileSummary};
        use kith_protocol::ids::EntryId;

        cx.update(gpui_kit::init);
        let (cmd_tx, mut cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let sid = SessionId::new("s-turn-card");
        let summary = SessionSummary {
            id: sid.clone(),
            project_id: None,
            title: None,
            title_generating: false,
            archived_at: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        };
        let prompt_id = EntryId::new("p1");
        let snapshot = SessionSnapshot {
            id: sid.clone(),
            project_id: None,
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 1,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![
                Message::user_text("edit files"),
                Message::assistant(vec![ContentBlock::Text { text: "done".into() }]),
            ],
            entries: vec![EntrySummary {
                id: prompt_id.clone(),
                kind: "user".into(),
                preview: "edit files".into(),
                text: "edit files".into(),
                created_at: 0,
            }],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        let turn_result = TurnFileResult {
            turn: 1,
            complete: true,
            duration_ms: 1000,
            model_ms: 500,
            output_tokens: Some(10),
            prompt_entry: Some(prompt_id),
            files: vec![
                TurnFileSummary {
                    path: "a.rs".into(),
                    before_exists: true,
                    after_exists: true,
                    additions: Some(1),
                    deletions: Some(1),
                },
                TurnFileSummary {
                    path: "b.rs".into(),
                    before_exists: true,
                    after_exists: true,
                    additions: Some(2),
                    deletions: Some(0),
                },
            ],
        };
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![summary]))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::TurnFiles(sid.clone(), Ok(vec![turn_result])))).unwrap();
        cx.run_until_parked();
        while cmd_rx.try_recv().is_ok() {}

        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            assert!(window.try_find(("turn-files-card", 1usize)).is_some());
            window.click(("turn-result-file", 1000usize), cx);
            window.render_frame(cx);
            assert!(app.read(cx).current_tabs().is_none_or(|tabs| !tabs.visible));
        });
        cx.run_until_parked();

        let mut requested = false;
        while let Ok(cmd) = cmd_rx.try_recv() {
            if matches!(cmd, UiCmd::TurnFileContent { turn: 1, path, .. } if path == "a.rs") {
                requested = true;
            }
        }
        assert!(requested, "expected clicking turn-result-file to request TurnFileContent");

        update_tx
            .unbounded_send((
                0,
                UiUpdate::TurnFileContent {
                    session: sid,
                    turn: 1,
                    path: "a.rs".into(),
                    content: Some(TurnFileContent {
                        before: Some("old\n".into()),
                        after: Some("new\n".into()),
                        binary: false,
                    }),
                },
            ))
            .unwrap();
        cx.run_until_parked();

        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(("turn-inline-diff-view", 1000usize)).is_some());
            assert!(app.read(cx).current_tabs().is_none_or(|tabs| !tabs.visible));

            window.click(("turn-files-review", 1usize), cx);
            window.render_frame(cx);
            assert!(app.read(cx).current_tabs().is_some_and(|tabs| tabs.visible && tabs.tabs.len() == 2));
        });
    }

    #[test]
    fn concise_work_fades_track_overflow_and_scroll_position() {
        use super::concise_work_fades;

        assert_eq!(concise_work_fades(0., 0.), (false, false));
        assert_eq!(concise_work_fades(0., 1.), (false, false));
        assert_eq!(concise_work_fades(0., 200.), (false, true));
        assert_eq!(concise_work_fades(-80., 200.), (true, true));
        assert_eq!(concise_work_fades(-200., 200.), (true, false));
    }

    #[test]
    fn work_block_max_height_adapts_to_viewport_height() {
        use super::work_block_max_height;

        assert_eq!(work_block_max_height(0., true), 320.);
        assert_eq!(work_block_max_height(250., true), 160.);
        assert_eq!(work_block_max_height(660., true), 528.);
        assert_eq!(work_block_max_height(1000., true), 868.);

        assert_eq!(work_block_max_height(0., false), 240.);
        assert_eq!(work_block_max_height(200., false), 140.);
        assert_eq!(work_block_max_height(520., false), 400.);
        assert_eq!(work_block_max_height(900., false), 780.);
    }

    #[test]
    fn work_summary_counts_mcp_and_other_tools_without_raw_json() {
        use super::work_summary;
        use crate::transcript::ToolLine;
        use kith_protocol::message::ToolResultStatus;

        let make = |id: &str, name: &str| ToolLine {
            id: ToolCallId::new(id),
            name: name.into(),
            detail: String::new(),
            input: serde_json::json!({ "file_path": "internal/gpu/metal/metal.go" }),
            before: None,
            new_file: false,
            output: Some("ok".into()),
            expanded: false,
            status: Some(ToolResultStatus::Ok),
            classifier: None,
        };
        let tools =
            vec![make("1", "context7.read-code"), make("2", "context7.grep-code"), make("3", "context7.grep-code")];
        let summary = work_summary(&tools, &[0, 1, 2], 0);
        assert!(summary.contains('3'), "expected tool count in summary, got {summary:?}");
        assert!(!summary.contains("file_path"), "unexpected raw JSON in summary: {summary:?}");
    }

    #[gpui::test]
    fn work_group_shares_bounded_scroll_across_detailed_concise_and_mobile(cx: &mut TestAppContext) {
        use crate::theme::tokens;
        use crate::ui_prefs::ConversationDetail;
        use gpui_kit::{ScrollDelta, ScrollEvent, point, px, size};
        use kith_protocol::event::{AgentEvent, EventEnvelope, ItemDelta, ItemDone, StopReason};
        use kith_protocol::ids::ItemId;
        use kith_protocol::message::ToolResultStatus;

        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let sid = SessionId::new("s-concise-cap");
        let summary = SessionSummary {
            id: sid.clone(),
            project_id: None,
            title: None,
            title_generating: false,
            archived_at: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "running".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        };
        let mut calls = Vec::new();
        let mut results = Vec::new();
        for i in 0..32 {
            let id = ToolCallId::new(format!("call-{i}"));
            calls.push(ContentBlock::ToolUse {
                id: id.clone(),
                name: "shell".into(),
                input: serde_json::json!({ "command": format!("echo step {i}") }),
            });
            results.push(ContentBlock::tool_result(id, format!("step {i}"), ToolResultStatus::Ok));
        }
        let pending_id = ToolCallId::new("call-pending");
        calls.push(ContentBlock::ToolUse {
            id: pending_id.clone(),
            name: "shell".into(),
            input: serde_json::json!({ "command": "echo running" }),
        });
        let mut snapshot = SessionSnapshot {
            id: sid.clone(),
            project_id: None,
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "running".into(),
            leaf_entry_id: None,
            last_event_seq: 1,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![
                Message::user_text("run steps"),
                Message::assistant(calls),
                Message { role: Role::User, content: results },
            ],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        snapshot.process_timings.now_ms = 6000;
        snapshot.process_timings.tools.insert(
            ToolCallId::new("call-0"),
            kith_protocol::event::timing::ProcessSpan { start_ms: 1000, end_ms: Some(2000) },
        );
        snapshot
            .process_timings
            .tools
            .insert(pending_id, kith_protocol::event::timing::ProcessSpan { start_ms: 4000, end_ms: None });
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![summary]))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        cx.run_until_parked();

        // Detailed mode defaults expanded while the work stretch is active, leaves top/bottom
        // clearance, actually overflows and scrolls, and isolates upward scrolling from `chat-scroll`.
        let mut chat_before_up = px(0.);
        let mut work_before_up = px(0.);
        let mut work_center = point(px(0.), px(0.));
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            let viewport_h = f32::from(app.read(cx).chat_scroll.viewport_bounds().size.height);
            let elapsed = window.find("work-elapsed-work:1:0").bounds();
            let title = window.find("work-title-work:1:0").bounds();
            assert!((f32::from(elapsed.left() - title.right()) - tokens::SPACE_3).abs() <= 1.);
            let body = window.find("work-body-work:1:0").bounds();
            let expected_cap = (viewport_h - 132.).max(160.);
            assert!(
                f32::from(body.size.height) <= expected_cap + 1.,
                "expected detailed work body height <= {expected_cap}, got {}",
                f32::from(body.size.height),
            );
            let work_scroll = app.read(cx).work_scrolls.get("work:1:0").expect("work scroll").clone();
            assert!(
                work_scroll.max_offset().y > px(0.),
                "expected detailed work body to overflow and scroll rather than shrink rows",
            );
            let chat_scroll = app.read(cx).chat_scroll.clone();
            let chat_max = chat_scroll.max_offset_for_scrollbar().y;
            if chat_max > px(0.) {
                chat_scroll.set_offset_from_scrollbar(point(px(0.), -chat_max));
            }
            let work_max = work_scroll.max_offset().y;
            work_scroll.set_offset(point(px(0.), -work_max));
            window.render_frame(cx);
            chat_before_up = chat_scroll.scroll_px_offset_for_scrollbar().y;
            work_before_up = work_scroll.offset().y;
            work_center = body.center();
        });

        cx.simulate_event(ScrollEvent {
            position: work_center,
            delta: ScrollDelta::Lines(point(0., 3.)),
            ..Default::default()
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            let work_after = app.read(cx).work_scrolls.get("work:1:0").expect("work scroll").offset().y;
            let chat_after = app.read(cx).chat_scroll.scroll_px_offset_for_scrollbar().y;
            assert!(
                work_after > work_before_up,
                "expected upward scroll to move work body up: before={work_before_up:?}, after={work_after:?}",
            );
            assert_eq!(chat_after, chat_before_up, "expected upward scroll inside work body not to move chat-scroll",);
        });

        // Finishing the stretch auto-collapses Detailed mode; manual click can re-open and close it.
        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(EventEnvelope {
                    session_id: sid.clone(),
                    seq: 2,
                    ts: 7000,
                    event: AgentEvent::ItemCompleted {
                        item_id: ItemId::new("call-pending"),
                        item: ItemDone::ToolCall {
                            tool_call_id: ToolCallId::new("call-pending"),
                            is_error: false,
                            status: ToolResultStatus::Ok,
                            summary: "done".into(),
                        },
                    },
                }),
            ))
            .unwrap();
        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(EventEnvelope {
                    session_id: sid.clone(),
                    seq: 3,
                    ts: 8000,
                    event: AgentEvent::ItemDelta {
                        item_id: ItemId::new("reply-1"),
                        delta: ItemDelta::Text { text: "Done.".into() },
                    },
                }),
            ))
            .unwrap();
        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(EventEnvelope {
                    session_id: sid,
                    seq: 4,
                    ts: 9000,
                    event: AgentEvent::TurnFinished { reason: StopReason::EndTurn },
                }),
            ))
            .unwrap();
        cx.run_until_parked();

        cx.update(|window, cx| {
            window.render_frame(cx);
            let view = app.read(cx);
            let work = view
                .conversation_layout
                .rows
                .iter()
                .find_map(|row| match &row.body {
                    crate::conversation::RowBody::Work(work) => Some(work),
                    _ => None,
                })
                .unwrap();
            assert_eq!(view.work_process_seconds(work), Some(7));
            assert!(window.try_find("work-elapsed-work:1:0").is_some());
            assert!(
                window.try_find("work-body-work:1:0").is_none(),
                "expected detailed work block to auto-collapse once finished",
            );
            window.click("work:1:0", cx);
            window.render_frame(cx);
            assert!(window.try_find("work-body-work:1:0").is_some());
            window.click("work:1:0", cx);
            window.render_frame(cx);
            assert!(window.try_find("work-body-work:1:0").is_none());
        });

        // Concise mode defaults collapsed, expands on click, and uses the same height cap.
        cx.update(|window, cx| {
            app.update(cx, |view, cx| {
                view.ui_prefs.conversation_detail = ConversationDetail::Concise;
                view.work_groups_open.clear();
                view.work_scrolls.clear();
                view.work_scroll_detached.clear();
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("work-body-work:1:0").is_none());
            window.click("work:1:0", cx);
            window.render_frame(cx);
            let viewport_h = f32::from(app.read(cx).chat_scroll.viewport_bounds().size.height);
            let expected_cap = (viewport_h - 132.).max(160.);
            let body = window.find("work-body-work:1:0").bounds();
            assert!(
                f32::from(body.size.height) <= expected_cap + 1.,
                "expected concise work body height <= {expected_cap}, got {}",
                f32::from(body.size.height),
            );
            assert!(
                app.read(cx).work_scrolls.get("work:1:0").is_some_and(|s| s.max_offset().y > px(0.)),
                "expected concise work body to overflow and scroll rather than shrink rows",
            );
            // Finished rows keep a frozen per-row clock in the same right-hand slot;
            // call-0 ran 1000ms -> 2000ms, so its frozen clock shows.
            assert!(
                window.try_find(("tool-elapsed", 0usize)).is_some(),
                "expected finished 1s row to keep its frozen clock",
            );
            assert!(
                window.try_find(("tool-elapsed", 32usize)).is_some(),
                "expected finished pending row to keep a frozen clock",
            );
            assert!(
                window.try_find(("tool-elapsed", 31usize)).is_none(),
                "expected untimed finished row to hide its clock",
            );
        });

        // Mobile/PWA viewport uses the mobile clearance (viewport_h - 120, floor 140).
        cx.simulate_resize(size(px(390.), px(520.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            app.update(cx, |view, cx| {
                view.ui_prefs.conversation_detail = ConversationDetail::Detailed;
                view.work_groups_open.clear();
                view.work_scrolls.clear();
                view.work_scroll_detached.clear();
                cx.notify();
            });
            window.render_frame(cx);
            window.click("work:1:0", cx);
            window.render_frame(cx);
            let viewport_h = f32::from(app.read(cx).chat_scroll.viewport_bounds().size.height);
            let expected_cap = (viewport_h - 120.).max(140.);
            let body = window.find("work-body-work:1:0").bounds();
            assert!(
                f32::from(body.size.height) <= expected_cap + 1.,
                "expected mobile work body height <= {expected_cap}, got {}",
                f32::from(body.size.height),
            );
            assert!(
                app.read(cx).work_scrolls.get("work:1:0").is_some_and(|s| s.max_offset().y > px(0.)),
                "expected mobile work body to overflow and scroll rather than shrink rows",
            );
        });
    }

    #[gpui::test]
    fn concise_mode_folds_live_thinking_until_expanded(cx: &mut TestAppContext) {
        use crate::ui_prefs::ConversationDetail;
        use kith_protocol::event::{AgentEvent, EventEnvelope, ItemDelta, ItemDone};
        use kith_protocol::ids::{EntryId, ItemId};

        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let sid = SessionId::new("s-concise-ticker");
        let snapshot = SessionSnapshot {
            id: sid.clone(),
            project_id: None,
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 1,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![Message::user_text("check")],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        cx.run_until_parked();

        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.ui_prefs.conversation_detail = ConversationDetail::Concise;
                cx.notify();
            });
            window.render_frame(cx);
        });

        let item_id = ItemId::new("i-concise-1");
        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(EventEnvelope {
                    session_id: sid.clone(),
                    seq: 2,
                    ts: 0,
                    event: AgentEvent::TurnStarted { turn: 1 },
                }),
            ))
            .unwrap();
        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(EventEnvelope {
                    session_id: sid.clone(),
                    seq: 0,
                    ts: 0,
                    event: AgentEvent::ItemDelta {
                        item_id: item_id.clone(),
                        delta: ItemDelta::Thinking { text: "Checking details".into() },
                    },
                }),
            ))
            .unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(app.read(cx).stream_groups_open.is_empty());
            assert!(window.try_find("work-body-work:1:0").is_none());
            assert!(window.try_find("thought-ticker").is_none());
            window.click("work:1:0", cx);
            window.render_frame(cx);
            assert!(window.try_find("thought-ticker").is_some());
            window.click("work:1:0", cx);
        });

        update_tx
            .unbounded_send((
                0,
                UiUpdate::Event(EventEnvelope {
                    session_id: sid,
                    seq: 3,
                    ts: 0,
                    event: AgentEvent::ItemCompleted {
                        item_id,
                        item: ItemDone::Message {
                            entry: EntryId::new("reply"),
                            message: Message::assistant(vec![
                                ContentBlock::Thinking {
                                    text: "Checking details".into(),
                                    origin: None,
                                    signature: None,
                                    encrypted: None,
                                },
                                ContentBlock::Text { text: "Answer".into() },
                            ]),
                        },
                    },
                }),
            ))
            .unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("thought-ticker").is_none());
            assert!(window.try_find(("thinking-body", 1usize)).is_none());
            window.click("work:1:0", cx);
            window.render_frame(cx);
            assert!(window.try_find(("thinking-row", 1usize)).is_some());
            assert!(window.try_find(("thinking-body", 1usize)).is_none());
            window.click(("thinking-row", 1usize), cx);
            window.render_frame(cx);
            assert!(window.try_find(("thinking-body", 1usize)).is_some());
        });

        // Detailed mode changes only the default openness: after its manual
        // overrides are cleared (as switching the setting does), a finished
        // stretch starts collapsed and manual toggles use the same structure.
        cx.update(|window, cx| {
            app.update(cx, |view, cx| {
                view.ui_prefs.conversation_detail = ConversationDetail::Detailed;
                view.stream_groups_open.clear();
                view.thinking_open.clear();
                view.work_scrolls.clear();
                view.work_groups_open.clear();
                view.work_scroll_detached.clear();
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("work-body-work:1:0").is_none());
            assert!(window.try_find(("thinking-body", 1usize)).is_none());
            window.click("work:1:0", cx);
            window.render_frame(cx);
            assert!(window.try_find("work-body-work:1:0").is_some());
            assert!(window.try_find(("thinking-row", 1usize)).is_some());
            assert!(window.try_find(("thinking-body", 1usize)).is_none());
            window.click("work:1:0", cx);
            window.render_frame(cx);
            assert!(window.try_find("work-body-work:1:0").is_none());
        });
    }

    #[gpui::test]
    fn conversation_edge_fades_track_scroll_position(cx: &mut TestAppContext) {
        use gpui_kit::{point, px};

        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let snapshot = SessionSnapshot {
            id: SessionId::new("s-chat-fades"),
            project_id: None,
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 1,
            generation: None,
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: (0..40).map(|i| Message::user_text(format!("message line {i}"))).collect(),
            message_timestamps: vec![],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        cx.run_until_parked();

        // Bottom: only top fade is shown.
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            let max_y = app.read(cx).chat_scroll.max_offset_for_scrollbar().y;
            assert!(max_y > px(0.), "expected conversation to overflow vertically");
            assert!(window.try_find("chat-top-fade").is_some());
            assert!(window.try_find("chat-bottom-fade").is_none());

            // Top: only bottom fade is shown.
            app.update(cx, |view, cx| {
                view.stick_bottom = false;
                view.chat_scroll.set_offset_from_scrollbar(point(px(0.), px(0.)));
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("chat-top-fade").is_none());
            assert!(window.try_find("chat-bottom-fade").is_some());

            // Middle: both fades are shown.
            app.update(cx, |view, cx| {
                view.chat_scroll.set_offset_from_scrollbar(point(px(0.), -max_y * 0.5));
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("chat-top-fade").is_some());
            assert!(window.try_find("chat-bottom-fade").is_some());
        });
    }

    #[gpui::test]
    fn scrolling_loads_older_history_and_reopening_resumes_the_cached_transcript(cx: &mut TestAppContext) {
        use crate::live::UiCmd;
        use gpui_kit::{ListOffset, px};
        use kith_protocol::event::{AgentEvent, EventEnvelope, ItemDelta, ItemDone};
        use kith_protocol::history::{HistoryCursor, HistoryPage};
        use kith_protocol::ids::{EntryId, ItemId};

        cx.update(gpui_kit::init);
        let (cmd_tx, mut cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let id = SessionId::new("cached-conversation");
        let cursor = HistoryCursor { leaf: EntryId::new("leaf"), before: 20, skipped_questions: 0 };
        let snapshot = SessionSnapshot {
            id: id.clone(),
            project_id: None,
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: Some(cursor.leaf.clone()),
            last_event_seq: 1,
            generation: None,
            truncated: true,
            history_cursor: Some(cursor.clone()),
            history_outline: vec![],
            todo_items: None,
            messages: (20..60).map(|index| Message::user_text(format!("message {index}"))).collect(),
            message_timestamps: vec![],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        cx.run_until_parked();
        while cmd_rx.try_recv().is_ok() {}
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            app.update(cx, |view, cx| {
                view.stick_bottom = false;
                view.chat_scroll.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.) });
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("history-jump-loading").is_some());
        });
        assert!(matches!(
            cmd_rx.try_recv(),
            Ok(UiCmd::LoadHistory { session, cursor: before, from: None }) if session == id && before == cursor
        ));
        update_tx
            .unbounded_send((
                0,
                UiUpdate::HistoryPage {
                    session: id.clone(),
                    cursor,
                    result: Ok(HistoryPage {
                        messages: (0..20).map(|index| Message::user_text(format!("message {index}"))).collect(),
                        message_timestamps: vec![],
                        truncated: false,
                        history_cursor: None,
                    }),
                },
            ))
            .unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("history-jump-loading").is_none());
            let view = app.read(cx);
            assert_eq!(view.transcript.messages.len(), 60);
            assert_eq!(view.transcript.messages[20].text(), "message 20");
            let top = view.chat_scroll.logical_scroll_top();
            assert_eq!(view.conversation_layout.rows[top.item_ix].key, crate::conversation::RowKey::User(20));
        });

        let item_id = ItemId::new("latest");
        for (seq, event) in [
            (
                2,
                AgentEvent::ItemCompleted {
                    item_id: item_id.clone(),
                    item: ItemDone::Message {
                        entry: EntryId::new("latest-entry"),
                        message: Message::user_text("new message"),
                    },
                },
            ),
            (3, AgentEvent::ItemDelta { item_id, delta: ItemDelta::Text { text: "partial reply".into() } }),
        ] {
            update_tx
                .unbounded_send((0, UiUpdate::Event(EventEnvelope { session_id: id.clone(), seq, ts: 0, event })))
                .unwrap();
        }
        cx.run_until_parked();
        cx.update(|_, cx| {
            app.update(cx, |view, cx| {
                view.open_session(SessionId::new("other"), cx);
                view.open_session(id.clone(), cx);
                assert_eq!(view.transcript.messages.len(), 61);
                assert_eq!(view.transcript.messages.last().unwrap().text(), "new message");
                assert!(view.transcript.draft.is_empty());
            });
        });
        assert!(std::iter::from_fn(|| cmd_rx.try_recv().ok()).any(|cmd| {
            matches!(cmd, UiCmd::Open { id: session, after: Some(resume), .. } if session == id && resume.seq == 2)
        }));
    }

    #[gpui::test]
    fn long_conversations_render_visible_rows_and_reuse_parsed_markdown(cx: &mut TestAppContext) {
        use gpui_kit::{ListOffset, px};

        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let mut messages = Vec::new();
        for index in 0..334 {
            messages.push(Message::user_text(format!("Question {index}")));
            messages.push(Message::assistant(vec![
                ContentBlock::Thinking {
                    text: "reasoning ".repeat(512),
                    origin: None,
                    signature: None,
                    encrypted: None,
                },
                ContentBlock::Text { text: format!("## Reply {index}\n\n`example`\n\n- one\n- two") },
            ]));
        }
        let snapshot = SessionSnapshot {
            id: SessionId::new("long-conversation"),
            project_id: None,
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 1,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages,
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            let view = app.read(cx);
            assert_eq!(view.transcript.messages.len(), 668);
            assert_eq!(view.chat_scroll.item_count(), 1002);
            assert!(view.markdown_cache.len() < 32, "initial render parsed too many replies");
            assert!(window.try_find(("assistant-reply", 1usize)).is_none());
            assert!(window.try_find(("assistant-reply", 667usize)).is_some());

            app.update(cx, |view, cx| {
                view.chat_scroll.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.) });
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find(("assistant-reply", 1usize)).is_some());
            assert!(window.try_find(("assistant-reply", 667usize)).is_none());
            let parsed = app.read(cx).markdown_cache[&(1, 1)].clone();
            app.update(cx, |view, cx| {
                view.scroll_to_bottom = true;
                cx.notify();
            });
            window.render_frame(cx);
            app.update(cx, |view, cx| {
                view.chat_scroll.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.) });
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(app.read(cx).markdown_cache[&(1, 1)].entity_id(), parsed.entity_id());
            assert!(app.read(cx).markdown_cache.len() < 64);
        });
    }

    #[gpui::test]
    fn conversation_shows_permanent_timestamps_and_date_dividers_only_when_timed(cx: &mut TestAppContext) {
        use time::{Date, Month, OffsetDateTime, Time, UtcOffset};

        cx.update(gpui_kit::init);
        let (cmd_tx, _cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let offset = crate::time_fmt::local_offset();
        let ts = |year, month, day, hour, min| {
            let dt = OffsetDateTime::new_in_offset(
                Date::from_calendar_date(year, month, day).unwrap(),
                Time::from_hms(hour, min, 0).unwrap(),
                offset,
            );
            (dt.unix_timestamp_nanos() / 1_000_000) as i64
        };
        let day1_u = ts(2026, Month::December, 24, 23, 50);
        let day1_a = ts(2026, Month::December, 24, 23, 55);
        let day2_u = ts(2026, Month::December, 25, 0, 10);
        let day2_a = ts(2026, Month::December, 25, 0, 12);
        let _ = UtcOffset::UTC;

        let sid = SessionId::new("s-timed-ui");
        let snapshot = SessionSnapshot {
            id: sid.clone(),
            project_id: None,
            title: Some("Timed chat".into()),
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 4,
            generation: None,
            messages: vec![
                Message::user_text("first day question"),
                Message::assistant(vec![ContentBlock::Text { text: "first day reply".into() }]),
                Message::user_text("second day question"),
                Message::assistant(vec![ContentBlock::Text { text: "second day reply".into() }]),
            ],
            message_timestamps: vec![day1_u, day1_a, day2_u, day2_a],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        let summary = SessionSummary {
            id: sid.clone(),
            project_id: None,
            title: Some("Timed chat".into()),
            title_generating: false,
            archived_at: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 4,
            created_at: day1_u,
            updated_at: day2_a,
        };

        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.sessions = vec![summary];
                view.current = Some(sid.clone());
                view.apply_update(0, UiUpdate::Snapshot(Box::new(snapshot)), window, cx);
            });
            window.render_frame(cx);
            assert!(window.try_find("date-divider-2026-12-24").is_some());
            assert!(window.try_find("date-divider-2026-12-25").is_some());
            for idx in 0..4usize {
                assert!(window.try_find(("message-time", idx)).is_some(), "missing message-time for {idx}");
            }

            // Clearing timestamps removes date dividers and per-message clock labels.
            app.update(cx, |view, cx| {
                view.transcript.message_timestamps = vec![0, 0, 0, 0];
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("date-divider-2026-12-24").is_none());
            assert!(window.try_find("date-divider-2026-12-25").is_none());
            for idx in 0..4usize {
                assert!(window.try_find(("message-time", idx)).is_none(), "unexpected message-time for {idx}");
            }
        });
        let _ = update_tx;
    }

    #[gpui::test]
    fn conversation_message_actions_support_fork_checkpoint_rewind_and_inline_edit(cx: &mut TestAppContext) {
        use crate::live::{UiCmd, UiUpdate};
        use crate::session_actions::DetailRequest;
        use kith_client::{EntrySummary, SessionSnapshot, SessionSummary};
        use kith_protocol::checkpoint::CheckpointSummary;
        use kith_protocol::ids::{CheckpointId, EntryId, SessionId};
        use kith_protocol::message::{ContentBlock, Message};

        cx.update(gpui_kit::init);
        let (cmd_tx, mut cmd_rx) = unbounded();
        let (_update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let sid = SessionId::new("s-actions");
        let summary = SessionSummary {
            id: sid.clone(),
            project_id: None,
            title: Some("Actions".into()),
            title_generating: false,
            archived_at: None,
            cwd: Some("/repo".into()),
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        };
        let snapshot = SessionSnapshot {
            id: sid.clone(),
            project_id: None,
            title: Some("Actions".into()),
            title_generating: false,
            cwd: Some("/repo".into()),
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: Some(EntryId::new("e2")),
            last_event_seq: 0,
            generation: None,
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            messages: vec![
                Message::user_text("first question"),
                Message::assistant(vec![ContentBlock::Text { text: "first answer".into() }]),
            ],
            message_timestamps: vec![1_766_534_400_000, 1_766_534_460_000],
            entries: vec![
                EntrySummary {
                    id: EntryId::new("e1"),
                    kind: "user".into(),
                    preview: "first question".into(),
                    text: "first question".into(),
                    created_at: 1_766_534_400_000,
                },
                EntrySummary {
                    id: EntryId::new("e2"),
                    kind: "assistant".into(),
                    preview: "first answer".into(),
                    text: "first answer".into(),
                    created_at: 1_766_534_460_000,
                },
            ],
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            todo_items: None,
            process_timings: Default::default(),
            shell_jobs: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
        };
        let cp = CheckpointSummary {
            id: CheckpointId::new("cp-1"),
            session_id: sid.clone(),
            turn: 1,
            entry_id: Some(EntryId::new("e1")),
            prompt_preview: "first question".into(),
            files: vec!["/repo/a.rs".into()],
            created_at: 1_766_534_400_000,
        };

        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.sessions = vec![summary];
                view.current = Some(sid.clone());
                view.apply_update(0, UiUpdate::Snapshot(Box::new(snapshot)), window, cx);
                view.apply_update(0, UiUpdate::Checkpoints(sid.clone(), vec![cp]), window, cx);
            });
            window.render_frame(cx);
            while cmd_rx.try_recv().is_ok() {}

            assert!(window.try_find("edit-message-0").is_some());
            assert!(window.try_find("fork-message-0").is_some());
            assert!(window.try_find("rewind-message-0").is_some());
            assert!(window.try_find("fork-message-1").is_some());

            // Forking from user message clones before e1 and prefills the prompt.
            window.click("fork-message-0", cx);
            let cmd = cmd_rx.try_recv().expect("fork command from user message");
            assert!(matches!(
                cmd,
                UiCmd::ForkSession {
                    ref from_entry,
                    before: true,
                    ref prompt,
                    ..
                } if *from_entry == Some(EntryId::new("e1")) && prompt.as_deref() == Some("first question")
            ));

            // Forking from assistant reply clones through e2 without prefill.
            window.click("fork-message-1", cx);
            let cmd = cmd_rx.try_recv().expect("fork command from assistant reply");
            assert!(matches!(
                cmd,
                UiCmd::ForkSession { ref from_entry, before: false, prompt: None, .. }
                    if *from_entry == Some(EntryId::new("e2"))
            ));

            // Clicking edit opens the inline editor with the optional rewind-and-send button.
            window.click("edit-message-0", cx);
            window.render_frame(cx);
            assert!(window.try_find(("user-edit-box", 0usize)).is_some());
            assert!(window.try_find("edit-message-rewind-send").is_some());
            window.click("edit-message-cancel", cx);
            window.render_frame(cx);
            assert!(window.try_find(("user-edit-box", 0usize)).is_none());

            // Submitting an edited message emits UiCmd::EditMessage and closes the editor.
            window.click("edit-message-0", cx);
            window.render_frame(cx);
            app.update(cx, |view, cx| {
                if let Some(edit) = &view.editing_message {
                    edit.input.update(cx, |state, cx| state.set_value("edited question", window, cx));
                }
            });
            window.render_frame(cx);
            window.click("edit-message-submit", cx);
            window.render_frame(cx);
            assert!(window.try_find(("user-edit-box", 0usize)).is_none());
            let cmd = cmd_rx.try_recv().expect("edit message command");
            assert!(matches!(
                cmd,
                UiCmd::EditMessage { ref entry_id, ref text, .. }
                    if *entry_id == EntryId::new("e1") && text == "edited question"
            ));

            // Clicking the message's rewind button opens a dry-run restore preview directly.
            window.click("rewind-message-0", cx);
            window.render_frame(cx);
            let cmd = cmd_rx.try_recv().expect("restore dry-run command");
            assert!(matches!(
                cmd,
                UiCmd::SessionDetails { request: DetailRequest::Restore { ref checkpoint, dry_run: true }, .. }
                    if *checkpoint == CheckpointId::new("cp-1")
            ));
        });
    }
}
