//! Document-only image resolution. Never hand an untrusted URI to GPUI's default loader.
mod load;

use super::{app::AppView, i18n::t, live::UiCmd};
use futures::{StreamExt as _, channel::mpsc};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::*;
use kith_protocol::{
    files::{Browse, Contents},
    ids::SessionId,
};
use load::Source;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

#[derive(Clone, Debug)]
pub(super) struct Request {
    source: Source,
    session: Option<SessionId>,
    reply: mpsc::UnboundedSender<Option<image::Frame>>,
}

impl Request {
    pub(super) fn browse(&self) -> Option<Browse> {
        let Source::Project(path) = &self.source else { return None };
        Some(Browse::Download { session: self.session.clone()?, path: path.clone() })
    }

    pub(super) async fn finish(self, local: Option<Contents>) {
        let bytes = match (self.source, local) {
            (Source::Project(_), Some(Contents::Binary { bytes, .. })) => Some(bytes),
            (Source::Remote(url), _) => load::fetch(url).await,
            _ => None,
        };
        let decode = move || bytes.as_deref().and_then(load::decode);
        #[cfg(not(target_family = "wasm"))]
        let frame = tokio::task::spawn_blocking(decode).await.ok().flatten();
        #[cfg(target_family = "wasm")]
        let frame = decode();
        let _ = self.reply.unbounded_send(frame);
    }
}

enum Entry {
    Consent,
    Loading,
    Ready(Arc<RenderImage>),
    Failed,
}

pub(super) struct Images {
    id: EntityId,
    session: Option<SessionId>,
    document: String,
    entries: Mutex<BTreeMap<String, Entry>>,
    queue: mpsc::UnboundedSender<(String, Option<Source>)>,
}

impl AppView {
    pub(super) fn images_for(
        &mut self,
        id: EntityId,
        session: Option<SessionId>,
        document: &str,
        cx: &mut Context<Self>,
    ) -> Arc<Images> {
        if let Some(images) = &self.document_images
            && images.id == id
            && images.session == session
            && images.document == document
        {
            return images.clone();
        }
        let (queue, mut pending) = mpsc::unbounded();
        let images = Arc::new(Images {
            id,
            session: session.clone(),
            document: document.into(),
            entries: Mutex::default(),
            queue,
        });
        self.document_images = Some(images.clone());
        let cache = Arc::downgrade(&images);
        let commands = self.cmd_tx.clone();
        // Serialize downloads and bound retained pixels across the entire active document.
        cx.spawn(async move |this, cx| {
            let mut remaining = 16 * 1024 * 1024usize;
            while let Some((key, source)) = pending.next().await {
                if cache.strong_count() == 0 {
                    break;
                }
                if let Some(source) = source {
                    let (reply, mut result) = mpsc::unbounded();
                    let request = Request { source, session: session.clone(), reply };
                    let frame = if remaining > 0 && commands.unbounded_send(UiCmd::DocumentImage(request)).is_ok() {
                        result.next().await.flatten()
                    } else {
                        None
                    };
                    let Some(cache) = cache.upgrade() else { break };
                    let entry = if let Some(frame) = frame
                        && frame.buffer().len() / 4 <= remaining
                    {
                        remaining -= frame.buffer().len() / 4;
                        Entry::Ready(Arc::new(RenderImage::new(vec![frame])))
                    } else {
                        Entry::Failed
                    };
                    if let Ok(mut entries) = cache.entries.lock() {
                        entries.insert(key, entry);
                    }
                }
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
        images
    }
}

impl Images {
    pub(super) fn resolver(self: &Arc<Self>) -> impl Fn(&SharedUri) -> ImageSource + Send + Sync + 'static + use<> {
        // TextViewState can outlive the active tab. It must not retain the cache or its worker.
        let cache = Arc::downgrade(self);
        move |uri| {
            let cache = cache.clone();
            let uri = uri.clone();
            ImageSource::from(move |_: &mut Window, _: &mut App| {
                match cache.upgrade().and_then(|images| images.lookup(uri.as_ref())) {
                    Some(Entry::Ready(image)) => Some(Ok(image)),
                    Some(Entry::Loading) => None,
                    _ => Some(Err(ImageCacheError::Asset("unavailable".into()))),
                }
            })
        }
    }

    fn lookup(&self, raw: &str) -> Option<Entry> {
        let mut entries = self.entries.lock().ok()?;
        if let Some(entry) = entries.get(raw) {
            return match entry {
                Entry::Ready(image) => Some(Entry::Ready(image.clone())),
                Entry::Loading => Some(Entry::Loading),
                _ => None,
            };
        }
        if entries.len() >= 48 {
            return None;
        }
        let source = Source::parse(&self.document, raw)?;
        let automatic = source.automatic();
        entries.insert(raw.into(), if automatic { Entry::Loading } else { Entry::Consent });
        self.queue.unbounded_send((raw.into(), automatic.then_some(source))).ok()?;
        automatic.then_some(Entry::Loading)
    }

    // TextView controls inline hit targets (including links around badges). Keep permission
    // actions separate so approving an image never also follows the enclosing link.
    pub(super) fn controls(self: &Arc<Self>) -> Vec<Button> {
        let Ok(entries) = self.entries.lock() else { return Vec::new() };
        entries
            .iter()
            .filter(|(_, entry)| matches!(entry, Entry::Consent))
            .enumerate()
            .filter_map(|(i, (key, _))| {
                let source = Source::parse(&self.document, key)?;
                let Source::Remote(url) = &source else { return None };
                let label = format!("{} · {}", t("markdown-load-image"), url.origin().ascii_serialization());
                let images = self.clone();
                let key = key.clone();
                Some(Button::new(("load-document-image", i)).ghost().label(label).tooltip(url.to_string()).on_click(
                    move |_, _, cx| {
                        if let Ok(mut entries) = images.entries.lock()
                            && let Some(entry @ Entry::Consent) = entries.get_mut(&key)
                        {
                            *entry = Entry::Loading;
                            let _ = images.queue.unbounded_send((key.clone(), Some(source.clone())));
                            cx.refresh_windows();
                        }
                    },
                ))
            })
            .collect()
    }
}
