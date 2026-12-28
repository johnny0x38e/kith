use crate::theme::KithTheme as _;
use crate::ui_prefs::{MermaidEdgeStyle, MermaidTheme};
use gpui_kit::component::{ActiveTheme as _, Theme};
use gpui_kit::*;
use merman::Renderer;
use merman::theme::{Appearance, Color, ThemeCompiler, ThemeSelection};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

const MAX_CACHE_ENTRIES: usize = 8;
const MAX_SVG_DIMENSION: f32 = 4096.;
const MAX_SVG_AREA: f32 = 6_000_000.;
#[cfg(target_family = "wasm")]
const MAX_RASTER_AREA: f32 = 12_000_000.;

// Keep each stack between 2 and 8 entries to satisfy Merman's Theme v2 validator.
const SANS_STACK: [&str; 8] = [
    "Inter",
    "SF Pro Text",
    "PingFang SC",
    "Helvetica Neue",
    "Segoe UI",
    "Microsoft YaHei",
    "Noto Sans SC",
    "sans-serif",
];
const MONO_STACK: [&str; 6] =
    ["JetBrains Mono", "SF Mono", "Cascadia Mono", "Consolas", "Noto Sans Mono CJK SC", "monospace"];
const SERIF_STACK: [&str; 5] = ["Newsreader", "Georgia", "Songti SC", "Noto Serif SC", "serif"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct MermaidPrefs {
    pub(crate) theme: MermaidTheme,
    pub(crate) edge_style: MermaidEdgeStyle,
}

impl Global for MermaidPrefs {}

pub(crate) fn set_mermaid_prefs(theme: MermaidTheme, edge_style: MermaidEdgeStyle, cx: &mut App) {
    cx.set_global(MermaidPrefs { theme, edge_style });
}

fn current_prefs(cx: &App) -> MermaidPrefs {
    cx.try_global::<MermaidPrefs>().copied().unwrap_or_default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct KithDiagramPalette {
    canvas: u32,
    surface: u32,
    ink: u32,
    accent: u32,
    container: u32,
    emphasis: u32,
    border: u32,
    connector: u32,
    guide: u32,
    muted: u32,
}

impl KithDiagramPalette {
    fn from_theme(theme: &Theme) -> Self {
        let kit = theme.kit();
        let dark = theme.is_dark();
        let base_bg = opaque_rgb(theme.background);
        let canvas = blend_rgb(kit.layer_01, base_bg);
        let surface = if dark { blend_rgb(kit.layer_02, base_bg) } else { base_bg };
        let container = if dark { blend_rgb(kit.layer_01, base_bg) } else { blend_rgb(kit.layer_02, base_bg) };
        let ink = blend_rgb(theme.foreground, surface);
        let accent = blend_rgb(theme.primary, surface);
        let emphasis = mix_rgb(accent, surface, if dark { 0.22 } else { 0.12 });
        let border = mix_rgb(ink, surface, if dark { 0.26 } else { 0.28 });
        let connector = mix_rgb(ink, canvas, if dark { 0.50 } else { 0.52 });
        let guide = blend_rgb(theme.border, canvas);
        let muted = blend_rgb(kit.text_muted, surface);
        Self { canvas, surface, ink, accent, container, emphasis, border, connector, guide, muted }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct RenderKey {
    theme: MermaidTheme,
    edge_style: MermaidEdgeStyle,
    dark: bool,
    palette: Option<KithDiagramPalette>,
}

impl RenderKey {
    fn validation() -> Self {
        Self { theme: MermaidTheme::Studio, edge_style: MermaidEdgeStyle::Curved, dark: false, palette: None }
    }

    fn from_app(cx: &App) -> Self {
        let prefs = current_prefs(cx);
        let theme = cx.theme();
        let dark = theme.is_dark();
        let palette = (prefs.theme == MermaidTheme::Kith).then(|| KithDiagramPalette::from_theme(theme));
        Self { theme: prefs.theme, edge_style: prefs.edge_style, dark, palette }
    }
}

pub(super) struct Diagram {
    source: String,
    cache: Mutex<HashMap<RenderKey, Option<Arc<Graphic>>>>,
}

#[cfg(target_family = "wasm")]
struct BrowserRasterState {
    completed: Option<(u32, Arc<Image>)>,
    in_flight: Option<u32>,
}

pub(super) struct Graphic {
    #[cfg(target_family = "wasm")]
    raster: Arc<Mutex<BrowserRasterState>>,
    image: Arc<Image>,
    pub(super) width: f32,
    pub(super) height: f32,
}

impl Diagram {
    pub(super) fn parse(source: &str) -> Option<Self> {
        if source.len() > 32 * 1024 || source.lines().count() > 512 {
            return None;
        }
        let diagram = Self { source: source.to_owned(), cache: Mutex::new(HashMap::new()) };
        diagram.graphic_for(RenderKey::validation())?;
        Some(diagram)
    }

    pub(super) fn source(&self) -> &str {
        &self.source
    }

    pub(super) fn resolve(&self, cx: &App) -> Option<Arc<Graphic>> {
        self.graphic_for(RenderKey::from_app(cx))
    }

    fn graphic_for(&self, key: RenderKey) -> Option<Arc<Graphic>> {
        if let Some(cached) = self.cache.lock().unwrap_or_else(PoisonError::into_inner).get(&key).cloned() {
            return cached;
        }
        let built = build_graphic(&self.source, key).map(Arc::new);
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        if cache.len() >= MAX_CACHE_ENTRIES {
            cache.clear();
        }
        cache.insert(key, built.clone());
        built
    }
}

impl Graphic {
    pub(super) fn image_for(&self, _zoom: f32, _cx: &App) -> Option<Arc<Image>> {
        #[cfg(not(target_family = "wasm"))]
        {
            Some(self.image.clone())
        }
        #[cfg(target_family = "wasm")]
        {
            self.browser_image(_zoom, _cx)
        }
    }

    #[cfg(target_family = "wasm")]
    // The browser can resolve CJK fonts that are unavailable to the WASM SVG renderer.
    fn browser_image(&self, zoom: f32, cx: &App) -> Option<Arc<Image>> {
        let dpr = web_sys::window().map_or(1., |window| window.device_pixel_ratio() as f32).clamp(1., 4.);
        let mut target_scale = (zoom * dpr).clamp(0.25, 8.);
        let max_axis_scale = (MAX_SVG_DIMENSION / self.width.max(1.)).min(MAX_SVG_DIMENSION / self.height.max(1.));
        let max_area_scale = (MAX_RASTER_AREA / (self.width * self.height).max(1.)).sqrt();
        target_scale = target_scale.min(max_axis_scale).min(max_area_scale).max(0.25);
        let quantized = (target_scale * 100.).round().max(25.) as u32;

        let mut state = self.raster.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((cached_scale, ref image)) = state.completed
            && cached_scale == quantized
        {
            return Some(image.clone());
        }
        let fallback = state.completed.as_ref().map(|(_, image)| image.clone());
        if state.in_flight != Some(quantized) {
            state.in_flight = Some(quantized);
            drop(state);
            let scale = quantized as f32 / 100.;
            let width = (self.width * scale).ceil().clamp(1., MAX_SVG_DIMENSION) as u32;
            let height = (self.height * scale).ceil().clamp(1., MAX_SVG_DIMENSION) as u32;
            let svg = self.image.clone();
            let slot = self.raster.clone();
            let cx = cx.to_async();
            wasm_bindgen_futures::spawn_local(async move {
                let image = rasterize(&svg.bytes, width, height).await;
                let mut state = slot.lock().unwrap_or_else(PoisonError::into_inner);
                if state.in_flight == Some(quantized) {
                    state.in_flight = None;
                }
                if let Some(image) = image {
                    state.completed = Some((quantized, image));
                }
                drop(state);
                cx.refresh();
            });
        }
        fallback
    }
}

#[cfg(target_family = "wasm")]
async fn rasterize(svg: &[u8], width: u32, height: u32) -> Option<Arc<Image>> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use wasm_bindgen::JsCast as _;
    use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, HtmlImageElement};

    let image = HtmlImageElement::new().ok()?;
    image.set_src(&format!("data:image/svg+xml;base64,{}", STANDARD.encode(svg)));
    wasm_bindgen_futures::JsFuture::from(image.decode()).await.ok()?;
    let canvas = web_sys::window()?.document()?.create_element("canvas").ok()?.dyn_into::<HtmlCanvasElement>().ok()?;
    canvas.set_width(width);
    canvas.set_height(height);
    let ctx = canvas.get_context("2d").ok()??.dyn_into::<CanvasRenderingContext2d>().ok()?;
    ctx.draw_image_with_html_image_element_and_dw_and_dh(&image, 0., 0., width.into(), height.into()).ok()?;
    let data = canvas.to_data_url().ok()?;
    let png = STANDARD.decode(data.strip_prefix("data:image/png;base64,")?).ok()?;
    Some(Arc::new(Image::from_bytes(ImageFormat::Png, png)))
}

fn build_graphic(source: &str, key: RenderKey) -> Option<Graphic> {
    let appearance = if key.dark { Appearance::Dark } else { Appearance::Light };
    let curve = match key.edge_style {
        MermaidEdgeStyle::Curved => "basis",
        MermaidEdgeStyle::Rounded => "rounded",
        MermaidEdgeStyle::Orthogonal => "step",
    };
    // Keep labels in SVG text so desktop rendering does not need an HTML engine.
    let mut config_json = serde_json::json!({
        "look": if key.theme == MermaidTheme::Sketch { "handDrawn" } else { "classic" },
        "htmlLabels": false,
        "flowchart": { "htmlLabels": false, "curve": curve }
    });
    if key.theme == MermaidTheme::Sketch {
        config_json["handDrawnSeed"] = serde_json::json!(1);
    }
    let config = merman::MermaidConfig::from_value(config_json);
    let selection = theme_selection(key, appearance)?;
    let renderer =
        Renderer::builder().prefer_shoal_layout().with_site_config(config).with_native_theme(selection).build().ok()?;
    let output = renderer.render_svg(source).ok()?;
    let svg = output.svg();
    let document = roxmltree::Document::parse(svg).ok()?;
    let mut bounds = document.root_element().attribute("viewBox")?.split_ascii_whitespace().skip(2);
    let width = bounds.next()?.parse::<f32>().ok()?;
    let height = bounds.next()?.parse::<f32>().ok()?;
    if !(1.0..=MAX_SVG_DIMENSION).contains(&width)
        || !(1.0..=MAX_SVG_DIMENSION).contains(&height)
        || width * height > MAX_SVG_AREA
    {
        return None;
    }
    Some(Graphic {
        #[cfg(target_family = "wasm")]
        raster: Arc::new(Mutex::new(BrowserRasterState { completed: None, in_flight: None })),
        image: Arc::new(Image::from_bytes(ImageFormat::Svg, svg.as_bytes().to_vec())),
        width,
        height,
    })
}

fn preset_id(theme: MermaidTheme) -> Option<&'static str> {
    match theme {
        MermaidTheme::Kith => None,
        MermaidTheme::Studio => Some("studio"),
        MermaidTheme::Tokyo => Some("tokyo"),
        MermaidTheme::Aurora => Some("aurora"),
        MermaidTheme::Prism => Some("prism"),
        MermaidTheme::Gruvbox => Some("gruvbox"),
        MermaidTheme::Paper => Some("paper"),
        MermaidTheme::Sketch => Some("sketch"),
        MermaidTheme::Monograph => Some("monograph"),
    }
}

fn theme_selection(key: RenderKey, appearance: Appearance) -> Option<ThemeSelection> {
    let compiler = ThemeCompiler::new();
    let document_json = match preset_id(key.theme) {
        None => {
            let palette = key.palette?;
            let appearance_name = if key.dark { "dark" } else { "light" };
            let edge_style = match key.edge_style {
                MermaidEdgeStyle::Curved => "curved",
                MermaidEdgeStyle::Rounded | MermaidEdgeStyle::Orthogonal => "orthogonal",
            };
            let (callout, text_callout, data_ink, data_fill) = if key.dark {
                (
                    "#352B18",
                    "#FDE68A",
                    ["#60A5FA", "#2DD4BF", "#A78BFA", "#FBBF24", "#FB7185", "#818CF8", "#38BDF8", "#A3E635"],
                    ["#1E3A5F", "#134E4A", "#3B2667", "#5C3D12", "#5F1D32", "#2A327C", "#0E4266", "#2E4A14"],
                )
            } else {
                (
                    "#FEF3C7",
                    "#713F12",
                    ["#2563EB", "#0F766E", "#7C3AED", "#B45309", "#BE123C", "#4338CA", "#0369A1", "#4D7C0F"],
                    ["#DBEAFE", "#CCFBF1", "#EDE9FE", "#FEF3C7", "#FFE4E6", "#E0E7FF", "#E0F2FE", "#ECFCCB"],
                )
            };
            let mut appearances = serde_json::Map::new();
            appearances.insert(
                appearance_name.to_owned(),
                serde_json::json!({
                    "seed": {
                        "canvas": format_hex(palette.canvas),
                        "surface": format_hex(palette.surface),
                        "ink": format_hex(palette.ink),
                        "accent": format_hex(palette.accent),
                        "callout": callout,
                    },
                    "roles": {
                        "surface.container": format_hex(palette.container),
                        "surface.emphasis": format_hex(palette.emphasis),
                        "stroke.border": format_hex(palette.border),
                        "stroke.connector": format_hex(palette.connector),
                        "stroke.guide": format_hex(palette.guide),
                        "text.muted": format_hex(palette.muted),
                        "text.callout": text_callout,
                        "text.on_emphasis": format_hex(palette.ink),
                    },
                    "data": {
                        "ink": data_ink,
                        "fill": data_fill,
                        "fill_ink": "auto",
                    }
                }),
            );
            serde_json::json!({
                "schema_version": 2,
                "id": "kith",
                "name": "Kith",
                "default_appearance": appearance_name,
                "typography": {
                    "sans": SANS_STACK,
                    "mono": MONO_STACK,
                    "serif": SERIF_STACK,
                    "body_family": "sans",
                    "title_family": "sans",
                    "code_family": "mono",
                    "base_size_px": 13.5,
                    "title_weight": 600,
                    "label_weight": 500,
                },
                "form": {
                    "density": "balanced",
                    "radius": 8,
                    "container_radius": 12,
                    "stroke_width": 1.25,
                    "connector_width": 1.45,
                    "edge_style": edge_style,
                    "marker_style": "stealth",
                    "edge_label_bg": "pill",
                    "elevation": "soft",
                },
                "appearances": appearances,
            })
        }
        Some(preset_id) => {
            let mut doc = serde_json::json!({
                "schema_version": 2,
                "extends": preset_id,
                "typography": {
                    "sans": SANS_STACK,
                    "mono": MONO_STACK,
                    "serif": SERIF_STACK,
                },
            });
            // Keep Sketch's own `edge_style: "sketch"` so hand-drawn strokes remain active.
            if key.theme != MermaidTheme::Sketch {
                let edge_style = match key.edge_style {
                    MermaidEdgeStyle::Curved => "curved",
                    MermaidEdgeStyle::Rounded | MermaidEdgeStyle::Orthogonal => "orthogonal",
                };
                doc["form"] = serde_json::json!({ "edge_style": edge_style });
            }
            doc
        }
    };
    let bytes = serde_json::to_vec(&document_json).ok()?;
    let document = compiler.parse_json(&bytes).ok()?;
    let selection = ThemeSelection::document(document, Some(appearance)).ok()?;
    if key.theme == MermaidTheme::Kith { Some(selection.with_background(Color::TRANSPARENT)) } else { Some(selection) }
}

fn opaque_rgb(color: Hsla) -> u32 {
    let rgb = color.to_rgb();
    pack_rgb(rgb.r, rgb.g, rgb.b)
}

fn blend_rgb(fg: Hsla, bg: u32) -> u32 {
    let rgb = fg.to_rgb();
    let alpha = fg.a.clamp(0., 1.);
    mix_rgb(pack_rgb(rgb.r, rgb.g, rgb.b), bg, alpha)
}

fn mix_rgb(fg: u32, bg: u32, t: f32) -> u32 {
    let t = t.clamp(0., 1.);
    let inv = 1. - t;
    let r = channel_f(fg, 16) * t + channel_f(bg, 16) * inv;
    let g = channel_f(fg, 8) * t + channel_f(bg, 8) * inv;
    let b = channel_f(fg, 0) * t + channel_f(bg, 0) * inv;
    pack_rgb(r, g, b)
}

fn channel_f(rgb: u32, shift: u32) -> f32 {
    ((rgb >> shift) & 0xFF) as f32 / 255.
}

fn pack_rgb(r: f32, g: f32, b: f32) -> u32 {
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
    (byte(r) << 16) | (byte(g) << 8) | byte(b)
}

fn format_hex(rgb: u32) -> String {
    format!("#{:06X}", rgb & 0xFF_FFFF)
}

#[cfg(test)]
mod tests {
    use super::{Diagram, KithDiagramPalette, MermaidEdgeStyle, MermaidTheme, RenderKey};
    use gpui_kit::SvgRenderer;
    use std::sync::Arc;

    fn sample_palette(dark: bool) -> KithDiagramPalette {
        if dark {
            KithDiagramPalette {
                canvas: 0x1F1F21,
                surface: 0x29292C,
                ink: 0xF4F3EF,
                accent: 0xE8E6E1,
                container: 0x1F1F21,
                emphasis: 0x4A4A4F,
                border: 0x5E5E62,
                connector: 0x8A8987,
                guide: 0x353538,
                muted: 0x9E9B96,
            }
        } else {
            KithDiagramPalette {
                canvas: 0xFCFBFA,
                surface: 0xF8F7F5,
                ink: 0x171615,
                accent: 0x1C1B1A,
                container: 0xF1EFEC,
                emphasis: 0xDFDDDA,
                border: 0xB5B2AE,
                connector: 0x82807D,
                guide: 0xE5E3E0,
                muted: 0x63615E,
            }
        }
    }

    #[test]
    fn mermaid_renders_project_architecture_examples() {
        let mut count = 0;
        for block in include_str!("../../../../docs/architecture.md").split("\x60\x60\x60mermaid\n").skip(1) {
            let (source, _) = block.split_once("\x60\x60\x60").unwrap();
            let diagram = Diagram::parse(source).unwrap_or_else(|| panic!("unsupported diagram: {source}"));
            for dark in [false, true] {
                let key = RenderKey {
                    theme: MermaidTheme::Kith,
                    edge_style: MermaidEdgeStyle::Curved,
                    dark,
                    palette: Some(sample_palette(dark)),
                };
                let graphic = diagram.graphic_for(key).unwrap();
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
    fn mermaid_renders_all_themes_and_edge_styles() {
        let flowchart = "flowchart LR\nA[Start] -->|ok| B{Check}\nB -->|yes| C[Done]\nB -->|no| A";
        let sequence = "sequenceDiagram\nClient->>Server: Request\nServer-->>Client: Response";
        let state = "stateDiagram-v2\n[*] --> Idle\nIdle --> Running: start\nRunning --> [*]";
        for source in [flowchart, sequence, state] {
            let diagram = Diagram::parse(source).unwrap();
            for theme in MermaidTheme::ALL {
                for edge_style in MermaidEdgeStyle::ALL {
                    for dark in [false, true] {
                        let key = RenderKey {
                            theme,
                            edge_style,
                            dark,
                            palette: (theme == MermaidTheme::Kith).then(|| sample_palette(dark)),
                        };
                        let graphic = diagram.graphic_for(key).unwrap_or_else(|| {
                            panic!("failed to render theme={theme:?} edge={edge_style:?} dark={dark} for:\n{source}")
                        });
                        let svg = std::str::from_utf8(&graphic.image.bytes).unwrap();
                        assert!(svg.contains("<svg"), "missing <svg for {theme:?}/{edge_style:?}/{dark}");
                    }
                }
            }
        }
    }

    #[test]
    fn invalid_diagrams_remain_code() {
        assert!(Diagram::parse("graph TD\nA -->").is_none());
        assert!(Diagram::parse("unknown\nA-->B").is_none());
    }
}
