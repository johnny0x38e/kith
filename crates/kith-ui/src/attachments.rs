//! Image attachment selection and preview decoding (K-150).

use super::app::AppView;
use super::error_ui;
use super::i18n::t;
use base64::Engine as _;
#[cfg(not(target_family = "wasm"))]
use gpui_kit::PathPromptOptions;
use gpui_kit::{ClipboardEntry, ClipboardItem, Context, Image, ImageFormat, Window};
use kith_protocol::message::{ImageAttachment, MAX_IMAGE_BYTES, MAX_IMAGES_PER_MESSAGE};
use std::sync::Arc;

const IMAGE_CACHE_LIMIT: usize = 128;

fn image_format(media_type: &str) -> Option<ImageFormat> {
    match media_type {
        "image/png" => Some(ImageFormat::Png),
        "image/jpeg" => Some(ImageFormat::Jpeg),
        "image/gif" => Some(ImageFormat::Gif),
        "image/webp" => Some(ImageFormat::Webp),
        _ => None,
    }
}

fn media_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

fn attachment(name: Option<String>, bytes: Vec<u8>) -> Result<ImageAttachment, &'static str> {
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err("chat-image-too-large");
    }
    let media_type = media_type(&bytes).ok_or("chat-image-unsupported-format")?;
    Ok(ImageAttachment {
        media_type: media_type.into(),
        data: base64::engine::general_purpose::STANDARD.encode(bytes),
        name,
    })
}

fn attachments_from_bytes(images: Vec<Vec<u8>>) -> Result<Vec<ImageAttachment>, &'static str> {
    if images.len() > MAX_IMAGES_PER_MESSAGE {
        return Err("chat-image-limit");
    }
    let mut attachments = Vec::with_capacity(images.len());
    for bytes in images {
        attachments.push(attachment(None, bytes)?);
    }
    if attachments.is_empty() { Err("chat-image-read-failed") } else { Ok(attachments) }
}

#[cfg(not(target_family = "wasm"))]
fn is_image_path(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ["png", "jpg", "jpeg", "gif", "webp"].iter().any(|known| ext.eq_ignore_ascii_case(known)))
}

#[cfg(not(target_family = "wasm"))]
enum PastedImages {
    Bytes(Vec<Vec<u8>>),
    Paths(Vec<std::path::PathBuf>),
}

#[cfg(target_family = "wasm")]
enum PastedImages {
    Bytes(Vec<Vec<u8>>),
}

impl PastedImages {
    fn decode(self) -> Result<Vec<ImageAttachment>, &'static str> {
        match self {
            Self::Bytes(images) => attachments_from_bytes(images),
            #[cfg(not(target_family = "wasm"))]
            Self::Paths(paths) => read_paths(paths),
        }
    }
}

fn clipboard_payload(item: &ClipboardItem) -> Option<PastedImages> {
    let mut images = Vec::new();
    for entry in item.entries() {
        if let ClipboardEntry::Image(image) = entry {
            images.push(image.bytes.clone());
        }
    }
    if !images.is_empty() {
        return Some(PastedImages::Bytes(images));
    }
    #[cfg(not(target_family = "wasm"))]
    for entry in item.entries() {
        if let ClipboardEntry::ExternalPaths(paths) = entry {
            let paths = paths.paths();
            if !paths.is_empty() && paths.iter().all(|path| is_image_path(path)) {
                return Some(PastedImages::Paths(paths.to_vec()));
            }
        }
    }
    None
}

impl AppView {
    pub(super) fn current_model_supports_images(&self) -> bool {
        let Some(spec) = self.active_model_spec() else {
            return false;
        };
        let Some((provider, model)) = spec.split_once('/') else { return false };
        self.providers
            .providers
            .iter()
            .find(|option| option.id == provider)
            .and_then(|option| option.models.iter().find(|item| item.id == model))
            .and_then(|item| item.capabilities.images.value())
            .copied()
            .unwrap_or(false)
    }

    fn images_allowed(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.current_model_supports_images() {
            return true;
        }
        error_ui::push_error(t("chat-images-unsupported"), window, cx);
        cx.notify();
        false
    }

    pub(super) fn receive_images(
        &mut self,
        result: Result<Vec<ImageAttachment>, &'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(images) => {
                let room = MAX_IMAGES_PER_MESSAGE.saturating_sub(self.attachments.len());
                if images.len() > room {
                    error_ui::push_error(t("chat-image-limit"), window, cx);
                }
                self.attachments.extend(images.into_iter().take(room));
            }
            Err(key) => error_ui::push_error(t(key), window, cx),
        }
        cx.notify();
    }

    pub(super) fn remove_attachment(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.attachments.len() {
            self.attachments.remove(index);
            cx.notify();
        }
    }

    /// Attach images from a paste payload. Returns whether the paste was consumed.
    pub(super) fn paste_images(&mut self, item: &ClipboardItem, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(payload) = clipboard_payload(item) else {
            return false;
        };
        if !self.images_allowed(window, cx) {
            return true;
        }
        cx.spawn_in(window, async move |this, cx| {
            let images = cx.background_executor().spawn(async move { payload.decode() }).await;
            let _ = this.update_in(cx, |this, window, cx| this.receive_images(images, window, cx));
        })
        .detach();
        true
    }

    #[cfg(target_family = "wasm")]
    pub(super) fn receive_pasted_images(
        &mut self,
        result: Result<Vec<ImageAttachment>, &'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.images_allowed(window, cx) {
            return;
        }
        self.receive_images(result, window, cx);
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn pick_images(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.images_allowed(window, cx) {
            return;
        }
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t("chat-attach")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let images = cx.background_executor().spawn(async move { read_paths(paths) }).await;
            let _ = this.update_in(cx, |this, window, cx| this.receive_images(images, window, cx));
        })
        .detach();
    }

    #[cfg(target_family = "wasm")]
    pub(super) fn pick_images(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.images_allowed(window, cx) {
            return;
        }
        let receiver = match web_picker() {
            Ok(receiver) => receiver,
            Err(key) => {
                error_ui::push_error(t(key), window, cx);
                cx.notify();
                return;
            }
        };
        cx.spawn_in(window, async move |this, cx| {
            let Ok(files) = receiver.await else { return };
            let images = read_web_files(files).await;
            let _ = this.update_in(cx, |this, window, cx| this.receive_images(images, window, cx));
        })
        .detach();
    }
}

/// Decode and cache an image from an attachment payload.
pub(super) fn cached_source(
    cache: &mut std::collections::HashMap<u64, Arc<Image>>,
    image: &ImageAttachment,
) -> Option<Arc<Image>> {
    cached_source_parts(cache, &image.media_type, &image.data)
}

pub(super) fn cached_source_parts(
    cache: &mut std::collections::HashMap<u64, Arc<Image>>,
    media_type: &str,
    data: &str,
) -> Option<Arc<Image>> {
    use std::hash::{Hash as _, Hasher as _};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    media_type.hash(&mut hasher);
    data.hash(&mut hasher);
    let key = hasher.finish();
    if let Some(cached) = cache.get(&key) {
        return Some(cached.clone());
    }
    let format = image_format(media_type)?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).ok()?;
    let decoded = Arc::new(Image::from_bytes(format, bytes));
    if cache.len() >= IMAGE_CACHE_LIMIT {
        cache.clear();
    }
    cache.insert(key, decoded.clone());
    Some(decoded)
}

#[cfg(not(target_family = "wasm"))]
fn read_paths(paths: Vec<std::path::PathBuf>) -> Result<Vec<ImageAttachment>, &'static str> {
    if paths.len() > MAX_IMAGES_PER_MESSAGE {
        return Err("chat-image-limit");
    }
    let mut images = Vec::with_capacity(paths.len());
    for path in paths {
        let bytes = std::fs::read(&path).map_err(|_| "chat-image-read-failed")?;
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned());
        images.push(attachment(name, bytes)?);
    }
    if images.is_empty() { Err("chat-image-read-failed") } else { Ok(images) }
}

#[cfg(target_family = "wasm")]
fn web_picker() -> Result<futures::channel::oneshot::Receiver<Vec<web_sys::File>>, &'static str> {
    use wasm_bindgen::JsCast as _;
    use wasm_bindgen::closure::Closure;
    use web_sys::HtmlInputElement;

    let document = web_sys::window().and_then(|window| window.document()).ok_or("chat-image-read-failed")?;
    let input = document
        .create_element("input")
        .map_err(|_| "chat-image-read-failed")?
        .dyn_into::<HtmlInputElement>()
        .map_err(|_| "chat-image-read-failed")?;
    input.set_type("file");
    input.set_accept("image/png,image/jpeg,image/gif,image/webp");
    input.set_multiple(true);
    input.set_attribute("style", "display:none").map_err(|_| "chat-image-read-failed")?;
    document.body().ok_or("chat-image-read-failed")?.append_child(&input).map_err(|_| "chat-image-read-failed")?;

    let (tx, rx) = futures::channel::oneshot::channel();
    let input_for_handler = input.clone();
    let tx = std::rc::Rc::new(std::cell::RefCell::new(Some(tx)));
    let handler = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
        let files = input_for_handler
            .files()
            .map(|list| (0..list.length()).filter_map(|index| list.get(index)).collect())
            .unwrap_or_default();
        if let Some(tx) = tx.borrow_mut().take() {
            let _ = tx.send(files);
        }
    });
    input
        .add_event_listener_with_callback("change", handler.as_ref().unchecked_ref())
        .map_err(|_| "chat-image-read-failed")?;
    handler.forget();
    input.click();
    Ok(rx)
}

#[cfg(target_family = "wasm")]
thread_local! {
    static WEB_COMPOSER_FOCUSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(target_family = "wasm")]
pub(super) fn set_web_composer_focused(focused: bool) {
    WEB_COMPOSER_FOCUSED.with(|state| state.set(focused));
}

/// DOM paste events expose image files only on the web, and only in their
/// `clipboardData`; capture them before gpui-pre-web's input handler drops
/// them and forward the bytes to the composer.
#[cfg(target_family = "wasm")]
pub(super) fn install_web_paste_listener(
    tx: futures::channel::mpsc::UnboundedSender<Result<Vec<ImageAttachment>, &'static str>>,
) -> Result<(), &'static str> {
    use wasm_bindgen::JsCast as _;
    use wasm_bindgen::closure::Closure;
    use web_sys::{AddEventListenerOptions, ClipboardEvent};

    let window = web_sys::window().ok_or("chat-image-read-failed")?;
    let handler = Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
        if !WEB_COMPOSER_FOCUSED.with(|state| state.get()) {
            return;
        }
        let Ok(event) = event.dyn_into::<ClipboardEvent>() else { return };
        let Some(data) = event.clipboard_data() else { return };
        let items = data.items();
        let mut files = Vec::new();
        for index in 0..items.length() {
            let Some(item) = items.get(index) else { continue };
            if item.kind() == "file"
                && item.type_().starts_with("image/")
                && let Ok(Some(file)) = item.get_as_file()
            {
                files.push(file);
            }
        }
        if files.is_empty() {
            return;
        }
        event.prevent_default();
        event.stop_propagation();
        let tx = tx.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let _ = tx.unbounded_send(read_web_files(files).await);
        });
    });
    let options = AddEventListenerOptions::new();
    options.set_capture(true);
    window
        .add_event_listener_with_callback_and_add_event_listener_options(
            "paste",
            handler.as_ref().unchecked_ref(),
            &options,
        )
        .map_err(|_| "chat-image-read-failed")?;
    handler.forget();
    Ok(())
}

#[cfg(target_family = "wasm")]
async fn read_web_files(files: Vec<web_sys::File>) -> Result<Vec<ImageAttachment>, &'static str> {
    use js_sys::Uint8Array;
    use wasm_bindgen_futures::JsFuture;
    use web_sys::Blob;

    if files.len() > MAX_IMAGES_PER_MESSAGE {
        return Err("chat-image-limit");
    }
    let mut images = Vec::with_capacity(files.len());
    for file in files {
        let name = Some(file.name());
        let buffer = JsFuture::from(Blob::array_buffer(&file)).await.map_err(|_| "chat-image-read-failed")?;
        let bytes = Uint8Array::new(&buffer).to_vec();
        images.push(attachment(name, bytes)?);
    }
    Ok(images)
}
