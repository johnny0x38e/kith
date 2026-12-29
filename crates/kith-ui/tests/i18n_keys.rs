//! Every UI copy key used in `kith-ui` must have both an `en` and a `zh-CN` translation.
//!
//! Keys are collected from the source rather than a hand-written list:
//!
//! * every literal passed to `t("…")`;
//! * every other key-shaped string literal (`mode-manual`, `approval-risk-r3`, ...) whose first
//!   segment is a namespace used by the Fluent resources. This covers keys returned by helpers such
//!   as `mode_key` and then passed to `t(key)`.
//!
//! Test modules are skipped, so tests may use deliberately unknown keys. Keys must stay literal:
//! building one with `format!` would hide it from this check, so that is rejected too.
//!
//! The reverse also holds: every key in the desktop section of `en/main.ftl` must be used here.
//!
//! Runs without the `gpui` feature, so plain `cargo test --workspace` covers it.

use kith_i18n::I18n;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const LOCALES: [&str; 2] = ["en", "zh-CN"];

struct Literal {
    text: String,
    /// The literal is the direct argument of `t(…)`.
    in_t_call: bool,
    /// The literal is a GPUI element id: `Button::new("…")`, `.id("…")`, `.id(("…", i))`,
    /// the id of a resizable group, or the first argument of a helper such as `service_card`.
    element_id: bool,
}

impl Literal {
    fn new(text: String, before: &str) -> Self {
        Self { text, in_t_call: ends_with_t_call(before), element_id: ends_with_element_id(before) }
    }
}

fn ends_with_element_id(before: &str) -> bool {
    let is_id_call = |s: &str| {
        s.ends_with("::new(")
            || s.ends_with(".id(")
            || s.ends_with(".use_keyed_state(")
            || s.ends_with("h_resizable(")
            || s.ends_with("v_resizable(")
            || s.ends_with("segment_button(")
            || s.ends_with("diff_wrap_button(")
            || s.ends_with("diff_mode_button(")
            || s.ends_with("diff_button(")
            || s.ends_with("tool_shimmer(")
            || s.ends_with("service_card(")
            || s.ends_with("review_icon_button(")
            || s.ends_with("settings_icon_button(")
            || s.ends_with("dropdown_trigger(")
            || s.ends_with("drawer_footer(")
            || s.ends_with("mobile_icon_button(")
            || s.ends_with("mobile_settings_button(")
            || s.ends_with("render_inline_diff_box(")
            || s.ends_with("render_memory_change_row(")
            || s.ends_with("process_elapsed(")
            || s.ends_with("changes_empty(")
            || s.ends_with("error_card(")
            || s.ends_with("error_inline_note(")
            || s.ends_with("error_ui::field_message(")
            || s.ends_with("error_ui::selectable(")
            || s.ends_with("content_header(")
    };
    let mut s = before.trim_end();
    // Tuple id `("id", index)` (including `Some(("id", index))`): strip the tuple paren first
    // unless the `(` belongs to `Some(`.
    if !is_id_call(s)
        && !s.ends_with("Some(")
        && let Some(rest) = s.strip_suffix('(')
    {
        s = rest.trim_end();
    }
    if !is_id_call(s)
        && let Some(rest) = s.strip_suffix("Some(")
    {
        s = rest.trim_end();
    }
    is_id_call(s)
}

fn source_files() -> Vec<PathBuf> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut pending = vec![src];
    let mut files = Vec::new();
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).unwrap_or_else(|err| panic!("read {}: {err}", dir.display())) {
            let entry = entry.unwrap_or_else(|err| panic!("read {}: {err}", dir.display()));
            let path = entry.path();
            let kind = entry.file_type().unwrap_or_else(|err| panic!("stat {}: {err}", path.display()));
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "rs") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

/// Drops the trailing `#[cfg(...test...)] mod tests { ... }` block. The crate keeps test modules
/// at the end of each file.
fn strip_test_module(source: &str) -> &str {
    let lines: Vec<&str> = source.lines().collect();
    for (i, line) in lines.iter().enumerate().skip(1) {
        let prev = lines[i - 1].trim();
        if line.starts_with("mod tests") && prev.starts_with("#[cfg(") && prev.contains("test") {
            let cut: usize = lines[..i - 1].iter().map(|l| l.len() + 1).sum();
            return &source[..cut.min(source.len())];
        }
    }
    source
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `true` if `before` (source up to an opening quote) ends with a call to the free function `t(`
/// (`t(` or `i18n::t(`, but not a method `.t(` or another name ending in `t`).
fn ends_with_t_call(before: &str) -> bool {
    let trimmed = before.trim_end();
    let Some(rest) = trimmed.strip_suffix("t(") else { return false };
    !rest.chars().next_back().is_some_and(|c| is_ident_char(c) || c == '.')
}

/// Collects string literals, skipping comments and char literals. Handles `r"…"` / `r#"…"#`.
fn string_literals(source: &str) -> Vec<Literal> {
    let chars: Vec<(usize, char)> = source.char_indices().collect();
    let at = |i: usize| chars.get(i).map(|&(_, c)| c);
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(c) = at(i) {
        match c {
            '/' if at(i + 1) == Some('/') => {
                while at(i).is_some_and(|c| c != '\n') {
                    i += 1;
                }
            }
            '/' if at(i + 1) == Some('*') => {
                i += 2;
                while at(i).is_some() && !(at(i) == Some('*') && at(i + 1) == Some('/')) {
                    i += 1;
                }
                i += 2;
            }
            '\'' => {
                // Char literal ('x', '\n', '"') or a lifetime ('a). Skip char literals whole.
                if at(i + 1) == Some('\\') {
                    i += 2;
                    while at(i).is_some_and(|c| c != '\'') {
                        i += 1;
                    }
                    i += 1;
                } else if at(i + 2) == Some('\'') {
                    i += 3;
                } else {
                    i += 1;
                }
            }
            'r' if (at(i + 1) == Some('"') || at(i + 1) == Some('#'))
                && !i.checked_sub(1).and_then(at).is_some_and(is_ident_char) =>
            {
                let mut j = i + 1;
                let mut hashes = 0;
                while at(j) == Some('#') {
                    hashes += 1;
                    j += 1;
                }
                if at(j) != Some('"') {
                    i += 1;
                    continue;
                }
                let start = j + 1;
                let mut k = start;
                loop {
                    match at(k) {
                        None => break,
                        Some('"') if (1..=hashes).all(|h| at(k + h) == Some('#')) => break,
                        Some(_) => k += 1,
                    }
                }
                let text: String = chars[start..k.min(chars.len())].iter().map(|&(_, c)| c).collect();
                out.push(Literal::new(text, &source[..chars[i].0]));
                i = k + 1 + hashes;
            }
            '"' => {
                let before = &source[..chars[i].0];
                let mut text = String::new();
                i += 1;
                while let Some(c) = at(i) {
                    match c {
                        '\\' => {
                            if let Some(next) = at(i + 1) {
                                text.push('\\');
                                text.push(next);
                            }
                            i += 2;
                        }
                        '"' => break,
                        _ => {
                            text.push(c);
                            i += 1;
                        }
                    }
                }
                out.push(Literal::new(text, before));
                i += 1;
            }
            _ => i += 1,
        }
    }
    out
}

/// `namespace-segment(-segment)*`, lower-case ASCII: the shape of a Fluent message id here.
fn is_key_shaped(s: &str) -> bool {
    let mut parts = s.split('-');
    let first_ok = parts.next().is_some_and(|p| p.starts_with(|c: char| c.is_ascii_lowercase()) && valid_segment(p));
    let rest: Vec<&str> = parts.collect();
    first_ok && !rest.is_empty() && rest.iter().all(|p| valid_segment(p))
}

fn valid_segment(p: &str) -> bool {
    !p.is_empty() && p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

fn namespace(key: &str) -> &str {
    key.split('-').next().unwrap_or(key)
}

struct Scan {
    /// `(key, file)` pairs, deduplicated.
    keys: BTreeSet<(String, String)>,
    /// `t(...)` calls whose argument is built at runtime with `format!`.
    formatted_calls: Vec<String>,
    /// `t("…")` literals that are not key-shaped.
    malformed: Vec<String>,
}

fn scan(namespaces: &BTreeSet<String>) -> Scan {
    let mut keys = BTreeSet::new();
    let mut formatted_calls = Vec::new();
    let mut malformed = Vec::new();
    for path in source_files() {
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let source = std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
        let source = source.replace("\r\n", "\n").replace('\r', "\n");
        let source = strip_test_module(&source);
        for pattern in ["t(format!", "t(&format!"] {
            for (pos, _) in source.match_indices(pattern) {
                if !source[..pos].chars().next_back().is_some_and(|c| is_ident_char(c) || c == '.') {
                    let line = source[..pos].lines().count();
                    formatted_calls.push(format!("{file}:{line}"));
                }
            }
        }
        for lit in string_literals(source) {
            if lit.in_t_call {
                if is_key_shaped(&lit.text) {
                    keys.insert((lit.text, file.clone()));
                } else {
                    malformed.push(format!("{file}: t({:?})", lit.text));
                }
            } else if !lit.element_id && is_key_shaped(&lit.text) && namespaces.contains(namespace(&lit.text)) {
                keys.insert((lit.text, file.clone()));
            }
        }
    }
    Scan { keys, formatted_calls, malformed }
}

#[test]
fn every_ui_key_has_en_and_zh_cn_translations() {
    let i18n = I18n::global();
    let ids: Vec<BTreeSet<String>> = LOCALES.iter().map(|l| i18n.message_ids(l).into_iter().collect()).collect();
    let namespaces: BTreeSet<String> = ids.iter().flatten().map(|id| namespace(id).to_owned()).collect();

    let scan = scan(&namespaces);
    assert!(
        scan.formatted_calls.is_empty(),
        "keep UI keys literal, found t(format!(..)) at {:?}",
        scan.formatted_calls
    );
    assert!(scan.malformed.is_empty(), "t() arguments must be message ids: {:?}", scan.malformed);

    let mut missing = Vec::new();
    for (key, file) in &scan.keys {
        for (locale, have) in LOCALES.iter().zip(&ids) {
            if !have.contains(key) {
                missing.push(format!("{file}: {key} ({locale})"));
            }
        }
    }
    assert!(missing.is_empty(), "UI keys without a translation:\n  {}", missing.join("\n  "));
}

/// Message ids in the desktop section of `en/main.ftl` (from its `## Desktop ...` header to the
/// next `## ` header).
fn desktop_section_ids() -> Vec<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../kith-i18n/locales/en/main.ftl");
    let ftl = std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    let mut in_desktop = false;
    let mut ids = Vec::new();
    for line in ftl.lines() {
        if let Some(header) = line.strip_prefix("## ") {
            in_desktop = header.starts_with("Desktop");
        } else if in_desktop
            && let Some((id, _)) = line.split_once(" =")
            && is_key_shaped(id)
        {
            ids.push(id.to_owned());
        }
    }
    ids
}

#[test]
fn every_desktop_key_is_used() {
    let i18n = I18n::global();
    let namespaces: BTreeSet<String> = i18n.message_ids("en").iter().map(|id| namespace(id).to_owned()).collect();
    let used: BTreeSet<String> = scan(&namespaces).keys.into_iter().map(|(key, _)| key).collect();
    let defined = desktop_section_ids();
    assert!(defined.len() > 50, "desktop section not found in en/main.ftl ({} ids)", defined.len());
    let unused: Vec<&String> = defined.iter().filter(|id| !used.contains(*id)).collect();
    assert!(unused.is_empty(), "desktop keys no longer used by kith-ui: {unused:?}");
}

/// Guards the scanner itself: literal calls and keys from helper functions must both be found.
#[test]
fn scan_finds_literal_and_helper_keys() {
    let i18n = I18n::global();
    let namespaces: BTreeSet<String> = i18n.message_ids("en").iter().map(|id| namespace(id).to_owned()).collect();
    let found: BTreeSet<String> = scan(&namespaces).keys.into_iter().map(|(key, _)| key).collect();
    for key in [
        "chat-send",
        "mode-beast",
        "settings-rule-deny",
        "approval-risk-r3",
        "drawer-tab-changes",
        "drawer-tab-tasks",
        "drawer-tab-terminal",
        "drawer-tab-artifacts",
    ] {
        assert!(found.contains(key), "scanner missed {key}");
    }
    for id in [
        "composer-tray-tab-messages",
        "composer-tray-tab-todos",
        "composer-tray-tab-tasks",
        "artifacts-project-filter",
        "turn-diff-prev",
        "turn-diff-next",
        "tool-shimmer",
        "memory-change",
        "turn-inline-diff-view",
        "thinking-elapsed",
    ] {
        assert!(!found.contains(id), "element id was mistaken for a translation key: {id}");
    }
    assert!(found.len() > 50, "scanner found only {} keys", found.len());
}

#[test]
fn error_helpers_only_use_the_first_argument_as_an_element_id() {
    let lits = string_literals(
        r#"
        error_ui::field_message("question-answer", t("question-answer-required"), &theme);
        super::error_ui::selectable("tool-text", t("tool-raw"));
        "#,
    );
    assert_eq!(lits.len(), 4);
    for [id, message] in lits.as_chunks::<2>().0 {
        assert!(id.element_id);
        assert!(message.in_t_call && !message.element_id);
    }
}

#[test]
fn literal_scanner_handles_comments_chars_and_raw_strings() {
    let src = r##"
        // t("in-comment")
        /* "block-comment" */
        let q = '"'; let b = '\\'; fn f<'a>(x: &'a str) {}
        t("chat-send"); label(t(key)); s.t("not-a-call-key");
        let r = r#"raw-key "quoted""#;
        Button::new("chat-attach").id(("tool-row", i));
        let split = h_resizable("split-pane").child(panel());
        service_card("server-footer-card", row, theme, border);
        dropdown_trigger("artifacts-project-filter", label, kit);
        drawer_footer("drawer-changes-footer", trigger, theme);
        diff_button("turn-diff-prev", icon, "diff-prev-file", false, compact);
        tool_shimmer(("tool-shimmer", tool_ix), label, color, highlight);
        render_inline_diff_box(("turn-inline-diff-view", i), diff);
        render_memory_change_row(Some(("memory-change", i)), change);
        window.use_keyed_state(("markdown-block-scroll", offset), cx, state);
        process_elapsed(("thinking-elapsed", key), secs, &theme);
        Some("mode-ask");
    "##;
    let lits = string_literals(src);
    let texts: Vec<&str> = lits.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "chat-send",
            "not-a-call-key",
            "raw-key \"quoted\"",
            "chat-attach",
            "tool-row",
            "split-pane",
            "server-footer-card",
            "artifacts-project-filter",
            "drawer-changes-footer",
            "turn-diff-prev",
            "diff-prev-file",
            "tool-shimmer",
            "turn-inline-diff-view",
            "memory-change",
            "markdown-block-scroll",
            "thinking-elapsed",
            "mode-ask"
        ]
    );
    assert!(lits[0].in_t_call);
    assert!(!lits[1].in_t_call, "method `.t(` is not the UI lookup");
    assert!(
        !lits[0].element_id
            && lits[3].element_id
            && lits[4].element_id
            && lits[5].element_id
            && lits[6].element_id
            && lits[7].element_id
            && lits[8].element_id
            && lits[9].element_id
            && !lits[10].element_id
            && lits[11].element_id
            && lits[12].element_id
            && lits[13].element_id
            && lits[14].element_id
            && lits[15].element_id
            && !lits[16].element_id
    );
}
