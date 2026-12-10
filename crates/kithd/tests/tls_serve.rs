#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith_core::provider::FakeProvider;
use kith_protocol::auth::IssuedDeviceToken;
use kith_store::{Store, StoreHandle};
use kithd::auth::AuthConfig;
use kithd::routes::{AppState, api_router_with_auth};
use kithd::session::{SessionManager, SessionManagerConfig};
use kithd::tls::{load_tls_acceptor, serve_tls};
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::sync::oneshot;

#[tokio::test]
async fn tls_listener_serves_https_device_tokens_and_secure_cookies() {
    let cert_pair = rcgen::generate_simple_self_signed(vec!["localhost".into(), "127.0.0.1".into()]).unwrap();
    let cert_pem = cert_pair.cert.pem();
    let key_pem = cert_pair.key_pair.serialize_pem();

    let dir = tempfile::tempdir().unwrap();
    let cert_path = dir.path().join("cert.pem");
    let key_path = dir.path().join("key.pem");
    std::fs::write(&cert_path, &cert_pem).unwrap();
    std::fs::write(&key_path, &key_pem).unwrap();

    let acceptor = load_tls_acceptor(&cert_path, &key_path).unwrap();

    let store = StoreHandle::spawn(Store::open_in_memory().unwrap()).unwrap();
    let manager = SessionManager::new(store.clone(), SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![]))));
    let mut auth = AuthConfig::with_store("local-token", store);
    auth.set_tls_enabled(true);
    let app = api_router_with_auth(AppState::new(manager), auth);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let server = tokio::spawn(async move {
        let _ = serve_tls(listener, acceptor, app, async {
            let _ = shutdown_rx.await;
        })
        .await;
    });

    let ca = reqwest::Certificate::from_pem(cert_pem.as_bytes()).unwrap();
    let client = reqwest::Client::builder().add_root_certificate(ca).no_proxy().build().unwrap();
    let base = format!("https://127.0.0.1:{}", addr.port());

    let health = client.get(format!("{base}/healthz")).send().await.unwrap();
    assert_eq!(health.status(), reqwest::StatusCode::OK);
    assert_eq!(health.text().await.unwrap(), "ok");

    // Issue a device token over HTTPS, then exchange it for a Secure session cookie.
    let issued: IssuedDeviceToken = client
        .post(format!("{base}/v1/auth/devices"))
        .bearer_auth("local-token")
        .json(&serde_json::json!({ "label": "Remote Laptop" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(issued.token.starts_with("kith_dev_"));

    let login = client
        .post(format!("{base}/v1/auth/session"))
        .header("Origin", &base)
        .bearer_auth(&issued.token)
        .send()
        .await
        .unwrap();
    assert_eq!(login.status(), reqwest::StatusCode::NO_CONTENT);
    let cookie = login.headers().get(reqwest::header::SET_COOKIE).unwrap().to_str().unwrap();
    assert!(cookie.contains("HttpOnly"));
    assert!(cookie.contains("SameSite=Strict"));
    assert!(cookie.contains("Secure"));

    let _ = shutdown_tx.send(());
    let _ = server.await;
}
