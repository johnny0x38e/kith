use crate::tool::*;
use async_trait::async_trait;
use globset::GlobBuilder;
use ignore::WalkBuilder;
use regex::RegexBuilder;
use serde_json::{Value, json};
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use tokio_util::sync::CancellationToken;

/// Default maximum number of matching lines returned by [`GrepTool`].
pub const MAX_GREP_MATCHES: usize = 200;
/// Maximum total output characters returned by [`GrepTool`].
pub const MAX_GREP_OUTPUT_CHARS: usize = 30_000;
/// Maximum characters kept per matched line to avoid minified-file blowups.
const MAX_LINE_CHARS: usize = 500;
/// Bytes inspected at the start of a file for NUL-byte binary detection.
const BINARY_SNIFF_LEN: usize = 8192;

/// In-process regex search across files, respecting `.gitignore` and skipping binary files.
pub struct GrepTool;

#[async_trait]
impl Tool for GrepTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "grep".into(),
            description: "Regex search file contents. Optional `path`, `glob` filter, `case_insensitive`, `limit`."
                .into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "pattern": {"type": "string"},
                    "path": {"type": "string"},
                    "glob": {"type": "string"},
                    "case_insensitive": {"type": "boolean"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": MAX_GREP_MATCHES}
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
            summary: format!("Grep {}", str_field(input, "pattern")?),
        })
    }

    async fn call(&self, input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let pattern = str_field(&input, "pattern")?.to_string();
        let root = input
            .get("path")
            .and_then(Value::as_str)
            .map(|p| resolve_canonical(ctx, p))
            .unwrap_or_else(|| ctx.cwd.clone());
        let glob = input.get("glob").and_then(Value::as_str).map(str::to_owned);
        let case_insensitive = input.get("case_insensitive").and_then(Value::as_bool).unwrap_or(false);
        let limit = input
            .get("limit")
            .and_then(Value::as_u64)
            .map(|n| (n as usize).clamp(1, MAX_GREP_MATCHES))
            .unwrap_or(MAX_GREP_MATCHES);
        let exclude = search_exclusions(ctx, &root);
        let cancel = ctx.cancel.clone();

        tokio::task::spawn_blocking(move || {
            run_grep(
                &root,
                &pattern,
                glob.as_deref(),
                case_insensitive,
                (limit, MAX_GREP_OUTPUT_CHARS),
                &cancel,
                exclude,
            )
        })
        .await
        .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?
    }
}

fn compile_glob(raw: &str) -> Result<(globset::GlobMatcher, bool), String> {
    let trimmed = raw.trim_start_matches("./");
    let has_slash = trimmed.contains('/');
    let glob = GlobBuilder::new(trimmed)
        .literal_separator(has_slash)
        .build()
        .map_err(|e| format!("invalid glob `{raw}`: {e}"))?;
    Ok((glob.compile_matcher(), has_slash))
}

fn run_grep(
    root: &Path,
    pattern: &str,
    glob: Option<&str>,
    case_insensitive: bool,
    (max_matches, max_chars): (usize, usize),
    cancel: &CancellationToken,
    exclude: Vec<std::path::PathBuf>,
) -> Result<ToolOutput, ToolError> {
    let regex = match RegexBuilder::new(pattern).case_insensitive(case_insensitive).build() {
        Ok(r) => r,
        Err(e) => return Ok(ToolOutput::err(format!("invalid regex `{pattern}`: {e}"))),
    };
    let glob_filter = match glob {
        Some(g) => match compile_glob(g) {
            Ok(compiled) => Some(compiled),
            Err(msg) => return Ok(ToolOutput::err(msg)),
        },
        None => None,
    };

    let meta = match std::fs::metadata(root) {
        Ok(m) => m,
        Err(e) => return Ok(ToolOutput::err(format!("cannot access {}: {e}", root.display()))),
    };

    let mut lines: Vec<String> = Vec::new();
    let mut total_chars = 0usize;
    let mut truncated = false;

    if meta.is_file() {
        let label =
            root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| root.display().to_string());
        search_file(
            root,
            &label,
            &regex,
            max_matches,
            max_chars,
            cancel,
            &mut lines,
            &mut total_chars,
            &mut truncated,
        )?;
    } else if meta.is_dir() {
        let mut builder = WalkBuilder::new(root);
        builder
            .hidden(true)
            .filter_entry(move |entry| !exclude.iter().any(|path| entry.path().starts_with(path)))
            .require_git(false)
            .git_ignore(true)
            .git_global(true)
            .git_exclude(true)
            .ignore(true)
            .parents(true)
            .sort_by_file_path(|a, b| a.cmp(b));

        for entry in builder.build() {
            if cancel.is_cancelled() {
                return Err(ToolError::Cancelled);
            }
            let Ok(entry) = entry else { continue };
            if entry.depth() == 0 {
                continue;
            }
            if entry.file_type().is_none_or(|ft| ft.is_dir()) {
                continue;
            }
            let Ok(rel) = entry.path().strip_prefix(root) else { continue };
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            if let Some((matcher, has_slash)) = &glob_filter {
                let matched = if *has_slash {
                    matcher.is_match(Path::new(&rel_str))
                } else {
                    entry.path().file_name().is_some_and(|n| matcher.is_match(Path::new(n)))
                        || matcher.is_match(Path::new(&rel_str))
                };
                if !matched {
                    continue;
                }
            }
            search_file(
                entry.path(),
                &rel_str,
                &regex,
                max_matches,
                max_chars,
                cancel,
                &mut lines,
                &mut total_chars,
                &mut truncated,
            )?;
            if truncated {
                break;
            }
        }
    } else {
        return Ok(ToolOutput::err(format!("unsupported path type: {}", root.display())));
    }

    if lines.is_empty() {
        return Ok(ToolOutput::ok("(no matches)"));
    }

    let shown = lines.len();
    let mut out = lines.join("\n");
    if truncated {
        out.push_str(&format!("\n... (truncated at {shown} matches; narrow pattern, path, or glob)"));
    }
    Ok(ToolOutput::ok(out))
}

#[expect(clippy::too_many_arguments)]
fn search_file(
    path: &Path,
    label: &str,
    regex: &regex::Regex,
    max_matches: usize,
    max_chars: usize,
    cancel: &CancellationToken,
    out: &mut Vec<String>,
    total_chars: &mut usize,
    truncated: &mut bool,
) -> Result<(), ToolError> {
    let Ok(mut file) = File::open(path) else { return Ok(()) };
    let mut sniff = [0u8; BINARY_SNIFF_LEN];
    let Ok(n) = file.read(&mut sniff) else { return Ok(()) };
    if sniff[..n].contains(&0) {
        return Ok(());
    }

    // Reopen from byte 0 for buffered line scanning.
    let Ok(file) = File::open(path) else { return Ok(()) };
    let mut reader = BufReader::new(file);
    let mut buf = Vec::new();
    let mut line_no = 0usize;
    loop {
        if cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        line_no += 1;
        while matches!(buf.last(), Some(b'\n' | b'\r')) {
            buf.pop();
        }
        let line = String::from_utf8_lossy(&buf);
        if !regex.is_match(&line) {
            continue;
        }
        if out.len() >= max_matches {
            *truncated = true;
            return Ok(());
        }
        let clipped = clip_line(&line, MAX_LINE_CHARS);
        let formatted = format!("{label}:{line_no}:{clipped}");
        let next_chars = *total_chars + formatted.len() + usize::from(!out.is_empty());
        if next_chars > max_chars && !out.is_empty() {
            *truncated = true;
            return Ok(());
        }
        *total_chars = next_chars;
        out.push(formatted);
    }
    Ok(())
}

fn clip_line(line: &str, max_chars: usize) -> String {
    if line.chars().count() <= max_chars {
        line.to_string()
    } else {
        let mut s: String = line.chars().take(max_chars).collect();
        s.push_str("...");
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::ids::SessionId;
    use std::fs;

    fn ctx(dir: &Path) -> ToolContext {
        ToolContext::new(SessionId::new("s1"), dir.to_path_buf(), CancellationToken::new())
    }

    #[tokio::test]
    async fn regex_search_respects_gitignore_glob_case_and_binary_skip() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".gitignore"), "ignored/\n").unwrap();
        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::create_dir_all(dir.path().join("ignored")).unwrap();

        fs::write(dir.path().join("src/a.rs"), "fn Alpha() {}\nlet beta = 1;\n").unwrap();
        fs::write(dir.path().join("src/b.txt"), "alpha in text\n").unwrap();
        fs::write(dir.path().join("ignored/c.rs"), "fn alpha() {}\n").unwrap();
        fs::write(dir.path().join("src/bin.dat"), b"alpha\0binary\n").unwrap();

        // Case-sensitive regex across repo (skips ignored and binary)
        let out = GrepTool.call(json!({"pattern": "alpha"}), &ctx(dir.path())).await.unwrap();
        assert!(!out.is_error, "{}", out.content);
        assert_eq!(out.content, "src/b.txt:1:alpha in text");

        // Case-insensitive + glob filter
        let out_ci = GrepTool
            .call(json!({"pattern": "alpha", "glob": "*.rs", "case_insensitive": true}), &ctx(dir.path()))
            .await
            .unwrap();
        assert!(!out_ci.is_error);
        assert_eq!(out_ci.content, "src/a.rs:1:fn Alpha() {}");

        // Single-file `path`
        let single = GrepTool.call(json!({"pattern": "beta", "path": "src/a.rs"}), &ctx(dir.path())).await.unwrap();
        assert!(!single.is_error);
        assert_eq!(single.content, "a.rs:2:let beta = 1;");
    }

    #[tokio::test]
    async fn parent_search_skips_credentials_but_direct_search_uses_the_normal_assessment() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let home = root.join("instance");
        let path = home.join("credentials/oauth/future.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "private-marker").unwrap();
        std::fs::write(root.join("public.txt"), "public-marker").unwrap();
        let mut context = ctx(&root);
        context.sandbox.kith_home = Some(home);
        let search = GrepTool.call(json!({"pattern":"marker"}), &context).await.unwrap();
        assert!(search.content.contains("public-marker"));
        assert!(!search.content.contains("private-marker"));
        let input = json!({"path":path,"pattern":"marker"});
        assert_eq!(GrepTool.assess(&input, &context).unwrap().risk, kith_protocol::permission::Risk::Exec);
    }

    #[tokio::test]
    async fn caps_matches_and_character_budget() {
        let dir = tempfile::tempdir().unwrap();
        let body: String = (1..=10).map(|i| format!("match line {i}\n")).collect();
        fs::write(dir.path().join("many.txt"), body).unwrap();

        let out = GrepTool.call(json!({"pattern": "match", "limit": 3}), &ctx(dir.path())).await.unwrap();
        assert!(!out.is_error);
        let lines: Vec<&str> = out.content.lines().collect();
        assert_eq!(lines.len(), 4);
        assert!(lines[3].contains("truncated at 3 matches"));

        // Character cap triggers truncation even below match limit
        let capped = run_grep(dir.path(), "match", None, false, (100, 40), &CancellationToken::new(), vec![]).unwrap();
        assert!(!capped.is_error);
        assert!(capped.content.contains("truncated at"), "got: {}", capped.content);
    }

    #[tokio::test]
    async fn invalid_regex_and_missing_path_return_recoverable_errors() {
        let dir = tempfile::tempdir().unwrap();
        let bad = GrepTool.call(json!({"pattern": "(unclosed"}), &ctx(dir.path())).await.unwrap();
        assert!(bad.is_error);
        assert!(bad.content.contains("invalid regex"));

        let missing = GrepTool.call(json!({"pattern": "x", "path": "nope"}), &ctx(dir.path())).await.unwrap();
        assert!(missing.is_error);
    }
}
