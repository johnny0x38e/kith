#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use kith_core::provider::FakeProvider;
use kith_protocol::remote::{RemoteScheme, UpdateRemoteAccessRequest};
use kith_store::{Store, StoreHandle};
use kithd::auth::AuthConfig;
use kithd::listen::{RemoteAccess, RemoteAccessConfig};
use kithd::routes::{AppState, api_router_with_auth};
use kithd::session::{SessionManager, SessionManagerConfig};

#[tokio::test]
async fn remote_entrance_defaults_off_and_http_can_be_toggled() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().to_path_buf();
    let store = StoreHandle::spawn(Store::open_in_memory().unwrap()).unwrap();
    let manager = SessionManager::new(store.clone(), SessionManagerConfig::new(Arc::new(FakeProvider::new(vec![]))));
    let auth = AuthConfig::with_store("local-token", store);
    let state = AppState::new(manager);
    let app = api_router_with_auth(state.clone(), auth.clone());
    let probe = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = probe.local_addr().unwrap().port();
    drop(probe);
    let remote = RemoteAccess::new(RemoteAccessConfig {
        home,
        port,
        loopback_url: format!("http://127.0.0.1:{port}"),
        app,
        auth,
        tls_cert: None,
        tls_key: None,
        cli_locked: false,
    });
    assert!(state.remote.set(remote.clone()).is_ok());

    let status = remote.status();
    assert!(!status.enabled);
    assert!(!status.restore_on_start);
    assert_eq!(status.scheme, RemoteScheme::Https);

    let opened = remote
        .apply(UpdateRemoteAccessRequest {
            enabled: Some(true),
            scheme: Some(RemoteScheme::Http),
            restore_on_start: Some(false),
            ..Default::default()
        })
        .await;
    if let Ok(status) = opened {
        assert!(status.enabled);
        assert_eq!(status.scheme, RemoteScheme::Http);
        assert!(!status.candidate_urls.is_empty());
        let candidate = status.candidate_urls[0].trim_start_matches("http://").to_owned();
        let mut held = tokio::net::TcpStream::connect(&candidate).await.unwrap();
        tokio::io::AsyncWriteExt::write_all(
            &mut held,
            format!("GET /healthz HTTP/1.1\r\nHost: {candidate}\r\n\r\n").as_bytes(),
        )
        .await
        .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let closed = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            remote.apply(UpdateRemoteAccessRequest { enabled: Some(false), ..Default::default() }),
        )
        .await
        .expect("closing the remote entrance must not wait for open connections")
        .unwrap();
        assert!(!closed.enabled);
        assert!(closed.candidate_urls.is_empty());
    } else {
        // CI hosts without a non-loopback address cannot open the entrance.
        assert!(opened.unwrap_err().contains("non-loopback"));
    }
}
