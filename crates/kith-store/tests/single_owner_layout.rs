#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith_protocol::ids::{ProjectId, SessionId};
use kith_store::layout::DataLayout;

#[test]
fn single_owner_paths_use_project_ids_and_reject_unsafe_segments() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let layout = DataLayout::new(home);
    assert_eq!(layout.global_memory_markdown_path(), home.join("memory").join("MEMORY.md"));
    assert_eq!(
        layout.project_memory_markdown_path(&ProjectId::new("project-1")).unwrap(),
        home.join("projects").join("project-1").join("memory").join("MEMORY.md")
    );
    assert_eq!(
        layout.project_session_dir(&ProjectId::new("project-1"), &SessionId::new("session-1")).unwrap(),
        home.join("projects").join("project-1").join("sessions").join("session-1")
    );
    for id in ["", ".", "..", "../project", "project/name", "project\\name"] {
        assert!(layout.project_dir(&ProjectId::new(id)).is_err(), "{id:?}");
        assert!(layout.ensure_project_dirs(&ProjectId::new(id)).is_err(), "{id:?}");
        assert!(layout.project_session_dir(&ProjectId::new("project"), &SessionId::new(id)).is_err(), "{id:?}");
    }
}

#[test]
fn single_owner_directories_are_created_and_private() {
    let temp = tempfile::tempdir().unwrap();
    let layout = DataLayout::new(temp.path());
    layout.ensure_global_memory_dir().unwrap();
    layout.ensure_project_dirs(&ProjectId::new("project-1")).unwrap();
    let dirs = [
        layout.global_memory_dir(),
        temp.path().join("projects"),
        layout.project_dir(&ProjectId::new("project-1")).unwrap(),
        layout.project_memory_dir(&ProjectId::new("project-1")).unwrap(),
        layout.project_dir(&ProjectId::new("project-1")).unwrap().join("sessions"),
    ];
    for dir in dirs {
        assert!(dir.is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        }
    }
}

#[test]
fn workspace_directories_are_private_and_distinct() {
    use kith_protocol::work_mode::WorkMode;
    let temp = tempfile::tempdir().unwrap();
    let layout = DataLayout::new(temp.path());
    for mode in WorkMode::ALL {
        let path = layout.ensure_workspace_dir(mode).unwrap();
        assert_eq!(path, layout.workspace_dir(mode).canonicalize().unwrap());
        assert!(path.is_dir());
        assert_eq!(path.file_name().unwrap(), mode.as_str());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        }
    }
    #[cfg(unix)]
    {
        let other = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(temp.path(), other.path().join("workspaces")).unwrap();
        assert!(DataLayout::new(other.path()).ensure_workspace_dir(WorkMode::Coding).is_err());
    }
}
