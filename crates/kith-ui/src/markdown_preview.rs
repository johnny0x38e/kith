//! Document-only Markdown extensions. Keep literal source for copy and code fallback.
mod alignment;
mod formula;
mod lightbox;
mod mermaid;

pub(crate) use alignment::document_text;

#[cfg(test)]
pub(crate) use mermaid::MermaidPrefs;
pub(crate) use mermaid::set_mermaid_prefs;

use crate::i18n::t;
use crate::theme::{KithTheme as _, tokens};
use crate::tooltip::CaptionTooltipExt as _;
use formula::Formula;
use gpui_kit::assets::IconName;
use gpui_kit::base::{
    InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast::Node,
};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::{ScrollableMask, Scrollbar};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use mermaid::Diagram;
use std::sync::Arc;
use std::time::Duration;

pub(super) struct InlineFormula;
pub(super) struct DocumentBlock;

impl MarkdownPlugin for InlineFormula {
    fn name(&self) -> &str {
        "kith-inline-math"
    }

    fn parse(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::InlineMath(math) = node else { return None };
        let source = cx.node_source(node)?;
        // Do not consume the gap between two currency amounts as math.
        if source.starts_with("$ ")
            || source.ends_with(" $")
            || cx.source().get(node.position()?.end.offset..)?.starts_with(|c: char| c.is_ascii_digit())
        {
            return None;
        }
        Some(
            MarkdownNode::new(self.name(), Formula::parse(&math.value, true)?)
                .text(math.value.clone())
                .markdown(source.to_owned()),
        )
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _: &mut Window,
        _: &mut App,
    ) -> Option<InlineElement> {
        let size = f32::from(context.font_size());
        let formula = node.data::<Formula>()?;
        let element = InlineElement::new(formula.render(size, context.text_style().color));
        Some(element.with_baseline(formula.baseline(size)))
    }
}

enum Block {
    Math(Formula),
    Diagram(Arc<Diagram>),
}

impl MarkdownPlugin for DocumentBlock {
    fn name(&self) -> &str {
        "kith-document-block"
    }
    fn is_block(&self) -> bool {
        true
    }

    fn parse(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let source = cx.node_source(node)?;
        let (content, block) = match node {
            Node::Code(code) => match code.lang.as_deref()?.to_ascii_lowercase().as_str() {
                "mermaid" => (&code.value, Block::Diagram(Arc::new(Diagram::parse(&code.value)?))),
                "math" | "latex" => (&code.value, Block::Math(Formula::parse(&code.value, false)?)),
                _ => return None,
            },
            Node::Math(math) => (&math.value, Block::Math(Formula::parse(&math.value, false)?)),
            Node::Paragraph(p) if source.starts_with("$$") && source.ends_with("$$") => {
                let [Node::InlineMath(math)] = p.children.as_slice() else { return None };
                (&math.value, Block::Math(Formula::parse(&math.value, false)?))
            }
            _ => return None,
        };
        Some(MarkdownNode::new(self.name(), block).text(content.clone()).markdown(source.to_owned()))
    }

    fn render(&self, node: &MarkdownNode, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let offset = node.source_range().map_or(0, |span| span.start);
        let scroll_handle = window
            .use_keyed_state(("markdown-block-scroll", offset), cx, |_, _| ScrollHandle::default())
            .read(cx)
            .clone();

        match node.data::<Block>() {
            Some(Block::Math(math)) => {
                let theme = cx.theme();
                let math_size = 18. * theme.kit().ui_scale;
                let track_w = math.width(math_size);
                div()
                    .w_full()
                    .min_w_0()
                    .relative()
                    .py(px(tokens::SPACE_3))
                    .child(
                        div()
                            .id(("markdown-math-viewport", offset))
                            .w_full()
                            .min_w_0()
                            .overflow_hidden()
                            .track_scroll(&scroll_handle)
                            .child(
                                div()
                                    .min_w_full()
                                    .w(px(track_w))
                                    .flex()
                                    .justify_center()
                                    .child(math.render(math_size, theme.foreground).flex_none()),
                            ),
                    )
                    .child(ScrollableMask::new(Axis::Horizontal, &scroll_handle).id(("markdown-math-mask", offset)))
                    .child(div().absolute().inset_0().child(Scrollbar::horizontal(&scroll_handle)))
                    .into_any_element()
            }
            Some(Block::Diagram(diagram)) => render_diagram_card(diagram.clone(), offset, &scroll_handle, window, cx),
            None => div().py(px(tokens::SPACE_3)).child(node.as_text().to_owned()).into_any_element(),
        }
    }
}

fn render_diagram_card(
    diagram: Arc<Diagram>,
    offset: usize,
    scroll_handle: &ScrollHandle,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Some(graphic) = diagram.resolve(cx) else {
        return div().py(px(tokens::SPACE_3)).child(diagram.source().to_owned()).into_any_element();
    };
    let theme = cx.theme();
    let kit = theme.kit();
    let scale = kit.ui_scale;
    let width = graphic.width * scale;
    let height = graphic.height * scale;
    let pad_x = tokens::SPACE_4;
    let pad_y = tokens::SPACE_4;

    let copied_state = window.use_keyed_state(("mermaid-copied", offset), cx, |_, _| false);
    let copied = *copied_state.read(cx);
    let copy_icon = if copied { IconName::Check } else { IconName::Copy };
    let copy_tip = if copied { t("mermaid-copied") } else { t("mermaid-copy-source") };

    let frame = div()
        .w(px(width))
        .h(px(height))
        .flex_none()
        .when_some(graphic.image_for(1.0, cx), |el, image| el.child(img(image).size_full()));

    let source_for_copy = diagram.source().to_owned();
    let diagram_for_click = diagram.clone();
    let diagram_for_button = diagram;

    let toolbar = h_flex()
        .absolute()
        .top(px(tokens::SPACE_2))
        .right(px(tokens::SPACE_2))
        .items_center()
        .gap(px(tokens::SPACE_0_5))
        .p(px(tokens::SPACE_0_5))
        .rounded(px(tokens::CONTROL_RADIUS))
        .border_1()
        .border_color(kit.border_muted)
        .bg(kit.layer_01.opacity(0.92))
        .child(
            Button::new(("mermaid-copy", offset))
                .ghost()
                .small()
                .icon(Icon::new(copy_icon).size(px(tokens::ICON_SIZE_SMALL)).text_color(kit.text_muted))
                .accessibility_label(copy_tip.clone())
                .caption_tooltip(copy_tip)
                .when(!copied, |btn| {
                    btn.on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        cx.write_to_clipboard(ClipboardItem::new_string(source_for_copy.clone()));
                        copied_state.update(cx, |flag, cx| {
                            *flag = true;
                            cx.notify();
                        });
                        let state = copied_state.clone();
                        cx.spawn(async move |cx| {
                            cx.background_executor().timer(Duration::from_secs(2)).await;
                            state.update(cx, |flag, cx| {
                                *flag = false;
                                cx.notify();
                            });
                        })
                        .detach();
                    })
                }),
        )
        .child(
            Button::new(("mermaid-expand", offset))
                .ghost()
                .small()
                .icon(Icon::new(IconName::Maximize2).size(px(tokens::ICON_SIZE_SMALL)).text_color(kit.text_muted))
                .accessibility_label(t("mermaid-zoom-open"))
                .caption_tooltip(t("mermaid-zoom-open"))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    lightbox::open(diagram_for_button.clone(), window, cx);
                }),
        );

    div()
        .id(("mermaid-card", offset))
        .relative()
        .w_full()
        .min_w_0()
        .my(px(tokens::SPACE_3))
        .rounded(px(tokens::CARD_RADIUS))
        .border_1()
        .border_color(kit.border_muted)
        .bg(kit.layer_01)
        .overflow_hidden()
        .child(
            div()
                .id(("mermaid-viewport", offset))
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .track_scroll(scroll_handle)
                .cursor_pointer()
                .on_click(move |_, window, cx| {
                    lightbox::open(diagram_for_click.clone(), window, cx);
                })
                .child(
                    div()
                        .min_w_full()
                        .w(px(width + pad_x * 2.))
                        .px(px(pad_x))
                        .py(px(pad_y))
                        .flex()
                        .justify_center()
                        .child(frame),
                ),
        )
        .child(ScrollableMask::new(Axis::Horizontal, scroll_handle).id(("mermaid-scroll-mask", offset)))
        .child(div().absolute().inset_0().child(Scrollbar::horizontal(scroll_handle)))
        .child(toolbar)
        .into_any_element()
}
