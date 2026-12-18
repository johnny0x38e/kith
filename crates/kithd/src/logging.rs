//! Structured logging with level filtering, size-based file rotation, and secret redaction (K-144).

use crate::RedactingMakeWriter;
use kith_store::layout::DataLayout;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::MakeWriter;

/// Default size limit per log file (10 MiB) before rotation.
pub const DEFAULT_LOG_MAX_BYTES: u64 = 10 * 1024 * 1024;
/// Default number of rotated backups kept (`kithd.log.1` .. `kithd.log.5`).
pub const DEFAULT_LOG_MAX_FILES: usize = 5;
/// Primary daemon log filename under `<KITH_DATA_HOME>/logs/`.
pub const LOG_FILE_NAME: &str = "kithd.log";

/// Configuration for daemon structured logging and file rotation.
#[derive(Debug, Clone)]
pub struct LogConfig {
    pub dir: PathBuf,
    pub file_name: String,
    pub max_bytes: u64,
    pub max_files: usize,
    pub filter: String,
}

impl LogConfig {
    pub fn from_env(home: &Path) -> Self {
        let dir = DataLayout::new(home).logs_dir();
        let max_bytes = std::env::var("KITHD_LOG_MAX_BYTES")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|&n| n >= 1024)
            .unwrap_or(DEFAULT_LOG_MAX_BYTES);
        let max_files = std::env::var("KITHD_LOG_MAX_FILES")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .unwrap_or(DEFAULT_LOG_MAX_FILES);
        let filter = std::env::var("KITHD_LOG")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| std::env::var("RUST_LOG").ok().filter(|v| !v.trim().is_empty()))
            .unwrap_or_else(|| "info".into());
        Self { dir, file_name: LOG_FILE_NAME.into(), max_bytes, max_files, filter }
    }

    pub fn log_path(&self) -> PathBuf {
        self.dir.join(&self.file_name)
    }
}

struct RotatingState {
    dir: PathBuf,
    file_name: String,
    max_bytes: u64,
    max_files: usize,
    current_size: u64,
    file: Option<File>,
}

impl RotatingState {
    fn log_path(&self) -> PathBuf {
        self.dir.join(&self.file_name)
    }

    fn rotated_path(&self, index: usize) -> PathBuf {
        self.dir.join(format!("{}.{index}", self.file_name))
    }

    fn ensure_open(&mut self) -> io::Result<()> {
        if self.file.is_some() {
            return Ok(());
        }
        fs::create_dir_all(&self.dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = fs::set_permissions(&self.dir, fs::Permissions::from_mode(0o700));
        }
        let path = self.log_path();
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }
        self.current_size = file.metadata().map(|m| m.len()).unwrap_or(0);
        self.file = Some(file);
        Ok(())
    }

    fn rotate(&mut self) -> io::Result<()> {
        if let Some(mut f) = self.file.take() {
            let _ = f.flush();
        }
        if self.max_files == 0 {
            let _ = fs::remove_file(self.log_path());
        } else {
            let oldest = self.rotated_path(self.max_files);
            if oldest.exists() {
                let _ = fs::remove_file(&oldest);
            }
            for idx in (1..self.max_files).rev() {
                let src = self.rotated_path(idx);
                let dst = self.rotated_path(idx + 1);
                if src.exists() {
                    let _ = fs::rename(&src, &dst);
                }
            }
            let active = self.log_path();
            if active.exists() {
                let _ = fs::rename(&active, self.rotated_path(1));
            }
        }
        self.current_size = 0;
        self.ensure_open()
    }

    fn write_bytes(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.ensure_open()?;
        if self.current_size > 0 && self.current_size.saturating_add(buf.len() as u64) > self.max_bytes {
            self.rotate()?;
        }
        let Some(file) = self.file.as_mut() else {
            return Err(io::Error::other("log file not opened"));
        };
        file.write_all(buf)?;
        self.current_size = self.current_size.saturating_add(buf.len() as u64);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some(file) = self.file.as_mut() {
            file.flush()?;
        }
        Ok(())
    }
}

/// Thread-safe size-rotating file writer usable as a `tracing_subscriber` `MakeWriter`.
#[derive(Clone)]
pub struct RotatingFileMakeWriter {
    state: Arc<Mutex<RotatingState>>,
}

impl RotatingFileMakeWriter {
    pub fn new(dir: PathBuf, file_name: impl Into<String>, max_bytes: u64, max_files: usize) -> io::Result<Self> {
        let mut state = RotatingState {
            dir,
            file_name: file_name.into(),
            max_bytes: max_bytes.max(1),
            max_files,
            current_size: 0,
            file: None,
        };
        state.ensure_open()?;
        Ok(Self { state: Arc::new(Mutex::new(state)) })
    }
}

pub struct RotatingFileWriter {
    state: Arc<Mutex<RotatingState>>,
}

impl Write for RotatingFileWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut guard = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.write_bytes(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut guard = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.flush()
    }
}

impl<'a> MakeWriter<'a> for RotatingFileMakeWriter {
    type Writer = RotatingFileWriter;

    fn make_writer(&'a self) -> Self::Writer {
        RotatingFileWriter { state: Arc::clone(&self.state) }
    }
}

/// Fan-out writer that forwards each log record to both `first` and `second`.
#[derive(Clone)]
pub struct TeeMakeWriter<A, B> {
    first: A,
    second: B,
}

impl<A, B> TeeMakeWriter<A, B> {
    pub fn new(first: A, second: B) -> Self {
        Self { first, second }
    }
}

pub struct TeeWriter<A, B> {
    first: A,
    second: B,
}

impl<A: Write, B: Write> Write for TeeWriter<A, B> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let _ = self.first.write_all(buf);
        let _ = self.second.write_all(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        let _ = self.first.flush();
        let _ = self.second.flush();
        Ok(())
    }
}

impl<'a, A, B> MakeWriter<'a> for TeeMakeWriter<A, B>
where
    A: MakeWriter<'a>,
    B: MakeWriter<'a>,
{
    type Writer = TeeWriter<A::Writer, B::Writer>;

    fn make_writer(&'a self) -> Self::Writer {
        TeeWriter { first: self.first.make_writer(), second: self.second.make_writer() }
    }
}

/// Initialize global `tracing` subscriber writing redacted structured logs to stderr and `<data>/logs/kithd.log`.
pub fn init(home: &Path) -> io::Result<PathBuf> {
    let cfg = LogConfig::from_env(home);
    let log_path = cfg.log_path();
    let filter = EnvFilter::try_new(&cfg.filter).unwrap_or_else(|_| EnvFilter::new("info"));
    let file_writer = RotatingFileMakeWriter::new(cfg.dir, cfg.file_name, cfg.max_bytes, cfg.max_files)?;
    let tee = TeeMakeWriter::new(io::stderr, file_writer);
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(true)
        .with_ansi(false)
        .with_writer(RedactingMakeWriter::new(tee))
        .try_init();
    Ok(log_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotates_log_files_prunes_excess_backups_and_redacts_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let rotating = RotatingFileMakeWriter::new(dir.path().to_path_buf(), "kithd.log", 80, 2).unwrap();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_target(false)
            .with_writer(RedactingMakeWriter::new(rotating))
            .finish();

        let secret = "sk-ant-api03-abcdefghijklmnopqrstuvwx";
        tracing::subscriber::with_default(subscriber, || {
            for idx in 0..6 {
                tracing::info!(idx, key = secret, "structured rotation event payload");
            }
        });

        let active = dir.path().join("kithd.log");
        let b1 = dir.path().join("kithd.log.1");
        let b2 = dir.path().join("kithd.log.2");
        let b3 = dir.path().join("kithd.log.3");

        assert!(active.exists());
        assert!(b1.exists(), "expected first rotated backup");
        assert!(b2.exists(), "expected second rotated backup");
        assert!(!b3.exists(), "backups beyond max_files=2 must be pruned");

        let mut all_text = String::new();
        for p in [&active, &b1, &b2] {
            all_text.push_str(&fs::read_to_string(p).unwrap());
        }
        assert!(!all_text.contains(secret), "secret leaked into rotated logs");
        assert!(all_text.contains(kith_core::redact::REDACTED));
    }
}
