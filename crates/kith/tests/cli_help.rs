#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::{Command, Output};

fn invoke(args: &[&str]) -> Output {
    let home = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_kith"))
        .args(args)
        .env("KITH_HOME", home.path())
        .env_remove("KITH_DATA_HOME")
        .env("KITH_LOCALE", "en")
        .env("KITH_TOKEN", "do-not-print-this-test-token")
        .env("KITH_URL", "http://127.0.0.1:1")
        .output()
        .unwrap()
}

#[test]
fn offline_help_is_navigable_and_never_prints_tokens() {
    for (args, expected) in [
        ("--help", "kith service --help"),
        ("service --help", "kith service install --enable --now"),
        ("service install --help", "--allow-remote"),
        ("help service logs", "--follow"),
        ("device add --help", "--expires-in"),
        ("device ls --help", "--active"),
        ("--locale zh-CN --help", "用法"),
        ("service --locale=zh-CN --help", "登录自启"),
        ("--locale zh-CN device add --help", "令牌只显示一次"),
    ] {
        let output = invoke(&args.split_whitespace().collect::<Vec<_>>());
        assert!(output.status.success(), "{args}: {}", String::from_utf8_lossy(&output.stderr));
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains(expected), "{args}: {text}");
        assert!(!text.contains("do-not-print-this-test-token"));
        assert!(!text.contains("cli-help-") && !text.contains("cli-opt-"));
    }
}

#[test]
fn rejects_invalid_device_options_before_connecting() {
    for args in
        ["device add device --quiet --json", "device add device --expires-in 0d", "device add device --expires-in 1m"]
    {
        let output = invoke(&args.split_whitespace().collect::<Vec<_>>());
        assert_eq!(output.status.code(), Some(2));
        assert!(!String::from_utf8_lossy(&output.stderr).contains("do-not-print-this-test-token"));
    }
}

#[test]
fn both_version_commands_print_the_same_version() {
    let version = invoke(&["version"]);
    assert!(version.status.success());
    assert_eq!(version.stdout, invoke(&["--version"]).stdout);
}
