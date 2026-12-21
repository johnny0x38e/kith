use gpui_kit::{Image, ImageFormat, IntoElement, Styled, Window, img, px};
use kith_protocol::config::AppIcon;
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

/// Transparent swallow mark for the empty-chat greeting, adapted for light and dark canvases.
pub(super) fn mark(icon: AppIcon, dark: bool, size: f32) -> impl IntoElement {
    const FLYING_LIGHT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 350 350" width="128" height="128"><path d="M166 230C215 242 263 219 284 175" fill="none" stroke="#141518" stroke-width="5" stroke-linecap="round"/><path fill="#ff4d29" d="M267 148L285 119L306 123C300 144 293 165 281 183C291 159 278 149 267 148Z"/><path fill="#14171e" d="M53 37C108 103 176 82 224 125Q231 133 238 125C258 99 282 94 303 115H320L306 124Q289 128 272 149C238 143 241 196 175 234C134 259 92 280 55 307C91 276 131 253 142 232C121 233 76 245 34 257C96 227 145 214 175 190Q182 184 175 178C135 144 97 132 53 37Z"/><circle cx="282" cy="120" r="4.4" fill="#fff"/></svg>"##;
    const FLYING_DARK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 350 350" width="128" height="128"><path d="M166 230C215 242 263 219 284 175" fill="none" stroke="#ebe9e4" stroke-width="5" stroke-linecap="round"/><path fill="#ff5a36" d="M267 148L285 119L306 123C300 144 293 165 281 183C291 159 278 149 267 148Z"/><path fill="#ebe9e4" d="M53 37C108 103 176 82 224 125Q231 133 238 125C258 99 282 94 303 115H320L306 124Q289 128 272 149C238 143 241 196 175 234C134 259 92 280 55 307C91 276 131 253 142 232C121 233 76 245 34 257C96 227 145 214 175 190Q182 184 175 178C135 144 97 132 53 37Z"/><circle cx="282" cy="120" r="4.4" fill="#141518"/></svg>"##;
    const PERCHED_LIGHT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 350 350" width="128" height="128"><path d="M162 230C244 254 306 190 286 122" fill="none" stroke="#141518" stroke-width="5" stroke-linecap="round"/><path fill="#ff502e" d="M232 128L266 96L292 92Q284 108 287 127C275 145 248 142 232 128Z"/><path fill="#1c222e" d="M35 267L102 225L167 161L177 128C188 70 245 53 282 82L303 78L292 94C277 98 261 120 235 130L198 205C173 237 117 254 66 307C92 274 124 248 132 234C108 235 63 254 35 267Z"/><path fill="#101115" d="M102 221C130 169 166 122 207 120C265 117 249 186 198 205C171 218 134 224 109 226Q99 227 102 221Z"/><circle cx="252" cy="90" r="6.6" fill="#fff"/></svg>"##;
    const PERCHED_DARK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 350 350" width="128" height="128"><path d="M162 230C244 254 306 190 286 122" fill="none" stroke="#ebe9e4" stroke-width="5" stroke-linecap="round"/><path fill="#ff5a36" d="M232 128L266 96L292 92Q284 108 287 127C275 145 248 142 232 128Z"/><path fill="#dcd9d2" d="M35 267L102 225L167 161L177 128C188 70 245 53 282 82L303 78L292 94C277 98 261 120 235 130L198 205C173 237 117 254 66 307C92 274 124 248 132 234C108 235 63 254 35 267Z"/><path fill="#f0eee9" d="M102 221C130 169 166 122 207 120C265 117 249 186 198 205C171 218 134 224 109 226Q99 227 102 221Z"/><circle cx="252" cy="90" r="6.6" fill="#141518"/></svg>"##;

    static FL: LazyLock<Arc<Image>> =
        LazyLock::new(|| Arc::new(Image::from_bytes(ImageFormat::Svg, FLYING_LIGHT.to_vec())));
    static FD: LazyLock<Arc<Image>> =
        LazyLock::new(|| Arc::new(Image::from_bytes(ImageFormat::Svg, FLYING_DARK.to_vec())));
    static PL: LazyLock<Arc<Image>> =
        LazyLock::new(|| Arc::new(Image::from_bytes(ImageFormat::Svg, PERCHED_LIGHT.to_vec())));
    static PD: LazyLock<Arc<Image>> =
        LazyLock::new(|| Arc::new(Image::from_bytes(ImageFormat::Svg, PERCHED_DARK.to_vec())));
    let source = match (icon, dark) {
        (AppIcon::Flying, false) => FL.clone(),
        (AppIcon::Flying, true) => FD.clone(),
        (AppIcon::Perched, false) => PL.clone(),
        (AppIcon::Perched, true) => PD.clone(),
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
