use crate::theme::KithTheme as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use merman::Renderer;
use merman::theme::{Appearance, BuiltinPreset};
use std::sync::{Arc, OnceLock};

pub(super) struct Diagram {
    source: String,
    variants: [OnceLock<Option<Graphic>>; 2],
}

#[cfg(target_family = "wasm")]
type BrowserRaster = Arc<OnceLock<Option<Arc<Image>>>>;

struct Graphic {
    #[cfg(target_family = "wasm")]
    raster: OnceLock<BrowserRaster>,
    image: Arc<Image>,
    width: f32,
    height: f32,
}

impl Diagram {
    pub(super) fn parse(source: &str) -> Option<Self> {
        if source.len() > 32 * 1024 || source.lines().count() > 512 {
            return None;
        }
        let diagram = Self { source: source.to_owned(), variants: Default::default() };
        diagram.graphic(false)?;
        Some(diagram)
    }

    fn graphic(&self, dark: bool) -> Option<&Graphic> {
        self.variants[usize::from(dark)]
            .get_or_init(|| {
                let appearance = if dark { Appearance::Dark } else { Appearance::Light };
                // Keep labels in SVG text so desktop rendering does not need an HTML engine.
                let config = merman::MermaidConfig::from_value(serde_json::json!({
                    "look": "classic",
                    "htmlLabels": false,
                    "flowchart": { "htmlLabels": false, "curve": "linear" }
                }));
                let renderer = Renderer::builder()
                    .prefer_shoal_layout()
                    .with_site_config(config)
                    .with_theme_preset(BuiltinPreset::Monograph, Some(appearance))
                    .build()
                    .ok()?;
                let output = renderer.render_svg(&self.source).ok()?;
                let svg = output.svg();
                let document = roxmltree::Document::parse(svg).ok()?;
                let mut bounds = document.root_element().attribute("viewBox")?.split_ascii_whitespace().skip(2);
                let width = bounds.next()?.parse::<f32>().ok()?;
                let height = bounds.next()?.parse::<f32>().ok()?;
                if !(1.0..=4096.).contains(&width) || !(1.0..=4096.).contains(&height) || width * height > 6_000_000. {
                    return None;
                }
                Some(Graphic {
                    #[cfg(target_family = "wasm")]
                    raster: OnceLock::new(),
                    image: Arc::new(Image::from_bytes(ImageFormat::Svg, svg.as_bytes().to_vec())),
                    width,
                    height,
                })
            })
            .as_ref()
    }

    pub(super) fn render(&self, cx: &App) -> Div {
        let theme = cx.theme();
        let Some(graphic) = self.graphic(theme.is_dark()) else { return div().child(self.source.clone()) };
        let scale = theme.kit().ui_scale;
        let frame = div().w(px(graphic.width * scale)).h(px(graphic.height * scale));
        #[cfg(not(target_family = "wasm"))]
        let image = graphic.image.clone();
        #[cfg(target_family = "wasm")]
        let image = match graphic.browser_image(cx) {
            Some(Some(image)) => image.clone(),
            Some(None) => return div().child(self.source.clone()),
            None => return frame,
        };
        frame.child(img(image).size_full())
    }
}

#[cfg(target_family = "wasm")]
impl Graphic {
    // The browser can resolve CJK fonts that are unavailable to the WASM SVG renderer.
    fn browser_image(&self, cx: &App) -> Option<&Option<Arc<Image>>> {
        self.raster
            .get_or_init(|| {
                let slot = Arc::new(OnceLock::new());
                let result = slot.clone();
                let svg = self.image.clone();
                let (width, height) = (self.width.ceil() as u32, self.height.ceil() as u32);
                let cx = cx.to_async();
                wasm_bindgen_futures::spawn_local(async move {
                    let image = Self::rasterize(&svg.bytes, width, height).await;
                    let _ = result.set(image);
                    cx.refresh();
                });
                slot
            })
            .get()
    }

    async fn rasterize(svg: &[u8], width: u32, height: u32) -> Option<Arc<Image>> {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        use wasm_bindgen::JsCast as _;
        use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, HtmlImageElement};

        let image = HtmlImageElement::new().ok()?;
        image.set_src(&format!("data:image/svg+xml;base64,{}", STANDARD.encode(svg)));
        wasm_bindgen_futures::JsFuture::from(image.decode()).await.ok()?;
        let canvas =
            web_sys::window()?.document()?.create_element("canvas").ok()?.dyn_into::<HtmlCanvasElement>().ok()?;
        canvas.set_width(width);
        canvas.set_height(height);
        let ctx = canvas.get_context("2d").ok()??.dyn_into::<CanvasRenderingContext2d>().ok()?;
        ctx.draw_image_with_html_image_element_and_dw_and_dh(&image, 0., 0., width.into(), height.into()).ok()?;
        let data = canvas.to_data_url().ok()?;
        let png = STANDARD.decode(data.strip_prefix("data:image/png;base64,")?).ok()?;
        Some(Arc::new(Image::from_bytes(ImageFormat::Png, png)))
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, Diagram, SvgRenderer};

    #[test]
    fn mermaid_renders_project_architecture_examples() {
        let mut count = 0;
        for block in include_str!("../../../../docs/architecture.md").split("\x60\x60\x60mermaid\n").skip(1) {
            let (source, _) = block.split_once("\x60\x60\x60").unwrap();
            let diagram = Diagram::parse(source).unwrap_or_else(|| panic!("unsupported diagram: {source}"));
            for dark in [false, true] {
                let graphic = diagram.graphic(dark).unwrap();
                let svg = std::str::from_utf8(&graphic.image.bytes).unwrap();
                let pixels = graphic.image.to_image_data(SvgRenderer::new(Arc::new(()))).unwrap();
                let bytes = pixels.as_bytes(0).unwrap();
                let (pixels, remainder) = bytes.as_chunks::<4>();
                assert!(remainder.is_empty());
                assert!(pixels.iter().any(|p| p[3] != 0 && p != &pixels[0]));
                assert!(svg.contains("<path") && svg.contains("<text"));
                assert!(svg.chars().any(|c| ('一'..='龥').contains(&c)));
            }
            count += 1;
        }
        assert!(count >= 5);
    }

    #[test]
    fn invalid_diagrams_remain_code() {
        assert!(Diagram::parse("graph TD\nA -->").is_none());
        assert!(Diagram::parse("unknown\nA-->B").is_none());
    }
}
