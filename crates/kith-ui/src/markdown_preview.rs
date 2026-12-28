//! Document-only Markdown extensions. Keep literal source for copy and code fallback.
mod formula;
mod mermaid;

use crate::theme::{KithTheme as _, tokens};
use formula::Formula;
use gpui_kit::base::{
    InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast::Node,
};
use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::*;
use mermaid::Diagram;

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
    Diagram(Diagram),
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
                "mermaid" => (&code.value, Block::Diagram(Diagram::parse(&code.value)?)),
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

    fn render(&self, node: &MarkdownNode, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let content = match node.data::<Block>() {
            Some(Block::Math(math)) => math.render(18. * theme.kit().ui_scale, theme.foreground),
            Some(Block::Diagram(diagram)) => diagram.render(cx),
            None => div().child(node.as_text().to_owned()),
        };
        let offset = node.source_range().map_or(0, |span| span.start);
        div()
            .id(("markdown-block", offset))
            .w_full()
            .min_w_0()
            .overflow_x_scroll()
            .py(px(tokens::SPACE_3))
            .child(h_flex().min_w(relative(1.)).child(content.flex_none().mx_auto()))
    }
}
