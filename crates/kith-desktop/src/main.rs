//! Native window entry for Kith. The views live in `kith-ui`.

#[cfg(feature = "gpui")]
fn main() {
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
