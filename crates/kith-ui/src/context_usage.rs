//! Composer popover for current context occupancy, token breakdown, and cache hit rate.

use super::app::AppView;
use super::chat::composer_trigger_height;
use super::i18n::{t, t_args};
use super::tooltip::CaptionTooltipExt as _;
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_i18n::FluentValue;
use kith_protocol::context::{ContextTokens, SessionContext};
use kith_protocol::event::Usage;

impl AppView {
    pub(super) fn refresh_session_context(&self) {
        if let Some(id) = self.current.clone() {
            let _ = self.cmd_tx.unbounded_send(super::live::UiCmd::SessionContext(id));
        }
    }

    pub(super) fn context_usage_trigger(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.current.as_ref()?;
        let theme = cx.theme().clone();
        let percent = self.session_context.as_ref().and_then(|context| {
            (context.context_window > 0).then(|| occupancy_percent(context.used_tokens, context.context_window))
        });
        let hint = percent
            .map(|percent| t_args("context-usage-percent", &[("percent", FluentValue::from(percent))]))
            .unwrap_or_else(|| t("context-usage"));
        let ring = occupancy_ring(percent, &theme);
        let trigger = Button::new("context-usage")
            .ghost()
            .h(px(composer_trigger_height(window)))
            .w(px(composer_trigger_height(window)))
            .p_0()
            .rounded(px(tokens::RADIUS_PILL))
            .accessibility_label(hint.clone())
            .caption_tooltip(hint)
            .child(ring)
            .on_click(cx.listener(|this, _, _, cx| {
                this.refresh_session_context();
                cx.notify();
            }));
        let context = self.session_context.clone();
        Some(
            Popover::new("context-usage-popover")
                .rounded(px(tokens::CARD_RADIUS))
                .anchor(Anchor::BottomRight)
                .w(px(320.))
                .p(px(tokens::SPACE_3))
                .trigger(trigger)
                .content(move |_, _, cx| context_usage_panel(context.as_ref(), cx))
                .into_any_element(),
        )
    }
}

fn occupancy_ring(percent: Option<u64>, theme: &gpui_kit::component::Theme) -> impl IntoElement {
    let track = theme.kit().border_muted;
    let fill = if percent.is_some_and(|value| value >= 90) { theme.danger } else { theme.foreground.opacity(0.82) };
    let fraction = percent.map(|value| (value.min(100) as f32) / 100.).unwrap_or(0.);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            paint_ring(window, bounds, track, fill, fraction);
        },
    )
    .size(px(tokens::CONTEXT_RING_SIZE))
}

fn paint_ring(window: &mut Window, bounds: Bounds<Pixels>, track: Hsla, fill: Hsla, fraction: f32) {
    let stroke = px(tokens::CONTEXT_RING_STROKE);
    let radius = px((bounds.size.width.min(bounds.size.height).as_f32() - stroke.as_f32()) / 2.);
    if radius <= px(0.) {
        return;
    }
    let center = bounds.center();
    paint_arc(window, center, radius, stroke, track, 1.);
    if fraction > 0. {
        paint_arc(window, center, radius, stroke, fill, fraction);
    }
}

fn paint_arc(window: &mut Window, center: Point<Pixels>, radius: Pixels, stroke: Pixels, color: Hsla, fraction: f32) {
    let start = point(center.x, center.y - radius);
    let mut builder = PathBuilder::stroke(stroke).with_style(PathStyle::Stroke(StrokeOptions {
        line_width: stroke.as_f32(),
        line_cap: LineCap::Round,
        ..Default::default()
    }));
    builder.move_to(start);
    if fraction >= 0.999 {
        let bottom = point(center.x, center.y + radius);
        builder.arc_to(point(radius, radius), px(0.), false, true, bottom);
        builder.arc_to(point(radius, radius), px(0.), false, true, start);
    } else {
        let theta = fraction * std::f32::consts::TAU;
        let end = point(center.x + radius * theta.sin(), center.y - radius * theta.cos());
        builder.arc_to(point(radius, radius), px(0.), fraction > 0.5, true, end);
    }
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn occupancy_percent(used: u64, window: u32) -> u64 {
    if window == 0 {
        return 0;
    }
    ((used.saturating_mul(100)) + u64::from(window) / 2) / u64::from(window)
}

fn context_usage_panel(context: Option<&SessionContext>, cx: &App) -> AnyElement {
    let theme = cx.theme().clone();
    let kit = theme.kit();
    let Some(context) = context else {
        return div().text_ui_small().text_color(kit.text_muted).child(t("context-usage-loading")).into_any_element();
    };
    let percent = occupancy_percent(context.used_tokens, context.context_window);
    let rows = scale_breakdown(breakdown_rows(&context.approx_tokens), context.used_tokens);
    let visible: Vec<(usize, u64)> =
        rows.iter().enumerate().filter_map(|(index, row)| (row.tokens > 0).then_some((index, row.tokens))).collect();
    let visible_tokens: Vec<u64> = visible.iter().map(|&(_, tokens)| tokens).collect();
    let widths = bar_segment_widths(&visible_tokens, 296.);
    let last_pos = visible.len().saturating_sub(1);
    let mut bar = h_flex().w_full().h(px(8.)).rounded(px(tokens::RADIUS_PILL)).overflow_hidden().bg(kit.layer_02);
    for (pos, (&(index, _), width)) in visible.iter().zip(widths).enumerate() {
        bar = bar.child(
            div()
                .h_full()
                .w(px(width))
                .bg(tokens::context_segment_color(index, theme.is_dark()))
                .when(pos == 0, |seg| seg.rounded_l(px(tokens::RADIUS_PILL)))
                .when(pos == last_pos, |seg| seg.rounded_r(px(tokens::RADIUS_PILL))),
        );
    }
    let mut list = v_flex().w_full().gap(px(tokens::SPACE_1_5));
    for (index, row) in rows.iter().enumerate() {
        if row.tokens == 0 {
            continue;
        }
        list = list.child(
            h_flex()
                .w_full()
                .items_center()
                .gap(px(tokens::SPACE_2))
                .child(
                    div()
                        .size(px(8.))
                        .rounded(px(tokens::BADGE_RADIUS))
                        .bg(tokens::context_segment_color(index, theme.is_dark())),
                )
                .child(div().flex_1().min_w_0().text_ui_small().text_color(theme.foreground).child(row.label.clone()))
                .child(div().text_ui_small().text_color(kit.text_muted).child(format_tokens(row.tokens))),
        );
    }
    v_flex()
        .w_full()
        .gap(px(tokens::SPACE_3))
        .child(
            div().text_caption().font_weight(FontWeight::MEDIUM).text_color(kit.text_muted).child(t("context-usage")),
        )
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_ui_small()
                        .child(t_args("context-usage-percent", &[("percent", FluentValue::from(percent))])),
                )
                .child(div().text_ui_small().text_color(kit.text_muted).child(t_args(
                    "context-usage-tokens",
                    &[
                        ("used", FluentValue::from(format_tokens(context.used_tokens).as_str())),
                        ("window", FluentValue::from(format_tokens(u64::from(context.context_window)).as_str())),
                    ],
                ))),
        )
        .child(bar)
        .child(list)
        .child(div().h(px(1.)).w_full().bg(kit.border_muted))
        .child(
            div()
                .text_caption()
                .font_weight(FontWeight::MEDIUM)
                .text_color(kit.text_muted)
                .child(t("context-usage-cache")),
        )
        .child(cache_row(t("context-usage-last-turn"), &context.last_turn_usage, &kit))
        .child(cache_row(t("context-usage-session"), &context.session_usage.usage, &kit))
        .into_any_element()
}

/// Distributes `total_width` across non-zero segments while reserving enough width on the first
/// and last segments for the 8px bar's pill end caps to stay round.
fn bar_segment_widths(tokens: &[u64], total_width: f32) -> Vec<f32> {
    let count = tokens.len();
    if count == 0 {
        return Vec::new();
    }
    if count == 1 {
        return vec![total_width];
    }
    let mins: Vec<f32> = (0..count).map(|i| if i == 0 || i + 1 == count { 5. } else { 2. }).collect();
    let min_sum: f32 = mins.iter().sum();
    let remaining = (total_width - min_sum).max(0.);
    let token_sum = tokens.iter().sum::<u64>().max(1) as f32;
    tokens.iter().zip(mins).map(|(&value, min_w)| min_w + remaining * value as f32 / token_sum).collect()
}

struct BreakdownRow {
    label: SharedString,
    tokens: u64,
}

fn scale_breakdown(mut rows: Vec<BreakdownRow>, used: u64) -> Vec<BreakdownRow> {
    let raw = rows.iter().map(|row| row.tokens).sum::<u64>();
    if raw == 0 || used == 0 {
        return rows;
    }
    let mut assigned = 0_u64;
    let last = rows.iter().rposition(|row| row.tokens > 0);
    for (index, row) in rows.iter_mut().enumerate() {
        if row.tokens == 0 {
            continue;
        }
        if Some(index) == last {
            row.tokens = used.saturating_sub(assigned);
        } else {
            row.tokens = row.tokens.saturating_mul(used) / raw;
            assigned = assigned.saturating_add(row.tokens);
        }
    }
    rows
}

fn breakdown_rows(tokens: &ContextTokens) -> Vec<BreakdownRow> {
    [
        ("context-prompt", tokens.prompt),
        ("context-rules", tokens.rules),
        ("context-skills", tokens.skills),
        ("context-memory", tokens.memory),
        ("context-plugins", tokens.plugins),
        ("context-tools", tokens.tool_definitions),
        ("context-mcp", tokens.mcp_tools),
        ("context-tool-calls", tokens.tool_calls),
        ("context-summarized", tokens.summarized),
        ("context-conversation", tokens.conversation),
    ]
    .into_iter()
    .map(|(key, tokens)| BreakdownRow { label: t(key), tokens })
    .collect()
}

fn cache_row(label: SharedString, usage: &Usage, kit: &crate::theme::KithTokens) -> impl IntoElement {
    let value = usage
        .cache_hit_percent()
        .map(|percent| t_args("context-usage-cache-percent", &[("percent", FluentValue::from(u64::from(percent)))]))
        .unwrap_or_else(|| t("context-usage-none"));
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .child(div().text_ui_small().child(label))
        .child(div().text_ui_small().text_color(kit.text_muted).child(value))
}

fn format_tokens(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        format!("{:.1}M", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1_000 {
        format!("{:.1}k", tokens as f64 / 1_000.0)
    } else {
        tokens.to_string()
    }
}

pub(super) fn cache_hit_label(usage: &Usage) -> String {
    usage.cache_hit_percent().map(|percent| format!("{percent}%")).unwrap_or_else(|| "—".into())
}
