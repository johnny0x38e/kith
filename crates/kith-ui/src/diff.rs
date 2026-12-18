//! Unified diff generation for `edit` and `write` tool calls.
//!
//! Produces standard Git-flavored unified patches consumable by `gpui-kit`'s `DiffFile::parse`.
#![cfg_attr(not(feature = "gpui"), allow(dead_code))]

use serde_json::Value;
use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};

/// Number of unchanged context lines emitted around each changed block.
const CONTEXT_LINES: usize = 3;

/// Maximum DP table cells for exact LCS; larger changed spans fall back to a single replacement block.
const MAX_LCS_CELLS: usize = 250_000;

/// Maximum local file size read when previewing a pending `edit` or `write` against disk.
pub const MAX_PREVIEW_BYTES: u64 = 512 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolDiff {
    pub path: String,
    pub patch: String,
    pub additions: usize,
    pub deletions: usize,
    pub is_new_file: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiffOp<'a> {
    Equal(&'a str),
    Delete(&'a str),
    Insert(&'a str),
}

/// Build a diff for an `edit` or `write` tool call.
///
/// When `before_override` is provided (for example, content captured before `write` ran), it takes
/// precedence over reading from disk. When `read_disk` is true and no override was supplied, the
/// local file is read (if accessible and within [`MAX_PREVIEW_BYTES`]) so pending approvals show
/// real line numbers and context.
pub fn build_tool_diff(
    tool: &str,
    input: &Value,
    cwd: Option<&Path>,
    before_override: Option<&str>,
    read_disk: bool,
) -> Option<ToolDiff> {
    let raw_path = input.get("path").and_then(Value::as_str)?.trim();
    if raw_path.is_empty() {
        return None;
    }
    let display_path = display_rel_path(raw_path, cwd);

    match tool {
        "edit" => {
            let old_string = input.get("old_string").and_then(Value::as_str)?;
            let new_string = input.get("new_string").and_then(Value::as_str)?;
            let replace_all = input.get("replace_all").and_then(Value::as_bool).unwrap_or(false);

            if let Some(full_before) = before_override
                .map(str::to_owned)
                .or_else(|| read_disk.then(|| read_local_file(raw_path, cwd)).flatten())
                && let Some(full_after) = apply_edit_preview(&full_before, old_string, new_string, replace_all)
            {
                return Some(build_unified_diff(&display_path, Some(&full_before), &full_after));
            }
            // For standalone edit snippets that both omit a trailing newline, terminate both lines
            // so the diff view does not show spurious "No newline at end of file" markers.
            if !old_string.is_empty()
                && !new_string.is_empty()
                && !old_string.ends_with('\n')
                && !new_string.ends_with('\n')
            {
                let old_nl = format!("{old_string}\n");
                let new_nl = format!("{new_string}\n");
                Some(build_unified_diff(&display_path, Some(&old_nl), &new_nl))
            } else {
                Some(build_unified_diff(&display_path, Some(old_string), new_string))
            }
        }
        "write" => {
            let content = input.get("content").and_then(Value::as_str)?;
            if let Some(before) = before_override {
                return Some(build_unified_diff(&display_path, Some(before), content));
            }
            if read_disk && let Some(before) = read_local_file(raw_path, cwd) {
                return Some(build_unified_diff(&display_path, Some(&before), content));
            }
            Some(build_unified_diff(&display_path, None, content))
        }
        _ => None,
    }
}

/// Number of rows the diff viewer actually renders: one hunk header per hunk plus its content
/// lines. Patch framing (`---`/`+++` headers also start with `-`/`+`) and `\ No newline`
/// markers are parsed into annotations instead of rendered rows.
pub fn rendered_row_count(patch: &str) -> usize {
    let mut in_hunk = false;
    patch
        .lines()
        .filter(|row| match row.as_bytes().first() {
            Some(b'@') => {
                in_hunk = true;
                true
            }
            Some(b' ') | Some(b'-') | Some(b'+') => in_hunk && !row.starts_with("\\ No newline"),
            _ => false,
        })
        .count()
}

/// Read an existing local file for diff preview, returning `None` if absent, unreadable, or too large.
pub fn read_local_file(raw_path: &str, cwd: Option<&Path>) -> Option<String> {
    let resolved = resolve_path(raw_path, cwd)?;
    let meta = std::fs::metadata(&resolved).ok()?;
    if !meta.is_file() || meta.len() > MAX_PREVIEW_BYTES {
        return None;
    }
    std::fs::read_to_string(&resolved).ok()
}

fn resolve_path(raw_path: &str, cwd: Option<&Path>) -> Option<PathBuf> {
    let path = Path::new(raw_path);
    if path.is_absolute() { Some(path.to_path_buf()) } else { cwd.map(|base| base.join(path)) }
}

fn apply_edit_preview(text: &str, old: &str, new: &str, replace_all: bool) -> Option<String> {
    if old.is_empty() {
        return None;
    }
    let count = text.matches(old).count();
    match (count, replace_all) {
        (1, _) | (2.., true) => Some(text.replace(old, new)),
        _ => None,
    }
}

fn display_rel_path(raw_path: &str, cwd: Option<&Path>) -> String {
    let candidate = Path::new(raw_path);
    let trimmed = cwd.and_then(|base| candidate.strip_prefix(base).ok()).unwrap_or(candidate);
    let mut parts = Vec::new();
    for component in trimmed.components() {
        match component {
            Component::Normal(seg) => parts.push(seg.to_string_lossy().into_owned()),
            Component::ParentDir => parts.push("..".into()),
            _ => {}
        }
    }
    if parts.is_empty() { raw_path.replace('\\', "/") } else { parts.join("/") }
}

fn format_header_path(prefix: &str, path: &str) -> String {
    let full = format!("{prefix}{path}");
    let needs_quote = full.bytes().any(|b| b < 0x20 || b == 0x7f || b == b'"' || b == b'\\');
    if !needs_quote {
        return full;
    }
    let mut out = String::with_capacity(full.len() + 2);
    out.push('"');
    for ch in full.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                let _ = write!(out, "\\{:03o}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Build a Git-flavored unified diff between `old_text` (or `/dev/null` when `None`) and `new_text`.
pub fn build_unified_diff(path: &str, old_text: Option<&str>, new_text: &str) -> ToolDiff {
    let clean_path = path.replace('\\', "/");
    let header_a = format_header_path("a/", &clean_path);
    let header_b = format_header_path("b/", &clean_path);

    let mut patch = String::new();
    let _ = writeln!(patch, "diff --git {header_a} {header_b}");
    let is_new_file = old_text.is_none();
    if is_new_file {
        patch.push_str("new file mode 100644\n");
        patch.push_str("--- /dev/null\n");
    } else {
        let _ = writeln!(patch, "--- {header_a}");
    }
    let _ = writeln!(patch, "+++ {header_b}");

    let old_lines: Vec<&str> = old_text.map(split_lines_inclusive).unwrap_or_default();
    let new_lines: Vec<&str> = split_lines_inclusive(new_text);

    if is_new_file {
        let additions = new_lines.len();
        if additions > 0 {
            let _ = writeln!(patch, "@@ -0,0 +1,{additions} @@");
            for line in &new_lines {
                push_patch_line(&mut patch, '+', line);
            }
        }
        return ToolDiff { path: clean_path, patch, additions, deletions: 0, is_new_file: true };
    }

    let ops = diff_lines(&old_lines, &new_lines);
    let hunks = group_hunks(&ops, CONTEXT_LINES);
    let mut additions = 0usize;
    let mut deletions = 0usize;

    for range in hunks {
        let mut old_before = 0usize;
        let mut new_before = 0usize;
        for op in &ops[..range.start] {
            match op {
                DiffOp::Equal(_) => {
                    old_before += 1;
                    new_before += 1;
                }
                DiffOp::Delete(_) => old_before += 1,
                DiffOp::Insert(_) => new_before += 1,
            }
        }

        let mut old_count = 0usize;
        let mut new_count = 0usize;
        for op in &ops[range.clone()] {
            match op {
                DiffOp::Equal(_) => {
                    old_count += 1;
                    new_count += 1;
                }
                DiffOp::Delete(_) => {
                    old_count += 1;
                    deletions += 1;
                }
                DiffOp::Insert(_) => {
                    new_count += 1;
                    additions += 1;
                }
            }
        }

        let old_start = if old_count == 0 { old_before } else { old_before + 1 };
        let new_start = if new_count == 0 { new_before } else { new_before + 1 };
        let _ = writeln!(patch, "@@ -{old_start},{old_count} +{new_start},{new_count} @@");

        for op in &ops[range] {
            match op {
                DiffOp::Equal(line) => push_patch_line(&mut patch, ' ', line),
                DiffOp::Delete(line) => push_patch_line(&mut patch, '-', line),
                DiffOp::Insert(line) => push_patch_line(&mut patch, '+', line),
            }
        }
    }

    ToolDiff { path: clean_path, patch, additions, deletions, is_new_file: false }
}

fn split_lines_inclusive(text: &str) -> Vec<&str> {
    if text.is_empty() { Vec::new() } else { text.split_inclusive('\n').collect() }
}

fn push_patch_line(out: &mut String, tag: char, raw_line: &str) {
    let has_nl = raw_line.ends_with('\n');
    let body = raw_line.strip_suffix('\n').unwrap_or(raw_line);
    let body = body.strip_suffix('\r').unwrap_or(body);
    out.push(tag);
    out.push_str(body);
    out.push('\n');
    if !has_nl {
        out.push_str("\\ No newline at end of file\n");
    }
}

fn diff_lines<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<DiffOp<'a>> {
    let mut prefix = 0;
    while prefix < old.len() && prefix < new.len() && old[prefix] == new[prefix] {
        prefix += 1;
    }

    let mut suffix = 0;
    while suffix < (old.len() - prefix)
        && suffix < (new.len() - prefix)
        && old[old.len() - 1 - suffix] == new[new.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let old_mid = &old[prefix..old.len() - suffix];
    let new_mid = &new[prefix..new.len() - suffix];

    let mut ops = Vec::with_capacity(old.len() + new.len());
    for &line in &old[..prefix] {
        ops.push(DiffOp::Equal(line));
    }

    if old_mid.is_empty() {
        for &line in new_mid {
            ops.push(DiffOp::Insert(line));
        }
    } else if new_mid.is_empty() {
        for &line in old_mid {
            ops.push(DiffOp::Delete(line));
        }
    } else if old_mid.len().saturating_mul(new_mid.len()) <= MAX_LCS_CELLS {
        lcs_diff(old_mid, new_mid, &mut ops);
    } else {
        for &line in old_mid {
            ops.push(DiffOp::Delete(line));
        }
        for &line in new_mid {
            ops.push(DiffOp::Insert(line));
        }
    }

    for &line in &old[old.len() - suffix..] {
        ops.push(DiffOp::Equal(line));
    }
    ops
}

fn lcs_diff<'a>(old: &[&'a str], new: &[&'a str], out: &mut Vec<DiffOp<'a>>) {
    let n = old.len();
    let m = new.len();
    let cols = m + 1;
    let mut dp = vec![0u32; (n + 1) * cols];

    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i * cols + j] = if old[i] == new[j] {
                dp[(i + 1) * cols + (j + 1)] + 1
            } else {
                dp[(i + 1) * cols + j].max(dp[i * cols + (j + 1)])
            };
        }
    }

    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if old[i] == new[j] {
            out.push(DiffOp::Equal(old[i]));
            i += 1;
            j += 1;
        } else if dp[(i + 1) * cols + j] >= dp[i * cols + (j + 1)] {
            out.push(DiffOp::Delete(old[i]));
            i += 1;
        } else {
            out.push(DiffOp::Insert(new[j]));
            j += 1;
        }
    }
    while i < n {
        out.push(DiffOp::Delete(old[i]));
        i += 1;
    }
    while j < m {
        out.push(DiffOp::Insert(new[j]));
        j += 1;
    }
}

fn group_hunks(ops: &[DiffOp<'_>], context: usize) -> Vec<std::ops::Range<usize>> {
    let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
    for (idx, op) in ops.iter().enumerate() {
        if matches!(op, DiffOp::Equal(_)) {
            continue;
        }
        let start = idx.saturating_sub(context);
        let end = (idx + context + 1).min(ops.len());
        if let Some(last) = ranges.last_mut()
            && start <= last.end
        {
            last.end = last.end.max(end);
        } else {
            ranges.push(start..end);
        }
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn counts_only_rows_the_diff_viewer_renders() {
        let patch = [
            "diff --git a/a.txt b/a.txt",
            "--- a/a.txt",
            "+++ b/a.txt",
            "@@ -1,1 +1,1 @@",
            "-old",
            "+new",
            "\\ No newline at end of file",
        ]
        .join("\n");
        assert_eq!(rendered_row_count(&patch), 3);
    }

    #[test]
    fn builds_unified_diff_for_modified_and_new_files() {
        let edited = build_unified_diff(
            "src/lib.rs",
            Some("fn a() {}\nfn b() {\n    old();\n}\nfn c() {}\n"),
            "fn a() {}\nfn b() {\n    new_one();\n    new_two();\n}\nfn c() {}\n",
        );
        assert!(!edited.is_new_file);
        assert_eq!(edited.additions, 2);
        assert_eq!(edited.deletions, 1);
        assert!(edited.patch.contains("--- a/src/lib.rs\n+++ b/src/lib.rs\n"));
        assert!(edited.patch.contains("-    old();\n+    new_one();\n+    new_two();\n"));

        let added = build_unified_diff("notes/hello.txt", None, "first\nsecond\n");
        assert!(added.is_new_file);
        assert_eq!(added.additions, 2);
        assert_eq!(added.deletions, 0);
        assert!(added.patch.contains("--- /dev/null\n+++ b/notes/hello.txt\n@@ -0,0 +1,2 @@\n+first\n+second\n"));
    }

    #[test]
    fn handles_missing_trailing_newline_changes() {
        let diff = build_unified_diff("a.txt", Some("hello"), "hello\n");
        assert_eq!(diff.deletions, 1);
        assert_eq!(diff.additions, 1);
        assert!(diff.patch.contains("-hello\n\\ No newline at end of file\n+hello\n"));
    }

    #[test]
    fn edit_preview_uses_disk_context_when_available_and_falls_back_otherwise() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("demo.rs");
        std::fs::write(&file, "line 1\nline 2\nline 3\nline 4\nline 5\nold()\nline 7\n").unwrap();

        let input = json!({
            "path": "demo.rs",
            "old_string": "old()",
            "new_string": "new()",
        });

        let preview = build_tool_diff("edit", &input, Some(dir.path()), None, true).unwrap();
        assert!(preview.patch.contains("@@ -3,5 +3,5 @@"), "patch:\n{}", preview.patch);
        assert!(preview.patch.contains(" line 5\n-old()\n+new()\n line 7\n"));

        let historical = build_tool_diff("edit", &input, Some(dir.path()), None, false).unwrap();
        assert!(historical.patch.contains("@@ -1,1 +1,1 @@"));
        assert!(historical.patch.contains("-old()\n+new()\n"));
    }

    #[test]
    fn write_preview_diffs_against_existing_file_or_override() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("README.md");
        std::fs::write(&file, "# Old\nbody\n").unwrap();

        let input = json!({ "path": "README.md", "content": "# New\nbody\n" });

        let preview = build_tool_diff("write", &input, Some(dir.path()), None, true).unwrap();
        assert!(!preview.is_new_file);
        assert_eq!(preview.additions, 1);
        assert_eq!(preview.deletions, 1);
        assert!(preview.patch.contains("-# Old\n+# New\n body\n"));

        let created_input = json!({ "path": "fresh.md", "content": "hi\n" });
        let created = build_tool_diff("write", &created_input, Some(dir.path()), None, true).unwrap();
        assert!(created.is_new_file);
        assert_eq!(created.additions, 1);
        assert_eq!(created.deletions, 0);

        let with_override = build_tool_diff("write", &input, Some(dir.path()), Some("# Snap\nbody\n"), false).unwrap();
        assert!(!with_override.is_new_file);
        assert!(with_override.patch.contains("-# Snap\n+# New\n"));
    }

    #[test]
    fn ignores_non_file_mutating_tools() {
        assert!(build_tool_diff("shell", &json!({"command": "ls"}), None, None, true).is_none());
        assert!(build_tool_diff("read", &json!({"path": "a.rs"}), None, None, true).is_none());
    }

    #[cfg(feature = "gpui")]
    #[test]
    fn generated_patches_parse_cleanly_with_gpui_kit_diff() {
        use gpui_kit::component::diff::DiffFile;

        let cases = [
            build_unified_diff("src/lib.rs", Some("a\nb\nc\n"), "a\nB\nc\nd\n"),
            build_unified_diff("docs/my file.md", None, "hello\nworld"),
            build_unified_diff("empty.txt", None, ""),
            build_unified_diff("same.txt", Some("unchanged\n"), "unchanged\n"),
            build_unified_diff("eol.txt", Some("no_nl"), "no_nl\n"),
            build_unified_diff("both_no_nl.txt", Some("a\nb"), "a\nc"),
        ];
        for case in cases {
            let parsed = DiffFile::parse(&case.patch).unwrap_or_else(|err| {
                panic!("failed to parse patch for {}:\n{}\nerror: {err}", case.path, case.patch);
            });
            assert_eq!(parsed.len(), 1, "patch:\n{}", case.patch);
            assert_eq!(parsed[0].additions(), case.additions, "path: {}", case.path);
            assert_eq!(parsed[0].deletions(), case.deletions, "path: {}", case.path);
        }
    }
}
