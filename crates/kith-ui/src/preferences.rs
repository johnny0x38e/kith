use kith_client::CreateSessionOpts;
use kith_protocol::permission::PermissionMode;
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};

#[derive(Default, Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(default)]
pub(super) struct Preferences {
    pub model: Option<String>,
    pub mode: Option<PermissionMode>,
    pub locale: Option<String>,
}

impl Preferences {
    pub fn load(home: &Path) -> io::Result<Self> {
        match fs::File::open(home.join("desktop.json")) {
            Ok(file) => Ok(serde_json::from_reader(file)?),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err),
        }
    }

    pub fn save(&self, home: &Path) -> io::Result<()> {
        fs::create_dir_all(home)?;
        let mut temp = tempfile::NamedTempFile::new_in(home)?;
        serde_json::to_writer_pretty(temp.as_file_mut(), self)?;
        temp.persist(home.join("desktop.json"))?;
        Ok(())
    }

    pub fn session_options(&self) -> CreateSessionOpts {
        CreateSessionOpts { model: self.model.clone(), permission_mode: self.mode, ..Default::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_creation_uses_saved_defaults_and_can_restore_profile_defaults() {
        let home = tempfile::tempdir().unwrap();
        let initial = Preferences::load(home.path()).unwrap();
        assert!(initial.session_options().model.is_none());
        assert!(initial.session_options().permission_mode.is_none());
        let prefs = Preferences {
            model: Some("local/org/model".into()),
            mode: Some(PermissionMode::Plan),
            locale: Some("en".into()),
        };
        prefs.save(home.path()).unwrap();
        let saved = Preferences::load(home.path()).unwrap();
        assert_eq!(saved, prefs);
        assert_eq!(saved.session_options().model.as_deref(), Some("local/org/model"));
        assert_eq!(saved.session_options().permission_mode, Some(PermissionMode::Plan));
        initial.save(home.path()).unwrap();
        assert_eq!(Preferences::load(home.path()).unwrap(), initial);
    }
}
