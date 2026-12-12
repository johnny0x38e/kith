//! Copyright 2025 OpenAI
//! Copyright 2026 the Kith authors
//!
//! Licensed under the Apache License, Version 2.0.
//! Adapted from https://github.com/openai/codex
//! `codex-rs/linux-sandbox/src/seccomp.rs` (commit 640a5d9).
//! The proxy-routed mode is omitted. Restricted mode still denies connect and
//! non-unix sockets. The enabled mode keeps the ptrace, io_uring, and vsock denies.

use std::collections::BTreeMap;
use std::io;

use seccompiler::BpfProgram;
use seccompiler::SeccompAction;
use seccompiler::SeccompCmpArgLen;
use seccompiler::SeccompCmpOp;
use seccompiler::SeccompCondition;
use seccompiler::SeccompFilter;
use seccompiler::SeccompRule;
use seccompiler::TargetArch;
use seccompiler::apply_filter;

pub fn install(network_restricted: bool) -> io::Result<()> {
    let mut rules: BTreeMap<i64, Vec<SeccompRule>> = BTreeMap::new();
    deny_syscall(&mut rules, libc::SYS_ptrace);
    deny_syscall(&mut rules, libc::SYS_process_vm_readv);
    deny_syscall(&mut rules, libc::SYS_process_vm_writev);
    deny_syscall(&mut rules, libc::SYS_request_key);
    deny_syscall(&mut rules, libc::SYS_io_uring_setup);
    deny_syscall(&mut rules, libc::SYS_io_uring_enter);
    deny_syscall(&mut rules, libc::SYS_io_uring_register);

    if network_restricted {
        deny_syscall(&mut rules, libc::SYS_connect);
        deny_syscall(&mut rules, libc::SYS_accept);
        deny_syscall(&mut rules, libc::SYS_accept4);
        deny_syscall(&mut rules, libc::SYS_bind);
        deny_syscall(&mut rules, libc::SYS_listen);
        deny_syscall(&mut rules, libc::SYS_getpeername);
        deny_syscall(&mut rules, libc::SYS_getsockname);
        deny_syscall(&mut rules, libc::SYS_shutdown);
        deny_syscall(&mut rules, libc::SYS_sendto);
        deny_syscall(&mut rules, libc::SYS_sendmmsg);
        deny_syscall(&mut rules, libc::SYS_recvmmsg);
        deny_syscall(&mut rules, libc::SYS_getsockopt);
        deny_syscall(&mut rules, libc::SYS_setsockopt);
        let unix_only = unix_only_rule()?;
        add_syscall_rules(&mut rules, libc::SYS_socket, vec![unix_only.clone()]);
        add_syscall_rules(&mut rules, libc::SYS_socketpair, vec![unix_only]);
    } else {
        let deny_vsock = vsock_rule()?;
        add_syscall_rules(&mut rules, libc::SYS_socket, vec![deny_vsock.clone()]);
        add_syscall_rules(&mut rules, libc::SYS_socketpair, vec![deny_vsock]);
    }

    let filter =
        SeccompFilter::new(rules, SeccompAction::Allow, SeccompAction::Errno(libc::EPERM as u32), target_arch()?)
            .map_err(|err| io::Error::other(err.to_string()))?;
    let prog: BpfProgram = filter.try_into().map_err(|err| io::Error::other(format!("{err}")))?;
    apply_filter(&prog).map_err(|err| io::Error::other(err.to_string()))
}

fn target_arch() -> io::Result<TargetArch> {
    if cfg!(target_arch = "x86_64") {
        Ok(TargetArch::x86_64)
    } else if cfg!(target_arch = "aarch64") {
        Ok(TargetArch::aarch64)
    } else {
        Err(io::Error::other("seccomp is not supported on this architecture"))
    }
}

fn unix_only_rule() -> io::Result<SeccompRule> {
    let condition = SeccompCondition::new(0, SeccompCmpArgLen::Dword, SeccompCmpOp::Ne, libc::AF_UNIX as u64)
        .map_err(|err| io::Error::other(err.to_string()))?;
    SeccompRule::new(vec![condition]).map_err(|err| io::Error::other(err.to_string()))
}

fn vsock_rule() -> io::Result<SeccompRule> {
    let condition = SeccompCondition::new(0, SeccompCmpArgLen::Dword, SeccompCmpOp::Eq, libc::AF_VSOCK as u64)
        .map_err(|err| io::Error::other(err.to_string()))?;
    SeccompRule::new(vec![condition]).map_err(|err| io::Error::other(err.to_string()))
}

fn deny_syscall(rules: &mut BTreeMap<i64, Vec<SeccompRule>>, nr: i64) {
    add_syscall_rules(rules, nr, Vec::new());
}

fn add_syscall_rules(rules: &mut BTreeMap<i64, Vec<SeccompRule>>, nr: i64, syscall_rules: Vec<SeccompRule>) {
    #[cfg(target_arch = "x86_64")]
    {
        const X32_SYSCALL_BIT: i64 = 0x4000_0000;
        rules.insert(nr | X32_SYSCALL_BIT, syscall_rules.clone());
        let x32_nr = match nr {
            libc::SYS_ptrace => Some(521),
            libc::SYS_recvmmsg => Some(537),
            libc::SYS_sendmmsg => Some(538),
            libc::SYS_process_vm_readv => Some(539),
            libc::SYS_process_vm_writev => Some(540),
            libc::SYS_setsockopt => Some(541),
            libc::SYS_getsockopt => Some(542),
            _ => None,
        };
        if let Some(x32_nr) = x32_nr {
            rules.insert(x32_nr | X32_SYSCALL_BIT, syscall_rules.clone());
            rules.insert(x32_nr, syscall_rules.clone());
        }
    }
    rules.insert(nr, syscall_rules);
}
