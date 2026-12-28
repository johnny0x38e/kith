//! Native window entry for Kith. The views live in `kith-ui`.

#![cfg_attr(all(windows, feature = "gpui"), windows_subsystem = "windows")]

#[cfg(any(feature = "gpui", test))]
mod bootstrap;

mod logging;

#[cfg(feature = "gpui")]
fn main() {
    kith_ui::capture_local_offset();
    let spike = std::env::var("KITH_SPIKE").ok().is_some_and(|v| v != "0" && v != "false");
    if !spike {
        kith_ui::configure_desktop(|| {
            let mut cfg = bootstrap::BootstrapConfig::from_env();
            cfg.base_url = "http://127.0.0.1:9495".into();
            if let bootstrap::BootstrapOutcome::Failed(reason) = bootstrap::ensure_daemon_running(&cfg) {
                // `eprintln!` is lost under the Windows GUI subsystem; the file log is the
                // durable record. Never include tokens here: only the failure reason.
                eprintln!("kith-desktop: could not auto-start kithd ({reason})");
                logging::log(&format!("could not auto-start kithd: {reason}"));
            }
        });
    }
    kith_ui::run();
}

#[cfg(not(feature = "gpui"))]
fn main() {
    let message = "kith-desktop was built without the `gpui` feature (placeholder). \
         Rebuild with `--features gpui` once the GPUI toolchain prerequisites are met \
         (docs/architecture.md §14).";
    eprintln!("{message}");
    logging::log(message);
    std::process::exit(2);
}
