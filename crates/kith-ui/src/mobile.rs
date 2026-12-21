//! Decoupled compact/mobile layout shell (K-078).
//!
//! Pure layout and navigation state lives in [`state`] with zero GPUI dependencies so a future
//! native mobile client (K-109) can reuse or extract it cleanly.

pub mod state;

#[cfg(any(feature = "gpui", feature = "web"))]
mod composer;
#[cfg(any(feature = "gpui", feature = "web"))]
mod settings;
#[cfg(any(feature = "gpui", feature = "web"))]
mod shell;
