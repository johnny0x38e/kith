#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::process::Command;

#[test]
fn paths_runs_offline_and_resolves_both_roots_without_creating_files() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("user root");
    let data = temp.path().join("data root");
    let mut command = Command::new(env!("CARGO_BIN_EXE_kith"));
    command.env("KITH_HOME", temp.path().join("ignored")).env_remove("KITH_DATA_HOME");
    command.arg("--home").arg(&home).args(["paths", "--json"]);
    for expected in [home.join("data"), data.clone()] {
        let output = command.output().unwrap();
        assert!(output.status.success());
        let paths: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(Path::new(paths["home"].as_str().unwrap()), home);
        assert_eq!(Path::new(paths["data"].as_str().unwrap()), expected);
        assert_eq!(Path::new(paths["database"].as_str().unwrap()), expected.join("database/kith.db"));
        assert!(!expected.exists());
        assert!(!home.exists());
        command.env("KITH_DATA_HOME", &data);
    }
}
