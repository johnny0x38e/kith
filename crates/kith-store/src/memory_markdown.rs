//! Parse Markdown memory mirrors.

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
