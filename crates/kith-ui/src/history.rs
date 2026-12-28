use super::app::AppView;
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use gpui_kit::InteractiveElement as _;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::*;
use kith_protocol::history::{HistoryPrompt, reply_preview, summary_excerpt};

#[derive(Default)]
pub(super) struct History {
    hovered: Option<(usize, Pixels)>,
    scroll: ScrollHandle,
    active: Option<usize>,
}

impl History {
    pub(super) fn clear_hover(&mut self) {
        self.hovered = None;
    }
}

enum HistoryTick<'a> {
    Unloaded(&'a HistoryPrompt),
    Loaded { message_index: usize, local_index: usize, item_ix: usize },
}

impl HistoryTick<'_> {
    fn message_index(&self) -> usize {
        match self {
            Self::Unloaded(entry) => entry.message_index,
            Self::Loaded { message_index, .. } => *message_index,
        }
    }
}

impl AppView {
    pub(super) fn render_history(&mut self, indices: &[(usize, usize)], cx: &mut Context<Self>) -> Option<AnyElement> {
        let base = self.conversation_layout.base;
        let unloaded: Vec<&HistoryPrompt> =
            self.transcript.history_outline.iter().filter(|entry| entry.message_index < base).collect();
        let unloaded_count = unloaded.len();
        let mut ticks: Vec<HistoryTick<'_>> = unloaded.into_iter().map(HistoryTick::Unloaded).collect();
        ticks.extend(indices.iter().map(|&(local_index, item_ix)| HistoryTick::Loaded {
            message_index: base + local_index,
            local_index,
            item_ix,
        }));
        let history = &mut self.history;
        let bounds = self.chat_scroll.viewport_bounds();
        if ticks.len() < 2 || bounds.size.width < px(tokens::HISTORY_MIN_WIDTH) {
            history.active = None;
            history.hovered = None;
            return None;
        }
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let active = if let Some(target) = self.pending_history_jump
            && let Some(ordinal) = ticks.iter().position(|tick| tick.message_index() == target)
        {
            ordinal
        } else if self.stick_bottom {
            ticks.len() - 1
        } else {
            let top = self.chat_scroll.logical_scroll_top().item_ix;
            (unloaded_count + indices.iter().rposition(|&(_, row)| row <= top).unwrap_or(0)).min(ticks.len() - 1)
        };
        if history.active != Some(active) {
            history.active = Some(active);
            history.scroll.scroll_to_item(active);
        }
        let hover = history.hovered.map(|(index, _)| index);
        let rail_width = px(if hover.is_some() { 32. } else { 24. });
        let mut rail =
            v_flex().id("history-rail").w(rail_width).max_h_full().overflow_y_scroll().track_scroll(&history.scroll);
        for (ordinal, tick_entry) in ticks.iter().enumerate() {
            let message_index = tick_entry.message_index();
            let loaded_item = match tick_entry {
                HistoryTick::Loaded { item_ix, .. } => Some(*item_ix),
                HistoryTick::Unloaded(_) => None,
            };
            let distance = hover.map(|i| i.abs_diff(ordinal)).unwrap_or(usize::MAX);
            let emphasized = distance == 0 || (hover.is_none() && ordinal == active);
            let width = match distance {
                0 => 22.,
                1 => 18.,
                2 => 13.,
                _ if emphasized => 14.,
                _ => 7.,
            };
            let color = if emphasized { theme.foreground } else { theme.kit().text_muted.opacity(0.42) };
            let tick = div()
                .id(("history-tick", message_index))
                .test_support()
                .w_full()
                .h(px(12.))
                .flex_none()
                .flex()
                .items_center()
                .pl(px(8.))
                .cursor_pointer()
                .on_hover(cx.listener(move |this, over, window, cx| {
                    if *over {
                        let y = window.mouse_position().y - this.chat_scroll.viewport_bounds().top();
                        this.history.hovered = Some((ordinal, y));
                    } else if this.history.hovered.is_some_and(|(i, _)| i == ordinal) {
                        this.history.hovered = None;
                    }
                    cx.notify();
                }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(item_ix) = loaded_item {
                        this.stick_bottom = false;
                        this.scroll_to_bottom = false;
                        this.pending_history_jump = None;
                        this.history_autoload_paused = item_ix <= 1;
                        this.chat_scroll.scroll_to(ListOffset { item_ix, offset_in_item: px(0.) });
                        this.history.hovered = None;
                        cx.notify();
                    } else {
                        this.jump_to_history(message_index, window, cx);
                    }
                }))
                .child(div().flex_none().h(px(2.)).w(px(width)).bg(color));
            rail = rail.child(tick);
        }
        let mut layer = div()
            .absolute()
            .left_0()
            .top_0()
            .bottom_0()
            .w(rail_width)
            .py(px(12.))
            .flex()
            .flex_col()
            .justify_center()
            .child(gpui_kit::base::ScrollBounce::new("history-rail-bounce", &history.scroll, rail));
        if let Some((ordinal, y)) = history.hovered
            && let Some(tick_entry) = ticks.get(ordinal)
        {
            let (question, answer, timestamp) = match tick_entry {
                HistoryTick::Unloaded(entry) => {
                    (entry.question.clone(), entry.answer.clone(), (entry.created_at > 0).then_some(entry.created_at))
                }
                HistoryTick::Loaded { local_index, .. } => (
                    summary_excerpt(&self.transcript.messages[*local_index].text(), 240),
                    summary_excerpt(
                        &reply_preview(&self.transcript.messages[*local_index + 1..], &self.transcript.draft),
                        360,
                    ),
                    self.transcript.message_timestamp(*local_index),
                ),
            };
            let time_label = timestamp.map(super::time_fmt::format_history_time).filter(|s| !s.is_empty());
            let line = px((tokens::UI_LINE_HEIGHT * kit.ui_scale).ceil());
            let time_line = px((tokens::UI_CAPTION_LINE_HEIGHT * kit.ui_scale).ceil());
            let padding = px(10.);
            let gap = px(6.);
            let time_overhead = if time_label.is_some() { time_line + px(2.) } else { px(0.) };
            let inset = (padding + px(1.)) * 2.;
            let available = (bounds.size.height - inset - time_overhead).max(px(0.));
            let show_answer = !answer.is_empty() && available >= line * 2. + gap;
            let space = if show_answer { available - gap } else { available };
            let lines = (f32::from(space) / f32::from(line)).floor() as usize;
            if lines == 0 {
                return Some(layer.into_any_element());
            }
            let question_lines = (lines - usize::from(show_answer)).min(2);
            let answer_lines = if show_answer { (lines - question_lines).min(3) } else { 0 };
            let height = inset
                + time_overhead
                + line * (question_lines + answer_lines) as f32
                + if show_answer { gap } else { px(0.) };
            let top = (y - height * 0.5).min(bounds.size.height - height).max(px(0.));
            let mut card = v_flex()
                .id("history-preview")
                .test_support()
                .absolute()
                .left(px(38.))
                .top(top)
                .w(px(346.).min((bounds.size.width - px(46.)).max(px(0.))))
                .rounded(px(tokens::CARD_RADIUS))
                .border_1()
                .border_color(kit.border_muted)
                .bg(kit.layer_01)
                .shadow_md()
                .p(padding)
                .gap(gap)
                .text_ui()
                .line_height(line);
            if let Some(time_label) = time_label {
                card = card.child(
                    h_flex()
                        .id("history-time")
                        .test_support()
                        .flex_none()
                        .items_center()
                        .gap(px(tokens::SPACE_1))
                        .text_caption()
                        .line_height(time_line)
                        .text_color(kit.text_faint)
                        .font_features(super::time_fmt::tabular_numerals())
                        .child(Icon::new(IconName::Clock).size(px(12.)).text_color(kit.text_faint).flex_none())
                        .child(time_label),
                );
            }
            card = card.child(
                div()
                    .id("history-question")
                    .test_support()
                    .flex_none()
                    .line_clamp(question_lines)
                    .text_ellipsis()
                    .text_color(theme.foreground)
                    .child(question),
            );
            if show_answer {
                card = card.child(
                    div()
                        .id("history-answer")
                        .test_support()
                        .flex_none()
                        .line_clamp(answer_lines)
                        .text_ellipsis()
                        .text_color(theme.kit().text_muted)
                        .child(answer),
                );
            }
            layer = layer.child(card);
        }
        Some(layer.into_any_element())
    }
}
