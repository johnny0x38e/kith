//! Shared caption tooltip used by settings hints and other hover labels.

use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use gpui_kit::component::button::Button;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// Maximum width of a structured detail hover card.
const DETAIL_TOOLTIP_MAX_WIDTH: f32 = 300.;

/// Leading visual marker for a metadata row inside a [`DetailTooltip`].
#[derive(Clone)]
pub(crate) enum DetailLeading {
    Icon(gpui_kit::assets::IconName),
    Dot(Hsla),
}

/// One metadata line rendered beneath the title of a [`DetailTooltip`].
#[derive(Clone)]
pub(crate) struct DetailTooltipRow {
    pub leading: DetailLeading,
    pub text: SharedString,
    pub tabular: bool,
}

/// Structured hover card with an optional primary title and icon metadata rows.
#[derive(Clone)]
pub(crate) struct DetailTooltip {
    pub title: Option<SharedString>,
    pub rows: Vec<DetailTooltipRow>,
}

/// Widest a caption tooltip grows before its text wraps onto the next line.
/// Keeps long permission/hint copy inside the window on narrow panes.
const CAPTION_TOOLTIP_MAX_WIDTH: f32 = 420.;

/// Caption-sized muted tooltip matching the default permission-mode help.
/// Long hints wrap at [`CAPTION_TOOLTIP_MAX_WIDTH`] instead of stretching past the window.
pub(crate) fn caption_tooltip(text: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> AnyView {
    caption_tooltip_element(
        {
            let text = text.into();
            move |_, cx| {
                div()
                    .max_w(px(CAPTION_TOOLTIP_MAX_WIDTH))
                    .whitespace_normal()
                    .text_caption()
                    .text_color(cx.theme().kit().text_muted)
                    .child(text.clone())
                    .into_any_element()
            }
        },
        window,
        cx,
    )
}

/// Same chrome as [`caption_tooltip`], with custom inner content.
pub(crate) fn caption_tooltip_element(
    content: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    Tooltip::element(content).px(px(tokens::SPACE_3)).py(px(tokens::SPACE_2)).build(window, cx)
}

/// Structured hover card matching the conversation history preview hierarchy.
pub(crate) fn detail_tooltip(card: DetailTooltip, window: &mut Window, cx: &mut App) -> AnyView {
    Tooltip::element(move |_, cx| {
        let theme = cx.theme();
        let kit = theme.kit();
        let rows = (!card.rows.is_empty()).then(|| {
            let mut list = v_flex().gap(px(if card.title.is_some() { tokens::SPACE_1 } else { tokens::SPACE_1_5 }));
            for row in &card.rows {
                let leading: AnyElement = match &row.leading {
                    DetailLeading::Icon(icon) => {
                        Icon::new(*icon).size(px(13.)).text_color(kit.text_muted).flex_none().into_any_element()
                    }
                    DetailLeading::Dot(color) => div()
                        .flex_none()
                        .w(px(13.))
                        .h(px(13.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().size(px(6.)).rounded_full().bg(*color))
                        .into_any_element(),
                };
                list = list.child(
                    h_flex().items_center().gap(px(tokens::SPACE_1_5)).child(leading).child(
                        div()
                            .min_w_0()
                            .whitespace_normal()
                            .text_caption()
                            .text_color(kit.text_muted)
                            .when(row.tabular, |el| el.font_features(super::time_fmt::tabular_numerals()))
                            .child(row.text.clone()),
                    ),
                );
            }
            list
        });

        let mut body = v_flex().max_w(px(DETAIL_TOOLTIP_MAX_WIDTH)).gap(px(tokens::SPACE_2));
        if let Some(title) = &card.title {
            body = body.child(
                div()
                    .min_w_0()
                    .whitespace_normal()
                    .text_ui_small()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.foreground)
                    .child(title.clone()),
            );
        }
        if let Some(rows) = rows {
            body = body.child(rows);
        }
        body.into_any_element()
    })
    .rounded(px(tokens::CARD_RADIUS))
    .px(px(tokens::SPACE_3))
    .py(px(10.))
    .build(window, cx)
}

/// Attach the Kith caption tooltip. Kit controls that only accept plain text use this instead of
/// [`Button::tooltip`], which paints the default component chrome.
pub(crate) trait CaptionTooltipExt: InteractiveElement + Sized {
    fn caption_tooltip(mut self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        self.interactivity().tooltip({
            let text = text.clone();
            move |window, cx| caption_tooltip(text.clone(), window, cx)
        });
        self
    }
}

impl CaptionTooltipExt for Button {
    fn caption_tooltip(mut self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        // Icon-only buttons have no visible name; keep the hover text as the accessible name.
        self = self.accessibility_label(text.clone());
        self.interactivity().tooltip({
            let text = text.clone();
            move |window, cx| caption_tooltip(text.clone(), window, cx)
        });
        self
    }
}

/// Clipboard only accepts the kit tooltip string, so wrap it with the caption style.
pub(crate) fn clipboard_caption_tooltip(
    clipboard: gpui_kit::component::clipboard::Clipboard,
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
) -> impl IntoElement {
    let text = text.into();
    div()
        .id(id)
        .tooltip({
            let text = text.clone();
            move |window, cx| caption_tooltip(text.clone(), window, cx)
        })
        .child(clipboard.accessibility_label(text))
}
