//! Inline approval and question cards (K-173), thinking blocks, and the run status line (K-174).

use super::app::AppView;
use super::i18n::{t, t_args};
use super::live::UiCmd;
use super::run_status::{Phase, ThinkingView, thinking_view};
use super::tooltip::CaptionTooltipExt as _;
use super::transcript::{PromptCard, outcome_key, pending_hint_visible};
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::shimmer::ShimmerText;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_i18n::FluentValue;
use kith_protocol::event::PromptRecord;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

/// Key in `thinking_open` for the block still being written.
pub(super) const LIVE_THINKING: usize = usize::MAX;

/// Inter's default figures are proportional. Tabular numerals give every digit the same advance
/// width so process headings keep their geometry while the elapsed seconds tick.
static TABULAR_NUMERALS: LazyLock<FontFeatures> =
    LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".to_owned(), 1)])));

pub(super) fn process_elapsed(id: impl Into<ElementId>, secs: u64, theme: &gpui_kit::component::Theme) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .flex_none()
        .font_features(TABULAR_NUMERALS.clone())
        .text_ui_small()
        .text_color(theme.kit().text_muted)
        .child(t_args("run-elapsed", &[("secs", FluentValue::from(format!("{secs:02}")))]))
        .into_any_element()
}

/// Layout and animation state for the currently streaming thought.
#[derive(Default)]
pub(super) struct ThinkingTickerState {
    text: String,
    size: Option<Size<Pixels>>,
    offset: f32,
    elapsed: Option<Box<dyn Fn() -> f32>>,
}

struct ThinkingTickerText {
    child: AnyElement,
    state: Rc<RefCell<ThinkingTickerState>>,
}

impl Element for ThinkingTickerText {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut state = self.state.borrow_mut();
        let remaining = state.elapsed.as_ref().map_or(0., |elapsed| {
            let progress = (elapsed() / 0.18).min(1.);
            state.offset * (1. - progress).powi(2)
        });
        if cx.reduce_motion() {
            state.elapsed = None;
        } else if let Some(previous) = state.size {
            if previous.width == bounds.size.width && bounds.size.height > previous.height {
                // Keep at most one line of lag when several lines arrive at once.
                let line_height = f32::from(window.rem_size()) * tokens::BODY_LINE_HEIGHT / tokens::BASE_REM;
                state.offset = (remaining + f32::from(bounds.size.height - previous.height)).min(line_height);
                let clock = cx.background_executor().clone();
                let started = clock.now();
                state.elapsed = Some(Box::new(move || clock.now().saturating_duration_since(started).as_secs_f32()));
            } else if previous.width != bounds.size.width || bounds.size.height < previous.height {
                state.elapsed = None;
            }
        }
        state.size = Some(bounds.size);
        let offset = state.elapsed.as_ref().map_or(0., |elapsed| {
            let progress = (elapsed() / 0.18).min(1.);
            state.offset * (1. - progress).powi(2)
        });
        if offset > 0.01 {
            window.request_animation_frame();
        } else {
            state.elapsed = None;
        }
        drop(state);
        window.with_element_offset(point(px(0.), px(offset)), |window| {
            self.child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

fn format_memory_change(change: &kith_protocol::memory::MemoryChange) -> String {
    match change.op {
        kith_protocol::memory::MemoryChangeOp::Add => {
            format!("{} {}", t("memory-proposal-add"), change.content)
        }
        kith_protocol::memory::MemoryChangeOp::Update => format!(
            "{} {} → {}",
            t("memory-proposal-update"),
            change.previous.clone().unwrap_or_default(),
            change.content
        ),
        kith_protocol::memory::MemoryChangeOp::Delete => format!(
            "{} {}",
            t("memory-proposal-delete"),
            change.previous.clone().unwrap_or_else(|| change.content.clone())
        ),
    }
}

fn render_memory_change_row(
    id: Option<ElementId>,
    change: &kith_protocol::memory::MemoryChange,
    theme: &gpui_kit::component::Theme,
    kit: &crate::theme::KithTokens,
) -> AnyElement {
    let (label, color, text) = match change.op {
        kith_protocol::memory::MemoryChangeOp::Add => {
            (t("memory-proposal-add"), theme.success_foreground, change.content.clone())
        }
        kith_protocol::memory::MemoryChangeOp::Update => (
            t("memory-proposal-update"),
            kit.text_muted,
            format!("{} → {}", change.previous.clone().unwrap_or_default(), change.content),
        ),
        kith_protocol::memory::MemoryChangeOp::Delete => (
            t("memory-proposal-delete"),
            theme.danger,
            change.previous.clone().unwrap_or_else(|| change.content.clone()),
        ),
    };
    let badge = div()
        .flex_none()
        .h(rems(tokens::UI_LINE_HEIGHT / tokens::BASE_REM))
        .px(px(tokens::SPACE_1_5))
        .flex()
        .items_center()
        .rounded(px(tokens::BADGE_RADIUS))
        .border_1()
        .border_color(kit.border_muted)
        .bg(kit.layer_01)
        .text_caption()
        .text_color(color)
        .child(label);
    let row = h_flex()
        .w_full()
        .min_w_0()
        .min_h(px(tokens::QUESTION_OPTION_HEIGHT))
        .px(px(tokens::SPACE_3))
        .py(px(tokens::SPACE_2))
        .items_start()
        .gap(px(tokens::SPACE_2))
        .rounded(px(tokens::CONTROL_RADIUS))
        .border_1()
        .border_color(kit.border_muted)
        .bg(kit.layer_02)
        .overflow_hidden()
        .child(badge)
        .child(div().flex_1().min_w_0().text_ui().text_color(theme.foreground).whitespace_normal().child(text));
    match id {
        Some(id) => row.id(id).test_support().into_any_element(),
        None => row.into_any_element(),
    }
}

impl AppView {
    pub(super) fn render_prompt_card(
        &mut self,
        ix: usize,
        hover_only: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let header_height = if hover_only {
            tokens::TOOL_ROW_HEIGHT + tokens::SPACE_2
        } else {
            tokens::MOBILE_SMALL_BUTTON + tokens::SPACE_1
        };
        let card = self.transcript.prompts.get(ix)?.clone();
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let muted = |text: String| {
            div().w_full().min_w_0().text_ui().text_color(theme.kit().text_muted).whitespace_normal().child(text)
        };
        if let PromptCard::Resolved(PromptRecord::Permission { request, allowed, by, reply }) = &card {
            let record =
                PromptRecord::Permission { request: request.clone(), allowed: *allowed, by: *by, reply: reply.clone() };
            let (key, quoted) = outcome_key(&record);
            let outcome = match quoted {
                Some(text) => t_args(key, &[("text", FluentValue::from(text.as_str()))]),
                None => t(key),
            };
            let color = if *allowed { theme.success_foreground } else { theme.kit().text_muted };
            let summary = format!("{} · {}", request.tool, request.summary);
            let card_key = card.key();
            let expanded = self.resolved_prompts_open.contains(&card_key);
            let toggle_key = card_key.clone();
            let header = h_flex()
                .id(("resolved-permission-toggle", ix))
                .test_support()
                .w_full()
                .min_w_0()
                .h(px(header_height))
                .px(px(tokens::SPACE_3))
                .items_center()
                .gap(px(tokens::SPACE_2))
                .cursor_pointer()
                .when(!expanded, |row| row.rounded(px(tokens::CARD_RADIUS)))
                .when(expanded, |row| row.rounded_tl(px(tokens::CARD_RADIUS)).rounded_tr(px(tokens::CARD_RADIUS)))
                .hover(|row| row.bg(kit.overlay_hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.resolved_prompts_open.remove(&toggle_key) {
                        this.resolved_prompts_open.insert(toggle_key.clone());
                    }
                    cx.notify();
                }))
                .child(
                    Icon::new(if *allowed { IconName::Check } else { IconName::Close })
                        .size(px(tokens::ICON_SIZE_SMALL))
                        .text_color(color),
                )
                .child(div().flex_none().text_ui_medium().text_color(color).child(outcome))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_ui_small()
                        .text_color(kit.text_muted)
                        .child(summary.clone()),
                )
                .child(
                    Icon::new(if expanded { IconName::ChevronDown } else { IconName::ChevronRight })
                        .size(px(tokens::ICON_SIZE_SMALL))
                        .text_color(kit.text_muted),
                );
            let mut card_el = v_flex()
                .id(("inline-card", ix))
                .test_support()
                .w_full()
                .min_w_0()
                .rounded(px(tokens::CARD_RADIUS))
                .border_1()
                .border_color(kit.border_muted)
                .bg(kit.layer_01)
                .overflow_hidden()
                .child(header);
            if expanded {
                let mut details =
                    v_flex().w_full().min_w_0().gap_2().px(px(tokens::SPACE_3)).pb(px(tokens::SPACE_3)).child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_ui()
                            .text_color(theme.foreground)
                            .whitespace_normal()
                            .child(summary),
                    );
                if !request.resource.is_empty() {
                    details = details.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .px(px(tokens::SPACE_3))
                            .py(px(tokens::SPACE_2))
                            .rounded(px(tokens::CONTROL_RADIUS))
                            .border_1()
                            .border_color(kit.border_muted)
                            .bg(kit.layer_02)
                            .text_code(&theme)
                            .text_color(theme.foreground)
                            .whitespace_normal()
                            .child(request.resource.clone()),
                    );
                }
                card_el = card_el.child(details);
            }
            return Some(card_el.into_any_element());
        }
        if let PromptCard::Resolved(PromptRecord::Memory { proposal, accepted }) = &card {
            let record = PromptRecord::Memory { proposal: proposal.clone(), accepted: *accepted };
            let (key, quoted) = outcome_key(&record);
            let outcome = match quoted {
                Some(text) => t_args(key, &[("text", FluentValue::from(text.as_str()))]),
                None => t(key),
            };
            let color = if *accepted { theme.success_foreground } else { theme.kit().text_muted };
            let formatted: Vec<String> = proposal.changes.iter().map(format_memory_change).collect();
            let summary = match formatted.first() {
                Some(first) if formatted.len() > 1 => format!("{first} (+{})", formatted.len() - 1),
                Some(first) => first.clone(),
                None => String::new(),
            };
            let card_key = card.key();
            let expanded = self.resolved_prompts_open.contains(&card_key);
            let toggle_key = card_key.clone();
            let header = h_flex()
                .id(("resolved-memory-toggle", ix))
                .test_support()
                .w_full()
                .min_w_0()
                .h(px(header_height))
                .px(px(tokens::SPACE_3))
                .items_center()
                .gap(px(tokens::SPACE_2))
                .cursor_pointer()
                .when(!expanded, |row| row.rounded(px(tokens::CARD_RADIUS)))
                .when(expanded, |row| row.rounded_tl(px(tokens::CARD_RADIUS)).rounded_tr(px(tokens::CARD_RADIUS)))
                .hover(|row| row.bg(kit.overlay_hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.resolved_prompts_open.remove(&toggle_key) {
                        this.resolved_prompts_open.insert(toggle_key.clone());
                    }
                    cx.notify();
                }))
                .child(
                    Icon::new(if *accepted { IconName::Check } else { IconName::Close })
                        .size(px(tokens::ICON_SIZE_SMALL))
                        .text_color(color),
                )
                .child(div().flex_none().text_ui_medium().text_color(color).child(outcome))
                .child(div().flex_1().min_w_0().truncate().text_ui_small().text_color(kit.text_muted).child(summary))
                .child(
                    Icon::new(if expanded { IconName::ChevronDown } else { IconName::ChevronRight })
                        .size(px(tokens::ICON_SIZE_SMALL))
                        .text_color(kit.text_muted),
                );
            let mut card_el = v_flex()
                .id(("inline-card", ix))
                .test_support()
                .w_full()
                .min_w_0()
                .rounded(px(tokens::CARD_RADIUS))
                .border_1()
                .border_color(kit.border_muted)
                .bg(kit.layer_01)
                .overflow_hidden()
                .child(header);
            if expanded {
                let mut details = v_flex().w_full().min_w_0().gap_2().px(px(tokens::SPACE_3)).pb(px(tokens::SPACE_3));
                for change in &proposal.changes {
                    details = details.child(render_memory_change_row(None, change, &theme, &kit));
                }
                card_el = card_el.child(details);
            }
            return Some(card_el.into_any_element());
        }
        let (icon, title, body) = match &card {
            PromptCard::Permission(request) => {
                let form = self.approval.clone().filter(|form| form.read(cx).request.id == request.id);
                let body = match form {
                    Some(form) => form.into_any_element(),
                    None => v_flex()
                        .w_full()
                        .min_w_0()
                        .gap_1()
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_ui()
                                .text_color(theme.foreground)
                                .whitespace_normal()
                                .child(request.summary.clone()),
                        )
                        .child(muted(t("prompt-queued").to_string()))
                        .into_any_element(),
                };
                (gpui_kit::assets::IconName::ShieldQuestionMark, t("permission-title"), body)
            }
            PromptCard::Memory(proposal) => {
                let proposal_id = proposal.id.clone();
                let session = self.current.clone();
                let mut change_rows = v_flex().w_full().min_w_0().gap_2();
                for (change_ix, change) in proposal.changes.iter().enumerate() {
                    change_rows = change_rows.child(render_memory_change_row(
                        Some(("memory-change", ix * 100 + change_ix).into()),
                        change,
                        &theme,
                        &kit,
                    ));
                }
                let changes_scroll = self.card_scrolls.entry(format!("memory-changes:{ix}")).or_default().clone();
                let changes = gpui_kit::base::ScrollBounce::new(
                    ("memory-changes-bounce", ix),
                    &changes_scroll,
                    div()
                        .id(("memory-changes", ix))
                        .track_scroll(&changes_scroll)
                        .w_full()
                        .min_w_0()
                        .max_h(px(tokens::QUESTION_PROMPT_MAX_HEIGHT))
                        .overflow_y_scroll()
                        .child(change_rows),
                );
                let mut body = v_flex().w_full().min_w_0().gap_3().child(changes);
                if let Some(session) = session {
                    let accept_id = proposal_id.clone();
                    let decline_id = proposal_id.clone();
                    let accept_session = session.clone();
                    body = body.child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                super::settings::action_button(Button::new(("memory-proposal-accept", ix)))
                                    .primary()
                                    .label(t("memory-proposal-accept"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let _ = this.cmd_tx.unbounded_send(UiCmd::ResolveMemoryProposal {
                                            session: accept_session.clone(),
                                            id: accept_id.clone(),
                                            accepted: true,
                                        });
                                        cx.notify();
                                    })),
                            )
                            .child(
                                super::settings::action_button(Button::new(("memory-proposal-decline", ix)))
                                    .label(t("memory-proposal-decline"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let _ = this.cmd_tx.unbounded_send(UiCmd::ResolveMemoryProposal {
                                            session: session.clone(),
                                            id: decline_id.clone(),
                                            accepted: false,
                                        });
                                        cx.notify();
                                    })),
                            ),
                    );
                }
                (gpui_kit::assets::IconName::Brain, t("memory-proposal-title"), body.into_any_element())
            }
            PromptCard::Question(question) => {
                let form = self.question.clone().filter(|form| form.read(cx).question.id == question.id);
                let body = match form {
                    Some(form) => form.into_any_element(),
                    None => v_flex()
                        .w_full()
                        .min_w_0()
                        .gap_1()
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_ui()
                                .text_color(theme.foreground)
                                .whitespace_normal()
                                .child(question.question.clone()),
                        )
                        .child(muted(t("prompt-queued").to_string()))
                        .into_any_element(),
                };
                (gpui_kit::assets::IconName::MessageSquare, t("question-title"), body)
            }
            PromptCard::Resolved(record @ PromptRecord::Question { question, .. }) => {
                let (key, quoted) = outcome_key(record);
                let outcome = match quoted {
                    Some(answer_text) => h_flex()
                        .id(("resolved-question-outcome", ix))
                        .test_support()
                        .w_full()
                        .min_w_0()
                        .min_h(px(tokens::QUESTION_OPTION_HEIGHT))
                        .px(px(tokens::SPACE_3))
                        .py(px(tokens::SPACE_2))
                        .items_start()
                        .gap(px(tokens::SPACE_2))
                        .rounded(px(tokens::CONTROL_RADIUS))
                        .border_1()
                        .border_color(kit.border_muted)
                        .bg(kit.layer_02)
                        .overflow_hidden()
                        .child(
                            h_flex()
                                .flex_none()
                                .h(rems(tokens::UI_LINE_HEIGHT / tokens::BASE_REM))
                                .px(px(tokens::SPACE_1_5))
                                .items_center()
                                .gap(px(tokens::SPACE_1))
                                .rounded(px(tokens::BADGE_RADIUS))
                                .border_1()
                                .border_color(kit.border_muted)
                                .bg(kit.layer_01)
                                .child(
                                    Icon::new(IconName::Check)
                                        .size(px(tokens::UI_CAPTION_SIZE))
                                        .text_color(theme.success_foreground),
                                )
                                .child(div().text_caption().text_color(theme.success_foreground).child(t(key))),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_ui()
                                .text_color(theme.foreground)
                                .whitespace_normal()
                                .child(answer_text),
                        )
                        .into_any_element(),
                    None => h_flex()
                        .id(("resolved-question-outcome", ix))
                        .test_support()
                        .w_full()
                        .min_w_0()
                        .items_start()
                        .gap(px(tokens::SPACE_1_5))
                        .child(
                            div()
                                .flex_none()
                                .h(rems(tokens::UI_LINE_HEIGHT / tokens::BASE_REM))
                                .flex()
                                .items_center()
                                .child(
                                    Icon::new(IconName::Close)
                                        .size(px(tokens::ICON_SIZE_SMALL))
                                        .text_color(kit.text_muted),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_ui_small()
                                .text_color(kit.text_muted)
                                .whitespace_normal()
                                .child(t(key)),
                        )
                        .into_any_element(),
                };
                let body = v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(px(tokens::SPACE_2))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_ui()
                            .text_color(theme.foreground)
                            .whitespace_normal()
                            .child(question.question.clone()),
                    )
                    .child(outcome)
                    .into_any_element();
                (gpui_kit::assets::IconName::MessageSquare, t("question-title"), body)
            }
            PromptCard::Resolved(_) => return None,
        };
        Some(
            v_flex()
                .id(("inline-card", ix))
                .test_support()
                .w_full()
                .min_w_0()
                .gap(px(tokens::SPACE_2))
                .p(px(tokens::SPACE_3))
                .rounded(px(tokens::CARD_RADIUS))
                .border_1()
                .border_color(kit.border_muted)
                .bg(kit.layer_01)
                .overflow_hidden()
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap(px(tokens::SPACE_1_5))
                        .child(Icon::new(icon).size(px(tokens::ICON_SIZE_SMALL)).text_color(kit.text_muted))
                        .child(
                            div()
                                .text_ui_small()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(kit.text_muted)
                                .child(title),
                        ),
                )
                .child(body)
                .into_any_element(),
        )
    }

    /// A block of thinking text: full, a ticker window, or one folded line the owner can open.
    pub(super) fn render_thinking(
        &mut self,
        key: usize,
        text: String,
        live: bool,
        secs: Option<u64>,
        hover_only: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let display = kith_protocol::config::ThinkingDisplay::Ticker;
        let opened = self.thinking_open.contains(&key);
        let view = thinking_view(display, live, opened);
        let label = if live { t("run-thinking") } else { t("thinking-done-short") };
        let foldable = !live && display != kith_protocol::config::ThinkingDisplay::Expanded;
        let group: SharedString = format!("thinking-{key}").into();
        let title: AnyElement = if live && view != ThinkingView::Collapsed {
            ShimmerText::new(label.clone()).text_ui().text_color(theme.kit().text_muted).into_any_element()
        } else {
            div().text_ui().text_color(theme.kit().text_muted).child(label).into_any_element()
        };
        let row = h_flex()
            .h(px(if hover_only { tokens::TOOL_ROW_HEIGHT } else { tokens::MOBILE_SMALL_BUTTON }))
            .w_full()
            .min_w_0()
            .items_center()
            .gap(px(tokens::SPACE_2))
            .px(px(tokens::SPACE_2))
            .rounded(px(tokens::CONTROL_RADIUS))
            .child(
                Icon::new(gpui_kit::assets::IconName::Brain)
                    .size(px(tokens::ICON_SIZE_SMALL))
                    .text_color(kit.text_muted),
            )
            .child(title)
            .when_some(secs, |row, secs| row.child(process_elapsed(("thinking-elapsed", key), secs, &theme)))
            .child(div().flex_1())
            .children(foldable.then(|| {
                div()
                    .opacity(if view == ThinkingView::Collapsed && hover_only { 0. } else { 1. })
                    .group_hover(group.clone(), |this| this.opacity(1.))
                    .child(
                        Icon::new(if view == ThinkingView::Collapsed {
                            IconName::ChevronRight
                        } else {
                            IconName::ChevronDown
                        })
                        .size(px(tokens::ICON_SIZE_SMALL))
                        .text_color(theme.kit().text_muted),
                    )
            }));
        let header = if foldable {
            row.id(("thinking-row", key))
                .test_support()
                .group(group)
                .cursor_pointer()
                .hover(|this| this.bg(kit.overlay_hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.thinking_open.remove(&key) {
                        this.thinking_open.insert(key);
                    }
                    cx.notify();
                }))
                .into_any_element()
        } else {
            row.into_any_element()
        };
        let mut block = v_flex().w_full().min_w_0().gap(px(tokens::SPACE_1)).child(header);
        match view {
            ThinkingView::Collapsed => {}
            ThinkingView::Full => {
                let body = div()
                    .id(("thinking-body", key))
                    .test_support()
                    .w_full()
                    .pl(px(tokens::TOOL_DETAIL_INDENT))
                    .border_l_1()
                    .border_color(theme.border)
                    .text_body()
                    .text_color(theme.kit().text_muted)
                    .whitespace_normal()
                    .child(text);
                block = block.child(body);
            }
            ThinkingView::Ticker => {
                block = block.child(self.render_thinking_ticker(key, text, cx));
            }
        }
        block.into_any_element()
    }

    /// Fixed-height scrolling window with top and bottom edge fades for live thinking text.
    pub(super) fn render_thinking_ticker(&mut self, key: usize, text: String, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let body = div()
            .id(("thinking-body", key))
            .test_support()
            .w_full()
            .pl(px(tokens::TOOL_DETAIL_INDENT))
            .border_l_1()
            .border_color(theme.border)
            .text_body()
            .text_color(theme.kit().text_muted)
            .whitespace_normal()
            .child(text.clone());
        let state = self.thinking_ticker.get_or_insert_with(Default::default).clone();
        {
            let mut state = state.borrow_mut();
            if !text.starts_with(&state.text) {
                *state = ThinkingTickerState::default();
            }
            state.text = text;
        }
        let ticker_body = ThinkingTickerText { child: body.flex_none().into_any_element(), state };
        let fade_height = rems(tokens::THINKING_TICKER_HEIGHT / 3. / tokens::BASE_REM);
        let fade_color = theme.background;
        div()
            .id("thought-ticker")
            .test_support()
            .relative()
            .h(rems(tokens::THINKING_TICKER_HEIGHT / tokens::BASE_REM))
            .overflow_hidden()
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .py(rems(tokens::THINKING_TICKER_FADE_HEIGHT / 2. / tokens::BASE_REM))
                    .child(ticker_body),
            )
            .child(div().absolute().top_0().left_0().right_0().h(fade_height).bg(linear_gradient(
                180.,
                linear_color_stop(fade_color, 0.),
                linear_color_stop(fade_color.opacity(0.), 1.),
            )))
            .child(div().absolute().bottom_0().left_0().right_0().h(fade_height).bg(linear_gradient(
                180.,
                linear_color_stop(fade_color.opacity(0.), 0.),
                linear_color_stop(fade_color, 1.),
            )))
            .into_any_element()
    }

    /// Inline status while a model request has no thinking or tool row yet, or while compacting.
    pub(super) fn render_process_activity(&self, hover_only: bool, cx: &App) -> Option<AnyElement> {
        let phase = self.run_status.phase.clone()?;
        let label = match &phase {
            Phase::Working => t("run-working"),
            Phase::Thinking => t("run-thinking"),
            Phase::Responding => t("run-responding"),
            Phase::Tool(name) => t_args("run-tool", &[("tool", FluentValue::from(name.as_str()))]),
            Phase::WaitingApproval => t("run-waiting-approval"),
            Phase::WaitingAnswer => t("run-waiting-answer"),
            Phase::Compacting => t("run-compacting"),
            Phase::Retrying => t("run-retrying"),
        };
        let timings = &self.transcript.process_timings;
        let secs = if phase == Phase::Compacting {
            self.run_status.elapsed_secs()
        } else {
            timings.model.map_or_else(
                || self.run_status.elapsed_secs(),
                |span| {
                    let (start, end) = span.bounds(timings.now_ms);
                    end.saturating_sub(start) as u64 / 1000
                },
            )
        };
        Some(
            h_flex()
                .id("process-activity")
                .test_support()
                .w_full()
                .min_w_0()
                .h(px(if hover_only { tokens::TOOL_ROW_HEIGHT } else { tokens::MOBILE_SMALL_BUTTON }))
                .px(px(tokens::SPACE_2))
                .gap(px(tokens::SPACE_2))
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(ShimmerText::new(label).text_ui().text_color(cx.theme().kit().text_muted)),
                )
                .child(process_elapsed("activity-elapsed", secs, cx.theme()))
                .into_any_element(),
        )
    }

    pub(super) fn render_chat_indicator(&self, scrolled_up: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        if !scrolled_up {
            return None;
        }
        let count = self.transcript.prompts.iter().filter(|card| card.is_pending()).count();
        let pending = pending_hint_visible(
            count,
            f32::from(self.chat_scroll.scroll_px_offset_for_scrollbar().y),
            f32::from(self.chat_scroll.max_offset_for_scrollbar().y),
        );
        let detail = if pending {
            Some(
                div()
                    .id("chat-pending-indicator")
                    .test_support()
                    .text_ui_small()
                    .text_color(theme.warning_foreground)
                    .child(t_args("prompt-pending", &[("count", FluentValue::from(count))]))
                    .into_any_element(),
            )
        } else {
            None
        };
        let show_label = !pending;
        let content = h_flex()
            .items_center()
            .min_w_0()
            .gap(px(tokens::SPACE_2))
            .when_some(detail, |row, detail| {
                row.child(detail).child(div().w(px(1.)).h(px(tokens::ICON_SIZE_SMALL)).bg(theme.border))
            })
            .child(Icon::new(IconName::ArrowDown).size(px(tokens::ICON_SIZE_SMALL)))
            .when(show_label, |row| row.child(t("chat-jump-latest")));
        Some(
            Button::new("chat-jump-latest")
                .custom(
                    ButtonCustomVariant::new(cx)
                        .color(theme.border)
                        .foreground(theme.foreground)
                        .hover(kit.layer_02)
                        .active(kit.layer_03),
                )
                .small()
                .h(px(tokens::COMPOSER_TRIGGER_HEIGHT))
                .max_w_full()
                .px(px(tokens::SPACE_3))
                .rounded(px(tokens::RADIUS_PILL))
                .border_1()
                .border_color(kit.border_muted)
                .bg(kit.composer_fill)
                .shadow_sm()
                .block_mouse_except_scroll()
                .accessibility_label(t("chat-jump-latest"))
                .when(!show_label, |button| button.caption_tooltip(t("chat-jump-latest")))
                .child(content)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.stick_bottom = true;
                    this.scroll_to_bottom = true;
                    cx.notify();
                }))
                .into_any_element(),
        )
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::LIVE_THINKING;
    use crate::app::AppView;
    use crate::live::{UiCmd, UiUpdate};
    use crate::run_status::Phase;
    use crate::transcript::PromptCard;
    use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
    use gpui_kit as gpui;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};
    use kith_client::SessionSnapshot;
    use kith_protocol::config::ThinkingDisplay;
    use kith_protocol::event::{AgentEvent, EventEnvelope, ItemDelta, PromptRecord, ResolvedBy, UserQuestion};
    use kith_protocol::ids::{ItemId, PermissionRequestId, ProjectId, QuestionId, SessionId, ToolCallId};
    use kith_protocol::message::{ContentBlock, Message};
    use kith_protocol::permission::{PermissionMode, PermissionReply, PermissionRequest, Risk};

    fn request(id: &str) -> PermissionRequest {
        PermissionRequest {
            id: PermissionRequestId::new(id),
            session_id: SessionId::new("s1"),
            tool_call_id: ToolCallId::new(format!("t-{id}")),
            tool: "shell".into(),
            action: "shell.exec".into(),
            resource: "cargo test".into(),
            risk: Risk::Exec,
            protected: false,
            summary: "Run cargo test".into(),
            subagent: None,
        }
    }

    fn tool_calls(ids: &[&str]) -> Message {
        Message::assistant(
            ids.iter()
                .map(|id| ContentBlock::ToolUse {
                    id: ToolCallId::new(format!("t-{id}")),
                    name: "shell".into(),
                    input: serde_json::json!({}),
                })
                .collect(),
        )
    }

    fn snapshot(status: &str, pending: Vec<PermissionRequest>, resolved: Vec<PromptRecord>) -> SessionSnapshot {
        SessionSnapshot {
            id: SessionId::new("s1"),
            project_id: Some(ProjectId::new("p1")),
            title: None,
            title_generating: false,
            cwd: None,
            model: None,
            permission_mode: PermissionMode::Ask,
            status: status.into(),
            leaf_entry_id: None,
            last_event_seq: 1,
            generation: None,
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: pending,
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: resolved,
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
        }
    }

    fn event(seq: u64, event: AgentEvent) -> UiUpdate {
        UiUpdate::Event(EventEnvelope { session_id: SessionId::new("s1"), seq, ts: 0, event })
    }

    type TestWindow<'a> =
        (Entity<AppView>, &'a mut VisualTestContext, UnboundedSender<(u64, UiUpdate)>, UnboundedReceiver<UiCmd>);

    fn open(cx: &mut TestAppContext) -> TestWindow<'_> {
        cx.update(gpui_kit::init);
        let (cmd_tx, cmd_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let Some(app) = app else { panic!("test window did not create the application view") };
        (app, cx, update_tx, cmd_rx)
    }

    #[gpui::test]
    fn approvals_render_inline_and_collapse_after_resolving(cx: &mut TestAppContext) {
        let (app, cx, update_tx, mut cmd_rx) = open(cx);
        let earlier = PromptRecord::Question {
            question: UserQuestion {
                id: QuestionId::new("q0"),
                session_id: SessionId::new("s1"),
                question: "Which crate?".into(),
                options: vec![],
                allow_free_text: true,
            },
            answer: Some("kith-ui".into()),
        };
        let mut session = snapshot("waiting_permission", vec![request("r1"), request("r2")], vec![earlier]);
        session.messages.push(tool_calls(&["r1", "r2"]));
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(session)))).unwrap();
        cx.run_until_parked();
        while cmd_rx.try_recv().is_ok() {}

        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            // The form sits in the conversation, not in a dialog.
            assert!(!window.has_active_dialog(cx));
            assert!(window.try_find("once").is_some());
            assert_eq!(app.read(cx).transcript.prompts.len(), 3);
            let view = app.read(cx);
            assert!(!view.transcript.prompts[0].is_pending());
            assert_eq!(view.approval.as_ref().unwrap().read(cx).request.id, PermissionRequestId::new("r1"));
            assert_eq!(view.run_status.phase, Some(Phase::WaitingApproval));
            window.click("once", cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
        match cmd_rx.try_recv().unwrap() {
            UiCmd::Resolve { id, reply, .. } => {
                assert_eq!(id, PermissionRequestId::new("r1"));
                assert_eq!(reply, PermissionReply::AllowOnce);
            }
            other => panic!("expected Resolve, got {other:?}"),
        }

        update_tx
            .unbounded_send((
                0,
                event(
                    2,
                    AgentEvent::PermissionResolved {
                        request_id: PermissionRequestId::new("r1"),
                        tool_call_id: None,
                        allowed: true,
                        by: ResolvedBy::Human,
                        reply: Some(PermissionReply::AllowOnce),
                    },
                ),
            ))
            .unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("once").is_some());
            let view = app.read(cx);
            assert_eq!(view.transcript.prompts.len(), 3);
            assert!(matches!(
                &view.transcript.prompts[1],
                PromptCard::Resolved(PromptRecord::Permission { reply: Some(PermissionReply::AllowOnce), .. })
            ));
            // The resolved card folds itself; its detail is one click away.
            assert!(view.resolved_prompts_open.is_empty());
            assert!(window.try_find(("resolved-permission-toggle", 1usize)).is_some());
            // The next open approval takes input in its own card.
            assert_eq!(view.approval.as_ref().unwrap().read(cx).request.id, PermissionRequestId::new("r2"));
            window.click(("resolved-permission-toggle", 1usize), cx);
            window.render_frame(cx);
            assert!(app.read(cx).resolved_prompts_open.contains("p:r1"));
            window.click(("resolved-permission-toggle", 1usize), cx);
            window.render_frame(cx);
            assert!(app.read(cx).resolved_prompts_open.is_empty());
        });
    }

    #[gpui::test]
    fn consecutive_resolved_permissions_use_stream_spacing(cx: &mut TestAppContext) {
        let (_app, cx, updates, _commands) = open(cx);
        let resolved = ["r1", "r2"]
            .into_iter()
            .map(|id| {
                let mut request = request(id);
                request.tool_call_id = ToolCallId::new("t-r1");
                PromptRecord::Permission {
                    request,
                    allowed: true,
                    by: ResolvedBy::Human,
                    reply: Some(PermissionReply::AllowOnce),
                }
            })
            .collect();
        let mut session = snapshot("idle", vec![], resolved);
        session.messages.push(tool_calls(&["r1", "r2"]));
        updates.unbounded_send((0, UiUpdate::Snapshot(Box::new(session)))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            let first = window.find(("inline-card", 0usize)).bounds();
            let second = window.find(("inline-card", 1usize)).bounds();
            assert_eq!(second.top() - first.bottom(), gpui_kit::px(crate::theme::tokens::RHYTHM_S));
        });
    }

    #[gpui::test]
    fn unmatched_resolved_cards_do_not_follow_later_messages(cx: &mut TestAppContext) {
        let (_app, cx, updates, _commands) = open(cx);
        let resolved = ["r1", "r2"]
            .into_iter()
            .map(|id| PromptRecord::Permission {
                request: request(id),
                allowed: true,
                by: ResolvedBy::Human,
                reply: Some(PermissionReply::AllowOnce),
            })
            .collect();
        let mut session = snapshot("waiting_permission", vec![request("r3")], resolved);
        session.messages = vec![
            tool_calls(&["r1"]),
            Message::user_text("A later turn"),
            Message::assistant(vec![ContentBlock::Text { text: "Latest reply".into() }]),
        ];
        updates.unbounded_send((0, UiUpdate::Snapshot(Box::new(session)))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(("resolved-permission-toggle", 0usize)).is_some());
            assert!(window.try_find(("resolved-permission-toggle", 1usize)).is_none());
            assert!(window.try_find("once").is_some());
        });
    }

    #[gpui::test]
    fn standard_width_aligns_messages_and_composer(cx: &mut TestAppContext) {
        use gpui_kit::{px, size};
        let (app, cx, updates, _commands) = open(cx);
        let mut session = snapshot("idle", vec![], vec![]);
        session.messages.push(kith_protocol::message::Message::user_text("Hello"));
        updates.unbounded_send((0, UiUpdate::Snapshot(Box::new(session)))).unwrap();
        cx.simulate_resize(size(px(1600.), px(900.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            let column = window.find("conversation-column").bounds();
            let composer = window.find("composer").bounds();
            assert_eq!(column.left(), composer.left());
            assert_eq!(column.size.width, px(832.));
            assert_eq!(composer.size.width, column.size.width);
            assert_eq!(window.find("composer-input-frame").bounds().size.width, px(760.));
            app.update(cx, |view, cx| {
                view.set_conversation_width(kith_protocol::config::ConversationWidth::Full, window, cx)
            });
            window.render_frame(cx);
            let pane = window.find("conversation-pane").bounds();
            let input = window.find("composer-input-frame").bounds();
            let message = window.find(("history-message", 0usize)).bounds();
            assert!(input.size.width > column.size.width);
            assert_eq!(input.left() - pane.left(), px(36.));
            assert_eq!(pane.right() - input.right(), px(36.));
            assert_eq!(message.left(), input.left());
            assert_eq!(message.right(), input.right());
        });
    }

    #[gpui::test]
    fn history_visibility_tracks_pane_width_without_changing_padding(cx: &mut TestAppContext) {
        use gpui_kit::{px, size};
        use kith_protocol::message::Message;
        let (app, cx, updates, _commands) = open(cx);
        let mut session = snapshot("idle", vec![], vec![]);
        session.messages = vec![Message::user_text("one"), Message::user_text("two")];
        updates.unbounded_send((0, UiUpdate::Snapshot(Box::new(session)))).unwrap();
        cx.run_until_parked();
        cx.update(|_, cx| {
            app.update(cx, |view, cx| {
                view.sidebar_open = true;
                cx.notify();
            })
        });
        cx.simulate_resize(size(px(1000.), px(800.)));
        cx.run_until_parked();
        let chrome_width = cx.update(|window, cx| {
            window.render_frame(cx);
            f32::from(px(1000.) - window.find("conversation-pane").bounds().size.width)
        });
        for pane_width in [640., 639., 772.] {
            cx.simulate_resize(size(px(pane_width + chrome_width), px(800.)));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.render_frame(cx);
                let pane = window.find("conversation-pane").bounds();
                assert!((pane.size.width - px(pane_width)).abs() <= px(1.));
                assert_eq!(window.try_find(("history-tick", 0usize)).is_some(), pane_width >= 640.);
                for row in
                    [window.find("composer-input-frame").bounds(), window.find(("history-message", 0usize)).bounds()]
                {
                    assert_eq!(row.left() - pane.left(), px(36.));
                    assert_eq!(pane.right() - row.right(), px(36.));
                }
            });
        }
        cx.simulate_resize(size(px(772.), px(800.)));
        for open in [true, false] {
            cx.update(|_, cx| {
                app.update(cx, |view, cx| {
                    view.sidebar_open = open;
                    cx.notify();
                })
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.render_frame(cx);
                assert_eq!(window.find("conversation-pane").bounds().size.width < px(640.), open);
                assert_eq!(window.try_find(("history-tick", 0usize)).is_none(), open);
            });
        }
    }

    #[gpui::test]
    fn history_preview_reserves_a_full_question_line_above_multiline_output(cx: &mut TestAppContext) {
        use gpui_kit::px;
        use kith_protocol::message::{ContentBlock, Message};
        let (_app, cx, updates, _commands) = open(cx);
        let mut session = snapshot("idle", vec![], vec![]);
        session.messages = vec![
            Message::user_text("你再试试看"),
            Message::assistant(vec![ContentBlock::Text {
                text: "还是没有权限。\n\n```\n$ example\nerror: unable to create file\nmore output\nmore output\n```"
                    .into(),
            }]),
            Message::user_text("下一条"),
        ];
        updates.unbounded_send((0, UiUpdate::Snapshot(Box::new(session)))).unwrap();
        cx.simulate_resize(gpui_kit::size(px(1200.), px(900.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            window.hover(("history-tick", 0usize), cx);
            window.render_frame(cx);
            let question = window.find("history-question").bounds();
            let answer = window.find("history-answer").bounds();
            let card = window.find("history-preview").bounds();
            assert!(question.size.height >= px(20.), "question height: {:?}", question.size.height);
            assert!(answer.top() >= question.bottom());
            assert!(answer.size.height <= px(60.));
            assert!(answer.bottom() <= card.bottom() - px(10.));
        });
    }

    #[gpui::test]
    fn history_ticks_preview_and_jump_to_a_virtualized_message(cx: &mut TestAppContext) {
        use gpui_kit::px;
        use kith_protocol::message::{ContentBlock, Message};
        let (app, cx, updates, _commands) = open(cx);
        let mut session = snapshot("idle", vec![], vec![]);
        for i in 0..20 {
            session.messages.push(Message::user_text("same"));
            session
                .messages
                .push(Message::assistant(vec![ContentBlock::Text { text: format!("reply {i}").repeat(i + 1) }]));
        }
        updates.unbounded_send((0, UiUpdate::Snapshot(Box::new(session)))).unwrap();
        cx.simulate_resize(gpui_kit::size(px(1200.), px(900.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            assert!(window.try_find(("history-tick", 1usize)).is_none());
            window.hover(("history-tick", 6usize), cx);
            window.render_frame(cx);
            assert!(window.try_find("history-preview").is_some());
            window.click(("history-tick", 6usize), cx);
            window.render_frame(cx);
            let view = app.read(cx);
            let top =
                window.find(("history-message", 6usize)).bounds().top() - view.chat_scroll.viewport_bounds().top();
            assert!((top - px(16.)).abs() <= px(1.), "top: {top:?}");
            assert!(!view.stick_bottom);
            assert!(window.try_find("chat-jump-latest").is_some());
            window.click("chat-jump-latest", cx);
            window.render_frame(cx);
            assert!(app.read(cx).stick_bottom);
        });
    }

    #[gpui::test]
    fn paginated_history_rail_previews_and_jumps_to_unloaded_prompts(cx: &mut TestAppContext) {
        use gpui_kit::px;
        use kith_protocol::history::{HistoryCursor, HistoryPage, HistoryPrompt};
        use kith_protocol::ids::EntryId;
        use kith_protocol::message::{ContentBlock, Message};

        let (app, cx, updates, mut commands) = open(cx);
        let cursor = HistoryCursor { leaf: EntryId::new("leaf"), before: 4, skipped_questions: 0 };
        let mut session = snapshot("idle", vec![], vec![]);
        session.leaf_entry_id = Some(cursor.leaf.clone());
        session.truncated = true;
        session.history_cursor = Some(cursor.clone());
        session.history_outline = vec![
            HistoryPrompt { message_index: 0, question: "first".into(), answer: "reply 1".into() },
            HistoryPrompt { message_index: 2, question: "second".into(), answer: "reply 2".into() },
        ];
        let long_reply = (0..40).map(|i| format!("reply 3 line {i}")).collect::<Vec<_>>().join("\n\n");
        session.messages =
            vec![Message::user_text("third"), Message::assistant(vec![ContentBlock::Text { text: long_reply }])];
        updates.unbounded_send((0, UiUpdate::Snapshot(Box::new(session)))).unwrap();
        cx.simulate_resize(gpui_kit::size(px(1200.), px(900.)));
        cx.run_until_parked();
        while commands.try_recv().is_ok() {}

        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            assert!(window.try_find(("history-tick", 0usize)).is_some());
            assert!(window.try_find(("history-tick", 2usize)).is_some());
            assert!(window.try_find(("history-tick", 4usize)).is_some());
            window.hover(("history-tick", 2usize), cx);
            window.render_frame(cx);
            assert!(window.try_find("history-preview").is_some());
            window.click(("history-tick", 2usize), cx);
            window.render_frame(cx);
            assert!(window.try_find("history-jump-loading").is_some());
        });
        assert!(matches!(
            commands.try_recv(),
            Ok(UiCmd::LoadHistory { session, cursor: before, from: Some(2) })
                if session == SessionId::new("s1") && before == cursor
        ));
        let next_cursor = HistoryCursor { leaf: cursor.leaf.clone(), before: 2, skipped_questions: 0 };
        updates
            .unbounded_send((
                0,
                UiUpdate::HistoryPage {
                    session: SessionId::new("s1"),
                    cursor,
                    result: Ok(HistoryPage {
                        messages: vec![
                            Message::user_text("second"),
                            Message::assistant(vec![ContentBlock::Text { text: "reply 2".into() }]),
                        ],
                        truncated: true,
                        history_cursor: Some(next_cursor),
                    }),
                },
            ))
            .unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("history-jump-loading").is_none());
            let view = app.read(cx);
            assert_eq!(
                view.transcript.history_outline.iter().map(|entry| entry.message_index).collect::<Vec<_>>(),
                vec![0]
            );
            let top =
                window.find(("history-message", 0usize)).bounds().top() - view.chat_scroll.viewport_bounds().top();
            assert!((top - px(16.)).abs() <= px(1.), "top: {top:?}");
            assert!(!view.stick_bottom);
        });
        assert!(commands.try_recv().is_err());
    }

    #[gpui::test]
    fn scrolling_up_shows_navigation_without_moving_the_composer(cx: &mut TestAppContext) {
        let (app, cx, updates, _commands) = open(cx);
        let mut session = snapshot("running", vec![], vec![]);
        session.messages = (0..40).map(|i| kith_protocol::message::Message::user_text(format!("line {i}"))).collect();
        updates.unbounded_send((0, UiUpdate::Snapshot(Box::new(session)))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            let composer = window.find("composer").bounds();
            assert!(window.try_find("process-activity").is_some());
            assert!(window.try_find("chat-jump-latest").is_none());
            app.update(cx, |view, cx| {
                view.chat_scroll.set_offset_from_scrollbar(Default::default());
                view.stick_bottom = false;
                cx.notify();
            });
            window.render_frame(cx);
            let jump_el = window.find("chat-jump-latest");
            let jump = jump_el.bounds();
            assert_eq!(jump_el.label(), Some(crate::i18n::t("chat-jump-latest").as_ref()));
            assert!(jump_el.description().is_none());
            assert!(window.try_find("chat-pending-indicator").is_none());
            let clearance = window.find("chat-indicator-clearance").bounds();
            assert_eq!(jump.top() - clearance.top(), gpui_kit::px(12.));
            assert_eq!(composer.top() - jump.bottom(), gpui_kit::px(8.));
            assert_eq!(window.find("composer").bounds(), composer);
            window.click("chat-jump-latest", cx);
            window.render_frame(cx);
            assert!(app.read(cx).stick_bottom);
            assert!(window.try_find("chat-jump-latest").is_none());
            assert!(window.try_find("process-activity").is_some());
        });
    }

    #[gpui::test]
    fn elapsed_seconds_do_not_change_the_process_timer_width(cx: &mut TestAppContext) {
        let (app, cx, updates, _commands) = open(cx);
        updates.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot("running", vec![], vec![]))))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            let mut widths = Vec::new();
            for secs in [0, 5, 9, 10, 11, 59, 99] {
                app.update(cx, |view, cx| {
                    view.run_status.elapsed_ms = secs * 1000;
                    cx.notify();
                });
                window.render_frame(cx);
                widths.push(window.find("activity-elapsed").bounds().size.width);
            }
            assert!(widths.windows(2).all(|pair| pair[0] == pair[1]), "process timer resized: {widths:?}");
        });
    }

    #[gpui::test]
    fn pending_approval_and_question_remain_visible_in_history_navigation(cx: &mut TestAppContext) {
        let (app, cx, updates, _commands) = open(cx);
        let mut session = snapshot("waiting_permission", vec![request("r1")], vec![]);
        session.pending_questions.push(UserQuestion {
            id: QuestionId::new("q1"),
            session_id: SessionId::new("s1"),
            question: "Continue?".into(),
            options: vec![],
            allow_free_text: true,
        });
        session.messages = (0..40).map(|i| Message::user_text(format!("line {i}"))).collect();
        updates.unbounded_send((0, UiUpdate::Snapshot(Box::new(session)))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            assert!(window.try_find("chat-jump-latest").is_none());
            app.update(cx, |view, cx| {
                view.chat_scroll.set_offset_from_scrollbar(Default::default());
                view.stick_bottom = false;
                cx.notify();
            });
            window.render_frame(cx);
            let jump = window.find("chat-jump-latest").bounds();
            assert!(jump.contains(&window.find("chat-pending-indicator").bounds().center()));
            assert!(window.try_find("process-activity").is_none());
            window.click("chat-jump-latest", cx);
            window.render_frame(cx);
            assert!(app.read(cx).stick_bottom);
            assert!(window.try_find("chat-jump-latest").is_none());
        });
    }

    #[gpui::test]
    fn jump_button_omits_redundant_tooltip_and_blocks_pointer_behind_it(cx: &mut TestAppContext) {
        use gpui_kit::{ListOffset, px};
        use kith_protocol::message::{ContentBlock, Message, Role};
        let (app, cx, updates, _commands) = open(cx);
        let mut session = snapshot("idle", vec![], vec![]);
        session.messages = (0..15).map(|i| Message::user_text(format!("top {i}"))).collect();
        let thinking_ix = session.messages.len();
        session.messages.push(Message {
            role: Role::Assistant,
            content: vec![
                ContentBlock::Thinking { text: "reasoning".into(), origin: None, signature: None, encrypted: None },
                ContentBlock::Text { text: "reply".into() },
            ],
        });
        session.messages.extend((0..30).map(|i| Message::user_text(format!("bottom {i}"))));
        updates.unbounded_send((0, UiUpdate::Snapshot(Box::new(session)))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            app.update(cx, |view, cx| {
                let item_ix = view.conversation_layout.rows.iter().position(|row| {
                    matches!(&row.body, crate::conversation::RowBody::Work(work) if work.parts.iter().any(|part| {
                        matches!(part, crate::conversation::WorkPart::Thinking { message, .. } if *message == thinking_ix)
                    }))
                }).unwrap();
                view.chat_scroll.scroll_to(ListOffset { item_ix: item_ix.saturating_sub(4), offset_in_item: px(0.) });
                view.stick_bottom = false;
                cx.notify();
            });
            window.render_frame(cx);
            let jump = window.find("chat-jump-latest");
            assert!(jump.description().is_none());
            let jump_center = jump.bounds().center();
            // Thinking now lives inside the collapsed work block; open it first.
            if window.try_find(("thinking-row", thinking_ix)).is_none()
                && let Some(key) = app
                    .read(cx)
                    .conversation_layout
                    .rows
                    .iter()
                    .find_map(|row| match &row.body {
                        crate::conversation::RowBody::Work(work)
                            if work.parts.iter().any(|part| {
                                matches!(part, crate::conversation::WorkPart::Thinking { message, .. } if *message == thinking_ix)
                            }) =>
                        {
                            Some(work.key.clone())
                        }
                        _ => None,
                    })
            {
                window.click(gpui_kit::SharedString::from(key.clone()), cx);
                window.render_frame(cx);
            }
            let row_center = window.find(("thinking-row", thinking_ix)).bounds().center();
            let shift = jump_center.y - row_center.y;
            app.update(cx, |view, cx| {
                view.chat_scroll.scroll_by(-shift);
                view.stick_bottom = false;
                cx.notify();
            });
            window.render_frame(cx);
            let jump_bounds = window.find("chat-jump-latest").bounds();
            let row_bounds = window.find(("thinking-row", thinking_ix)).bounds();
            assert!(row_bounds.contains(&jump_bounds.center()));
            window.click("chat-jump-latest", cx);
            window.render_frame(cx);
            assert!(app.read(cx).stick_bottom);
            assert!(app.read(cx).thinking_open.is_empty());
        });
    }

    #[gpui::test]
    fn inline_process_and_thinking_follow_the_turn(cx: &mut TestAppContext) {
        let (app, cx, update_tx, _cmd_rx) = open(cx);
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot("idle", vec![], vec![]))))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            app.update(cx, |view, _| view.ui_prefs.thinking_display = ThinkingDisplay::Expanded);
            window.activate_window();
            window.render_frame(cx);
            assert!(!app.read(cx).run_status.is_running());
        });

        let item = ItemId::new("i1");
        for (seq, update) in [
            (2, AgentEvent::TurnStarted { turn: 1 }),
            (
                0,
                AgentEvent::ItemDelta {
                    item_id: item.clone(),
                    delta: ItemDelta::Thinking { text: "Read the file".into() },
                },
            ),
        ] {
            update_tx.unbounded_send((0, event(seq, update))).unwrap();
        }
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            let view = app.read(cx);
            assert_eq!(view.run_status.phase, Some(Phase::Thinking));
            assert_eq!(view.transcript.thinking, "Read the file");
            assert!(window.try_find("thought-ticker").is_some());
            assert!(window.try_find(("thinking-elapsed", LIVE_THINKING)).is_some());
            assert!(window.try_find("chat-jump-latest").is_none());
            // A live ticker cannot fold yet.
            assert!(window.try_find(("thinking-row", LIVE_THINKING)).is_none());
        });

        update_tx
            .unbounded_send((
                0,
                event(0, AgentEvent::ItemDelta { item_id: item, delta: ItemDelta::Text { text: "Done".into() } }),
            ))
            .unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(app.read(cx).run_status.phase, Some(Phase::Responding));
            assert!(window.try_find("process-activity").is_none());
            // The live thinking row renders inside the unified work block, which
            // is collapsed while responding; open the block to reach the row.
            if window.try_find(("thinking-row", LIVE_THINKING)).is_none()
                && let Some(key) = app.read(cx).conversation_layout.rows.iter().find_map(|row| match &row.body {
                    crate::conversation::RowBody::Work(work) => Some(work.key.clone()),
                    _ => None,
                })
            {
                window.click(gpui_kit::SharedString::from(key.clone()), cx);
                window.render_frame(cx);
            }
            assert!(window.try_find(("thinking-elapsed", LIVE_THINKING)).is_some());
            assert!(window.try_find(("thinking-row", LIVE_THINKING)).is_some());
            assert!(window.try_find(("thinking-body", LIVE_THINKING)).is_none());
            window.click(("thinking-row", LIVE_THINKING), cx);
            window.render_frame(cx);
            assert!(app.read(cx).thinking_open.contains(&LIVE_THINKING));
            assert!(window.try_find(("thinking-body", LIVE_THINKING)).is_some());
        });

        update_tx
            .unbounded_send((
                0,
                event(3, AgentEvent::TurnFinished { reason: kith_protocol::event::StopReason::EndTurn }),
            ))
            .unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(!app.read(cx).run_status.is_running());
            assert!(window.try_find("process-activity").is_none());
        });
    }

    #[gpui::test]
    fn long_resolved_question_answer_wraps_inside_card(cx: &mut TestAppContext) {
        use gpui_kit::{px, size};
        use kith_protocol::message::{Role, ToolResultStatus};
        let (app, cx, update_tx, _cmd_rx) = open(cx);
        let long_answer =
            format!("先做 1/2/3（压缩、预压缩、缓存头、SW），其余拆成新任务（{}）", "K-263-details/".repeat(20));
        let resolved = PromptRecord::Question {
            question: UserQuestion {
                id: QuestionId::new("q-long"),
                session_id: SessionId::new("s1"),
                question: "你想怎么拆分这个任务？".into(),
                options: vec![],
                allow_free_text: true,
            },
            answer: Some(long_answer.clone()),
        };
        let mut session = snapshot("idle", vec![], vec![resolved]);
        let call = ToolCallId::new("ask-long");
        session.messages = vec![
            Message::assistant(vec![ContentBlock::ToolUse {
                id: call.clone(),
                name: "ask_user".into(),
                input: serde_json::json!({"question": "你想怎么拆分这个任务？"}),
            }]),
            Message {
                role: Role::User,
                content: vec![ContentBlock::tool_result(call, long_answer, ToolResultStatus::Ok)],
            },
        ];
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(session)))).unwrap();
        cx.run_until_parked();

        for width in [1400., 390.] {
            cx.simulate_resize(size(px(width), px(800.)));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.activate_window();
                app.update(cx, |view, cx| {
                    view.sidebar_open = false;
                    cx.notify();
                });
                window.render_frame(cx);
                let column = window.find("conversation-column").bounds();
                let card = window.find(("inline-card", 0usize)).bounds();
                let outcome = window.find(("resolved-question-outcome", 0usize)).bounds();
                assert!(
                    card.right() <= column.right() + px(0.5),
                    "card right {} > column right {} at width {width}",
                    f32::from(card.right()),
                    f32::from(column.right()),
                );
                assert!(
                    outcome.right() <= card.right() + px(0.5),
                    "outcome right {} > card right {} at width {width}",
                    f32::from(outcome.right()),
                    f32::from(card.right()),
                );
            });
        }
    }

    #[gpui::test]
    fn resolved_memory_card_renders_change_summary_and_expands(cx: &mut TestAppContext) {
        use crate::conversation::RowKey;
        use kith_client::EntrySummary;
        use kith_protocol::ids::EntryId;
        use kith_protocol::memory::{MemoryChange, MemoryChangeOp, MemoryProposal, MemoryProposalReason, MemoryScope};
        let (app, cx, update_tx, _cmd_rx) = open(cx);
        let entry = EntryId::new("reply-before-memory");
        let proposal = MemoryProposal {
            id: "mem-1".into(),
            session_id: SessionId::new("s1"),
            reason: MemoryProposalReason::Turn,
            after_entry: Some(entry.clone()),
            changes: vec![
                MemoryChange {
                    op: MemoryChangeOp::Add,
                    id: None,
                    scope: MemoryScope::Project,
                    content: "Prefer unified inline diffs".into(),
                    previous: None,
                    tags: vec![],
                },
                MemoryChange {
                    op: MemoryChangeOp::Update,
                    id: Some("m0".into()),
                    scope: MemoryScope::Global,
                    content: "Keep docs concise".into(),
                    previous: Some("Old note".into()),
                    tags: vec![],
                },
            ],
        };
        let resolved = PromptRecord::Memory { proposal, accepted: true };
        let mut snap = snapshot("idle", vec![], vec![resolved]);
        snap.messages = vec![
            Message::user_text("Remember this"),
            Message::assistant(vec![ContentBlock::Text { text: "First reply".into() }]),
            Message::user_text("Next question"),
        ];
        snap.entries =
            vec![EntrySummary { id: entry, kind: "assistant".into(), preview: String::new(), text: String::new() }];
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snap)))).unwrap();
        cx.run_until_parked();

        cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            let rows = &app.read(cx).conversation_layout.rows;
            assert_eq!(rows[1].key, RowKey::Reply(1, 0));
            assert_eq!(rows[2].key, RowKey::Prompt("m:mem-1".into()));
            assert_eq!(rows[3].key, RowKey::User(2));
            assert!(window.try_find(("resolved-memory-toggle", 0usize)).is_some());
            assert!(app.read(cx).resolved_prompts_open.is_empty());
            window.click(("resolved-memory-toggle", 0usize), cx);
            window.render_frame(cx);
            assert!(app.read(cx).resolved_prompts_open.contains("m:mem-1"));
            window.click(("resolved-memory-toggle", 0usize), cx);
            window.render_frame(cx);
            assert!(app.read(cx).resolved_prompts_open.is_empty());
        });
    }

    #[gpui::test]
    fn pending_memory_card_matches_question_card_layout_and_submits(cx: &mut TestAppContext) {
        use gpui_kit::{px, size};
        use kith_protocol::memory::{MemoryChange, MemoryChangeOp, MemoryProposal, MemoryProposalReason, MemoryScope};

        let (app, cx, update_tx, mut cmd_rx) = open(cx);
        let proposal = MemoryProposal {
            id: "mem-pending".into(),
            session_id: SessionId::new("s1"),
            reason: MemoryProposalReason::Turn,
            after_entry: None,
            changes: vec![
                MemoryChange {
                    op: MemoryChangeOp::Add,
                    id: None,
                    scope: MemoryScope::Project,
                    content: format!("Keep prompt card styles aligned across views: {}", "detail/".repeat(16)),
                    previous: None,
                    tags: vec![],
                },
                MemoryChange {
                    op: MemoryChangeOp::Update,
                    id: Some("m1".into()),
                    scope: MemoryScope::Global,
                    content: "Use concise verbs".into(),
                    previous: Some("Old wording".into()),
                    tags: vec![],
                },
                MemoryChange {
                    op: MemoryChangeOp::Delete,
                    id: Some("m2".into()),
                    scope: MemoryScope::Global,
                    content: String::new(),
                    previous: Some("Remove obsolete note".into()),
                    tags: vec![],
                },
            ],
        };
        let mut snap = snapshot("idle", vec![], vec![]);
        snap.pending_memory_proposals = vec![proposal];
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snap)))).unwrap();
        cx.simulate_resize(size(px(390.), px(800.)));
        cx.run_until_parked();
        while cmd_rx.try_recv().is_ok() {}

        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.sidebar_open = false;
                cx.notify();
            });
            window.render_frame(cx);
            let column = window.find("conversation-column").bounds();
            let card = window.find(("inline-card", 0usize)).bounds();
            let change = window.find(("memory-change", 0usize)).bounds();
            assert!(card.right() <= column.right() + px(0.5));
            assert!(change.right() <= card.right() + px(0.5));
            window.click(("memory-proposal-accept", 0usize), cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();

        match cmd_rx.try_recv().unwrap() {
            UiCmd::ResolveMemoryProposal { session, id, accepted } => {
                assert_eq!(session, SessionId::new("s1"));
                assert_eq!(id, "mem-pending");
                assert!(accepted);
            }
            other => panic!("expected ResolveMemoryProposal, got {other:?}"),
        }
    }
}
