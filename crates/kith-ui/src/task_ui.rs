//! Shared presentation for task rows, tray previews and full task tabs.
use super::app::AppView;
use super::empty::empty_state;
use super::error_ui::selectable;
use super::i18n::t;
use super::tabs::TabKind;
use super::tasks::{ShellJobItem, SubagentRun, TaskRef, TaskStatus, elapsed_secs};
use super::tooltip::CaptionTooltipExt as _;
use super::transcript::Transcript;
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, Theme, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::event::{SubagentDetail, TodoItem, TodoStatus};
use kith_protocol::message::{ContentBlock, Role};

#[derive(Clone, Copy)]
pub(super) enum TaskItem<'a> {
    Shell(&'a ShellJobItem),
    Subagent(&'a SubagentRun),
    Todo(&'a TodoItem),
}

impl TaskRef {
    pub(super) fn tab(&self) -> TabKind {
        match self {
            Self::Shell(id) => TabKind::ShellJob(id.clone()),
            Self::Subagent(id) => TabKind::Subagent(id.clone()),
            Self::Todo(id) => TabKind::Todo(id.clone()),
        }
    }
}

impl<'a> TaskItem<'a> {
    fn find(transcript: &'a Transcript, kind: &TabKind) -> Option<Self> {
        match kind {
            TabKind::ShellJob(id) => transcript.shell_jobs.iter().find(|item| &item.job.id == id).map(Self::Shell),
            TabKind::Subagent(id) => transcript.subagents.iter().find(|run| &run.child == id).map(Self::Subagent),
            TabKind::Todo(id) => transcript.todos.iter().find(|item| &item.id == id).map(Self::Todo),
            _ => None,
        }
    }

    pub(super) fn key(self) -> TaskRef {
        match self {
            Self::Shell(item) => TaskRef::Shell(item.job.id.clone()),
            Self::Subagent(run) => TaskRef::Subagent(run.child.clone()),
            Self::Todo(item) => TaskRef::Todo(item.id.clone()),
        }
    }

    pub(super) fn ready(self) -> bool {
        !matches!(self, Self::Subagent(run) if run.child.as_str().starts_with("pending:"))
    }

    pub(super) fn running(self) -> bool {
        match self {
            Self::Shell(item) => item.status().is_running(),
            Self::Subagent(run) => run.status.is_running(),
            Self::Todo(_) => false,
        }
    }

    pub(super) fn elapsed(self) -> Option<u64> {
        let start = match self {
            Self::Shell(item) if self.running() => item.job.started_at,
            Self::Subagent(run) if self.running() => run.started_at,
            _ => return None,
        };
        Some(elapsed_secs(start, crate::time_fmt::now_ms()))
    }

    pub(super) fn label(self) -> String {
        let text = match self {
            Self::Shell(item) => &item.job.command,
            Self::Subagent(run) if run.task.trim().is_empty() => &run.name,
            Self::Subagent(run) => &run.task,
            Self::Todo(item) => &item.content,
        };
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    pub(super) fn icon(self, theme: &Theme) -> Icon {
        let icon = match self {
            Self::Shell(_) => IconName::SquareTerminal,
            Self::Subagent(_) => IconName::Bot,
            Self::Todo(_) => IconName::CircleCheck,
        };
        Icon::new(icon).size(px(tokens::ICON_SIZE_SMALL)).text_color(theme.kit().text_muted)
    }

    /// Leading icon for a row in the right-hand Tasks panel.
    /// Todos reflect status directly so the row does not repeat a trailing status label.
    pub(super) fn row_leading(self, theme: &Theme) -> AnyElement {
        match self {
            Self::Todo(item) => match item.status {
                TodoStatus::Completed => Icon::new(IconName::Check)
                    .size(px(tokens::ICON_SIZE_SMALL))
                    .text_color(theme.kit().text_muted)
                    .into_any_element(),
                TodoStatus::InProgress => Spinner::new().xsmall().color(theme.primary).into_any_element(),
                TodoStatus::Pending => div()
                    .flex_none()
                    .size(px(6.))
                    .mx(px(4.))
                    .rounded_full()
                    .bg(theme.kit().text_muted.opacity(0.5))
                    .into_any_element(),
            },
            Self::Shell(_) | Self::Subagent(_) => self.icon(theme).into_any_element(),
        }
    }

    pub(super) fn row_label_color(self, theme: &Theme) -> Hsla {
        match self {
            Self::Todo(item) if item.status == TodoStatus::Completed => theme.kit().text_muted,
            _ => theme.foreground,
        }
    }

    /// Compact trailing status indicator for a row in the right-hand Tasks panel.
    /// Shows text only when stopped or failed; running and completed stay icon-only.
    pub(super) fn row_trailing(self, theme: &Theme) -> Option<AnyElement> {
        let status = match self {
            Self::Todo(_) => return None,
            Self::Shell(item) => item.status(),
            Self::Subagent(run) => run.status,
        };
        match status {
            TaskStatus::Running => Some(Spinner::new().xsmall().color(theme.primary).into_any_element()),
            TaskStatus::Completed => Some(
                Icon::new(IconName::Check)
                    .size(px(tokens::ICON_SIZE_SMALL))
                    .text_color(theme.kit().text_faint)
                    .into_any_element(),
            ),
            TaskStatus::Failed => Some(
                div().flex_none().text_caption().text_color(theme.danger).child(t(status.key())).into_any_element(),
            ),
            TaskStatus::Stopped => Some(
                div()
                    .flex_none()
                    .text_caption()
                    .text_color(theme.kit().text_muted)
                    .child(t(status.key()))
                    .into_any_element(),
            ),
        }
    }

    pub(super) fn status(self, theme: &Theme) -> Div {
        let muted = theme.kit().text_muted;
        let (key, color) = match self {
            Self::Todo(item) => match item.status {
                TodoStatus::Pending => ("drawer-pending", muted),
                TodoStatus::InProgress => ("drawer-running", theme.primary),
                TodoStatus::Completed => ("drawer-done", theme.success_foreground),
            },
            Self::Shell(item) => status_label(item.status(), theme),
            Self::Subagent(run) => status_label(run.status, theme),
        };
        div().flex_none().text_ui_small().text_color(color).child(t(key))
    }

    pub(super) fn stop_button(self, id: impl Into<ElementId>, cx: &mut Context<AppView>) -> Option<Button> {
        if !self.running() || !self.ready() {
            return None;
        }
        let task = self.key();
        Some(
            Button::new(id)
                .ghost()
                .small()
                .icon(Icon::new(IconName::Square).text_color(cx.theme().danger))
                .caption_tooltip(t("task-stop"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    match &task {
                        TaskRef::Shell(id) => this.stop_shell_job(id.clone(), cx),
                        TaskRef::Subagent(child) => this.stop_subagent(child.clone(), cx),
                        TaskRef::Todo(_) => {}
                    }
                })),
        )
    }

    pub(super) fn open_button(self, id: impl Into<ElementId>, cx: &mut Context<AppView>) -> Option<Button> {
        if !self.ready() {
            return None;
        }
        let kind = self.key().tab();
        Some(
            Button::new(id)
                .small()
                .ghost()
                .icon(gpui_kit::assets::IconName::ArrowUpRight)
                .caption_tooltip(t("tab-open-diff"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.open_content(kind.clone(), cx);
                })),
        )
    }
}

fn status_label(status: TaskStatus, theme: &Theme) -> (&'static str, Hsla) {
    let color = match status {
        TaskStatus::Running => theme.primary,
        TaskStatus::Completed => theme.success_foreground,
        TaskStatus::Failed => theme.danger,
        TaskStatus::Stopped => theme.kit().text_muted,
    };
    (status.key(), color)
}

impl AppView {
    pub(super) fn render_task_tab(&self, kind: &TabKind, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(item) = TaskItem::find(&self.transcript, kind) else {
            return empty_state(IconName::CircleCheck, t("task-missing")).into_any_element();
        };
        self.task_view(item, false, window, cx)
    }

    pub(super) fn render_task_preview(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let key = self.expanded_task.as_ref()?;
        let item = TaskItem::find(&self.transcript, &key.tab());
        let Some(item) = item.filter(|item| item.running() || matches!(item, TaskItem::Todo(_))) else {
            self.expanded_task = None;
            return None;
        };
        Some(self.task_view(item, true, window, cx))
    }

    fn task_view(&self, item: TaskItem<'_>, inline: bool, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let compact = crate::mobile::state::is_compact_viewport(f32::from(window.viewport_size().width));
        let action = |button: Button| {
            button.when(compact, |button| {
                button.h(px(tokens::MOBILE_SMALL_BUTTON)).min_w(px(tokens::MOBILE_SMALL_BUTTON))
            })
        };
        let pad = if inline {
            tokens::SPACE_2
        } else if compact {
            tokens::SPACE_3
        } else {
            tokens::SPACE_5
        };
        let header_h = if inline && !compact { tokens::COMPOSER_TRAY_ROW_HEIGHT } else { tokens::TITLE_BAR_HEIGHT };
        let title = match item {
            TaskItem::Shell(_) => t("task-group-shell"),
            TaskItem::Subagent(run) => format!("{} · {}", t("task-group-subagents"), run.name).into(),
            TaskItem::Todo(_) => t("tray-todos"),
        };
        let header = h_flex()
            .id(if inline { "inline-task-header" } else { "full-task-header" })
            .test_support()
            .w_full()
            .min_w_0()
            .flex_none()
            .h(px(header_h))
            .px(px(pad))
            .gap(px(tokens::SPACE_2))
            .items_center()
            .border_b_1()
            .border_color(kit.border_muted)
            .when(inline, |row| {
                row.child(action(
                    Button::new("inline-task-close")
                        .ghost()
                        .small()
                        .icon(IconName::ChevronLeft)
                        .caption_tooltip(t("task-back"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.expanded_task = None;
                            cx.notify();
                        })),
                ))
            })
            .child(item.icon(&theme))
            .child(div().flex_1().min_w_0().truncate().text_ui_medium().child(title))
            .when_some(item.elapsed(), |row, secs| {
                row.child(super::prompt_cards::process_elapsed("task-detail-elapsed", secs, &theme))
            })
            .when_some(
                match item {
                    TaskItem::Shell(job) => job.job.exit_code,
                    _ => None,
                },
                |row, code| {
                    row.child(
                        div().flex_none().text_code(&theme).text_color(kit.text_muted).child(format!("exit {code}")),
                    )
                },
            )
            .child(item.status(&theme))
            .children(item.stop_button(if inline { "inline-task-stop" } else { "full-task-stop" }, cx).map(action))
            .when(inline, |row| row.children(item.open_button("inline-task-open", cx).map(action)));

        let mut body = v_flex()
            .w_full()
            .min_w_0()
            .p(px(pad))
            .gap(px(if inline { tokens::SPACE_2 } else { tokens::SPACE_5 }))
            .when(!inline && !matches!(item, TaskItem::Shell(_)), |col| {
                col.max_w(px(tokens::CONVERSATION_CONTENT_WIDTH + 2. * pad)).mx_auto()
            });
        match item {
            TaskItem::Todo(todo) => {
                body = body.child(
                    div().w_full().min_w_0().text_body().child(selectable("todo-content", todo.content.clone())),
                );
            }
            TaskItem::Shell(job) => {
                let command = div()
                    .w_full()
                    .min_w_0()
                    .text_code(&theme)
                    .child(selectable("task-command", job.job.command.clone()));
                let output = if job.output.trim().is_empty() {
                    div().text_ui_small().text_color(kit.text_muted).child(t("task-no-output")).into_any_element()
                } else {
                    div()
                        .w_full()
                        .min_w_0()
                        .text_code(&theme)
                        .child(selectable("shell-job-output", job.output.clone()))
                        .into_any_element()
                };
                body = body.child(section("task-command", command, inline, &theme)).child(section(
                    "task-output",
                    div()
                        .w_full()
                        .min_w_0()
                        .bg(kit.layer_02)
                        .when(!inline, |el| el.p(px(tokens::SPACE_3)).rounded(px(tokens::CARD_RADIUS)))
                        .child(output),
                    inline,
                    &theme,
                ));
            }
            TaskItem::Subagent(run) => {
                let detail = self.transcript.subagent_details.get(&run.child);
                let summary = detail
                    .and_then(|d| d.summary.as_deref())
                    .or(run.summary.as_deref())
                    .filter(|s| !s.trim().is_empty());
                if !run.task.trim().is_empty() {
                    body = body.child(section(
                        "task-instruction",
                        div().text_body().child(super::error_ui::selectable("task-prompt", run.task.clone())),
                        inline,
                        &theme,
                    ));
                }
                let steps = subagent_steps(detail, &run.task, summary, &theme);
                if !steps.is_empty() {
                    body = body.child(section(
                        "task-steps",
                        v_flex().w_full().min_w_0().gap(px(tokens::SPACE_2)).children(steps),
                        inline,
                        &theme,
                    ));
                } else if run.status.is_running() && summary.is_none() {
                    body =
                        body.child(div().text_ui_small().text_color(kit.text_muted).child(t("task-subagent-waiting")));
                }
                if let Some(text) = summary {
                    body = body.child(section(
                        "task-summary",
                        div().text_body().child(selectable("subagent-summary", text.to_owned())),
                        inline,
                        &theme,
                    ));
                }
            }
        }
        let viewport = window.viewport_size().height;
        let workspace = if compact {
            let visible = window.visual_viewport_bounds().size.height;
            let height = if visible > px(0.) { visible.min(viewport) } else { viewport };
            f32::from(height - crate::mobile::safe_area(window).top) - tokens::MOBILE_HEADER_HEIGHT
        } else {
            f32::from(viewport) - tokens::TITLE_BAR_HEIGHT
        };
        let max_height = (workspace * 0.35).clamp(0., tokens::TOOL_DETAIL_MAX_HEIGHT);
        let scroll = div()
            .id(SharedString::from(format!("task-body-{:?}", item.key())))
            .min_h_0()
            .min_w_0()
            .w_full()
            .when(inline, |el| el.max_h(px((max_height - header_h).max(0.))))
            .when(!inline, |el| el.flex_1())
            .overflow_y_scroll()
            .child(body);
        v_flex()
            .id(if inline { "inline-task-detail" } else { "full-task-detail" })
            .test_support()
            .w_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .when(!inline, |el| el.h_full())
            .child(header)
            .child(scroll)
            .into_any_element()
    }
}

fn section(label: &'static str, content: impl IntoElement, inline: bool, theme: &Theme) -> Div {
    v_flex()
        .w_full()
        .min_w_0()
        .gap(px(tokens::SPACE_1))
        .when(!inline || label == "task-summary", |col| {
            col.child(div().text_field_label().text_color(theme.kit().text_muted).child(t(label)))
        })
        .child(content)
}

fn subagent_steps(
    detail: Option<&SubagentDetail>,
    prompt: &str,
    summary: Option<&str>,
    theme: &Theme,
) -> Vec<AnyElement> {
    let mut steps = Vec::new();
    let Some(detail) = detail else { return steps };
    let last_text = detail
        .messages
        .iter()
        .rev()
        .filter(|message| message.role == Role::Assistant)
        .flat_map(|message| message.content.iter().rev())
        .find_map(|block| match block {
            ContentBlock::Text { text } if !text.trim().is_empty() => Some(text),
            _ => None,
        });
    for (index, block) in detail.messages.iter().flat_map(|m| &m.content).enumerate() {
        let step = match block {
            ContentBlock::Text { text } if !text.trim().is_empty() => {
                if (index == 0 && text.trim() == prompt.trim())
                    || (last_text.is_some_and(|last| std::ptr::eq(last, text))
                        && summary.map(str::trim) == Some(text.trim()))
                {
                    continue;
                }
                div().text_body().child(selectable("subagent-text", text.clone()))
            }
            ContentBlock::ToolUse { name, input, .. } => {
                let raw = input.to_string();
                let mut snippet = raw.chars().take(80).collect::<String>();
                if snippet.len() < raw.len() {
                    snippet.push('…');
                }
                h_flex()
                    .gap(px(tokens::SPACE_2))
                    .items_center()
                    .text_color(theme.kit().text_muted)
                    .child(div().flex_none().text_ui_small().child(name.clone()))
                    .child(div().flex_1().min_w_0().truncate().text_code(theme).child(snippet))
            }
            _ => continue,
        };
        steps.push(div().id(("task-step", index)).w_full().min_w_0().child(step).into_any_element());
    }
    steps
}
