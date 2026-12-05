//! hestor-desktop entry point.

#[cfg(feature = "gpui")]
mod ui;

#[cfg(feature = "gpui")]
fn main() {
    ui::run();
}

#[cfg(not(feature = "gpui"))]
fn main() {
    eprintln!(
        "hestor-desktop was built without the `gpui` feature (placeholder). \
         Rebuild with `--features gpui` once the GPUI toolchain prerequisites are met (docs/architecture.md §14)."
    );
    std::process::exit(2);
}
