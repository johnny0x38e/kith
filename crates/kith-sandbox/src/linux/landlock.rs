//! Copyright 2025 OpenAI
//! Copyright 2026 the Kith authors
//!
//! Licensed under the Apache License, Version 2.0.
//! Adapted from `install_filesystem_landlock_rules_on_current_thread` in
//! https://github.com/openai/codex `codex-rs/linux-sandbox/src/seccomp.rs`
//! (commit 640a5d9).
//!
//! Landlock cannot subtract a path, so a writable project keeps `.git` writable
//! and the rest of the filesystem stays readable. Bubblewrap applies those
//! extra denies before this ruleset runs.

use std::io;
use std::path::{Path, PathBuf};

use landlock::ABI;
use landlock::Access;
use landlock::AccessFs;
use landlock::CompatLevel;
use landlock::Compatible;
use landlock::Ruleset;
use landlock::RulesetAttr;
use landlock::RulesetCreatedAttr;
use landlock::RulesetStatus;

pub fn install(writable_roots: &[PathBuf]) -> io::Result<()> {
    let abi = ABI::V5;
    let access_rw = AccessFs::from_all(abi);
    let access_ro = AccessFs::from_read(abi);
    let roots: Vec<&Path> = writable_roots.iter().map(PathBuf::as_path).filter(|path| path.exists()).collect();

    let mut ruleset = Ruleset::default()
        .set_compatibility(CompatLevel::BestEffort)
        .handle_access(access_rw)
        .map_err(|err| io::Error::other(err.to_string()))?
        .create()
        .map_err(|err| io::Error::other(err.to_string()))?
        .add_rules(landlock::path_beneath_rules(["/"], access_ro))
        .map_err(|err| io::Error::other(err.to_string()))?
        .add_rules(landlock::path_beneath_rules(["/dev/null"], access_rw))
        .map_err(|err| io::Error::other(err.to_string()))?;
    if !roots.is_empty() {
        ruleset = ruleset
            .add_rules(landlock::path_beneath_rules(roots, access_rw))
            .map_err(|err| io::Error::other(err.to_string()))?;
    }
    let status = ruleset.no_new_privs(true).restrict_self().map_err(|err| io::Error::other(err.to_string()))?;
    if status.ruleset == RulesetStatus::NotEnforced {
        return Err(io::Error::other("landlock is not enforced on this kernel"));
    }
    Ok(())
}
