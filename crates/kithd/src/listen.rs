//! Loopback listener plus the optional managed remote entrance (K-232).

use crate::auth::{AuthConfig, TlsConfigPaths, resolve_tls_paths};
use crate::tls::{load_tls_acceptor, serve_tls};
use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use hyper::Request;
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto::Builder;
use kith_protocol::remote::{RemoteAccessStatus, RemoteScheme, TailscaleStatus, UpdateRemoteAccessRequest};
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;
use tokio::task::{AbortHandle, JoinHandle};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt as _;

/// Persisted remote-entrance preference. Runtime `enabled` is separate from restore-on-start.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct RemotePrefs {
    #[serde(default)]
    restore_on_start: bool,
    #[serde(default)]
    scheme: RemoteScheme,
    #[serde(default)]
    enabled: bool,
}

impl Default for RemotePrefs {
    fn default() -> Self {
        Self { restore_on_start: false, scheme: RemoteScheme::Https, enabled: false }
    }
}

struct RemoteRuntime {
    prefs: RemotePrefs,
    enabled: bool,
    error: Option<String>,
    cancel: Option<CancellationToken>,
    tasks: Vec<JoinHandle<()>>,
    candidate_urls: Vec<String>,
}

/// Startup inputs for [`RemoteAccess`].
pub struct RemoteAccessConfig {
    pub home: PathBuf,
    pub port: u16,
    pub loopback_url: String,
    pub app: Router,
    pub auth: AuthConfig,
    pub tls_cert: Option<PathBuf>,
    pub tls_key: Option<PathBuf>,
    pub cli_locked: bool,
}

/// Controls the managed remote entrance of a loopback-started `kithd`.
#[derive(Clone)]
pub struct RemoteAccess {
    inner: Arc<Mutex<RemoteRuntime>>,
    tailscale: Arc<Mutex<TailscaleStatus>>,
    tailscale_operation: Arc<tokio::sync::Mutex<()>>,
    home: PathBuf,
    port: u16,
    loopback_url: String,
    app: Router,
    auth: AuthConfig,
    tls_cert: Option<PathBuf>,
    tls_key: Option<PathBuf>,
    cli_locked: bool,
}

impl RemoteAccess {
    pub fn new(config: RemoteAccessConfig) -> Self {
        let prefs = load_prefs(&config.home);
        Self {
            inner: Arc::new(Mutex::new(RemoteRuntime {
                prefs,
                enabled: false,
                error: None,
                cancel: None,
                tasks: Vec::new(),
                candidate_urls: Vec::new(),
            })),
            tailscale: Arc::new(Mutex::new(TailscaleStatus::default())),
            tailscale_operation: Arc::new(tokio::sync::Mutex::new(())),
            home: config.home,
            port: config.port,
            loopback_url: config.loopback_url,
            app: config.app,
            auth: config.auth,
            tls_cert: config.tls_cert,
            tls_key: config.tls_key,
            cli_locked: config.cli_locked,
        }
    }

    pub fn prefs_path(home: &Path) -> PathBuf {
        kith_paths::data(home).join(kith_paths::REMOTE_ACCESS)
    }

    pub fn status(&self) -> RemoteAccessStatus {
        let tls_available = self.tls_paths().is_ok();
        let runtime = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        RemoteAccessStatus {
            enabled: runtime.enabled,
            restore_on_start: runtime.prefs.restore_on_start,
            scheme: runtime.prefs.scheme,
            tls_available,
            port: self.port,
            loopback_url: self.loopback_url.clone(),
            candidate_urls: runtime.candidate_urls.clone(),
            tailscale: self.tailscale.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone(),
            error: runtime.error.clone(),
        }
    }

    fn record_tailscale(&self, status: TailscaleStatus) {
        // A failed refresh says nothing about the running Serve/Funnel proxy, so keep the last known host.
        if status.url.is_some() || status.error.is_none() {
            self.auth.set_tailscale_host(
                status.url.as_deref().and_then(|url| url.strip_prefix("https://")).map(str::to_owned),
            );
        }
        *self.tailscale.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = status;
    }

    pub async fn refresh_tailscale(&self) -> RemoteAccessStatus {
        let _guard = self.tailscale_operation.lock().await;
        self.record_tailscale(crate::tailscale::status(&self.loopback_url).await);
        self.status()
    }

    /// Open the remote entrance at process start when CLI or restore-on-start asks for it.
    pub async fn start_if_requested(&self, cli_allow_remote: bool, cli_insecure_http: bool) -> Result<(), String> {
        if cli_allow_remote {
            let scheme = if cli_insecure_http { RemoteScheme::Http } else { RemoteScheme::Https };
            self.apply(UpdateRemoteAccessRequest { enabled: Some(true), scheme: Some(scheme), ..Default::default() })
                .await?;
            return Ok(());
        }
        let restore = {
            let runtime = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            runtime.prefs.restore_on_start && runtime.prefs.enabled
        };
        if restore && let Err(err) = self.enable_locked_scheme().await {
            tracing::warn!(%err, "failed to restore remote entrance");
            let mut runtime = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            runtime.error = Some(err);
        }
        Ok(())
    }

    pub async fn apply(&self, req: UpdateRemoteAccessRequest) -> Result<RemoteAccessStatus, String> {
        if let Some(mode) = req.tailscale_mode {
            if req.enabled.is_some() || req.scheme.is_some() || req.restore_on_start.is_some() {
                return Err("Update Tailscale separately from the LAN listener".into());
            }
            let _guard = self.tailscale_operation.lock().await;
            match crate::tailscale::set_mode(&self.loopback_url, mode).await {
                Ok(status) => self.record_tailscale(status),
                Err(err) => {
                    let mut status = crate::tailscale::status(&self.loopback_url).await;
                    status.error = Some(err);
                    self.record_tailscale(status);
                }
            }
            return Ok(self.status());
        }
        if self.cli_locked && req.enabled == Some(false) {
            return Err(
                "this kithd was started with --allow-remote; restart without that flag to close the remote entrance"
                    .into(),
            );
        }
        if let Some(scheme) = req.scheme {
            let mut runtime = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            runtime.prefs.scheme = scheme;
        }
        if let Some(restore) = req.restore_on_start {
            let mut runtime = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            runtime.prefs.restore_on_start = restore;
        }
        let currently_enabled = self.status().enabled;
        let want_enabled = req.enabled.unwrap_or(currently_enabled);
        if req.scheme.is_some() && currently_enabled && want_enabled {
            self.stop_listeners(false).await;
        }
        if want_enabled {
            self.enable_locked_scheme().await?;
        } else if req.enabled == Some(false) {
            self.stop_listeners(true).await;
        }
        {
            let runtime = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            save_prefs(&self.home, &runtime.prefs)?;
        }
        Ok(self.status())
    }

    pub async fn shutdown(&self) {
        self.stop_listeners(false).await;
    }

    async fn enable_locked_scheme(&self) -> Result<(), String> {
        let scheme = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).prefs.scheme;
        if scheme == RemoteScheme::Https && self.tls_paths().is_err() {
            return Err("HTTPS requires tls/cert.pem and tls/key.pem, or --tls-cert and --tls-key".into());
        }
        if self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).enabled {
            return Ok(());
        }
        let tls = if scheme == RemoteScheme::Https {
            let paths = self.tls_paths()?;
            Some(load_tls_acceptor(&paths.cert_path, &paths.key_path)?)
        } else {
            tracing::warn!(
                "serving plaintext HTTP on the remote entrance; tokens and conversation content can be read on the network"
            );
            None
        };
        let addrs = remote_bind_addrs(self.port);
        if addrs.is_empty() {
            return Err("no non-loopback address is available for the remote entrance".into());
        }
        let cancel = CancellationToken::new();
        let mut tasks = Vec::new();
        let mut candidate_urls = Vec::new();
        let scheme_name = if tls.is_some() { "https" } else { "http" };
        for addr in addrs {
            let listener = TcpListener::bind(addr).await.map_err(|err| format!("failed to bind {addr}: {err}"))?;
            candidate_urls.push(format!("{scheme_name}://{}", display_addr(addr)));
            let app = self.app.clone();
            let stop = cancel.clone();
            let acceptor = tls.clone();
            tasks.push(tokio::spawn(async move {
                if let Some(acceptor) = acceptor {
                    let _ = serve_tls(listener, acceptor, app, async move { stop.cancelled().await }).await;
                } else {
                    serve_http(listener, app, stop).await;
                }
            }));
        }
        self.auth.set_allow_ip_hosts(true);
        let mut runtime = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        runtime.enabled = true;
        runtime.error = None;
        runtime.cancel = Some(cancel);
        runtime.tasks = tasks;
        runtime.candidate_urls = candidate_urls;
        runtime.prefs.enabled = true;
        tracing::info!(port = self.port, scheme = scheme_name, "remote entrance opened");
        Ok(())
    }

    async fn stop_listeners(&self, persist_disabled: bool) {
        let (cancel, tasks) = {
            let mut runtime = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            runtime.enabled = false;
            runtime.candidate_urls.clear();
            (runtime.cancel.take(), std::mem::take(&mut runtime.tasks))
        };
        if let Some(cancel) = cancel {
            cancel.cancel();
        }
        for task in tasks {
            let _ = task.await;
        }
        if !self.cli_locked {
            self.auth.set_allow_ip_hosts(false);
        }
        if persist_disabled {
            let mut runtime = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            runtime.prefs.enabled = false;
        }
        tracing::info!("remote entrance closed");
    }

    fn tls_paths(&self) -> Result<TlsConfigPaths, String> {
        resolve_tls_paths(&self.home, self.tls_cert.clone(), self.tls_key.clone(), true)?
            .ok_or_else(|| "HTTPS requires tls/cert.pem and tls/key.pem, or --tls-cert and --tls-key".into())
    }
}

fn load_prefs(home: &Path) -> RemotePrefs {
    let path = RemoteAccess::prefs_path(home);
    std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn save_prefs(home: &Path, prefs: &RemotePrefs) -> Result<(), String> {
    let path = RemoteAccess::prefs_path(home);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let text = serde_json::to_string_pretty(prefs).map_err(|err| err.to_string())?;
    crate::write_private_file(&path, &text).map_err(|err| err.to_string())
}

/// Serve plain HTTP until `cancel` fires, then abort accepted connections.
async fn serve_http(listener: TcpListener, app: Router, cancel: CancellationToken) {
    let connections = Mutex::new(Vec::<AbortHandle>::new());
    loop {
        let accepted = tokio::select! {
            biased;
            () = cancel.cancelled() => break,
            res = listener.accept() => res,
        };
        let (stream, peer_addr) = match accepted {
            Ok(pair) => pair,
            Err(err) => {
                tracing::warn!(%err, "remote HTTP listener accept error");
                continue;
            }
        };
        let app = app.clone();
        let handle = tokio::spawn(async move {
            let io = TokioIo::new(stream);
            let service = service_fn(move |req: Request<Incoming>| {
                let app = app.clone();
                async move {
                    let mut req = req.map(Body::new);
                    req.extensions_mut().insert(ConnectInfo(peer_addr));
                    app.oneshot(req).await
                }
            });
            let builder = Builder::new(TokioExecutor::new());
            if let Err(err) = builder.serve_connection_with_upgrades(io, service).await {
                tracing::debug!(%peer_addr, %err, "remote HTTP connection ended with error");
            }
        });
        connections.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(handle.abort_handle());
    }
    for handle in connections.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drain(..) {
        handle.abort();
    }
}

fn remote_bind_addrs(port: u16) -> Vec<SocketAddr> {
    let mut addrs = Vec::new();
    if let Ok(ifaces) = if_addrs::get_if_addrs() {
        for iface in ifaces {
            if iface.is_loopback() {
                continue;
            }
            let ip = iface.ip();
            if ip.is_unspecified() || ip.is_multicast() {
                continue;
            }
            let addr = SocketAddr::new(ip, port);
            if !addrs.contains(&addr) {
                addrs.push(addr);
            }
        }
    }
    addrs
}

fn display_addr(addr: SocketAddr) -> String {
    match addr.ip() {
        IpAddr::V4(ip) => format!("{ip}:{}", addr.port()),
        IpAddr::V6(ip) => format!("[{ip}]:{}", addr.port()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_prefs_do_not_restore_remote_access() {
        let prefs = RemotePrefs::default();
        assert!(!prefs.restore_on_start);
        assert!(!prefs.enabled);
        assert_eq!(prefs.scheme, RemoteScheme::Https);
    }
}
