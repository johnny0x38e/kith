//! Precompress the built Web assets so kithd can serve them without runtime compression (K-260).
//!
//! Usage: `precompress <dir>` writes a `.br` and a `.gz` sibling for every `.js`, `.wasm`, and
//! `.css` file under `<dir>`. Existing siblings are replaced. A file is compressed only when the
//! result is smaller than the original; otherwise a stale sibling is removed.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
    let Some(dir) = std::env::args().nth(1) else {
        return Err("usage: precompress <dir>".into());
    };
    let dir = Path::new(&dir);
    if !dir.is_dir() {
        return Err(format!("not a directory: {}", dir.display()).into());
    }
    let mut files = Vec::new();
    collect(dir, &mut files)?;
    files.sort();
    let mut total = 0u64;
    for file in &files {
        let bytes = fs::read(file)?;
        compress_one(file, &bytes)?;
        total += bytes.len() as u64;
    }
    println!("precompressed {} files ({} bytes uncompressed)", files.len(), total);
    Ok(())
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            collect(&path, out)?;
        } else if matches!(path.extension().and_then(|e| e.to_str()), Some("js" | "wasm" | "css")) {
            out.push(path);
        }
    }
    Ok(())
}

fn with_suffix(file: &Path, suffix: &str) -> PathBuf {
    let mut name = file.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn compress_one(file: &Path, bytes: &[u8]) -> Result<()> {
    let br_path = with_suffix(file, ".br");
    let gz_path = with_suffix(file, ".gz");

    let mut encoder = brotli::CompressorWriter::new(Vec::new(), 4096, 11, 24);
    encoder.write_all(bytes)?;
    let br = encoder.into_inner();
    write_or_remove(&br_path, &br, bytes.len())?;

    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(bytes)?;
    let gz = encoder.finish()?;
    write_or_remove(&gz_path, &gz, bytes.len())?;
    Ok(())
}

fn write_or_remove(path: &Path, compressed: &[u8], original_len: usize) -> Result<()> {
    if compressed.len() >= original_len {
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }
        return Ok(());
    }
    fs::write(path, compressed)?;
    Ok(())
}
