//! Native window entry for Kith. The views live in `kith-ui`.

#![cfg_attr(all(windows, feature = "gpui"), windows_subsystem = "windows")]

#[cfg(any(feature = "gpui", test))]
mod bootstrap;

#[cfg(feature = "gpui")]
fn main() {
    kith_ui::capture_local_offset();
    let spike = std::env::var("KITH_SPIKE").ok().is_some_and(|v| v != "0" && v != "false");
    if !spike {
        kith_ui::configure_desktop(|| {
            let mut cfg = bootstrap::BootstrapConfig::from_env();
            cfg.base_url = "http://127.0.0.1:9495".into();
            if let bootstrap::BootstrapOutcome::Failed(reason) = bootstrap::ensure_daemon_running(&cfg) {
                eprintln!("kith-desktop: could not auto-start kithd ({reason})");
            }
        });
    }
    kith_ui::run();
}

#[cfg(not(feature = "gpui"))]
fn main() {
    eprintln!(
        "kith-desktop was built without the `gpui` feature (placeholder). \
         Rebuild with `--features gpui` once the GPUI toolchain prerequisites are met (docs/architecture.md §14)."
    );
    std::process::exit(2);
}
