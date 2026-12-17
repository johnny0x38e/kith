//! Read and write the global and project memory mirrors.

use crate::layout::DataLayout;
use crate::memory_markdown::{MemorySection, fnv1a_64, parse_memory_markdown};
use crate::owner_memory_repo::OwnerMemoryRepository;
use crate::{Store, StoreError};
use kith_protocol::ids::ProjectId;
use kith_protocol::memory::{MemoryRecord, MemoryScope, MemorySource, MemoryStatus};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

pub fn path(layout: &DataLayout, project: Option<&ProjectId>, scope: MemoryScope) -> Result<PathBuf, StoreError> {
    Ok(match scope {
        MemoryScope::Global => layout.global_memory_markdown_path(),
        MemoryScope::Project => layout.project_memory_markdown_path(project.ok_or(StoreError::NotFound("project"))?)?,
    })
}

fn project_for(scope: MemoryScope, project: Option<&ProjectId>) -> Option<&ProjectId> {
    match scope {
        MemoryScope::Global => None,
        MemoryScope::Project => project,
    }
}

pub fn write(
    store: &Store,
    layout: &DataLayout,
    project: Option<&ProjectId>,
    scope: MemoryScope,
) -> Result<(PathBuf, u64), StoreError> {
    let records = OwnerMemoryRepository::new(&store.conn).list_scope(scope, project_for(scope, project))?;
    let title = match scope {
        MemoryScope::Global => "Global",
        MemoryScope::Project => "Project",
    };
    let mut text =
        format!("# Kith Memory ({title})\n\n<!-- Managed by Kith. Manual edits are synced to the database. -->\n");
    for (status, heading) in [(MemoryStatus::Active, "Active"), (MemoryStatus::PendingReview, "Pending Review")] {
        let matching: Vec<_> = records.iter().filter(|record| record.status == status).collect();
        if status == MemoryStatus::PendingReview && matching.is_empty() {
            continue;
        }
        text.push_str(&format!("\n## {heading}\n"));
        for record in matching {
            let tags = if record.tags.is_empty() { String::new() } else { format!(" tags={}", record.tags.join(",")) };
            text.push_str(&format!("\n<!-- kith-memory: id={}{tags} -->\n{}\n", record.id, record.content.trim()));
        }
    }
    let path = path(layout, project, scope)?;
    layout.write_memory_markdown(&path, &text)?;
    Ok((path, fnv1a_64(text.as_bytes())))
}

pub fn sync(
    store: &Store,
    layout: &DataLayout,
    project: Option<&ProjectId>,
    scope: MemoryScope,
    now: i64,
) -> Result<Option<u64>, StoreError> {
    let path = path(layout, project, scope)?;
    let raw = match std::fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    let tx = store.conn.unchecked_transaction()?;
    let repo = OwnerMemoryRepository::new(&tx);
    let existing = repo.list_scope(scope, project_for(scope, project))?;
    let by_id: HashMap<&str, &MemoryRecord> = existing.iter().map(|record| (record.id.as_str(), record)).collect();
    let parsed = parse_memory_markdown(&raw);
    let mut unique = HashSet::new();
    for entry in &parsed {
        if let Some(id) = &entry.id
            && !unique.insert(id)
        {
            return Err(StoreError::Invalid("duplicate memory ID in Markdown".into()));
        }
    }
    let mut seen = HashSet::new();
    let mut changed = false;
    for entry in parsed {
        let status = match entry.section {
            MemorySection::Active => MemoryStatus::Active,
            MemorySection::PendingReview => MemoryStatus::PendingReview,
        };
        if let Some(id) = entry.id.as_deref()
            && let Some(previous) = by_id.get(id)
        {
            if !seen.insert(id.to_owned()) {
                return Err(StoreError::Invalid("duplicate memory ID in Markdown".into()));
            }
            if previous.content.trim() != entry.content || previous.tags != entry.tags {
                repo.update(id, &entry.content, &entry.tags, now)?;
                changed = true;
            }
            if previous.status != status {
                match status {
                    MemoryStatus::Active => repo.confirm(id, now)?,
                    MemoryStatus::PendingReview => {
                        tx.execute("UPDATE memories SET status = 'pending_review', confirmed_at = NULL, updated_at = ?2 WHERE id = ?1 AND status = 'active'", rusqlite::params![id, now])?;
                    }
                    MemoryStatus::Archived => unreachable!(),
                }
                changed = true;
            }
        } else {
            let id = format!("mem-md-{now}-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed));
            repo.insert(&MemoryRecord {
                id,
                scope,
                project_id: project_for(scope, project).cloned(),
                content: entry.content,
                tags: entry.tags,
                source: if status == MemoryStatus::Active { MemorySource::User } else { MemorySource::Agent },
                status,
                source_session_id: None,
                source_entry_id: None,
                source_note: Some("MEMORY.md".into()),
                confirmed_at: None,
                created_at: now,
                updated_at: now,
            })?;
            changed = true;
        }
    }
    for previous in &existing {
        if !seen.contains(&previous.id) {
            repo.archive(&previous.id, now)?;
            changed = true;
        }
    }
    tx.commit()?;
    if changed { Ok(Some(write(store, layout, project, scope)?.1)) } else { Ok(Some(fnv1a_64(raw.as_bytes()))) }
}
