//! kith-protocol: the only crate every other Kith crate (including the WASM client) agrees on.
//!
//! Rules: pure data + serde, no tokio/IO, `wasm32-unknown-unknown` friendly.

pub mod audit;
pub mod auth;
pub mod checkpoint;
pub mod command;
pub mod context;
pub mod error;
pub mod event;
pub mod extensions;
pub mod files;
pub mod ids;
pub mod locale;
pub mod memory;
pub mod message;
pub mod model;
pub mod owner;
pub mod permission;
pub mod plugins;
pub mod provider;
pub mod reasoning;
pub mod usage;
pub mod work_mode;

/// Bumped on breaking wire changes. Sent in `GET /v1/version` and in the SSE handshake.
pub const PROTOCOL_VERSION: u32 = 2;
