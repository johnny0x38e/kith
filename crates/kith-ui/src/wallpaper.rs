//! Local storage for the app background wallpaper image.
//!
//! Desktop stores the picked image next to `ui.json` under `<KITH_DATA_HOME>/state/desktop/wallpaper.<ext>`.
//! Web stores a small base64 payload in `localStorage` under `kith.wallpaper`.

use gpui_kit::{Image, ImageFormat};
use std::sync::Arc;

#[cfg(not(target_family = "wasm"))]
const MAX_WALLPAPER_BYTES: usize = 15 * 1024 * 1024;
#[cfg(target_family = "wasm")]
const MAX_WALLPAPER_BYTES: usize = 2 * 1024 * 1024;

#[cfg(target_family = "wasm")]
const WEB_KEY: &str = "kith.wallpaper";

pub(super) struct DetectedImage {
    pub(super) format: ImageFormat,
    #[cfg(not(target_family = "wasm"))]
    pub(super) ext: &'static str,
    #[cfg(target_family = "wasm")]
    pub(super) media_type: &'static str,
}

pub(super) fn detect_format(bytes: &[u8]) -> Option<DetectedImage> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(DetectedImage {
            format: ImageFormat::Png,
            #[cfg(not(target_family = "wasm"))]
            ext: "png",
            #[cfg(target_family = "wasm")]
            media_type: "image/png",
        })
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(DetectedImage {
            format: ImageFormat::Jpeg,
            #[cfg(not(target_family = "wasm"))]
            ext: "jpg",
            #[cfg(target_family = "wasm")]
            media_type: "image/jpeg",
        })
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(DetectedImage {
            format: ImageFormat::Gif,
            #[cfg(not(target_family = "wasm"))]
            ext: "gif",
            #[cfg(target_family = "wasm")]
            media_type: "image/gif",
        })
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(DetectedImage {
            format: ImageFormat::Webp,
            #[cfg(not(target_family = "wasm"))]
            ext: "webp",
            #[cfg(target_family = "wasm")]
            media_type: "image/webp",
        })
    } else {
        None
    }
}

pub(super) fn validate_bytes(bytes: &[u8]) -> Result<DetectedImage, &'static str> {
    if bytes.len() > MAX_WALLPAPER_BYTES {
        return Err("settings-wallpaper-too-large");
    }
    detect_format(bytes).ok_or("settings-wallpaper-unsupported")
}

pub(super) fn decode_image(bytes: Vec<u8>) -> Result<(DetectedImage, Arc<Image>), &'static str> {
    let detected = validate_bytes(&bytes)?;
    let image = Arc::new(Image::from_bytes(detected.format, bytes));
    Ok((detected, image))
}

#[cfg(not(target_family = "wasm"))]
mod store {
    use super::{decode_image, validate_bytes};
    use gpui_kit::Image;
    use std::path::Path;
    #[cfg(not(test))]
    use std::path::PathBuf;
    use std::sync::Arc;

    const KNOWN_EXTS: [&str; 4] = ["png", "jpg", "gif", "webp"];

    #[cfg(not(test))]
    pub(super) fn dir() -> PathBuf {
        kith_paths::data(&super::super::live::kith_home()).join("state/desktop")
    }

    fn is_safe_filename(name: &str) -> bool {
        !name.is_empty() && !name.contains('/') && !name.contains('\\') && name != "." && name != ".."
    }

    pub(super) fn save_in(dir: &Path, bytes: &[u8]) -> Result<(String, Arc<Image>), String> {
        let detected = validate_bytes(bytes).map_err(|key| super::super::i18n::t(key).to_string())?;
        std::fs::create_dir_all(dir).map_err(|err| err.to_string())?;
        let filename = format!("wallpaper.{}", detected.ext);
        let target = dir.join(&filename);
        let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|err| err.to_string())?;
        std::io::Write::write_all(&mut temp, bytes).map_err(|err| err.to_string())?;
        temp.as_file().sync_all().map_err(|err| err.to_string())?;
        temp.persist(&target).map_err(|err| err.to_string())?;
        for ext in KNOWN_EXTS {
            if ext != detected.ext {
                let _ = std::fs::remove_file(dir.join(format!("wallpaper.{ext}")));
            }
        }
        let image = Arc::new(Image::from_bytes(detected.format, bytes.to_vec()));
        Ok((filename, image))
    }

    pub(super) fn load_in(dir: &Path, name: &str) -> Option<Arc<Image>> {
        if !is_safe_filename(name) {
            return None;
        }
        let bytes = std::fs::read(dir.join(name)).ok()?;
        let (_, image) = decode_image(bytes).ok()?;
        Some(image)
    }

    pub(super) fn clear_in(dir: &Path, name: Option<&str>) {
        if let Some(name) = name
            && is_safe_filename(name)
        {
            let _ = std::fs::remove_file(dir.join(name));
        }
        for ext in KNOWN_EXTS {
            let _ = std::fs::remove_file(dir.join(format!("wallpaper.{ext}")));
        }
    }
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn save(bytes: &[u8]) -> Result<(String, Arc<Image>), String> {
    #[cfg(test)]
    {
        let detected = validate_bytes(bytes).map_err(|key| super::i18n::t(key).to_string())?;
        let image = Arc::new(Image::from_bytes(detected.format, bytes.to_vec()));
        Ok((format!("wallpaper.{}", detected.ext), image))
    }
    #[cfg(not(test))]
    {
        store::save_in(&store::dir(), bytes)
    }
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn load(name: &str) -> Option<Arc<Image>> {
    #[cfg(test)]
    {
        let _ = name;
        None
    }
    #[cfg(not(test))]
    {
        store::load_in(&store::dir(), name)
    }
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn clear(name: Option<&str>) {
    #[cfg(test)]
    {
        let _ = name;
    }
    #[cfg(not(test))]
    {
        store::clear_in(&store::dir(), name);
    }
}

#[cfg(target_family = "wasm")]
mod web_store {
    use super::{WEB_KEY, decode_image, validate_bytes};
    use base64::Engine as _;
    use gpui_kit::Image;
    use std::sync::Arc;

    fn storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok().flatten()
    }

    pub(super) fn save(bytes: &[u8]) -> Result<(String, Arc<Image>), String> {
        let detected = validate_bytes(bytes).map_err(|key| super::super::i18n::t(key).to_string())?;
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        let payload = format!("data:{};base64,{encoded}", detected.media_type);
        let storage = storage().ok_or_else(|| "localStorage is unavailable".to_string())?;
        storage.set_item(WEB_KEY, &payload).map_err(|err| format!("{err:?}"))?;
        let image = Arc::new(Image::from_bytes(detected.format, bytes.to_vec()));
        Ok(("localStorage".to_string(), image))
    }

    pub(super) fn load(_name: &str) -> Option<Arc<Image>> {
        let payload = storage()?.get_item(WEB_KEY).ok().flatten()?;
        let (_, encoded) = payload.split_once(";base64,")?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(encoded).ok()?;
        let (_, image) = decode_image(bytes).ok()?;
        Some(image)
    }

    pub(super) fn clear(_name: Option<&str>) {
        if let Some(storage) = storage() {
            let _ = storage.remove_item(WEB_KEY);
        }
    }
}

#[cfg(target_family = "wasm")]
pub(super) fn save(bytes: &[u8]) -> Result<(String, Arc<Image>), String> {
    web_store::save(bytes)
}

#[cfg(target_family = "wasm")]
pub(super) fn load(name: &str) -> Option<Arc<Image>> {
    web_store::load(name)
}

#[cfg(target_family = "wasm")]
pub(super) fn clear(name: Option<&str>) {
    web_store::clear(name);
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;

    const PNG_BYTES: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
    const JPEG_BYTES: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10];
    const GIF_BYTES: &[u8] = b"GIF89a\x01\x00\x01\x00";
    const WEBP_BYTES: &[u8] = b"RIFF\x10\x00\x00\x00WEBPVP8 ";

    #[test]
    fn detect_format_identifies_supported_image_signatures() {
        assert_eq!(detect_format(PNG_BYTES).map(|d| d.ext), Some("png"));
        assert_eq!(detect_format(JPEG_BYTES).map(|d| d.ext), Some("jpg"));
        assert_eq!(detect_format(GIF_BYTES).map(|d| d.ext), Some("gif"));
        assert_eq!(detect_format(WEBP_BYTES).map(|d| d.ext), Some("webp"));
        assert!(detect_format(b"not an image").is_none());
    }

    #[test]
    fn validate_bytes_rejects_oversized_and_unsupported_inputs() {
        assert_eq!(validate_bytes(b"plain text").err(), Some("settings-wallpaper-unsupported"));
        let mut oversized = PNG_BYTES.to_vec();
        oversized.resize(MAX_WALLPAPER_BYTES + 1, 0);
        assert_eq!(validate_bytes(&oversized).err(), Some("settings-wallpaper-too-large"));
    }

    #[test]
    fn native_store_saves_replaces_loads_and_clears_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let (png_name, _) = store::save_in(dir.path(), PNG_BYTES).unwrap();
        assert_eq!(png_name, "wallpaper.png");
        assert!(store::load_in(dir.path(), &png_name).is_some());

        let (jpg_name, _) = store::save_in(dir.path(), JPEG_BYTES).unwrap();
        assert_eq!(jpg_name, "wallpaper.jpg");
        assert!(!dir.path().join("wallpaper.png").exists());
        assert!(store::load_in(dir.path(), &jpg_name).is_some());
        assert!(store::load_in(dir.path(), "../wallpaper.jpg").is_none());

        store::clear_in(dir.path(), Some(&jpg_name));
        assert!(!dir.path().join("wallpaper.jpg").exists());
    }
}
