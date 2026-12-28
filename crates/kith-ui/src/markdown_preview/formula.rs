use gpui_kit::*;
use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
use ratex_svg::{SvgColorSyntax, SvgOptions, render_to_svg_with_color_syntax};
use ratex_types::math_style::MathStyle;
use std::sync::{Arc, OnceLock};

pub(super) struct Formula {
    svg: String,
    width: f32,
    height: f32,
    baseline: f32,
    images: [OnceLock<Arc<Image>>; 2],
}

impl Formula {
    pub(super) fn parse(input: &str, inline: bool) -> Option<Self> {
        if input.len() > 4096 || input.trim().is_empty() {
            return None;
        }
        let style = if inline { MathStyle::Text } else { MathStyle::Display };
        let ast = ratex_parser::parser::parse(input).ok()?;
        let layout = layout(&ast, &LayoutOptions::default().with_style(style));
        validate_layout(&layout).ok()?;
        let list = to_display_list(&layout);
        if list.items.is_empty()
            || !(0.0..=100.).contains(&list.width)
            || !(0.0..=40.).contains(&(list.height + list.depth))
        {
            return None;
        }
        let options = SvgOptions { embed_glyphs: true, font_size: 40., padding: 2., ..Default::default() };
        let svg = render_to_svg_with_color_syntax(&list, &options, SvgColorSyntax::Rgb);
        Some(Self {
            svg,
            width: list.width as f32 + 0.1,
            height: (list.height + list.depth) as f32 + 0.1,
            baseline: list.height as f32 + 0.05,
            images: Default::default(),
        })
    }

    pub(super) fn width(&self, size: f32) -> f32 {
        self.width * size
    }

    pub(super) fn baseline(&self, size: f32) -> Pixels {
        px(self.baseline * size)
    }

    pub(super) fn render(&self, size: f32, color: Hsla) -> Div {
        let image = self.images[usize::from(color.l > 0.5)].get_or_init(|| {
            let rgb = color.to_rgb();
            let fill = format!("rgb({:.0},{:.0},{:.0})", rgb.r * 255., rgb.g * 255., rgb.b * 255.);
            Arc::new(Image::from_bytes(ImageFormat::Svg, self.svg.replace("rgb(0,0,0)", &fill).into_bytes()))
        });
        div().w(px(self.width * size)).h(px(self.height * size)).child(img(image.clone()).size_full())
    }
}

#[cfg(test)]
mod tests {
    use super::Formula;

    #[test]
    fn formula_uses_outlines_and_tex_baseline() {
        for input in
            [r"E=mc^2", r"\frac{\sqrt{x_1}}{\alpha}", r"\int_0^1 x^2\,dx", r"\begin{pmatrix}a&b\\c&d\end{pmatrix}"]
        {
            let formula = Formula::parse(input, false).unwrap();
            assert!(formula.svg.contains("<path"));
            assert!(!formula.svg.contains("<text"));
            assert!(formula.baseline > 0. && formula.baseline < formula.height);
        }
        assert!(Formula::parse(r"\frac{a", true).is_none());
        assert!(Formula::parse(&"x".repeat(4097), false).is_none());
    }
}
