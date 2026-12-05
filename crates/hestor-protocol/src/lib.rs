//! hestor-protocol: the only crate every other Hestor crate (including the WASM client) agrees on.
//!
//! Rules: pure data + serde, no tokio/IO, `wasm32-unknown-unknown` friendly.

pub mod audit;
pub mod authz;
pub mod command;
pub mod event;
pub mod ids;
pub mod locale;
pub mod memory;
pub mod message;
pub mod model;
pub mod permission;
pub mod plugins;
pub mod profile;
pub mod schedule;

/// Bumped on breaking wire changes. Sent in `GET /v1/version` and in the SSE handshake.
pub const PROTOCOL_VERSION: u32 = 1;
