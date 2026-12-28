//! Minimal file logging for the desktop process itself.
//!
//! The daemon (`kithd`) owns structured `tracing` logs; this module only ensures
//! desktop startup failures (notably the auto-start of `kithd`) reach a file on
//! Windows, where GUI-subsystem `eprintln!` output is discarded. It writes a small
//! rotating `logs/desktop.log` next to `logs/bootstrap.log`. Secrets must never be
//! passed in: callers log reasons and endpoint summaries only.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

const LOG_FILE_NAME: &str = "desktop.log";
const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_FILES: usize = 3;

static LOCK: Mutex<()> = Mutex::new(());

pub fn log_path() -> PathBuf {
    kith_paths::default_data_home().join(kith_paths::BOOTSTRAP_LOG).with_file_name(LOG_FILE_NAME)
}

/// Append one timestamped line, rotating when the file grows past the cap.
pub fn log(line: &str) {
    let Ok(_guard) = LOCK.lock() else {
        return;
    };
    let path = log_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let stamp = rfc3339_now();
    let _ = rotate_if_needed(&path);
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{stamp} {line}");
    }
}

fn rotate_if_needed(path: &PathBuf) -> std::io::Result<()> {
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size < MAX_BYTES {
        return Ok(());
    }
    let oldest = path.with_extension(format!("log.{MAX_FILES}"));
    let _ = std::fs::remove_file(oldest);
    for index in (1..MAX_FILES).rev() {
        let from = path.with_extension(format!("log.{index}"));
        let to = path.with_extension(format!("log.{}", index + 1));
        if from.exists() {
            let _ = std::fs::rename(from, to);
        }
    }
    std::fs::rename(path, path.with_extension("log.1"))
}

/// UTC timestamp for log lines, matching the daemon's RFC 3339 style without the offset
/// (offset capture needs the `time` local-offset feature plus a call before threads spawn;
/// a desktop log line only needs to be unambiguous and sortable).
fn rfc3339_now() -> String {
    let now = time::OffsetDateTime::now_utc();
    let (year, month, day) = (now.year(), u8::from(now.month()), now.day());
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        now.hour(),
        now.minute(),
        now.second(),
        now.millisecond()
    )
}

#[cfg(test)]
mod tests {
    use super::log_path;

    #[test]
    fn log_path_stays_under_the_logs_directory() {
        let path = log_path();
        assert_eq!(path.file_name().and_then(|n| n.to_str()), Some("desktop.log"));
        assert!(path.parent().is_some_and(|p| p.ends_with("logs")));
    }
}
