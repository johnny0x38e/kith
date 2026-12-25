#[cfg(windows)]
fn render_icon(name: &str, size: u32) -> Result<resvg::tiny_skia::Pixmap, Box<dyn std::error::Error>> {
    use resvg::{tiny_skia, usvg};

    let path = format!("../../assets/icons/{name}.svg");
    println!("cargo:rerun-if-changed={path}");
    let svg = std::fs::read(path)?;
    let tree = usvg::Tree::from_data(&svg, &usvg::Options::default())?;
    let mut canvas = tiny_skia::Pixmap::new(size, size).ok_or("invalid icon size")?;
    let inset = size as f32 / 16.0;
    let scale = (size as f32 - 2.0 * inset) / tree.size().width();
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(inset, inset);
    resvg::render(&tree, transform, &mut canvas.as_mut());
    Ok(canvas)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(windows)]
    {
        use image::ExtendedColorType;
        use image::codecs::ico::{IcoEncoder, IcoFrame};

        let out = std::path::PathBuf::from(std::env::var("OUT_DIR")?);
        let mut frames = Vec::new();
        for size in [16, 24, 32, 48, 64, 128, 256] {
            let png = render_icon("flying", size)?.encode_png()?;
            frames.push(IcoFrame::with_encoded(png, size, size, ExtendedColorType::Rgba8)?);
        }
        IcoEncoder::new(std::fs::File::create(out.join("flying.ico"))?).encode_images(&frames)?;
        let rc = out.join("kith.rc");
        std::fs::write(&rc, "1 ICON \"flying.ico\"\n")?;
        embed_resource::compile(&rc, embed_resource::ParamsIncludeDirs([out]))
            .manifest_required()
            .map_err(|err| format!("cannot embed Kith application icon: {err:?}"))?;
    }
    Ok(())
}
