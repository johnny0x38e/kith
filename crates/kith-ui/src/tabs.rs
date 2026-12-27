//! Per-session content previews. The conversation stays outside the tab list.
#![cfg_attr(not(any(feature = "gpui", feature = "web")), allow(dead_code))]

use kith_protocol::config::PreviewLayout;
use kith_protocol::ids::{ArtifactId, SessionId, ToolCallId};

/// What a closable tab shows. Equal kinds are the same tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TabKind {
    /// The diff of one `edit` / `write` tool call.
    Diff {
        tool: ToolCallId,
        path: String,
    },
    /// The Git diff of one staged or unstaged file in the session's repository.
    GitDiff {
        rel_path: String,
        staged: bool,
    },
    TurnDiff {
        turn: u32,
        rel_path: String,
    },
    /// Read-only preview of a file, by path relative to the session's working directory.
    File {
        rel_path: String,
    },
    Artifact {
        artifact_id: Option<ArtifactId>,
        rel_path: String,
    },
    /// A background shell job of this session (K-179 / K-213).
    ShellJob(String),
    /// A subagent child session of this session (K-213).
    Subagent(SessionId),
    Todo(String),
    Terminal,
}

impl TabKind {
    pub(super) fn title(&self) -> String {
        let path = match self {
            Self::Diff { path, .. } => path,
            Self::GitDiff { rel_path, .. }
            | Self::TurnDiff { rel_path, .. }
            | Self::File { rel_path }
            | Self::Artifact { rel_path, .. } => rel_path,
            Self::ShellJob(id) => return id.clone(),
            Self::Subagent(id) => return id.as_str().to_owned(),
            Self::Todo(id) => return id.clone(),
            Self::Terminal => return String::new(),
        };
        path.rsplit(['/', '\\']).next().filter(|name| !name.is_empty()).unwrap_or(path).to_owned()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct SessionTabs {
    pub tabs: Vec<TabKind>,
    pub active: usize,
    pub visible: bool,
    pub layout: Option<PreviewLayout>,
}

impl SessionTabs {
    pub(super) fn open(&mut self, kind: TabKind) -> usize {
        let ix = self.tabs.iter().position(|tab| tab == &kind).unwrap_or_else(|| {
            self.tabs.push(kind);
            self.tabs.len() - 1
        });
        self.select(ix);
        ix
    }

    pub(super) fn select(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.active = index;
            self.visible = true;
        }
    }

    pub(super) fn close(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        self.tabs.remove(index);
        if self.active >= index {
            self.active = self.active.saturating_sub(1);
        }
        if self.tabs.is_empty() {
            self.visible = false;
            self.layout = None;
        }
    }

    pub(super) fn close_others(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        let keep = self.tabs[index].clone();
        self.tabs = vec![keep];
        self.active = 0;
        self.visible = true;
    }

    pub(super) fn close_left(&mut self, index: usize) {
        if index == 0 || index >= self.tabs.len() {
            return;
        }
        self.tabs.drain(..index);
        self.active = self.active.saturating_sub(index);
        self.visible = true;
    }

    pub(super) fn close_right(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        self.tabs.truncate(index + 1);
        if self.active > index {
            self.active = index;
        }
        self.visible = true;
    }

    pub(super) fn close_all(&mut self) {
        self.tabs.clear();
        self.active = 0;
        self.visible = false;
        self.layout = None;
    }

    pub(super) fn active_tab(&self) -> Option<&TabKind> {
        self.tabs.get(self.active).filter(|_| self.visible)
    }
}

/// Whether a preview renders as Markdown instead of editor source.
pub(super) fn is_markdown_path(path: &str) -> bool {
    let ext = path.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "md" | "markdown")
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
        assert_eq!(tabs.open(file("src/a.rs")), 0);
        let diff = TabKind::Diff { tool: ToolCallId::new("t1"), path: "src/a.rs".into() };
        assert_eq!(tabs.open(diff.clone()), 1);
        tabs.select(0);
        assert_eq!(tabs.open(file("src/a.rs")), 0);
        assert_eq!(tabs.open(diff), 1);
        assert_eq!(tabs.tabs.len(), 2);
        assert_eq!(tabs.active_tab(), Some(&TabKind::Diff { tool: ToolCallId::new("t1"), path: "src/a.rs".into() }));
    }

    #[test]
    fn hiding_preserves_previews_and_the_last_close_returns_to_chat() {
        let mut tabs = SessionTabs::default();
        tabs.open(file("a"));
        tabs.open(file("b"));
        tabs.open(file("c"));
        tabs.visible = false;
        assert!(tabs.active_tab().is_none());
        tabs.select(1);
        tabs.close(1);
        assert_eq!(tabs.active_tab(), Some(&file("a")));
        tabs.select(1);
        tabs.close(0);
        assert_eq!(tabs.active_tab(), Some(&file("c")));
        tabs.layout = Some(PreviewLayout::Split);
        tabs.close(0);
        assert!(tabs.active_tab().is_none());
        assert_eq!(tabs.layout, None);
    }

    #[test]
    fn close_others_left_right_and_all_keep_the_chosen_tab() {
        let mut tabs = SessionTabs::default();
        tabs.open(file("a"));
        tabs.open(file("b"));
        tabs.open(file("c"));
        tabs.open(file("d"));
        tabs.select(2);
        tabs.close_left(2);
        assert_eq!(tabs.tabs, vec![file("c"), file("d")]);
        assert_eq!(tabs.active_tab(), Some(&file("c")));

        tabs.open(file("e"));
        tabs.open(file("f"));
        tabs.select(1);
        tabs.close_right(1);
        assert_eq!(tabs.tabs, vec![file("c"), file("d")]);
        assert_eq!(tabs.active_tab(), Some(&file("d")));

        tabs.open(file("g"));
        tabs.select(0);
        tabs.close_others(1);
        assert_eq!(tabs.tabs, vec![file("d")]);
        assert_eq!(tabs.active_tab(), Some(&file("d")));

        tabs.layout = Some(PreviewLayout::Split);
        tabs.close_all();
        assert!(tabs.active_tab().is_none());
        assert_eq!(tabs.layout, None);
    }

    #[test]
    fn titles_and_languages_come_from_the_file_name() {
        assert_eq!(file("crates/kith/src/main.rs").title(), "main.rs");
        assert_eq!(TabKind::Diff { tool: ToolCallId::new("t"), path: "lib.rs".into() }.title(), "lib.rs");
        assert_eq!(TabKind::GitDiff { rel_path: "theme/kith.json".into(), staged: false }.title(), "kith.json");
        assert_eq!(preview_language("a/B.RS"), "rust");
        assert_eq!(preview_language("Makefile"), "text");
        assert!(is_markdown_path("docs/README.md"));
        assert!(is_markdown_path("notes.MARKDOWN"));
        assert!(!is_markdown_path("src/main.rs"));
    }
}
