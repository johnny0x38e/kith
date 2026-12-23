//! kith-protocol: the only crate every other Kith crate (including the WASM client) agrees on.
//!
//! Rules: pure data + serde, no tokio/IO, `wasm32-unknown-unknown` friendly.

pub mod artifact;
pub mod audit;
pub mod auth;
pub mod checkpoint;
pub mod command;
pub mod config;
pub mod context;
pub mod error;
pub mod event;
pub mod extensions;
pub mod files;
pub mod history;
pub mod ids;
pub mod locale;
pub mod mcp;
pub mod memory;
pub mod message;
pub mod model;
pub mod permission;
pub mod plugins;
pub mod provider;
pub mod reasoning;
pub mod remote;
pub mod services;
pub mod usage;

/// Version of the HTTP/SSE JSON protocol between kithd and clients. Returned by `GET /v1/version`.
pub const PROTOCOL_VERSION: u32 = 1;
