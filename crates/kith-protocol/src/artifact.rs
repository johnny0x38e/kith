//! Artifact records produced by sessions (K-212): newly produced deliverables
//! (images, audio/video, PDF, Office documents, CSV/TSV, archives, Markdown, and
//! HTML) created by `write`, `shell`, or plugins. Project code, config/data
//! files (JSON, YAML, TOML), plain `.txt`, unknown/extensionless files, and
//! routine edits to pre-existing files stay in Changes and Files. The `Code`
//! and `Link` kinds and `Message` source remain decodable only so older stored
//! rows still load; new collection never produces them.

use crate::ids::{ArtifactId, EntryId, ProjectId, SessionId, ToolCallId};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactKind {
    Image,
    Document,
    Media,
    Code,
    Link,
    Other,
}

impl ArtifactKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Document => "document",
            Self::Media => "media",
            Self::Code => "code",
            Self::Link => "link",
            Self::Other => "other",
        }
    }

    /// Classify `path` when its extension is in the deliverable allowlist.
    ///
    /// Returns `None` for code, config/data (`json`, `yaml`, `toml`), plain
    /// `.txt`, unknown extensions, and extensionless files.
    pub fn deliverable_from_path(path: &Path) -> Option<Self> {
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
        match ext.as_str() {
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" | "avif" | "tif" | "tiff" | "heic"
            | "heif" => Some(Self::Image),
            "md" | "markdown" | "html" | "htm" | "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "csv"
            | "tsv" | "rtf" | "epub" | "odt" | "odp" | "ods" => Some(Self::Document),
            "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" | "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac"
            | "opus" => Some(Self::Media),
            "zip" | "tar" | "gz" | "tgz" | "bz2" | "tbz2" | "xz" | "txz" | "zst" | "7z" | "rar" => Some(Self::Other),
            _ => None,
        }
    }

    pub fn from_path(path: &Path) -> Self {
        if let Some(kind) = Self::deliverable_from_path(path) {
            return kind;
        }
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
        match ext.as_str() {
            "rs" | "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "py" | "go" | "java" | "c" | "cpp" | "cc" | "h"
            | "hpp" | "cs" | "rb" | "php" | "sh" | "bash" | "zsh" | "fish" | "ps1" | "sql" | "css" | "scss"
            | "sass" | "less" | "swift" | "kt" | "kts" | "lua" | "zig" | "vue" | "svelte" | "astro" => Self::Code,
            _ => Self::Other,
        }
    }

    pub fn is_text_previewable(self, path: &str) -> bool {
        if !matches!(self, Self::Document | Self::Code) {
            return false;
        }
        let ext = Path::new(path).extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
        !matches!(
            ext.as_str(),
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "epub" | "odt" | "odp" | "ods" | "rtf"
        )
    }
}

impl std::fmt::Display for ArtifactKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ArtifactKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "image" => Ok(Self::Image),
            "document" => Ok(Self::Document),
            "media" => Ok(Self::Media),
            "code" => Ok(Self::Code),
            "link" => Ok(Self::Link),
            "other" => Ok(Self::Other),
            other => Err(format!("unknown artifact kind: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactSource {
    Write,
    Shell,
    Plugin,
    Message,
}

impl ArtifactSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Write => "write",
            Self::Shell => "shell",
            Self::Plugin => "plugin",
            Self::Message => "message",
        }
    }
}

impl std::fmt::Display for ArtifactSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ArtifactSource {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "write" => Ok(Self::Write),
            "shell" => Ok(Self::Shell),
            "plugin" => Ok(Self::Plugin),
            "message" => Ok(Self::Message),
            other => Err(format!("unknown artifact source: {other}")),
        }
    }
}

/// A single generated artifact stored on `kithd` and surfaced in the sidebar, chat, and drawer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    pub id: ArtifactId,
    pub session_id: SessionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<ProjectId>,
    pub kind: ArtifactKind,
    pub source: ArtifactSource,
    /// Relative path under session cwd for file artifacts. Legacy `Link` rows
    /// keep their URL here.
    pub target: String,
    /// Display label (filename for files, link label or host/path for links).
    pub title: String,
    /// Absolute path on the `kithd` host for file artifacts (`None` only on
    /// legacy `Link` rows).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absolute_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<ToolCallId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_id: Option<EntryId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    /// Unix timestamp in milliseconds when first created.
    pub created_at: i64,
    /// Unix timestamp in milliseconds when last updated.
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactListResponse {
    pub artifacts: Vec<Artifact>,
}

/// Raw bytes of a file artifact fetched for preview or download over HTTP.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactContent {
    pub artifact_id: ArtifactId,
    pub media_type: String,
    pub file_name: String,
    pub bytes: Vec<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_deliverable_allowlist_and_excludes_non_deliverables() {
        assert_eq!(ArtifactKind::deliverable_from_path(Path::new("chart.PNG")), Some(ArtifactKind::Image));
        assert_eq!(ArtifactKind::deliverable_from_path(Path::new("report.md")), Some(ArtifactKind::Document));
        assert_eq!(ArtifactKind::deliverable_from_path(Path::new("index.html")), Some(ArtifactKind::Document));
        assert_eq!(ArtifactKind::deliverable_from_path(Path::new("data.xlsx")), Some(ArtifactKind::Document));
        assert_eq!(ArtifactKind::deliverable_from_path(Path::new("table.csv")), Some(ArtifactKind::Document));
        assert_eq!(ArtifactKind::deliverable_from_path(Path::new("table.tsv")), Some(ArtifactKind::Document));
        assert_eq!(ArtifactKind::deliverable_from_path(Path::new("manual.pdf")), Some(ArtifactKind::Document));
        assert_eq!(ArtifactKind::deliverable_from_path(Path::new("demo.mp4")), Some(ArtifactKind::Media));
        assert_eq!(ArtifactKind::deliverable_from_path(Path::new("voice.opus")), Some(ArtifactKind::Media));
        assert_eq!(ArtifactKind::deliverable_from_path(Path::new("bundle.tar.gz")), Some(ArtifactKind::Other));
        assert_eq!(ArtifactKind::deliverable_from_path(Path::new("release.zip")), Some(ArtifactKind::Other));
        assert_eq!(ArtifactKind::deliverable_from_path(Path::new("archive.7z")), Some(ArtifactKind::Other));

        assert_eq!(ArtifactKind::deliverable_from_path(Path::new("src/lib.rs")), None);
        assert_eq!(ArtifactKind::deliverable_from_path(Path::new("Cargo.toml")), None);
        assert_eq!(ArtifactKind::deliverable_from_path(Path::new("package.json")), None);
        assert_eq!(ArtifactKind::deliverable_from_path(Path::new("config.yaml")), None);
        assert_eq!(ArtifactKind::deliverable_from_path(Path::new("notes.txt")), None);
        assert_eq!(ArtifactKind::deliverable_from_path(Path::new("Makefile")), None);
        assert_eq!(ArtifactKind::deliverable_from_path(Path::new("Dockerfile")), None);
        assert_eq!(ArtifactKind::deliverable_from_path(Path::new("blob.unknown")), None);
    }

    #[test]
    fn classifies_artifact_kinds_from_extensions() {
        assert_eq!(ArtifactKind::from_path(Path::new("chart.PNG")), ArtifactKind::Image);
        assert_eq!(ArtifactKind::from_path(Path::new("report.md")), ArtifactKind::Document);
        assert_eq!(ArtifactKind::from_path(Path::new("data.xlsx")), ArtifactKind::Document);
        assert_eq!(ArtifactKind::from_path(Path::new("demo.mp4")), ArtifactKind::Media);
        assert_eq!(ArtifactKind::from_path(Path::new("src/lib.rs")), ArtifactKind::Code);
        assert_eq!(ArtifactKind::from_path(Path::new("bundle.tar.gz")), ArtifactKind::Other);
    }

    #[test]
    fn text_previewable_excludes_binary_documents() {
        assert!(ArtifactKind::Document.is_text_previewable("docs/guide.md"));
        assert!(ArtifactKind::Document.is_text_previewable("docs/page.html"));
        assert!(ArtifactKind::Document.is_text_previewable("data/export.csv"));
        assert!(ArtifactKind::Code.is_text_previewable("src/main.rs"));
        assert!(!ArtifactKind::Document.is_text_previewable("files/manual.pdf"));
        assert!(!ArtifactKind::Image.is_text_previewable("assets/logo.png"));
        assert!(!ArtifactKind::Other.is_text_previewable("bundle.zip"));
    }

    #[test]
    fn artifact_wire_json_roundtrip() {
        let item = Artifact {
            id: ArtifactId::new("art_1"),
            session_id: SessionId::new("ses_1"),
            project_id: Some(ProjectId::new("prj_1")),
            kind: ArtifactKind::Document,
            source: ArtifactSource::Write,
            target: "docs/report.md".into(),
            title: "report.md".into(),
            absolute_path: Some("/tmp/repo/docs/report.md".into()),
            tool_call_id: Some(ToolCallId::new("call_1")),
            entry_id: None,
            size_bytes: Some(128),
            created_at: 1000,
            updated_at: 2000,
        };
        let json = serde_json::to_string(&item).unwrap();
        assert!(json.contains(r#""kind":"document""#));
        assert!(json.contains(r#""source":"write""#));
        let back: Artifact = serde_json::from_str(&json).unwrap();
        assert_eq!(back, item);
        assert_eq!(ArtifactKind::from_str("document").unwrap(), ArtifactKind::Document);
        assert_eq!(ArtifactKind::from_str("code").unwrap(), ArtifactKind::Code);
        assert_eq!(ArtifactKind::from_str("link").unwrap(), ArtifactKind::Link);
        assert_eq!(ArtifactSource::from_str("shell").unwrap(), ArtifactSource::Shell);
        assert_eq!(ArtifactSource::from_str("message").unwrap(), ArtifactSource::Message);
    }
}
