use crate::status::{paint, row};
use clap::Subcommand;
use kith_client::HttpSseTransport;
use kith_protocol::auth::{DeviceTokenSummary, IssueDeviceTokenRequest};
use serde_json::json;
use std::process::ExitCode;
use time::OffsetDateTime;
use unicode_width::UnicodeWidthStr as _;

#[derive(Subcommand)]
pub(super) enum DeviceCmd {
    /// Issue a device token. Save it now, as it cannot be displayed again.
    Add {
        /// Device name, for example "Office laptop".
        name: String,
        /// Lifetime in hours, days or 365-day years (24h, 90d, 1y), or never.
        #[arg(long, default_value = "never", value_parser = lifetime)]
        expires_in: u64,
        /// Print only the new token.
        #[arg(short, long, conflicts_with = "json")]
        quiet: bool,
        /// Print metadata and the one-time token as JSON.
        #[arg(long)]
        json: bool,
    },
    /// List devices, including expired and revoked tokens.
    #[command(visible_alias = "ls")]
    List {
        /// Include only unexpired, unrevoked tokens.
        #[arg(long)]
        active: bool,
        /// Print JSON without token values.
        #[arg(long)]
        json: bool,
    },
    /// Revoke access by ID or unique device name.
    Revoke {
        /// Use the ID when two devices share a name.
        id_or_name: String,
    },
}

fn lifetime(raw: &str) -> Result<u64, String> {
    if raw == "never" {
        return Ok(0);
    }
    let invalid = || "expected a positive duration such as 24h, 90d, 1y, or never".to_string();
    let (digits, unit) = raw.split_at_checked(raw.len().saturating_sub(1)).ok_or_else(invalid)?;
    let scale = match unit {
        "h" => 1,
        "d" => 24,
        "y" => 365 * 24,
        _ => return Err(invalid()),
    };
    digits
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_mul(scale))
        .filter(|&n| n > 0 && n <= i64::MAX as u64 / 3_600_000)
        .ok_or_else(invalid)
}

fn timestamp(ms: i64) -> String {
    let Ok(date) = OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000) else {
        return ms.to_string();
    };
    let (year, month, day) = date.to_calendar_date();
    let (hour, minute, second) = date.to_hms();
    format!("{year:04}-{:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z", month as u8)
}

fn state(device: &DeviceTokenSummary, now: i64) -> &'static str {
    if device.revoked_at.is_some() {
        "revoked"
    } else if device.expires_at.is_some_and(|ms| ms <= now) {
        "expired"
    } else {
        "active"
    }
}

fn find_id<'a>(devices: &'a [DeviceTokenSummary], input: &str) -> Result<&'a str, &'static str> {
    if let Some(device) = devices.iter().find(|d| d.id == input) {
        return Ok(&device.id);
    }
    let mut named = devices.iter().filter(|d| d.label == input);
    let first = named.next().ok_or("device-missing")?;
    if named.next().is_some() {
        return Err("device-ambiguous");
    }
    Ok(&first.id)
}

fn metadata(device: &DeviceTokenSummary, now: i64) -> serde_json::Value {
    json!({
        "id": device.id, "name": device.label, "status": state(device, now),
        "created_at": timestamp(device.created_at), "last_used_at": device.last_used_at.map(timestamp),
        "expires_at": device.expires_at.map(timestamp), "revoked_at": device.revoked_at.map(timestamp)
    })
}

pub(super) async fn execute(action: DeviceCmd, client: &HttpSseTransport, locale: &str) -> ExitCode {
    match run(action, client, locale).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}", kith::localize_anyhow_error(locale, &error));
            ExitCode::FAILURE
        }
    }
}

async fn run(action: DeviceCmd, client: &HttpSseTransport, locale: &str) -> anyhow::Result<()> {
    let t = |key: &str| crate::status::text(locale, key);
    let now = || (OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64;
    match action {
        DeviceCmd::Add { name, expires_in, quiet, json } => {
            let whole_days = expires_in > 0 && expires_in.is_multiple_of(24);
            // An older daemon ignores unknown request fields and would issue a permanent token.
            if !expires_in.is_multiple_of(24) && !client.version().await?.device_expiry_hours {
                anyhow::bail!("{}", t("hours-unsupported"));
            }
            let issued = client
                .issue_device(IssueDeviceTokenRequest {
                    label: name,
                    expires_in_days: whole_days.then_some(expires_in / 24),
                    expires_in_hours: (!expires_in.is_multiple_of(24)).then_some(expires_in),
                })
                .await?;
            let d = &issued.device;
            if quiet {
                println!("{}", issued.token);
            } else if json {
                let mut result = metadata(d, now());
                result["token"] = issued.token.into();
                println!("{result}");
            } else {
                println!("{}  {}\n", paint(&t("device-added"), 32), d.label);
                row(locale, "id", &d.id);
                row(locale, "created", timestamp(d.created_at));
                row(locale, "expires", d.expires_at.map_or_else(|| t("never"), timestamp));
                println!("\n{}\n\n  {}\n\n{}", t("device-token"), issued.token, paint(&t("save-token"), 33));
            }
        }
        DeviceCmd::List { active, json } => {
            let now = now();
            let mut devices = client.list_devices().await?;
            devices.retain(|d| !active || state(d, now) == "active");
            if json {
                println!("{}", json!(devices.iter().map(|d| metadata(d, now)).collect::<Vec<_>>()));
            } else if devices.is_empty() {
                println!("{}", t("no-devices"));
            } else {
                let mut rows = vec![[t("id"), t("name"), t("status"), t("last-used"), t("expires")]];
                for d in &devices {
                    rows.push([
                        d.id.clone(),
                        d.label.replace(char::is_control, " "),
                        t(state(d, now)),
                        d.last_used_at.map_or_else(|| "—".into(), timestamp),
                        d.expires_at.map_or_else(|| t("never"), timestamp),
                    ]);
                }
                let widths: [usize; 5] = std::array::from_fn(|i| rows.iter().map(|r| r[i].width()).max().unwrap_or(0));
                for (index, columns) in rows.iter().enumerate() {
                    for (i, value) in columns.iter().enumerate() {
                        if index == 0 {
                            print!("{}", paint(value, 90));
                        } else if i == 2 {
                            let color = match state(&devices[index - 1], now) {
                                "active" => 32,
                                "expired" => 33,
                                _ => 90,
                            };
                            print!("{}", paint(value, color));
                        } else {
                            print!("{value}");
                        }
                        if i + 1 < columns.len() {
                            print!("{}", " ".repeat(widths[i] - value.width() + 2));
                        }
                    }
                    println!();
                }
                let total = devices.len();
                let active = devices.iter().filter(|d| state(d, now) == "active").count();
                println!("\n{} {active}/{total}", t("active"));
            }
        }
        DeviceCmd::Revoke { id_or_name } => {
            let devices = client.list_devices().await?;
            let id = find_id(&devices, &id_or_name).map_err(|key| anyhow::anyhow!("{}", t(key)))?;
            client.revoke_device(id).await?;
            println!("{}  {id}", t("revoked"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lifetimes_without_turning_invalid_input_into_never() {
        for (raw, hours) in [("never", 0), ("1h", 1), ("90d", 2160), ("1y", 8760)] {
            assert_eq!(lifetime(raw), Ok(hours));
        }
        for raw in ["", "0h", "1", "1m", "-1y", "天", "18446744073709551615d"] {
            assert!(lifetime(raw).is_err());
        }
        assert_eq!(timestamp(0), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn resolves_exact_ids_and_rejects_ambiguous_names() {
        let a = DeviceTokenSummary {
            id: "a".into(),
            label: "desk".into(),
            created_at: 0,
            last_used_at: None,
            expires_at: Some(10),
            revoked_at: None,
        };
        let b = DeviceTokenSummary { id: "b".into(), revoked_at: Some(2), ..a.clone() };
        assert_eq!(state(&a, 9), "active");
        assert_eq!(state(&a, 10), "expired");
        assert_eq!(state(&b, 10), "revoked");
        assert_eq!(find_id(std::slice::from_ref(&a), "desk"), Ok("a"));
        let devices = [a, b];
        assert_eq!(find_id(&devices, "b"), Ok("b"));
        assert_eq!(find_id(&devices, "desk"), Err("device-ambiguous"));
        assert!(find_id(&devices, "other").is_err());
    }
}
