//! Helper process: apply one backend, then run the requested command.

#[cfg(target_os = "linux")]
use crate::bwrap::{bwrap_command, find_bwrap};
use crate::policy::{BackendChoice, HelperPolicy, HelperStage};
#[cfg(target_os = "macos")]
use crate::seatbelt;
#[cfg(not(windows))]
use std::ffi::OsStr;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::Path;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::path::PathBuf;
#[cfg(not(windows))]
use std::process::{Command, Stdio};
use std::time::Duration;
#[cfg(target_os = "linux")]
use std::time::Instant;

/// True when this process was started as the sandbox helper.
pub fn args_request_helper() -> bool {
    let mut args = std::env::args_os();
    let argv0 = args.next();
    let stem = argv0.as_ref().and_then(|arg| Path::new(arg).file_stem());
    if stem.is_some_and(|stem| stem == "kith-sandbox-helper") {
        return true;
    }
    args.next().is_some_and(|arg| arg == "--kith-sandbox-helper")
}

pub fn run_helper() -> i32 {
    let mut args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "--kith-sandbox-helper") {
        args.remove(0);
    }
    let Some(flag) = args.first() else {
        eprintln!("kith sandbox helper: expected --probe, --connect-test, or --policy");
        return 2;
    };
    #[cfg(windows)]
    if flag == "--check-restricted-token" {
        return report_probe(crate::windows::check_restricted_token());
    }
    if flag == "--probe" {
        return probe_main();
    }
    if flag == "--connect-test" {
        return connect_test();
    }
    if flag == "--policy" {
        return run_policy(&args[1..]);
    }
    eprintln!("kith sandbox helper: unknown argument {}", flag.to_string_lossy());
    2
}

fn run_policy(args: &[OsString]) -> i32 {
    let Some(json) = args.first() else {
        eprintln!("kith sandbox helper: --policy needs a JSON policy");
        return 2;
    };
    let Some(json) = json.to_str() else {
        eprintln!("kith sandbox helper: policy is not UTF-8");
        return 2;
    };
    let rest = &args[1..];
    if rest.first().is_none_or(|arg| arg != "--") || rest.len() < 2 {
        eprintln!("kith sandbox helper: expected -- <command>");
        return 2;
    }
    let policy: HelperPolicy = match serde_json::from_str(json) {
        Ok(policy) => policy,
        Err(err) => {
            eprintln!("kith sandbox helper: {err}");
            return 2;
        }
    };
    match apply_and_run(&policy, &rest[1..]) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("sandbox: {err}");
            1
        }
    }
}

fn apply_and_run(policy: &HelperPolicy, command: &[OsString]) -> io::Result<i32> {
    let backend = resolve_backend(policy)?;
    match backend {
        BackendChoice::Bubblewrap => exec_bwrap(policy, command),
        BackendChoice::Landlock => {
            #[cfg(target_os = "linux")]
            {
                crate::linux::install_landlock(&policy.writable_roots)?;
                crate::linux::set_no_new_privs()?;
                crate::linux::install_seccomp(policy.network_restricted)?;
                spawn_command(command, &policy.cwd)
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = (policy, command);
                Err(io::Error::other("landlock is only available on Linux"))
            }
        }
        BackendChoice::Seatbelt => {
            #[cfg(target_os = "macos")]
            {
                run_seatbelt(policy, command)
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = (policy, command);
                Err(io::Error::other("seatbelt is only available on macOS"))
            }
        }
        BackendChoice::RestrictedToken => {
            #[cfg(windows)]
            {
                crate::windows::run(policy, command)
            }
            #[cfg(not(windows))]
            {
                let _ = (policy, command);
                Err(io::Error::other("restricted tokens are only available on Windows"))
            }
        }
        BackendChoice::Auto => Err(io::Error::other("sandbox backend was not resolved")),
    }
}

fn resolve_backend(policy: &HelperPolicy) -> io::Result<BackendChoice> {
    match policy.backend {
        BackendChoice::Auto if policy.stage == HelperStage::Inner => Ok(BackendChoice::Landlock),
        BackendChoice::Auto => {
            #[cfg(target_os = "linux")]
            {
                if bwrap_works(&policy.project_root) {
                    Ok(BackendChoice::Bubblewrap)
                } else {
                    Ok(BackendChoice::Landlock)
                }
            }
            #[cfg(target_os = "macos")]
            {
                Ok(BackendChoice::Seatbelt)
            }
            #[cfg(windows)]
            {
                Ok(BackendChoice::RestrictedToken)
            }
            #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
            {
                Err(io::Error::other("this platform has no sandbox mechanism"))
            }
        }
        other => Ok(other),
    }
}

fn exec_bwrap(policy: &HelperPolicy, command: &[OsString]) -> io::Result<i32> {
    #[cfg(target_os = "linux")]
    {
        let bwrap = find_bwrap(&[policy.project_root.clone(), policy.cwd.clone()])
            .ok_or_else(|| io::Error::other("bubblewrap is not on PATH"))?;
        let helper = std::env::current_exe()?;
        let mut argv = bwrap_command(&bwrap, &helper, policy);
        for arg in command {
            argv.push(arg.clone());
        }
        let mut cmd = Command::new(&argv[0]);
        cmd.args(&argv[1..]);
        let err = std::os::unix::process::CommandExt::exec(&mut cmd);
        Err(err)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (policy, command);
        Err(io::Error::other("bubblewrap is only used on Linux"))
    }
}

/// Seatbelt matches the path after symlink resolution. `/var` is `/private/var`
/// on macOS, so each rule lists the path we were given and its canonical form.
#[cfg(target_os = "macos")]
fn seatbelt_policy(policy: &HelperPolicy) -> HelperPolicy {
    let mut prepared = policy.clone();
    prepared.writable_roots = both_spellings(&prepared.writable_roots);
    prepared.read_only_subpaths = both_spellings(&prepared.read_only_subpaths);
    prepared.mask_paths = both_spellings(&prepared.mask_paths);
    prepared.allow_subpaths = both_spellings(&prepared.allow_subpaths);
    if let Ok(cwd) = prepared.cwd.canonicalize() {
        prepared.cwd = cwd;
    }
    prepared
}

#[cfg(target_os = "macos")]
fn both_spellings(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for path in paths {
        push_unique(&mut out, path.clone());
        if let Ok(canonical) = path.canonicalize() {
            push_unique(&mut out, canonical);
        }
    }
    out
}

#[cfg(target_os = "macos")]
fn push_unique(out: &mut Vec<PathBuf>, path: PathBuf) {
    if !out.iter().any(|existing| existing == &path) {
        out.push(path);
    }
}

#[cfg(target_os = "macos")]
fn run_seatbelt(policy: &HelperPolicy, command: &[OsString]) -> io::Result<i32> {
    let exec = seatbelt::sandbox_exec();
    if !exec.is_file() {
        return Err(io::Error::other("sandbox-exec is not available"));
    }
    let prepared = seatbelt_policy(policy);
    let mut profile_path = std::env::temp_dir();
    profile_path.push(format!("kith-seatbelt-{}.sb", std::process::id()));
    std::fs::write(&profile_path, seatbelt::profile(&prepared))?;
    let code = spawn_with(
        |cmd| {
            cmd.arg("-f").arg(&profile_path).arg("--");
            for arg in command {
                cmd.arg(arg);
            }
        },
        exec,
        &prepared.cwd,
    );
    let _ = std::fs::remove_file(&profile_path);
    code
}

#[cfg(target_os = "linux")]
fn spawn_command(command: &[OsString], cwd: &Path) -> io::Result<i32> {
    let Some(program) = command.first() else {
        return Err(io::Error::other("missing command"));
    };
    spawn_with(
        |cmd| {
            for arg in &command[1..] {
                cmd.arg(arg);
            }
        },
        program,
        cwd,
    )
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn spawn_with(fill: impl FnOnce(&mut Command), program: impl AsRef<OsStr>, cwd: &Path) -> io::Result<i32> {
    let mut cmd = Command::new(program);
    fill(&mut cmd);
    cmd.current_dir(cwd).stdin(Stdio::inherit()).stdout(Stdio::inherit()).stderr(Stdio::inherit());
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: `pre_exec` runs in the forked child before `exec`. The closure only
        // calls async-signal-safe `prctl`, `getppid`, and `raise`, and it does not allocate.
        unsafe {
            cmd.pre_exec(|| {
                let rc = libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                if rc != 0 {
                    return Err(io::Error::last_os_error());
                }
                if libc::getppid() == 1 {
                    libc::raise(libc::SIGKILL);
                }
                Ok(())
            });
        }
    }
    let status = cmd.spawn()?.wait()?;
    Ok(status.code().unwrap_or(128))
}

fn probe_main() -> i32 {
    #[cfg(windows)]
    let result = crate::windows::probe();
    #[cfg(not(windows))]
    let result = probe_here().map(|backend| println!("{backend}"));
    report_probe(result)
}

fn report_probe(result: io::Result<()>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("{err}");
            1
        }
    }
}

#[cfg(not(windows))]
fn probe_here() -> io::Result<&'static str> {
    #[cfg(target_os = "linux")]
    {
        if bwrap_works(&std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))) {
            return Ok("bubblewrap");
        }
        crate::linux::install_landlock(&[])?;
        crate::linux::set_no_new_privs()?;
        crate::linux::install_seccomp(true)?;
        Ok("landlock")
    }
    #[cfg(target_os = "macos")]
    {
        if seatbelt::sandbox_exec().is_file() {
            return Ok("seatbelt");
        }
        Err(io::Error::other("sandbox-exec is not available"))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        Err(io::Error::other("this platform has no sandbox mechanism"))
    }
}

#[cfg(target_os = "linux")]
fn bwrap_works(skip_under: &Path) -> bool {
    let Some(bwrap) = find_bwrap(&[skip_under.to_path_buf()]) else {
        return false;
    };
    let Ok(mut child) = Command::new(bwrap)
        .args(["--unshare-user", "--die-with-parent", "--ro-bind", "/", "/", "--", "/bin/true"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if started.elapsed() > Duration::from_secs(3) => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => return false,
        }
    }
}

fn connect_test() -> i32 {
    let address: std::net::SocketAddr = match "127.0.0.1:9".parse() {
        Ok(address) => address,
        Err(err) => {
            eprintln!("{err}");
            return 2;
        }
    };
    match std::net::TcpStream::connect_timeout(&address, Duration::from_secs(2)) {
        Ok(_) => {
            let _ = writeln!(std::io::stdout(), "connected");
            0
        }
        Err(err) if err.kind() == io::ErrorKind::PermissionDenied || err.raw_os_error() == Some(1) => {
            let _ = writeln!(std::io::stdout(), "blocked");
            2
        }
        Err(err) => {
            let _ = writeln!(std::io::stdout(), "allowed:{err}");
            0
        }
    }
}
