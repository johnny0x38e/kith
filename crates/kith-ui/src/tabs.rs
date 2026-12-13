//! Main-area tabs per session (K-171): the conversation is pinned first; diffs and file previews open
//! to its right, deduplicated by what they show.
//!
//! Pure state so `just test` covers it without GPUI. The built-in terminal (K-061) becomes another
//! [`TabKind`] variant; nothing else here needs to change for it.
#![cfg_attr(not(any(feature = "gpui", feature = "web")), allow(dead_code))]

use kith_protocol::ids::ToolCallId;

/// What a closable tab shows. Equal kinds are the same tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TabKind {
    /// The diff of one `edit` / `write` tool call.
    Diff { tool: ToolCallId, path: String },
    /// Read-only preview of a file, by path relative to the session's working directory.
    File { rel_path: String },
}

impl TabKind {
    pub(super) fn title(&self) -> String {
        let path = match self {
            Self::Diff { path, .. } => path,
            Self::File { rel_path } => rel_path,
        };
        let name = path.rsplit(['/', '\\']).next().filter(|name| !name.is_empty()).unwrap_or(path);
        match self {
            Self::Diff { .. } => format!("Δ {name}"),
            Self::File { .. } => name.to_owned(),
        }
    }
}

/// One session's tabs. Index 0 of the bar is the conversation; `active` uses bar indices.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct SessionTabs {
    pub tabs: Vec<TabKind>,
    pub active: usize,
}

impl SessionTabs {
    /// Open `kind` or jump to the tab already showing it. Returns its bar index.
    pub(super) fn open(&mut self, kind: TabKind) -> usize {
        let ix = match self.tabs.iter().position(|tab| tab == &kind) {
            Some(ix) => ix,
            None => {
                self.tabs.push(kind);
                self.tabs.len() - 1
            }
        };
        self.active = ix + 1;
        self.active
    }

    /// Select a bar index; out-of-range indices fall back to the conversation.
    pub(super) fn select(&mut self, index: usize) {
        self.active = if index <= self.tabs.len() { index } else { 0 };
    }

    /// Close the tab at bar `index`. The conversation (index 0) cannot be closed.
    pub(super) fn close(&mut self, index: usize) {
        if index == 0 || index > self.tabs.len() {
            return;
        }
        self.tabs.remove(index - 1);
        if self.active == index {
            self.active = index - 1;
        } else if self.active > index {
            self.active -= 1;
        }
    }

    pub(super) fn active_tab(&self) -> Option<&TabKind> {
        self.active.checked_sub(1).and_then(|ix| self.tabs.get(ix))
    }
}

/// Editor language for a file preview, from its extension.
pub(super) fn preview_language(path: &str) -> &'static str {
    let ext = path.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "rs" => "rust",
        "md" | "markdown" => "markdown",
        "toml" => "toml",
        "json" => "json",
        "js" | "mjs" | "cjs" => "javascript",
        "ts" | "tsx" => "typescript",
        "py" => "python",
        "go" => "go",
        "sh" | "bash" | "zsh" => "bash",
        "yaml" | "yml" => "yaml",
        "html" | "htm" => "html",
        "css" => "css",
        "c" | "h" => "c",
        "cpp" | "cc" | "hpp" => "cpp",
        "sql" => "sql",
        _ => "text",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str) -> TabKind {
        TabKind::File { rel_path: path.into() }
    }

    #[test]
    fn opening_the_same_target_twice_jumps_to_the_existing_tab() {
        let mut tabs = SessionTabs::default();
        assert_eq!(tabs.open(file("src/a.rs")), 1);
        let diff = TabKind::Diff { tool: ToolCallId::new("t1"), path: "src/a.rs".into() };
        assert_eq!(tabs.open(diff.clone()), 2);
        tabs.select(0);
        assert_eq!(tabs.open(file("src/a.rs")), 1);
        assert_eq!(tabs.open(diff), 2);
        assert_eq!(tabs.tabs.len(), 2);
        assert_eq!(tabs.active_tab(), Some(&TabKind::Diff { tool: ToolCallId::new("t1"), path: "src/a.rs".into() }));
    }

    #[test]
    fn the_conversation_tab_cannot_close_and_closing_moves_the_selection_left() {
        let mut tabs = SessionTabs::default();
        tabs.open(file("a"));
        tabs.open(file("b"));
        tabs.open(file("c"));
        tabs.close(0);
        assert_eq!(tabs.tabs.len(), 3);
        tabs.select(2);
        tabs.close(2);
        assert_eq!(tabs.active, 1);
        assert_eq!(tabs.active_tab(), Some(&file("a")));
        tabs.select(2);
        tabs.close(1);
        assert_eq!(tabs.active_tab(), Some(&file("c")));
        tabs.close(1);
        assert_eq!(tabs.active, 0);
        assert!(tabs.active_tab().is_none());
        tabs.select(9);
        assert_eq!(tabs.active, 0);
    }

    #[test]
    fn titles_and_languages_come_from_the_file_name() {
        assert_eq!(file("crates/kith/src/main.rs").title(), "main.rs");
        assert_eq!(TabKind::Diff { tool: ToolCallId::new("t"), path: "lib.rs".into() }.title(), "Δ lib.rs");
        assert_eq!(preview_language("a/B.RS"), "rust");
        assert_eq!(preview_language("Makefile"), "text");
    }
}
