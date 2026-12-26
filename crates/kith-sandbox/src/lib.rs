//! OS sandbox for commands the coding agent runs.
//!
//! The shape follows Codex (`codex-rs/sandboxing` at `640a5d9`): choose a platform
//! backend, turn a policy into a helper command, and apply the policy in that
//! helper so the service process stays unrestricted. Seatbelt profiles and the
//! Linux seccomp filter are adapted from that tree; see `NOTICE`.
//!
//! This crate allows `unsafe` because Landlock's parent-death signal, seccomp's
//! `prctl`, and the Windows token APIs have no safe wrapper that preserves the
//! required behavior. The rest of the workspace still forbids `unsafe`.

#[cfg_attr(not(any(test, target_os = "linux")), allow(dead_code))]
mod bwrap;
mod helper;
mod plan;
mod policy;
#[cfg_attr(not(any(test, windows)), allow(dead_code))]
mod reparse;
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
mod seatbelt;
mod status;
#[cfg_attr(not(any(test, windows)), allow(dead_code))]
mod winquote;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

pub use helper::{args_request_helper, run_helper};
pub use plan::{PluginSandbox, SpawnPlan, plan_plugin, plan_shell, probe_helper};
pub use policy::{BackendChoice, HelperPolicy, HelperStage, SandboxRuntime, discover_helper, is_workspace};
pub use status::{NetworkReport, StatusKind, status_line};
