#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::Router;
use axum::http::StatusCode;
use axum::routing::get;
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;

fn has_tool(name: &str) -> bool {
    Command::new(name).arg("--version").output().is_ok_and(|out| out.status.success())
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf()
}

fn run_generate_manifest(tag: &str, breaking_schema: bool) -> (tempfile::TempDir, Vec<u8>, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let dist = dir.path().join("dist");
    std::fs::create_dir_all(&dist).unwrap();

    let version = tag.trim_start_matches('v');
    let server_name = format!("Kith-Server-{version}-linux-x86_64.tar.gz");
    let desktop_name = format!("Kith-Desktop-{version}-macos-arm64.dmg");
    let server_bytes = b"fake-server-tarball".to_vec();
    let desktop_bytes = b"fake-desktop-dmg".to_vec();
    std::fs::write(dist.join(&server_name), &server_bytes).unwrap();
    std::fs::write(dist.join(&desktop_name), &desktop_bytes).unwrap();

    let sha_server = kith_client::update::sha256_hex(&server_bytes);
    let sha_desktop = kith_client::update::sha256_hex(&desktop_bytes);
    std::fs::write(dist.join("SHA256SUMS"), format!("{sha_server}  {server_name}\n{sha_desktop}  {desktop_name}\n"))
        .unwrap();
    std::fs::write(dist.join("notes.md"), "Test release notes\n").unwrap();

    let key_pem = dir.path().join("key.pem");
    let status =
        Command::new("openssl").args(["genpkey", "-algorithm", "ED25519", "-out"]).arg(&key_pem).status().unwrap();
    assert!(status.success());

    let der_out = Command::new("openssl")
        .args(["pkey", "-in"])
        .arg(&key_pem)
        .args(["-pubout", "-outform", "DER"])
        .output()
        .unwrap();
    assert!(der_out.status.success());
    assert_eq!(der_out.stdout.len(), 44);
    let pub_raw: [u8; 32] = der_out.stdout[12..44].try_into().unwrap();
    let pub_file = dir.path().join("pub.b64");
    let mut b64_out = Command::new("openssl")
        .args(["base64", "-A"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::Write as _;
        let mut stdin = b64_out.stdin.take().unwrap();
        stdin.write_all(&pub_raw).unwrap();
    }
    let pub_b64 = String::from_utf8(b64_out.wait_with_output().unwrap().stdout).unwrap().trim().to_owned();
    std::fs::write(&pub_file, format!("{pub_b64}\n")).unwrap();

    let script = repo_root().join("packaging/generate-manifest.sh");
    let output = Command::new("bash")
        .arg(&script)
        .env("DIST_DIR", &dist)
        .env("TAG", tag)
        .env("REPO", "johnny0x38e/kith")
        .env("NOTES_FILE", dist.join("notes.md"))
        .env("BREAKING_SCHEMA", if breaking_schema { "true" } else { "false" })
        .env("PUBLIC_KEY_FILE", &pub_file)
        .env("SIGNING_KEY_FILE", &key_pem)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "generate-manifest.sh failed: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let manifest = std::fs::read(dist.join("release-manifest.json")).unwrap();
    let sig = std::fs::read_to_string(dist.join("release-manifest.json.sig")).unwrap();
    kith_client::update::verify_manifest_signature(&manifest, &sig, &pub_raw).unwrap();
    (dir, manifest, sig, pub_b64)
}

#[tokio::test]
async fn upgrade_check_json_verifies_signed_manifest_from_script() {
    if !has_tool("openssl") || !has_tool("jq") || !has_tool("bash") {
        eprintln!("skipping upgrade_cli test: openssl, jq, or bash not available");
        return;
    }

    // Case 1: newer prerelease with breaking_schema = true.
    let (_tmp, manifest, sig, pub_b64) = run_generate_manifest("v99.0.0-beta.1", true);
    let m1 = manifest.clone();
    let s1 = sig.clone();
    let app = Router::new()
        .route("/release-manifest.json", get(move || async move { (StatusCode::OK, m1.clone()) }))
        .route("/release-manifest.json.sig", get(move || async move { (StatusCode::OK, s1.clone()) }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let pub_key = pub_b64.clone();
    let json: Value = tokio::task::spawn_blocking(move || {
        let home = tempfile::tempdir().unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_kith"))
            .env("KITH_LOCALE", "en")
            .env("KITH_HOME", home.path())
            .env("KITH_UPDATE_MANIFEST_URL", format!("http://{addr}/release-manifest.json"))
            .env("KITH_UPDATE_PUBLIC_KEY", &pub_key)
            .args(["upgrade", "--check", "--channel", "prerelease", "--json"])
            .output()
            .unwrap();
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        serde_json::from_slice(&out.stdout).unwrap()
    })
    .await
    .unwrap();
    server.abort();

    assert_eq!(json["status"], "available");
    assert_eq!(json["latest_version"], "99.0.0-beta.1");
    assert_eq!(json["breaking_schema"], true);

    // Case 2: manifest matches the current version -> up_to_date.
    let current_tag = format!("v{}", env!("CARGO_PKG_VERSION"));
    let (_tmp2, manifest2, sig2, pub_b64_2) = run_generate_manifest(&current_tag, false);
    let app2 = Router::new()
        .route("/release-manifest.json", get(move || async move { (StatusCode::OK, manifest2.clone()) }))
        .route("/release-manifest.json.sig", get(move || async move { (StatusCode::OK, sig2.clone()) }));
    let listener2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr2 = listener2.local_addr().unwrap();
    let server2 = tokio::spawn(async move { axum::serve(listener2, app2).await.unwrap() });

    let json2: Value = tokio::task::spawn_blocking(move || {
        let home = tempfile::tempdir().unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_kith"))
            .env("KITH_LOCALE", "en")
            .env("KITH_HOME", home.path())
            .env("KITH_UPDATE_MANIFEST_URL", format!("http://{addr2}/release-manifest.json"))
            .env("KITH_UPDATE_PUBLIC_KEY", &pub_b64_2)
            .args(["upgrade", "--check", "--channel", "prerelease", "--json"])
            .output()
            .unwrap();
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        serde_json::from_slice(&out.stdout).unwrap()
    })
    .await
    .unwrap();
    server2.abort();

    assert_eq!(json2["status"], "up_to_date");
}
