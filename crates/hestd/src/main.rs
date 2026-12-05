//! hestd: the long-running Hestor service.
//!
//! Skeleton: health/version endpoints only. Planned routes (docs §2.3):
//!   POST /v1/sessions                      create session
//!   POST /v1/sessions/{id}/messages        send user message (starts a turn)
//!   GET  /v1/sessions/{id}/events          SSE, resumable via Last-Event-ID = seq
//!   POST /v1/sessions/{id}/permissions/{pid}   answer an approval prompt
//!   POST /v1/sessions/{id}/interrupt
//!   /v1/plugins/*, /v1/memory/*, /v1/admin/*

mod auth;
mod routes;

use std::net::SocketAddr;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).init();
    // Loopback only by default; remote exposure requires explicit --listen + TLS/reverse proxy + auth.
    let addr: SocketAddr = std::env::var("HESTD_LISTEN").unwrap_or_else(|_| "127.0.0.1:7433".into()).parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(%addr, "hestd listening");
    axum::serve(listener, routes::router()).with_graceful_shutdown(shutdown()).await?;
    Ok(())
}

async fn shutdown() {
    let _ = tokio::signal::ctrl_c().await;
}
