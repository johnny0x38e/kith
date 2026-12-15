#[cfg(feature = "gpui")]
fn render_icon(name: &str, size: u32, inset: u32) -> Result<resvg::tiny_skia::Pixmap, Box<dyn std::error::Error>> {
    use resvg::{tiny_skia, usvg};

    let path = format!("../../assets/icons/{name}.svg");
    println!("cargo:rerun-if-changed={path}");
    let svg = std::fs::read(path)?;
    let tree = usvg::Tree::from_data(&svg, &usvg::Options::default())?;
    let mut canvas = tiny_skia::Pixmap::new(size, size).ok_or("invalid icon size")?;
    let scale = (size - 2 * inset) as f32 / tree.size().width();
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(inset as f32, inset as f32);
    resvg::render(&tree, transform, &mut canvas.as_mut());
    Ok(canvas)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "gpui")]
    {
        let out = std::path::PathBuf::from(std::env::var("OUT_DIR")?);
        for name in ["flying", "perched"] {
            match std::env::var("CARGO_CFG_TARGET_OS")?.as_str() {
                "macos" => render_icon(name, 1024, 100)?.save_png(out.join(format!("{name}-macos.png")))?,
                "linux" => {
                    let rgba = render_icon(name, 128, 0)?.take_demultiplied();
                    std::fs::write(out.join(format!("{name}.rgba")), rgba)?;
                }
                _ => {}
            }
        }
    }
    Ok(())
}
