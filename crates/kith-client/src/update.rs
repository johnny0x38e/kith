//! Online update types and (behind the `updater` feature) Ed25519-verified checking, download,
//! and platform installation helpers.
//!
//! Types in this module compile on `wasm32-unknown-unknown` so UI preference structs can share
//! [`UpdateChannel`] without pulling `ring`, `semver`, or `reqwest`.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

#[cfg(feature = "updater")]
mod fetch;
#[cfg(feature = "updater")]
mod install;
#[cfg(feature = "updater")]
mod verify;

#[cfg(feature = "updater")]
pub use fetch::{
    CheckConfig, check_for_updates, current_platform, detect_linux_package_format, download_and_verify_asset,
    select_asset,
};
#[cfg(feature = "updater")]
pub use install::{ServerInstallLocation, detect_server_install_dir, install_desktop_update, install_server_update};
#[cfg(feature = "updater")]
pub use verify::{
    UpdateError, is_loopback_http, parse_public_key_text, resolve_public_key_bytes, sha256_hex, validate_asset_name,
    validate_download_url, verify_manifest_signature,
};

/// Default GitHub repository hosting Kith releases.
pub const DEFAULT_GITHUB_REPO: &str = "johnny0x38e/kith";

/// Supported `release-manifest.json` schema version.
pub const MANIFEST_SCHEMA_VERSION: u32 = 1;

/// Minimum interval between automatic startup update checks (24 hours).
pub const AUTO_CHECK_INTERVAL_SECS: i64 = 24 * 60 * 60;

/// Maximum downloadable asset size (512 MiB).
pub const MAX_ASSET_BYTES: u64 = 512 * 1024 * 1024;

/// Release channel followed by the updater.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    Stable,
    Prerelease,
}

impl UpdateChannel {
    /// Choose the default channel from a semantic version string.
    ///
    /// Pre-release builds (`alpha`/`beta`) track `Prerelease`; release builds track `Stable`.
    pub fn default_for_version(version: &str) -> Self {
        if version.contains('-') { Self::Prerelease } else { Self::Stable }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Prerelease => "prerelease",
        }
    }
}

impl fmt::Display for UpdateChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for UpdateChannel {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "stable" => Ok(Self::Stable),
            "prerelease" | "pre" => Ok(Self::Prerelease),
            other => Err(format!("invalid update channel `{other}` (expected `stable` or `prerelease`)")),
        }
    }
}

/// Distribution package kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Desktop,
    Server,
}

/// Distribution package file format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssetFormat {
    #[serde(rename = "dmg")]
    Dmg,
    #[serde(rename = "deb")]
    Deb,
    #[serde(rename = "rpm")]
    Rpm,
    #[serde(rename = "exe")]
    Exe,
    #[serde(rename = "zip")]
    Zip,
    #[serde(rename = "tar.gz")]
    TarGz,
}

/// One downloadable release package entry inside `release-manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseAsset {
    pub kind: AssetKind,
    pub platform: String,
    pub format: AssetFormat,
    pub name: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

/// Signed release manifest attached to each GitHub Release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseManifest {
    pub schema_version: u32,
    pub version: String,
    pub tag: String,
    pub channel: UpdateChannel,
    #[serde(default)]
    pub published_at: Option<String>,
    pub release_url: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub breaking_schema: bool,
    pub assets: Vec<ReleaseAsset>,
}

/// Information about a verified newer release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateInfo {
    pub current_version: String,
    pub version: String,
    pub tag: String,
    pub channel: UpdateChannel,
    pub published_at: Option<String>,
    pub release_url: String,
    pub notes: String,
    pub breaking_schema: bool,
    pub asset: Option<ReleaseAsset>,
    /// True only when the update check itself used a loopback HTTP `KITH_UPDATE_MANIFEST_URL`.
    #[serde(skip)]
    pub allow_loopback_http: bool,
}

/// Outcome of one update check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckOutcome {
    UpToDate { current_version: String, channel: UpdateChannel, etag: Option<String> },
    NotModified { etag: Option<String> },
    Available { info: Box<UpdateInfo>, etag: Option<String> },
}

/// Incremental download progress report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadProgress {
    pub downloaded: u64,
    pub total: Option<u64>,
}

/// Outcome of launching or completing an update installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallOutcome {
    /// Detached updater or installer was launched; the current process should exit cleanly.
    Relaunching,
    /// Package is verified on disk and requires user action (e.g. Linux `.deb`/`.rpm`).
    ManualInstall { downloaded_path: PathBuf, command: Option<String> },
    /// Server installation script finished synchronously.
    Completed,
    /// Windows Server detached PowerShell upgrade script was launched; the CLI should exit.
    HandedOff,
}

/// Format a byte count into a short human-readable string (`B`, `KiB`, `MiB`, `GiB`).
pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.1} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.0} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_channel_tracks_prerelease_for_hyphenated_versions() {
        assert_eq!(UpdateChannel::default_for_version("0.1.0-alpha.16"), UpdateChannel::Prerelease);
        assert_eq!(UpdateChannel::default_for_version("0.1.0-beta.1"), UpdateChannel::Prerelease);
        assert_eq!(UpdateChannel::default_for_version("0.1.0"), UpdateChannel::Stable);
    }

    #[test]
    fn channel_round_trips_strings() {
        assert_eq!("stable".parse::<UpdateChannel>().ok(), Some(UpdateChannel::Stable));
        assert_eq!("prerelease".parse::<UpdateChannel>().ok(), Some(UpdateChannel::Prerelease));
        assert_eq!(UpdateChannel::Stable.to_string(), "stable");
        assert_eq!(UpdateChannel::Prerelease.to_string(), "prerelease");
    }

    #[test]
    fn format_bytes_scales_units() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2 KiB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MiB");
    }
}
