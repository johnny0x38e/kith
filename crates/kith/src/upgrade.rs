//! `kith upgrade`: check for signed Kith Server releases and upgrade in place.

use kith_client::update::{
    AssetKind, CheckConfig, ServerInstallLocation, UpdateChannel, UpdateCheckOutcome, check_for_updates,
    detect_server_install_dir, download_and_verify_asset, format_bytes, install_server_update,
};
use kith_i18n::{FluentValue, I18n};
use serde::Serialize;
use std::io::{BufRead as _, IsTerminal as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Debug, Clone)]
pub struct UpgradeOptions {
    pub check: bool,
    pub channel: Option<UpdateChannel>,
    pub yes: bool,
    pub json: bool,
    pub dest: Option<PathBuf>,
}

#[derive(Serialize)]
struct UpgradeJson<'a> {
    status: &'static str,
    current_version: &'a str,
    channel: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    latest_version: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tag: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    breaking_schema: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    release_url: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    asset_name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    asset_size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

fn t(locale: &str, key: &str) -> String {
    I18n::global().t(locale, key)
}

fn t_args(locale: &str, key: &str, args: &[(&str, FluentValue<'_>)]) -> String {
    I18n::global().t_args(locale, key, args)
}

fn validate_dest(dest: Option<PathBuf>, locale: &str) -> Result<PathBuf, String> {
    if let Some(dir) = dest {
        if dir.is_file() {
            return Err(t_args(
                locale,
                "cli-upgrade-invalid-dest",
                &[("path", FluentValue::from(dir.display().to_string()))],
            ));
        }
        return Ok(dir);
    }
    match detect_server_install_dir(None) {
        ServerInstallLocation::ServerDir(dir) => Ok(dir),
        ServerInstallLocation::DesktopAppBundle(app) => {
            Err(t_args(locale, "cli-upgrade-desktop-bundle", &[("path", FluentValue::from(app.display().to_string()))]))
        }
        ServerInstallLocation::SystemPackage(dir) => {
            Err(t_args(locale, "cli-upgrade-system-package", &[("path", FluentValue::from(dir.display().to_string()))]))
        }
        ServerInstallLocation::NotPackaged(dir) => {
            Err(t_args(locale, "cli-upgrade-not-packaged", &[("path", FluentValue::from(dir.display().to_string()))]))
        }
    }
}

fn confirm_install(locale: &str) -> bool {
    let mut stdout = std::io::stdout();
    let _ = write!(stdout, "{} ", t(locale, "cli-upgrade-confirm"));
    let _ = stdout.flush();
    let mut line = String::new();
    let stdin = std::io::stdin();
    if stdin.lock().read_line(&mut line).is_err() {
        return false;
    }
    matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

pub async fn run_upgrade(home: &Path, opts: UpgradeOptions, locale: &str) -> ExitCode {
    let current = env!("CARGO_PKG_VERSION");
    let channel = opts.channel.unwrap_or_else(|| UpdateChannel::default_for_version(current));
    let cfg = CheckConfig::new(current, channel, AssetKind::Server);

    let outcome = match check_for_updates(&cfg).await {
        Ok(out) => out,
        Err(err) => {
            if opts.json {
                let payload = UpgradeJson {
                    status: "error",
                    current_version: current,
                    channel: channel.as_str(),
                    latest_version: None,
                    tag: None,
                    breaking_schema: None,
                    release_url: None,
                    asset_name: None,
                    asset_size: None,
                    message: Some(err.to_string()),
                };
                if let Ok(line) = serde_json::to_string_pretty(&payload) {
                    println!("{line}");
                }
            } else {
                eprintln!(
                    "{}",
                    t_args(locale, "cli-upgrade-failed", &[("message", FluentValue::from(err.to_string()))])
                );
            }
            return ExitCode::FAILURE;
        }
    };

    let info = match outcome {
        UpdateCheckOutcome::UpToDate { .. } | UpdateCheckOutcome::NotModified { .. } => {
            if opts.json {
                let payload = UpgradeJson {
                    status: "up_to_date",
                    current_version: current,
                    channel: channel.as_str(),
                    latest_version: Some(current),
                    tag: None,
                    breaking_schema: None,
                    release_url: None,
                    asset_name: None,
                    asset_size: None,
                    message: None,
                };
                if let Ok(line) = serde_json::to_string_pretty(&payload) {
                    println!("{line}");
                }
            } else {
                println!(
                    "{}",
                    t_args(
                        locale,
                        "cli-upgrade-up-to-date",
                        &[("version", FluentValue::from(current)), ("channel", FluentValue::from(channel.as_str())),],
                    )
                );
            }
            return ExitCode::SUCCESS;
        }
        UpdateCheckOutcome::Available { info, .. } => *info,
    };

    if opts.json {
        let payload = UpgradeJson {
            status: "available",
            current_version: current,
            channel: channel.as_str(),
            latest_version: Some(&info.version),
            tag: Some(&info.tag),
            breaking_schema: Some(info.breaking_schema),
            release_url: Some(&info.release_url),
            asset_name: info.asset.as_ref().map(|a| a.name.as_str()),
            asset_size: info.asset.as_ref().map(|a| a.size),
            message: None,
        };
        if let Ok(line) = serde_json::to_string_pretty(&payload) {
            println!("{line}");
        }
        return ExitCode::SUCCESS;
    }

    println!(
        "{}",
        t_args(
            locale,
            "cli-upgrade-available",
            &[
                ("current", FluentValue::from(current)),
                ("latest", FluentValue::from(info.version.as_str())),
                ("channel", FluentValue::from(info.channel.as_str())),
            ],
        )
    );
    if !info.notes.trim().is_empty() {
        println!();
        for line in info.notes.lines().take(20) {
            println!("  {line}");
        }
        println!();
    }
    if info.breaking_schema {
        println!("{}", t(locale, "cli-upgrade-breaking-warning"));
    }
    println!("{}", t_args(locale, "cli-upgrade-release-url", &[("url", FluentValue::from(info.release_url.as_str()))]));

    if opts.check {
        return ExitCode::SUCCESS;
    }

    let Some(asset) = info.asset else {
        eprintln!("{}", t(locale, "cli-upgrade-no-asset"));
        return ExitCode::FAILURE;
    };

    let dest_dir = match validate_dest(opts.dest, locale) {
        Ok(dir) => dir,
        Err(msg) => {
            eprintln!("{msg}");
            return ExitCode::FAILURE;
        }
    };

    if !opts.yes {
        if !std::io::stdin().is_terminal() {
            eprintln!("{}", t(locale, "cli-upgrade-non-interactive"));
            return ExitCode::FAILURE;
        }
        if !confirm_install(locale) {
            println!("{}", t(locale, "cli-upgrade-cancelled"));
            return ExitCode::SUCCESS;
        }
    }

    println!(
        "{}",
        t_args(
            locale,
            "cli-upgrade-downloading",
            &[("name", FluentValue::from(asset.name.as_str())), ("size", FluentValue::from(format_bytes(asset.size))),],
        )
    );

    let cache_dir = kith_paths::data(home).join(kith_paths::UPDATES_CACHE);
    let archive_path = match download_and_verify_asset(&asset, &cache_dir, info.allow_loopback_http, |progress| {
        if let Some(total) = progress.total
            && total > 0
        {
            let pct = (progress.downloaded.saturating_mul(100) / total).min(100);
            let mut stdout = std::io::stdout();
            let _ = write!(stdout, "\r  {pct}% ({} / {})   ", format_bytes(progress.downloaded), format_bytes(total));
            let _ = stdout.flush();
        } else {
            let mut stdout = std::io::stdout();
            let _ = write!(stdout, "\r  {}   ", format_bytes(progress.downloaded));
            let _ = stdout.flush();
        }
    })
    .await
    {
        Ok(path) => {
            println!();
            path
        }
        Err(err) => {
            println!();
            eprintln!("{}", t_args(locale, "cli-upgrade-failed", &[("message", FluentValue::from(err.to_string()))]));
            return ExitCode::FAILURE;
        }
    };

    println!(
        "{}",
        t_args(locale, "cli-upgrade-installing", &[("path", FluentValue::from(dest_dir.display().to_string()))])
    );

    match install_server_update(&archive_path, &asset, &dest_dir) {
        Ok(kith_client::update::InstallOutcome::Completed) => {
            println!(
                "{}",
                t_args(locale, "cli-upgrade-done", &[("version", FluentValue::from(info.version.as_str()))])
            );
            ExitCode::SUCCESS
        }
        Ok(kith_client::update::InstallOutcome::HandedOff) => {
            println!(
                "{}",
                t_args(locale, "cli-upgrade-handed-off", &[("version", FluentValue::from(info.version.as_str()))])
            );
            ExitCode::SUCCESS
        }
        Ok(_) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{}", t_args(locale, "cli-upgrade-failed", &[("message", FluentValue::from(err.to_string()))]));
            ExitCode::FAILURE
        }
    }
}
