//! Linux-only sandbox primitives.

mod landlock;
mod seccomp;

pub use landlock::install as install_landlock;
pub use seccomp::install as install_seccomp;

pub fn set_no_new_privs() -> std::io::Result<()> {
    // SAFETY: PR_SET_NO_NEW_PRIVS only sets a one-way flag on this thread.
    // The arguments are integer constants; the call does not touch memory.
    let rc = unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) };
    if rc == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}
