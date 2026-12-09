//! Human-editable Markdown mirrors (`MEMORY.md`) for the three memory layers.
//!
//! Every write in SQLite mirrors the affected layer to its `MEMORY.md` file so users can inspect
//! and back up memories as plain text. For private layers (`profile` and `user`), manual edits to
//! `MEMORY.md` are synced back into SQLite (editing, adding, or archiving entries). Shared
//! `workspace` memory remains database-confirmed so hand-editing a file cannot bypass confirmation
//! or audit rules.

use crate::layout::DataLayout;
use crate::{Store, StoreError};
use kith_protocol::memory::{MemoryRecord, MemoryScope, MemorySource, MemoryStatus};
use kith_protocol::model::Principal;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static MD_ID_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedMemoryEntry {
    pub id: Option<String>,
    pub tags: Vec<String>,
    pub section: MemorySection,
    pub content: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemorySection {
    Active,
    PendingReview,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MarkdownSyncReport {
    pub added: usize,
    pub updated: usize,
    pub archived: usize,
}

/// Resolve the `MEMORY.md` path for one `(principal, scope)` layer.
pub fn memory_markdown_path(layout: &DataLayout, p: &Principal, scope: MemoryScope) -> Result<PathBuf, StoreError> {
    let path = match scope {
        MemoryScope::Workspace => layout.workspace_memory_markdown_path(),
        MemoryScope::User => layout.user_memory_markdown_path(&p.user_id)?,
        MemoryScope::Profile => layout.profile_memory_markdown_path(&p.user_id, &p.profile_id)?,
    };
    Ok(path)
}

/// Render all non-archived records of one memory layer to Markdown.
pub fn render_scope_markdown(scope: MemoryScope, records: &[MemoryRecord]) -> String {
    let title = match scope {
        MemoryScope::Profile => "Profile",
        MemoryScope::User => "User",
        MemoryScope::Workspace => "Workspace",
    };
    let mut out = format!(
        "# Kith Memory ({title})\n\n<!-- Managed by Kith. Private layers (Profile/User) sync manual edits back automatically. -->\n"
    );

    let active: Vec<&MemoryRecord> = records.iter().filter(|r| r.status == MemoryStatus::Active).collect();
    let pending: Vec<&MemoryRecord> = records.iter().filter(|r| r.status == MemoryStatus::PendingReview).collect();

    out.push_str("\n## Active\n");
    for rec in active {
        append_record(&mut out, rec);
    }

    if !pending.is_empty() {
        out.push_str("\n## Pending Review\n");
        for rec in pending {
            append_record(&mut out, rec);
        }
    }

    out
}

fn append_record(out: &mut String, rec: &MemoryRecord) {
    out.push('\n');
    if rec.tags.is_empty() {
        out.push_str(&format!("<!-- kith-memory: id={} -->\n", rec.id));
    } else {
        out.push_str(&format!("<!-- kith-memory: id={} tags={} -->\n", rec.id, rec.tags.join(",")));
    }
    out.push_str(rec.content.trim());
    out.push('\n');
}

/// Parse a `MEMORY.md` document into structured entries.
pub fn parse_memory_markdown(markdown: &str) -> Vec<ParsedMemoryEntry> {
    let mut section = MemorySection::Active;
    let mut entries = Vec::new();
    let mut pending_meta: Option<(Option<String>, Vec<String>)> = None;
    let mut buf: Vec<&str> = Vec::new();

    let flush = |entries: &mut Vec<ParsedMemoryEntry>,
                 pending_meta: &mut Option<(Option<String>, Vec<String>)>,
                 buf: &mut Vec<&str>,
                 section: MemorySection| {
        let content = buf.join("\n").trim().to_owned();
        buf.clear();
        if content.is_empty() {
            *pending_meta = None;
            return;
        }
        let (id, tags) = pending_meta.take().unwrap_or((None, Vec::new()));
        entries.push(ParsedMemoryEntry { id, tags, section, content });
    };

    for line in markdown.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("# ") {
            flush(&mut entries, &mut pending_meta, &mut buf, section);
            continue;
        }
        if let Some(heading) = trimmed.strip_prefix("## ") {
            flush(&mut entries, &mut pending_meta, &mut buf, section);
            section = if heading.trim().eq_ignore_ascii_case("Pending Review") {
                MemorySection::PendingReview
            } else {
                MemorySection::Active
            };
            continue;
        }
        if let Some(meta) = parse_meta_comment(trimmed) {
            flush(&mut entries, &mut pending_meta, &mut buf, section);
            pending_meta = Some(meta);
            continue;
        }
        if trimmed.starts_with("<!--") && trimmed.ends_with("-->") {
            continue;
        }
        if trimmed.is_empty() {
            flush(&mut entries, &mut pending_meta, &mut buf, section);
            continue;
        }
        buf.push(line.trim_end());
    }
    flush(&mut entries, &mut pending_meta, &mut buf, section);
    entries
}

fn parse_meta_comment(line: &str) -> Option<(Option<String>, Vec<String>)> {
    let inner = line.strip_prefix("<!--")?.strip_suffix("-->")?.trim();
    let body = inner.strip_prefix("kith-memory:")?.trim();
    let mut id = None;
    let mut tags = Vec::new();
    for part in body.split_whitespace() {
        if let Some(val) = part.strip_prefix("id=")
            && !val.is_empty()
        {
            id = Some(val.to_owned());
        } else if let Some(val) = part.strip_prefix("tags=") {
            tags = val.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect();
        }
    }
    Some((id, tags))
}

/// Write-through the current SQLite state for `scope` to its `MEMORY.md` file, returning `(path, hash)`.
pub fn write_scope_markdown(
    store: &Store,
    layout: &DataLayout,
    p: &Principal,
    scope: MemoryScope,
) -> Result<(PathBuf, u64), StoreError> {
    let records = store.list_scope_memories(p, scope)?;
    let markdown = render_scope_markdown(scope, &records);
    let path = memory_markdown_path(layout, p, scope)?;
    layout.write_memory_markdown(&path, &markdown)?;
    Ok((path, fnv1a_64(markdown.as_bytes())))
}

/// Sync manual edits from a private layer's `MEMORY.md` back into SQLite, then write-through the
/// canonical Markdown so newly added entries get stable IDs.
pub fn sync_private_memory_markdown(
    store: &Store,
    layout: &DataLayout,
    p: &Principal,
    scope: MemoryScope,
    now: i64,
) -> Result<(MarkdownSyncReport, Option<u64>), StoreError> {
    if scope == MemoryScope::Workspace {
        return Err(StoreError::Invalid("workspace memory cannot be synced directly from Markdown".into()));
    }
    let path = memory_markdown_path(layout, p, scope)?;
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Ok((MarkdownSyncReport::default(), None));
    };

    let existing = store.list_scope_memories(p, scope)?;
    let by_id: HashMap<&str, &MemoryRecord> = existing.iter().map(|r| (r.id.as_str(), r)).collect();
    let parsed = parse_memory_markdown(&raw);

    let mut seen_ids = HashSet::new();
    let mut report = MarkdownSyncReport::default();

    for entry in parsed {
        if let Some(id) = entry.id.as_deref()
            && let Some(prev) = by_id.get(id)
        {
            seen_ids.insert(id.to_owned());
            if prev.content.trim() != entry.content || prev.tags != entry.tags {
                store.update_memory(p, id, &entry.content, Some(&entry.tags), now)?;
                report.updated += 1;
            }
            continue;
        }

        // New user-authored paragraph in `MEMORY.md` (either no id or unknown id).
        let seq = MD_ID_COUNTER.fetch_add(1, Ordering::Relaxed);
        let new_id = format!("mem-md-{now}-{seq}");
        let source = match entry.section {
            MemorySection::Active => MemorySource::User,
            MemorySection::PendingReview => MemorySource::Agent,
        };
        store.add_memory(p, &new_id, scope, &entry.content, &entry.tags, source, None, None, Some("MEMORY.md"), now)?;
        report.added += 1;
    }

    for prev in &existing {
        if !seen_ids.contains(&prev.id) {
            store.archive_memory(p, &prev.id, now)?;
            report.archived += 1;
        }
    }

    let hash = if report.added > 0 || report.updated > 0 || report.archived > 0 {
        let (_, new_hash) = write_scope_markdown(store, layout, p, scope)?;
        Some(new_hash)
    } else {
        Some(fnv1a_64(raw.as_bytes()))
    };

    Ok((report, hash))
}

pub(crate) fn fnv1a_64(bytes: &[u8]) -> u64 {
    const OFFSET: u64 = 0xcbf29ce484222325;
    const PRIME: u64 = 0x100000001b3;
    let mut hash = OFFSET;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::ids::{ProfileId, UserId, WorkspaceId};
    use kith_protocol::model::WorkspaceKind;
    use kith_protocol::profile::{TEMPLATE_CODING, template_by_id};

    #[test]
    fn roundtrips_and_syncs_manual_private_markdown_edits() {
        let tmp = tempfile::tempdir().unwrap();
        let layout = DataLayout::new(tmp.path());
        let store = Store::open_in_memory().unwrap();
        let ws = WorkspaceId::new("w1");
        let uid = UserId::new("u1");
        let pid = ProfileId::new("p1");
        store.create_workspace_with_admin(&ws, WorkspaceKind::Personal, "Home", "zh-CN", &uid, "Johnny", 1).unwrap();
        let boot = Principal {
            workspace_id: ws.clone(),
            user_id: uid.clone(),
            profile_id: ProfileId::new("boot"),
            role: kith_protocol::model::Role::Admin,
        };
        store.create_profile(&boot, &uid, &pid, "coding", &template_by_id(TEMPLATE_CODING).unwrap(), 1).unwrap();
        let p = store.principal(&ws, &uid, &pid).unwrap();

        store
            .add_memory(
                &p,
                "m1",
                MemoryScope::User,
                "不吃香菜",
                &["food".into()],
                MemorySource::User,
                None,
                None,
                None,
                10,
            )
            .unwrap();
        store
            .add_memory(&p, "m2", MemoryScope::User, "喜欢喝美式", &[], MemorySource::User, None, None, None, 11)
            .unwrap();

        let (path, _) = write_scope_markdown(&store, &layout, &p, MemoryScope::User).unwrap();
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(written.contains("<!-- kith-memory: id=m1 tags=food -->\n不吃香菜"));
        assert!(written.contains("<!-- kith-memory: id=m2 -->\n喜欢喝美式"));

        // User edits m1, removes m2, and adds a plain new paragraph with no comment header.
        let edited = "# Kith Memory (User)\n\n## Active\n\n<!-- kith-memory: id=m1 tags=food,diet -->\n不吃香菜和芹菜\n\n周末常去跑步\n";
        std::fs::write(&path, edited).unwrap();

        let (report, _) = sync_private_memory_markdown(&store, &layout, &p, MemoryScope::User, 20).unwrap();
        assert_eq!(report, MarkdownSyncReport { added: 1, updated: 1, archived: 1 });

        let active = store.list_memories(&p, Some(MemoryScope::User), false, 10).unwrap();
        assert_eq!(active.len(), 2);
        let m1 = active.iter().find(|r| r.id == "m1").unwrap();
        assert_eq!(m1.content, "不吃香菜和芹菜");
        assert_eq!(m1.tags, vec!["food", "diet"]);
        assert!(active.iter().any(|r| r.content == "周末常去跑步"));
        assert!(!active.iter().any(|r| r.id == "m2"));

        // Re-written file now assigns a stable id comment to the newly added paragraph.
        let rewritten = std::fs::read_to_string(&path).unwrap();
        assert!(rewritten.contains("周末常去跑步"));
        assert_eq!(parse_memory_markdown(&rewritten).iter().filter(|e| e.id.is_some()).count(), 2);
    }
}
