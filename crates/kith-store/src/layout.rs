//! On-disk layout under `$KITH_HOME` (default `~/.kith`).
//!
//! `<data>/database/kith.db` stores SQLite data. Global memory lives under `memory/`;
//! project memory and session files live under `projects/<project_id>/`.
//!
//! Directory names are the immutable ids (never display names), validated as safe path segments so a
//! hostile id can never escape its directory.

use kith_protocol::ids::{ProjectId, SessionId};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum LayoutError {
    #[error("unsafe path segment {0:?} (allowed: [A-Za-z0-9_-], 1..=128 chars)")]
    UnsafeSegment(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// `[A-Za-z0-9_-]{1,128}`; rejects `.`/`..`, separators, NUL, empty.
pub fn safe_segment(s: &str) -> Result<&str, LayoutError> {
    if !s.is_empty() && s.len() <= 128 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        Ok(s)
    } else {
        Err(LayoutError::UnsafeSegment(s.to_string()))
    }
}

#[derive(Debug, Clone)]
pub struct DataLayout {
    home: PathBuf,
}

impl DataLayout {
    pub fn new(home: impl Into<PathBuf>) -> Self {
        Self { home: home.into() }
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn workspace_dir(&self) -> PathBuf {
        self.home.join("workspace")
    }

    pub fn ensure_workspace_dir(&self) -> Result<PathBuf, LayoutError> {
        let path = self.home.canonicalize()?.join("workspace");
        if path.is_symlink() {
            return Err(LayoutError::UnsafeSegment("workspace".into()));
        }
        create_private_dir(&path)?;
        if path.canonicalize()? != path {
            return Err(LayoutError::UnsafeSegment("workspace".into()));
        }
        Ok(path)
    }

    pub fn db_path(&self) -> PathBuf {
        kith_paths::data(&self.home).join(kith_paths::DATABASE)
    }

    /// Directory containing rotating daemon log files (`<data>/logs/kithd.log`).
    pub fn logs_dir(&self) -> PathBuf {
        kith_paths::data(&self.home).join("logs")
    }
    /// Directory containing installed process/WASM plugins (`<home>/plugins/<id>/plugin.toml`).
    pub fn plugins_dir(&self) -> PathBuf {
        self.home.join("plugins")
    }

    pub fn global_memory_dir(&self) -> PathBuf {
        self.home.join("memory")
    }

    pub fn global_memory_markdown_path(&self) -> PathBuf {
        self.global_memory_dir().join("MEMORY.md")
    }

    pub fn project_dir(&self, project_id: &ProjectId) -> Result<PathBuf, LayoutError> {
        Ok(self.home.join("projects").join(safe_segment(project_id.as_str())?))
    }

    pub fn project_memory_dir(&self, project_id: &ProjectId) -> Result<PathBuf, LayoutError> {
        Ok(self.project_dir(project_id)?.join("memory"))
    }

    pub fn project_memory_markdown_path(&self, project_id: &ProjectId) -> Result<PathBuf, LayoutError> {
        Ok(self.project_memory_dir(project_id)?.join("MEMORY.md"))
    }

    pub fn project_session_dir(&self, project_id: &ProjectId, session_id: &SessionId) -> Result<PathBuf, LayoutError> {
        Ok(self.project_dir(project_id)?.join("sessions").join(safe_segment(session_id.as_str())?))
    }

    /// Output file for a session's background shell jobs (K-179): overflow past the in-memory
    /// window is appended here.
    pub fn session_shell_log(
        &self,
        project_id: Option<&ProjectId>,
        session_id: &SessionId,
    ) -> Result<PathBuf, LayoutError> {
        let dir = match project_id {
            Some(project_id) => self.project_session_dir(project_id, session_id)?,
            None => self.home.join("sessions").join(safe_segment(session_id.as_str())?),
        };
        Ok(dir.join("shell.log"))
    }

    pub fn ensure_global_memory_dir(&self) -> Result<(), LayoutError> {
        create_private_dir(&self.global_memory_dir())?;
        Ok(())
    }

    pub fn ensure_project_dirs(&self, project_id: &ProjectId) -> Result<(), LayoutError> {
        let project_dir = self.project_dir(project_id)?;
        create_private_dir(&self.home.join("projects"))?;
        create_private_dir(&project_dir)?;
        create_private_dir(&project_dir.join("memory"))?;
        create_private_dir(&project_dir.join("sessions"))?;
        Ok(())
    }

    /// Atomically write a memory layer's `MEMORY.md` mirror.
    pub fn write_memory_markdown(&self, path: &Path, markdown: &str) -> Result<(), LayoutError> {
        if let Some(parent) = path.parent() {
            create_private_dir(parent)?;
        }
        let parent = path.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        tmp.write_all(markdown.as_bytes())?;
        tmp.as_file().sync_all()?;
        tmp.persist(path).map_err(|err| err.error)?;
        Ok(())
    }
}

fn create_private_dir(p: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(p)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
