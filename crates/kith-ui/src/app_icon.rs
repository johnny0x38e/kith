use gpui_kit::{Image, ImageFormat, IntoElement, Styled, Window, img, px};
use kith_protocol::owner::AppIcon;
use std::sync::{Arc, LazyLock};

fn svg(icon: AppIcon) -> &'static [u8] {
    match icon {
        AppIcon::Flying => include_bytes!("../../../assets/icons/flying.svg"),
        AppIcon::Perched => include_bytes!("../../../assets/icons/perched.svg"),
    }
}

pub(super) fn preview(icon: AppIcon, size: f32) -> impl IntoElement {
    fn image(icon: AppIcon) -> Arc<Image> {
        Arc::new(Image::from_bytes(ImageFormat::Svg, svg(icon).to_vec()))
    }
    static FLYING: LazyLock<Arc<Image>> = LazyLock::new(|| image(AppIcon::Flying));
    static PERCHED: LazyLock<Arc<Image>> = LazyLock::new(|| image(AppIcon::Perched));
    let source = match icon {
        AppIcon::Flying => FLYING.clone(),
        AppIcon::Perched => PERCHED.clone(),
    };
    img(source).size(px(size)).flex_none()
}

#[cfg(target_family = "wasm")]
pub(super) fn apply(icon: AppIcon, _: &mut Window) {
    let href = match icon {
        AppIcon::Flying => "assets/flying.svg",
        AppIcon::Perched => "assets/perched.svg",
    };
    if let Some(link) =
        web_sys::window().and_then(|window| window.document()).and_then(|doc| doc.get_element_by_id("kith-icon"))
    {
        let _ = link.set_attribute("href", href);
    }
}

#[cfg(target_os = "macos")]
pub(super) fn apply(icon: AppIcon, _: &mut Window) {
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage, NSImageScaling, NSImageView};
    use objc2_foundation::NSData;

    let Some(mtm) = MainThreadMarker::new() else { return };
    let bytes: &[u8] = match icon {
        AppIcon::Flying => include_bytes!(concat!(env!("OUT_DIR"), "/flying-macos.png")),
        AppIcon::Perched => include_bytes!(concat!(env!("OUT_DIR"), "/perched-macos.png")),
    };
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(bytes)) else { return };
    let tile = NSApplication::sharedApplication(mtm).dockTile();
    let view = NSImageView::imageViewWithImage(&image, mtm);
    view.setFrameSize(tile.size());
    view.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
    tile.setContentView(Some(&view));
    tile.display();
}

#[cfg(target_os = "linux")]
pub(super) fn apply(icon: AppIcon, window: &mut Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
    if let RawWindowHandle::Xcb(xcb) = handle.as_raw()
        && let Err(error) = set_x11_icon(icon, xcb.window.get())
    {
        eprintln!("kith-ui: cannot set window icon: {error}");
    }
}

#[cfg(target_os = "linux")]
fn set_x11_icon(icon: AppIcon, id: u32) -> gpui_kit::Result<()> {
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, PropMode};
    use x11rb::wrapper::ConnectionExt as _;

    let rgba: &[u8; 128 * 128 * 4] = match icon {
        AppIcon::Flying => include_bytes!(concat!(env!("OUT_DIR"), "/flying.rgba")),
        AppIcon::Perched => include_bytes!(concat!(env!("OUT_DIR"), "/perched.rgba")),
    };
    let mut data = vec![128, 128];
    data.extend(rgba.as_chunks::<4>().0.iter().map(|&[r, g, b, a]| u32::from_be_bytes([a, r, g, b])));
    let (connection, _) = x11rb::connect(None)?;
    let atom = connection.intern_atom(false, b"_NET_WM_ICON")?.reply()?.atom;
    connection.change_property32(PropMode::REPLACE, id, atom, AtomEnum::CARDINAL, &data)?.check()?;
    Ok(())
}

#[cfg(not(any(target_family = "wasm", target_os = "macos", target_os = "linux")))]
pub(super) fn apply(_: AppIcon, _: &mut Window) {}
