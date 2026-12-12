//! Short-lived process that applies an OS sandbox and then runs one command.

fn main() {
    std::process::exit(kith_sandbox::run_helper());
}
