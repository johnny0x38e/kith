//! On-disk layout under `$KITH_HOME` (default `~/.kith`) and the profile `config.toml` mirror.
//!
//! ```text
//! <home>/kith.db                                   SQLite: the source of truth for all rows
//! <home>/data/workspace/                             shared-layer files (attachments of workspace memory, shared docs)
//! <home>/data/users/<user_id>/memory/                attachments / exports of the user's private memory
//! <home>/data/users/<user_id>/files/                 default working dir for this user's tool runs
//! <home>/data/users/<user_id>/profiles/<profile_id>/config.toml    mirror of profiles.config_toml
//! <home>/data/users/<user_id>/profiles/<profile_id>/memory/        attachments of profile memory
//! <home>/data/users/<user_id>/profiles/<profile_id>/sessions/<session_id>/   spill-over blobs
//! ```
//! Directory names are the immutable ids (never display names), validated as safe path segments so a
//! hostile id can never escape its directory.

use kith_protocol::ids::{ProfileId, ProjectId, SessionId, UserId};
use kith_protocol::permission::Effect;
use kith_protocol::profile::RuleSpec;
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

    pub fn db_path(&self) -> PathBuf {
        self.home.join("kith.db")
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

    pub fn data_root(&self) -> PathBuf {
        self.home.join("data")
    }
    pub fn workspace_dir(&self) -> PathBuf {
        self.data_root().join("workspace")
    }
    pub fn workspace_memory_dir(&self) -> PathBuf {
        self.workspace_dir().join("memory")
    }
    pub fn workspace_memory_markdown_path(&self) -> PathBuf {
        self.workspace_memory_dir().join("MEMORY.md")
    }
    pub fn users_root(&self) -> PathBuf {
        self.data_root().join("users")
    }
    pub fn user_dir(&self, u: &UserId) -> Result<PathBuf, LayoutError> {
        Ok(self.users_root().join(safe_segment(u.as_str())?))
    }
    pub fn user_memory_dir(&self, u: &UserId) -> Result<PathBuf, LayoutError> {
        Ok(self.user_dir(u)?.join("memory"))
    }
    pub fn user_memory_markdown_path(&self, u: &UserId) -> Result<PathBuf, LayoutError> {
        Ok(self.user_memory_dir(u)?.join("MEMORY.md"))
    }
    pub fn user_files_dir(&self, u: &UserId) -> Result<PathBuf, LayoutError> {
        Ok(self.user_dir(u)?.join("files"))
    }
    pub fn profile_dir(&self, u: &UserId, p: &ProfileId) -> Result<PathBuf, LayoutError> {
        Ok(self.user_dir(u)?.join("profiles").join(safe_segment(p.as_str())?))
    }
    pub fn profile_config_path(&self, u: &UserId, p: &ProfileId) -> Result<PathBuf, LayoutError> {
        Ok(self.profile_dir(u, p)?.join("config.toml"))
    }
    pub fn profile_memory_dir(&self, u: &UserId, p: &ProfileId) -> Result<PathBuf, LayoutError> {
        Ok(self.profile_dir(u, p)?.join("memory"))
    }
    pub fn profile_memory_markdown_path(&self, u: &UserId, p: &ProfileId) -> Result<PathBuf, LayoutError> {
        Ok(self.profile_memory_dir(u, p)?.join("MEMORY.md"))
    }
    pub fn session_dir(&self, u: &UserId, p: &ProfileId, s: &SessionId) -> Result<PathBuf, LayoutError> {
        Ok(self.profile_dir(u, p)?.join("sessions").join(safe_segment(s.as_str())?))
    }

    /// Create the directory skeleton for a new user (private, `0700` on unix).
    pub fn ensure_user_dirs(&self, u: &UserId) -> Result<(), LayoutError> {
        for d in [self.user_memory_dir(u)?, self.user_files_dir(u)?, self.user_dir(u)?.join("profiles")] {
            create_private_dir(&d)?;
        }
        create_private_dir(&self.workspace_dir())?;
        Ok(())
    }

    pub fn ensure_profile_dirs(&self, u: &UserId, p: &ProfileId) -> Result<(), LayoutError> {
        self.ensure_user_dirs(u)?;
        create_private_dir(&self.profile_memory_dir(u, p)?)?;
        create_private_dir(&self.profile_dir(u, p)?.join("sessions"))?;
        Ok(())
    }

    /// Atomically (tmp + rename) write the `config.toml` mirror of a profile.
    pub fn write_profile_config(&self, u: &UserId, p: &ProfileId, toml_text: &str) -> Result<PathBuf, LayoutError> {
        self.ensure_profile_dirs(u, p)?;
        let path = self.profile_config_path(u, p)?;
        let tmp = path.with_extension("toml.tmp");
        {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(toml_text.as_bytes())?;
            f.sync_all()?;
        }
        std::fs::rename(&tmp, &path)?;
        Ok(path)
    }

    pub fn read_profile_config(&self, u: &UserId, p: &ProfileId) -> Result<String, LayoutError> {
        Ok(std::fs::read_to_string(self.profile_config_path(u, p)?)?)
    }

    /// Atomically write a memory layer's `MEMORY.md` mirror.
    pub fn write_memory_markdown(&self, path: &Path, markdown: &str) -> Result<(), LayoutError> {
        if let Some(parent) = path.parent() {
            create_private_dir(parent)?;
        }
        let tmp = path.with_extension("md.tmp");
        {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(markdown.as_bytes())?;
            f.sync_all()?;
        }
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Defense-in-depth permission rules for file tools of `me`: deny every `fs.*` action on other
    /// users' directories and on the database. (Deny wins over allow in every mode, so these cannot be
    /// overridden by an "always allow".) Real isolation still needs OS-level separation (M3); `bash`
    /// is only covered when the command line mentions the path.
    pub fn isolation_rules(&self, me: &UserId, all_users: &[UserId]) -> Vec<RuleSpec> {
        let mut rules: Vec<RuleSpec> = all_users
            .iter()
            .filter(|u| *u != me)
            .filter_map(|u| self.user_dir(u).ok())
            .map(|dir| RuleSpec {
                effect: Effect::Deny,
                action: "fs.*".into(),
                resource: format!("{}*", dir.display()),
            })
            .collect();
        rules.push(RuleSpec {
            effect: Effect::Deny,
            action: "fs.*".into(),
            resource: format!("{}*", self.db_path().display()),
        });
        rules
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
