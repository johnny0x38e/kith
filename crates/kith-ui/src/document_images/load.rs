use image::{Frame, ImageReader, RgbaImage};
use resvg::{tiny_skia, usvg};
use std::sync::{Arc, LazyLock};
use url::Url;

const MAX_BYTES: usize = 5 * 1024 * 1024;
const MAX_SIDE: u32 = 4096;
const MAX_PIXELS: u32 = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Source {
    Project(String),
    Remote(Url),
}

impl Source {
    pub(super) fn parse(document: &str, raw: &str) -> Option<Self> {
        if raw.len() > 4096 || raw.trim() != raw || raw.contains('\\') || raw.chars().any(char::is_control) {
            return None;
        }
        if let Some((scheme, rest)) = raw.split_once("://") {
            let authority = rest.split(['/', '?', '#']).next()?;
            if !scheme.eq_ignore_ascii_case("https") || authority.is_empty() || authority.contains('@') {
                return None;
            }
            let mut url = Url::parse(raw).ok()?;
            url.set_fragment(None);
            return Some(Self::Remote(url));
        }
        let path = percent_encoding::percent_decode_str(raw.split(['?', '#']).next()?).decode_utf8().ok()?;
        if path.is_empty() || path.starts_with('/') || document.starts_with('/') {
            return None;
        }
        let mut parts = Vec::new();
        let base = document.rsplit_once('/').map_or("", |(dir, _)| dir);
        for part in base.split('/').chain(path.split('/')) {
            match part {
                "" | "." => continue,
                ".." => {
                    parts.pop()?;
                }
                _ if part.contains([':', '\\']) || part.chars().any(char::is_control) => return None,
                _ => parts.push(part),
            }
        }
        (!parts.is_empty()).then(|| Self::Project(parts.join("/")))
    }

    pub(super) fn automatic(&self) -> bool {
        let Self::Remote(url) = self else { return true };
        if url.port().is_some() {
            return false;
        }
        match url.host_str() {
            Some("img.shields.io") => url.path().len() > 1,
            Some("github.com") => {
                let parts: Vec<_> = url.path().split('/').collect();
                matches!(parts.as_slice(), ["", owner, repo, "actions", "workflows", workflow, "badge.svg"]
                    if !owner.is_empty() && !repo.is_empty() && (workflow.ends_with(".yml") || workflow.ends_with(".yaml")))
            }
            _ => false,
        }
    }
}

fn fits(width: u32, height: u32) -> bool {
    (1..=MAX_SIDE).contains(&width) && (1..=MAX_SIDE).contains(&height) && width * height <= MAX_PIXELS
}

pub(super) fn decode(bytes: &[u8]) -> Option<Frame> {
    if bytes.len() > MAX_BYTES {
        return None;
    }
    let mut pixels = match image::guess_format(bytes) {
        Ok(
            format @ (image::ImageFormat::Png
            | image::ImageFormat::Jpeg
            | image::ImageFormat::Gif
            | image::ImageFormat::WebP),
        ) => {
            let mut reader = ImageReader::with_format(std::io::Cursor::new(bytes), format);
            let (w, h) = ImageReader::with_format(std::io::Cursor::new(bytes), format).into_dimensions().ok()?;
            if !fits(w, h) {
                return None;
            }
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(MAX_SIDE);
            limits.max_image_height = Some(MAX_SIDE);
            limits.max_alloc = Some(64 * 1024 * 1024);
            reader.limits(limits);
            reader.decode().ok()?.into_rgba8()
        }
        _ => svg(bytes)?,
    };
    // GPUI expects BGRA, including on the web.
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(Frame::new(pixels))
}

fn svg(bytes: &[u8]) -> Option<RgbaImage> {
    if bytes.len() > 512 * 1024 {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let doc = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions { nodes_limit: 8192, ..Default::default() },
    )
    .ok()?;
    if doc.root_element().tag_name().name() != "svg"
        || doc.descendants().any(|node| {
            // Shields badges apply a Gaussian blur to their text shadow. External references
            // stay blocked through the usvg resolvers below; reject embedded raster images.
            matches!(node.tag_name().name(), "pattern" | "use" | "image" | "marker" | "feImage")
                || node.ancestors().take(65).count() > 64
        })
    {
        return None;
    }
    static FONTS: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
        let mut fonts = usvg::fontdb::Database::new();
        fonts.load_font_data(include_bytes!("../../assets/fonts/InterVariable.ttf").to_vec());
        fonts.set_sans_serif_family("Inter");
        Arc::new(fonts)
    });
    let options = usvg::Options {
        font_family: "Inter".into(),
        fontdb: Arc::clone(&FONTS),
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(text, &options).ok()?;
    let size = tree.size().to_int_size();
    if !fits(size.width(), size.height()) {
        return None;
    }
    let mut pixmap = tiny_skia::Pixmap::new(size.width(), size.height())?;
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut pixmap.as_mut());
    let mut pixels = RgbaImage::new(size.width(), size.height());
    for (out, src) in pixels.pixels_mut().zip(pixmap.pixels()) {
        let c = src.demultiply();
        *out = image::Rgba([c.red(), c.green(), c.blue(), c.alpha()]);
    }
    Some(pixels)
}

#[cfg(not(target_family = "wasm"))]
pub(super) async fn fetch(url: Url) -> Option<Vec<u8>> {
    let client = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .ok()?;
    let mut response = client.get(url).send().await.ok()?;
    if !response.status().is_success() || response.content_length().is_some_and(|n| n > MAX_BYTES as u64) {
        return None;
    }
    let mut result = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > MAX_BYTES - result.len() {
            return None;
        }
        result.extend_from_slice(&chunk);
    }
    Some(result)
}

#[cfg(target_family = "wasm")]
pub(super) async fn fetch(url: Url) -> Option<Vec<u8>> {
    use wasm_bindgen::JsCast as _;
    use wasm_bindgen_futures::JsFuture;
    use web_sys::{
        AbortController, ReadableStreamDefaultReader, RequestCredentials, RequestInit, RequestRedirect, Response,
    };

    let controller = AbortController::new().ok()?;
    let init = RequestInit::new();
    init.set_signal(Some(&controller.signal()));
    init.set_credentials(RequestCredentials::Omit);
    init.set_redirect(RequestRedirect::Error);
    init.set_referrer("");
    let request = async {
        let promise = web_sys::window()?.fetch_with_str_and_init(url.as_str(), &init);
        let response = JsFuture::from(promise).await.ok()?.dyn_into::<Response>().ok()?;
        if !response.ok() || response.redirected() {
            return None;
        }
        let reader = response.body()?.get_reader().dyn_into::<ReadableStreamDefaultReader>().ok()?;
        let mut result = Vec::new();
        loop {
            let read = JsFuture::from(reader.read()).await.ok()?;
            if js_sys::Reflect::get(&read, &"done".into()).ok()?.as_bool()? {
                return Some(result);
            }
            let chunk = js_sys::Reflect::get(&read, &"value".into()).ok()?.dyn_into::<js_sys::Uint8Array>().ok()?;
            if chunk.length() as usize > MAX_BYTES - result.len() {
                return None;
            }
            result.extend_from_slice(&chunk.to_vec());
        }
    };
    let timeout = gloo_timers::future::TimeoutFuture::new(15_000);
    let result = match futures::future::select(Box::pin(request), timeout).await {
        futures::future::Either::Left((bytes, _)) => bytes,
        futures::future::Either::Right(_) => None,
    };
    controller.abort();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_paths_are_relative_to_document_and_confined() {
        assert_eq!(Source::parse("docs/a.md", "../img/a%20b.png?v=1#x"), Some(Source::Project("img/a b.png".into())));
        for path in [
            "../../x",
            "%2e%2e/%2E%2E/x",
            "/x",
            "//host/x",
            "C:/x",
            "a%5Cb",
            "file:///x",
            "data:image/png,x",
            "http://a/b",
            "https://user:pass@host/x",
            "https://@host/x",
        ] {
            assert_eq!(Source::parse("docs/a.md", path), None, "{path}");
        }
    }

    #[test]
    fn only_badges_are_automatic_remote_sources() {
        for url in [
            "https://github.com/a/b/actions/workflows/build.yml/badge.svg?branch=x",
            "https://img.shields.io/github/v/release/a/b",
        ] {
            assert!(Source::parse("README.md", url).unwrap().automatic());
        }
        for url in [
            "https://github.com/a/b/raw/badge.svg",
            "https://img.shields.io.example/badge/x",
            "https://img.shields.io:444/x",
            "https://example.com/x",
        ] {
            assert!(!Source::parse("README.md", url).unwrap().automatic());
        }
    }

    #[test]
    fn both_readme_headers_use_only_automatic_images() {
        for document in [include_str!("../../../../README.md"), include_str!("../../../../README.zh-CN.md")] {
            let header = document.split("</div>").next().unwrap();
            let images: Vec<_> = header
                .split("<img src=\"")
                .skip(1)
                .map(|tag| {
                    let (src, _) = tag.split_once('"').unwrap();
                    Source::parse("README.md", src).unwrap()
                })
                .collect();
            assert_eq!(images.first(), Some(&Source::Project("assets/icons/flying.svg".into())));
            assert!(images.len() > 1 && images.iter().all(Source::automatic));
        }
    }

    #[test]
    fn readme_logo_and_badges_decode_without_external_references() {
        assert!(decode(include_bytes!("../../../../assets/icons/flying.svg")).is_some());
        let badge = br#"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="20"><text y="16" font-family="sans-serif">Kith</text></svg>"#;
        assert!(decode(badge).unwrap().buffer().pixels().any(|p| p.0[3] != 0));
        // Shields.io badges blur their text shadow with a Gaussian filter.
        let shield = br##"<svg xmlns="http://www.w3.org/2000/svg" width="140" height="20" role="img" aria-label="license: Apache-2.0"><title>license: Apache-2.0</title><filter id="blur"><feGaussianBlur stdDeviation="16"/></filter><linearGradient id="s" x2="0" y2="100%"><stop offset="0" stop-color="#bbb" stop-opacity=".1"/><stop offset="1" stop-opacity=".1"/></linearGradient><clipPath id="r"><rect width="140" height="20" rx="3"/></clipPath><g clip-path="url(#r)"><rect width="61" height="20" fill="#555"/><rect x="61" width="79" height="20" fill="#007ec6"/><rect width="140" height="20" fill="url(#s)"/></g><g fill="#fff" text-anchor="middle" font-family="Verdana,Geneva,DejaVu Sans,sans-serif" text-rendering="geometricPrecision" font-size="110"><g transform="scale(.1)"><g aria-hidden="true" fill="#010101"><text x="315" y="150" fill-opacity=".8" filter="url(#blur)" textLength="510">license</text><text x="315" y="150" fill-opacity=".3" filter="url(#blur)" textLength="510">license</text></g><text x="315" y="140" textLength="510">license</text></g><g transform="scale(.1)"><g aria-hidden="true" fill="#010101"><text x="995" y="150" fill-opacity=".8" filter="url(#blur)" textLength="690">Apache-2.0</text><text x="995" y="150" fill-opacity=".3" filter="url(#blur)" textLength="690">Apache-2.0</text></g><text x="995" y="140" textLength="690">Apache-2.0</text></g></g></svg>"##;
        let pixels = decode(shield).unwrap();
        assert_eq!(pixels.buffer().width(), 140);
        assert!(pixels.buffer().pixels().any(|p| p.0[3] != 0));
        assert!(decode(br#"<svg xmlns="http://www.w3.org/2000/svg" width="4096" height="4096"/>"#).is_none());
        assert!(
            decode(br#"<svg xmlns="http://www.w3.org/2000/svg"><image href="file:///etc/passwd"/></svg>"#).is_none()
        );
        assert!(decode(br#"<svg xmlns="http://www.w3.org/2000/svg"><filter id="x"><feImage href="https://example.com/a.png"/></filter></svg>"#).is_none());
        assert!(decode(&vec![0; MAX_BYTES + 1]).is_none());
    }
}
