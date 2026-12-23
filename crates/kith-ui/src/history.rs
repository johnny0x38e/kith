use super::app::AppView;
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use gpui_kit::InteractiveElement as _;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::*;
use kith_protocol::message::{ContentBlock, Message, Role};
use std::{cell::Cell, rc::Rc};

#[derive(Default)]
pub(super) struct History {
    positions: Vec<Rc<Cell<Pixels>>>,
    hovered: Option<(usize, Pixels)>,
    scroll: ScrollHandle,
    active: Option<usize>,
}

impl History {
    pub(super) fn anchor(&mut self, ordinal: usize, scroll: ScrollHandle, bubble: Div) -> Div {
        if ordinal == self.positions.len() {
            self.positions.push(Rc::default());
        }
        let position = self.positions[ordinal].clone();
        bubble.on_children_prepainted(move |bounds, _, _| {
            if let Some(child) = bounds.first() {
                // Keep offsets in content coordinates across scrolling and reflow.
                position.set(child.top() - scroll.bounds().top() - scroll.offset().y);
            }
        })
    }
}

fn preview(messages: &[Message], draft: &str) -> String {
    let mut reply = String::new();
    for message in messages {
        if message.role == Role::User {
            if message.content.iter().any(|b| matches!(b, ContentBlock::Text { text } if !text.is_empty()))
                || message.has_images()
            {
                return reply;
            }
            continue;
        }
        for block in &message.content {
            if let ContentBlock::Text { text } = block {
                append_excerpt(&mut reply, text);
            }
        }
        if reply.len() >= 600 {
            return reply;
        }
    }
    append_excerpt(&mut reply, draft);
    reply
}

fn append_excerpt(output: &mut String, text: &str) {
    if !text.is_empty() && output.len() < 600 {
        if !output.is_empty() {
            output.push(' ');
        }
        output.extend(text.chars().take(300));
    }
}

impl AppView {
    pub(super) fn render_history(&mut self, indices: &[usize], cx: &mut Context<Self>) -> Option<AnyElement> {
        let history = &mut self.history;
        history.positions.truncate(indices.len());
        let bounds = self.chat_scroll.bounds();
        if indices.len() < 2 || bounds.size.width < px(tokens::HISTORY_MIN_WIDTH) {
            history.active = None;
            history.hovered = None;
            return None;
        }
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let active = if self.stick_bottom {
            indices.len() - 1
        } else {
            let top = -self.chat_scroll.offset().y + px(24.);
            history.positions.iter().rposition(|y| y.get() <= top).unwrap_or(0)
        };
        if history.active != Some(active) {
            history.active = Some(active);
            history.scroll.scroll_to_item(active);
        }
        let hover = history.hovered.map(|(index, _)| index);
        let rail_width = px(if hover.is_some() { 32. } else { 24. });
        let mut rail =
            v_flex().id("history-rail").w(rail_width).max_h_full().overflow_y_scroll().track_scroll(&history.scroll);
        for (ordinal, &index) in indices.iter().enumerate() {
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
                .id(("history-tick", index))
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
                        let y = window.mouse_position().y - this.chat_scroll.bounds().top();
                        this.history.hovered = Some((ordinal, y));
                    } else if this.history.hovered.is_some_and(|(i, _)| i == ordinal) {
                        this.history.hovered = None;
                    }
                    cx.notify();
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let Some(position) = this.history.positions.get(ordinal) else { return };
                    let y = (position.get() - px(16.)).max(px(0.)).min(this.chat_scroll.max_offset().y);
                    this.stick_bottom = false;
                    this.scroll_to_bottom = false;
                    this.chat_scroll.set_offset(point(px(0.), -y));
                    this.history.hovered = None;
                    cx.notify();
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
            && let Some(&index) = indices.get(ordinal)
        {
            let question = summary(&self.transcript.messages[index].text());
            let answer = summary(&preview(&self.transcript.messages[index + 1..], &self.transcript.draft));
            let line = px((tokens::UI_LINE_HEIGHT * kit.ui_scale).ceil());
            let padding = px(10.);
            let gap = px(6.);
            let inset = (padding + px(1.)) * 2.;
            let available = bounds.size.height - inset;
            let show_answer = !answer.is_empty() && available >= line * 2. + gap;
            let space = if show_answer { available - gap } else { available };
            let lines = (f32::from(space) / f32::from(line)).floor() as usize;
            if lines == 0 {
                return Some(layer.into_any_element());
            }
            let question_lines = (lines - usize::from(show_answer)).min(2);
            let answer_lines = if show_answer { (lines - question_lines).min(3) } else { 0 };
            let height = inset + line * (question_lines + answer_lines) as f32 + if show_answer { gap } else { px(0.) };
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
                .line_height(line)
                .child(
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

fn summary(text: &str) -> String {
    text.lines()
        .filter(|line| !line.trim_start().starts_with("```"))
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::{ContentBlock, Message, Role, preview};
    use kith_protocol::ids::ToolCallId;

    #[test]
    fn history_preview_skips_tool_output_and_stops_before_the_next_question() {
        let messages = [
            Message {
                role: Role::User,
                content: vec![ContentBlock::tool_result(
                    ToolCallId::new("t"),
                    "hidden",
                    kith_protocol::message::ToolResultStatus::Ok,
                )],
            },
            Message::assistant(vec![ContentBlock::Text { text: "answer".into() }]),
            Message::user_text("another question"),
        ];
        assert_eq!(preview(&messages, "later"), "answer");
        assert_eq!(preview(&messages[..2], "streaming"), "answer streaming");
        assert_eq!(preview(&messages[2..], "later"), "");
    }
}
