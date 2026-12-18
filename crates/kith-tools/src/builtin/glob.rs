use crate::tool::*;
use async_trait::async_trait;
use globset::GlobBuilder;
use ignore::WalkBuilder;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use tokio_util::sync::CancellationToken;

/// Default maximum number of matching paths returned by [`GlobTool`].
pub const MAX_GLOB_RESULTS: usize = 500;

/// Find files matching a glob pattern, respecting `.gitignore` and sorted newest-first by mtime.
pub struct GlobTool;

#[async_trait]
impl Tool for GlobTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "glob".into(),
            description: "Find files by glob pattern, e.g. `src/**/*.rs`. Respects `.gitignore`, newest first.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "pattern": {"type": "string"},
                    "path": {"type": "string"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": MAX_GLOB_RESULTS}
                },
                "required": ["pattern"]
            }),
            read_only: true,
        }
    }

    fn assess(&self, input: &Value, ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let root = input
            .get("path")
            .and_then(Value::as_str)
            .map(|p| resolve_canonical(ctx, p))
            .unwrap_or_else(|| ctx.cwd.clone());
        Ok(ActionAssessment {
            action: "fs.read".into(),
            resource: root.display().to_string(),
            risk: fs_risk(ctx, &root, false),
            summary: format!("Glob {}", str_field(input, "pattern")?),
        })
    }

    async fn call(&self, input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let pattern = str_field(&input, "pattern")?.to_string();
        let root = input
            .get("path")
            .and_then(Value::as_str)
            .map(|p| resolve_canonical(ctx, p))
            .unwrap_or_else(|| ctx.cwd.clone());
        let limit = input
            .get("limit")
            .and_then(Value::as_u64)
            .map(|n| (n as usize).clamp(1, MAX_GLOB_RESULTS))
            .unwrap_or(MAX_GLOB_RESULTS);
        let exclude = search_exclusions(ctx, &root);
        let cancel = ctx.cancel.clone();

        tokio::task::spawn_blocking(move || run_glob(&root, &pattern, limit, &cancel, exclude))
            .await
            .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?
    }
}

fn pattern_wants_hidden(pattern: &str) -> bool {
    pattern.split('/').any(|seg| seg.starts_with('.') && seg != "." && seg != "..")
}

fn run_glob(
    root: &Path,
    raw_pattern: &str,
    limit: usize,
    cancel: &CancellationToken,
    exclude: Vec<PathBuf>,
) -> Result<ToolOutput, ToolError> {
    let meta = match std::fs::metadata(root) {
        Ok(m) => m,
        Err(e) => return Ok(ToolOutput::err(format!("cannot access {}: {e}", root.display()))),
    };
    if !meta.is_dir() {
        return Ok(ToolOutput::err(format!("path is not a directory: {}", root.display())));
    }

    let pattern = raw_pattern.trim_start_matches("./");
    let matcher = match GlobBuilder::new(pattern).literal_separator(true).build() {
        Ok(g) => g.compile_matcher(),
        Err(e) => return Ok(ToolOutput::err(format!("invalid glob pattern `{raw_pattern}`: {e}"))),
    };

    let include_hidden = pattern_wants_hidden(pattern);
    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(!include_hidden)
        .require_git(false)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .ignore(true)
        .parents(true)
        .filter_entry(move |entry| {
            if exclude.iter().any(|path| entry.path().starts_with(path)) {
                return false;
            }
            // Never descend into `.git` even when the pattern explicitly targets hidden files.
            !(entry.depth() > 0 && entry.file_name() == ".git" && entry.file_type().is_some_and(|ft| ft.is_dir()))
        });

    let mut matches: Vec<(String, SystemTime)> = Vec::new();
    for entry in builder.build() {
        if cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        let Ok(entry) = entry else { continue };
        if entry.depth() == 0 {
            continue;
        }
        let Some(ft) = entry.file_type() else { continue };
        if ft.is_dir() {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(root) else { continue };
        let rel_str = normalize_rel_path(rel);
        if matcher.is_match(Path::new(&rel_str)) {
            let mtime = entry.metadata().ok().and_then(|m| m.modified().ok()).unwrap_or(SystemTime::UNIX_EPOCH);
            matches.push((rel_str, mtime));
        }
    }

    if matches.is_empty() {
        return Ok(ToolOutput::ok("(no matches)"));
    }

    // Sort newest modified first; break ties deterministically by path ascending.
    matches.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let total = matches.len();
    let truncated = total > limit;
    let shown: Vec<String> = matches.into_iter().take(limit).map(|(p, _)| p).collect();
    let mut out = shown.join("\n");
    if truncated {
        out.push_str(&format!("\n... (showing {limit} of {total} matching files; narrow your pattern or path)"));
    }
    Ok(ToolOutput::ok(out))
}

fn normalize_rel_path(path: &Path) -> String {
    let buf: PathBuf = path.to_path_buf();
    buf.to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::ids::SessionId;
    use std::fs::{self, File};
    use std::time::Duration;

    fn ctx(dir: &Path) -> ToolContext {
        ToolContext::new(SessionId::new("s1"), dir.to_path_buf(), CancellationToken::new())
    }

    fn write_with_mtime(path: &Path, content: &str, secs_since_epoch: u64) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
        let file = File::options().write(true).open(path).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(secs_since_epoch)).unwrap();
    }

    #[tokio::test]
    async fn respects_gitignore_and_sorts_by_mtime_desc() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".gitignore"), "ignored/\n*.tmp\n").unwrap();
        write_with_mtime(&dir.path().join("src/old.rs"), "old", 1_700_000_010);
        write_with_mtime(&dir.path().join("src/nested/new.rs"), "new", 1_700_000_030);
        write_with_mtime(&dir.path().join("root.rs"), "mid", 1_700_000_020);
        write_with_mtime(&dir.path().join("ignored/skip.rs"), "skip", 1_700_000_040);
        write_with_mtime(&dir.path().join("note.tmp"), "tmp", 1_700_000_050);

        let out = GlobTool.call(json!({"pattern": "**/*.rs"}), &ctx(dir.path())).await.unwrap();
        assert!(!out.is_error, "{}", out.content);
        let lines: Vec<&str> = out.content.lines().collect();
        assert_eq!(lines, vec!["src/nested/new.rs", "root.rs", "src/old.rs"]);

        let sub = GlobTool.call(json!({"pattern": "*.rs", "path": "src"}), &ctx(dir.path())).await.unwrap();
        assert!(!sub.is_error);
        assert_eq!(sub.content, "old.rs");
    }

    #[tokio::test]
    async fn caps_output_and_reports_truncation() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..5 {
            write_with_mtime(&dir.path().join(format!("f{i}.txt")), "x", 1_700_000_000 + i);
        }

        let out = GlobTool.call(json!({"pattern": "*.txt", "limit": 2}), &ctx(dir.path())).await.unwrap();
        assert!(!out.is_error);
        let lines: Vec<&str> = out.content.lines().collect();
        assert_eq!(lines[0], "f4.txt");
        assert_eq!(lines[1], "f3.txt");
        assert!(lines[2].contains("showing 2 of 5"), "got: {}", out.content);
    }

    #[tokio::test]
    async fn reports_missing_root_and_invalid_pattern() {
        let dir = tempfile::tempdir().unwrap();
        let missing =
            GlobTool.call(json!({"pattern": "*.rs", "path": "does-not-exist"}), &ctx(dir.path())).await.unwrap();
        assert!(missing.is_error);

        let bad = GlobTool.call(json!({"pattern": "[unclosed"}), &ctx(dir.path())).await.unwrap();
        assert!(bad.is_error);
        assert!(bad.content.contains("invalid glob pattern"));
    }
}
