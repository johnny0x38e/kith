//! Filesystem watcher for `<home>/plugins/` with event debouncing (K-084).

use super::PluginManagerInner;
use notify::{Config, Event, EventKind, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::sync::Weak;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// Extract the first-level subdirectory name under `plugins_dir` from a filesystem event path.
/// Returns `None` when the event points to `plugins_dir` itself or cannot be mapped cleanly.
fn subdir_from_event_path(path: &Path, roots: &[PathBuf]) -> Option<String> {
    for root in roots {
        if let Ok(rel) = path.strip_prefix(root) {
            let mut components = rel.components();
            if let Some(Component::Normal(first)) = components.next() {
                return first.to_str().map(str::to_owned);
            }
            return None;
        }
    }
    None
}

fn is_relevant_kind(kind: EventKind) -> bool {
    matches!(kind, EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_) | EventKind::Any)
}

/// Start watching `plugins_dir` recursively and forward debounced changes to `PluginManagerInner`.
pub(crate) fn spawn_directory_watcher(
    plugins_dir: PathBuf,
    debounce: Duration,
    shutdown: CancellationToken,
    weak: Weak<PluginManagerInner>,
) -> Result<(), notify::Error> {
    std::fs::create_dir_all(&plugins_dir)?;

    let mut roots = vec![plugins_dir.clone()];
    if let Ok(canonical) = std::fs::canonicalize(&plugins_dir)
        && canonical != plugins_dir
    {
        roots.insert(0, canonical);
    }
    let watch_root = roots[0].clone();

    let (tx, mut rx) = mpsc::unbounded_channel::<Event>();
    // Exclude access/open events so reading plugin.toml inside reconciliation does not loop on inotify.
    let cfg = Config::default().with_event_kinds(EventKindMask::CORE);
    let mut watcher = RecommendedWatcher::new(
        move |res: notify::Result<Event>| match res {
            Ok(event) => {
                if is_relevant_kind(event.kind) {
                    let _ = tx.send(event);
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, "plugin directory watcher error");
            }
        },
        cfg,
    )?;
    watcher.watch(&watch_root, RecursiveMode::Recursive)?;
    let home = super::mcp_config::home(&plugins_dir).map(Path::to_owned);
    if let Some(home) = &home {
        watcher.watch(home, RecursiveMode::NonRecursive)?;
    }

    tokio::spawn(async move {
        // Keep the OS watcher alive for the lifetime of this task.
        let _watcher = watcher;
        let mut pending_subdirs: BTreeSet<String> = BTreeSet::new();
        let mut full_rescan = false;
        let mut mcp_changed = false;
        let mut deadline: Option<tokio::time::Instant> = None;

        loop {
            let sleep_fut = async {
                match deadline {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            };

            tokio::select! {
                () = shutdown.cancelled() => break,
                maybe_ev = rx.recv() => {
                    let Some(ev) = maybe_ev else {
                        break;
                    };
                    let mut relevant = ev.paths.is_empty();
                    if ev.paths.is_empty() {
                        full_rescan = true;
                        mcp_changed = true;
                    } else {
                        for path in &ev.paths {
                            if path.ends_with("mcp.json") && !roots.iter().any(|root| path.starts_with(root)) {
                                relevant = true;
                                mcp_changed = true;
                                continue;
                            }
                            if !roots.iter().any(|root| path.starts_with(root)) {
                                continue;
                            }
                            relevant = true;
                            match subdir_from_event_path(path, &roots) {
                                Some(sub) => {
                                    pending_subdirs.insert(sub);
                                }
                                None => {
                                    full_rescan = true;
                                }
                            }
                        }
                    }
                    if relevant {
                        deadline = Some(tokio::time::Instant::now() + debounce);
                    }
                }
                () = sleep_fut, if deadline.is_some() => {
                    deadline = None;
                    let do_full = std::mem::take(&mut full_rescan);
                    let subdirs: Vec<String> = std::mem::take(&mut pending_subdirs).into_iter().collect();
                    let Some(inner) = weak.upgrade() else {
                        break;
                    };
                    if std::mem::take(&mut mcp_changed) && let Some(home) = &home {
                        inner.refresh_servers(home, None).await;
                    }
                    if do_full {
                        inner.reconcile_all_dirs().await;
                    } else {
                        for sub in subdirs {
                            inner.reconcile_subdir(&sub).await;
                        }
                    }
                }
            }
        }
    });

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_first_level_subdir_across_canonical_and_raw_roots() {
        let roots = vec![PathBuf::from("/private/tmp/kith/plugins"), PathBuf::from("/tmp/kith/plugins")];
        assert_eq!(
            subdir_from_event_path(Path::new("/private/tmp/kith/plugins/acme/plugin.toml"), &roots).as_deref(),
            Some("acme")
        );
        assert_eq!(
            subdir_from_event_path(Path::new("/tmp/kith/plugins/acme/bin/run"), &roots).as_deref(),
            Some("acme")
        );
        assert_eq!(subdir_from_event_path(Path::new("/private/tmp/kith/plugins"), &roots), None);
        assert_eq!(subdir_from_event_path(Path::new("/other/path/plugin.toml"), &roots), None);
    }
}
