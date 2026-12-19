//! Built-in TLS listener backed by `rustls` + `tokio-rustls` + `hyper-util` (K-145).

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use hyper::Request;
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto::Builder;
use std::future::Future;
use std::io::{self, BufReader};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::task::AbortHandle;
use tokio_rustls::TlsAcceptor;
use tower::ServiceExt as _;

const TLS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);

/// Load PEM certificate chain and private key into a `tokio_rustls::TlsAcceptor`.
pub fn load_tls_acceptor(cert_path: &Path, key_path: &Path) -> Result<TlsAcceptor, String> {
    #[expect(deprecated, reason = "workspace uses ring rustls provider to avoid native C/C++ crypto build deps")]
    let _ = rustls::crypto::ring::default_provider().install_default();

    let cert_file = std::fs::File::open(cert_path)
        .map_err(|err| format!("failed to open TLS certificate {}: {err}", cert_path.display()))?;
    let mut cert_reader = BufReader::new(cert_file);
    let certs: Vec<_> = rustls_pemfile::certs(&mut cert_reader)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| format!("failed to parse TLS certificate {}: {err}", cert_path.display()))?;
    if certs.is_empty() {
        return Err(format!("TLS certificate file {} contains no certificates", cert_path.display()));
    }

    let key_file = std::fs::File::open(key_path)
        .map_err(|err| format!("failed to open TLS private key {}: {err}", key_path.display()))?;
    let mut key_reader = BufReader::new(key_file);
    let key = rustls_pemfile::private_key(&mut key_reader)
        .map_err(|err| format!("failed to parse TLS private key {}: {err}", key_path.display()))?
        .ok_or_else(|| format!("TLS private key file {} contains no private key", key_path.display()))?;

    let mut config = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(|err| format!("invalid TLS certificate/key pair: {err}"))?;
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(TlsAcceptor::from(Arc::new(config)))
}

/// Accept TLS connections on `listener` and serve `app` until `shutdown` resolves.
pub async fn serve_tls(
    listener: TcpListener,
    acceptor: TlsAcceptor,
    app: Router,
    shutdown: impl Future<Output = ()>,
) -> io::Result<()> {
    tokio::pin!(shutdown);
    let connections = Mutex::new(Vec::<AbortHandle>::new());
    loop {
        let accepted = tokio::select! {
            biased;
            () = &mut shutdown => break,
            res = listener.accept() => res,
        };
        let (stream, peer_addr) = match accepted {
            Ok(pair) => pair,
            Err(err) => {
                tracing::warn!(%err, "TLS listener accept error");
                continue;
            }
        };
        let acceptor = acceptor.clone();
        let app = app.clone();
        let handle = tokio::spawn(async move {
            let tls_stream = match tokio::time::timeout(TLS_HANDSHAKE_TIMEOUT, acceptor.accept(stream)).await {
                Ok(Ok(stream)) => stream,
                Ok(Err(err)) => {
                    tracing::debug!(%peer_addr, %err, "TLS handshake failed");
                    return;
                }
                Err(_) => {
                    tracing::debug!(%peer_addr, "TLS handshake timed out");
                    return;
                }
            };
            let io = TokioIo::new(tls_stream);
            let service = service_fn(move |req: Request<Incoming>| {
                let app = app.clone();
                async move {
                    let mut req = req.map(Body::new);
                    req.extensions_mut().insert(ConnectInfo(peer_addr));
                    req.extensions_mut().insert(crate::auth::SecureTransport);
                    app.oneshot(req).await
                }
            });
            let builder = Builder::new(TokioExecutor::new());
            if let Err(err) = builder.serve_connection_with_upgrades(io, service).await {
                tracing::debug!(%peer_addr, %err, "TLS HTTP connection ended with error");
            }
        });
        connections.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(handle.abort_handle());
    }
    for handle in connections.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drain(..) {
        handle.abort();
    }
    Ok(())
}
