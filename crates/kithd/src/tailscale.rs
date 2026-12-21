use kith_protocol::remote::{TailscaleMode, TailscaleStatus};
use serde_json::Value;
use std::{io::ErrorKind, process::Stdio, time::Duration};
use tokio::process::Command;

const HTTPS_PORT: &str = "443";

fn executable() -> std::path::PathBuf {
    let name = if cfg!(windows) { "tailscale.exe" } else { "tailscale" };
    // /usr/local/bin/tailscale and similar PATH entries can be shell wrappers without exec;
    // killing the wrapper would leave the real CLI alive holding the output pipes, so prefer the app binary.
    #[cfg(target_os = "macos")]
    {
        let app = "/Applications/Tailscale.app/Contents/MacOS/Tailscale";
        if std::path::Path::new(app).is_file() {
            return app.into();
        }
    }
    if let Some(path) = std::env::var_os("PATH")
        && let Some(executable) = std::env::split_paths(&path).map(|dir| dir.join(name)).find(|path| path.is_file())
    {
        return executable;
    }
    #[cfg(target_os = "macos")]
    for path in ["/opt/homebrew/bin/tailscale", "/usr/local/bin/tailscale"] {
        if std::path::Path::new(path).is_file() {
            return path.into();
        }
    }
    #[cfg(target_os = "windows")]
    if let Some(program_files) = std::env::var_os("ProgramFiles") {
        let path = std::path::PathBuf::from(program_files).join("Tailscale").join(name);
        if path.is_file() {
            return path;
        }
    }
    name.into()
}

/// Link printed by `tailscale serve` / `tailscale funnel` when the tailnet still has to enable the feature.
const ENABLE_LINK: &str = "https://login.tailscale.com/f/";
const COMMAND_TIMEOUT: Duration = Duration::from_secs(12);
/// Grace period for the CLI to finish printing its enable prompt before it is stopped.
const PROMPT_GRACE: Duration = Duration::from_millis(200);
/// Upper bound for reading what a stopped CLI left in its pipes; a surviving grandchild may keep them open.
const DRAIN_TIMEOUT: Duration = Duration::from_millis(100);

async fn command(args: &[&str]) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new(executable());
    kith_paths::hide_console(cmd.as_std_mut());
    // The macOS app binary opens the GUI unless it is told to act as the CLI.
    cmd.env("TAILSCALE_BE_CLI", "1").args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.kill_on_drop(true).spawn().map_err(|err| {
        if err.kind() == ErrorKind::NotFound {
            "Tailscale CLI not found".to_owned()
        } else {
            format!("Tailscale CLI: {err}")
        }
    })?;
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let mut out = Vec::new();
    let mut err_out = Vec::new();
    let mut out_chunk = [0u8; 4096];
    let mut err_chunk = [0u8; 4096];
    let started = tokio::time::Instant::now();
    let mut prompt_deadline: Option<tokio::time::Instant> = None;
    let mut status = None;
    let interrupted = loop {
        if let Some(done) = status
            && stdout.is_none()
            && stderr.is_none()
        {
            break (false, done);
        }
        let deadline = prompt_deadline.unwrap_or(started + COMMAND_TIMEOUT);
        tokio::select! {
            read = read_chunk(stdout.as_mut(), &mut out_chunk), if stdout.is_some() => {
                if !append(&mut out, &out_chunk, read) {
                    stdout = None;
                }
            }
            read = read_chunk(stderr.as_mut(), &mut err_chunk), if stderr.is_some() => {
                if !append(&mut err_out, &err_chunk, read) {
                    stderr = None;
                }
            }
            exit = child.wait(), if status.is_none() => {
                status = Some(exit.map_err(|err| format!("Tailscale CLI: {err}"))?);
            }
            () = tokio::time::sleep_until(deadline) => {
                let _ = child.start_kill();
                break (true, child.wait().await.map_err(|err| format!("Tailscale CLI: {err}"))?);
            }
        }
        // Serve and Funnel print an enable link and then wait for the browser; stop early and report it.
        if prompt_deadline.is_none()
            && status.is_none()
            && [out.as_slice(), err_out.as_slice()].iter().any(|bytes| contains(bytes, ENABLE_LINK.as_bytes()))
        {
            prompt_deadline = Some(tokio::time::Instant::now() + PROMPT_GRACE);
        }
    };
    let (stopped, status) = interrupted;
    if stopped {
        // Collect whatever the CLI printed before it was stopped, without waiting on pipes a grandchild still holds.
        let drain = async {
            if let Some(reader) = stdout.as_mut() {
                let _ = tokio::io::AsyncReadExt::read_to_end(reader, &mut out).await;
            }
            if let Some(reader) = stderr.as_mut() {
                let _ = tokio::io::AsyncReadExt::read_to_end(reader, &mut err_out).await;
            }
        };
        let _ = tokio::time::timeout(DRAIN_TIMEOUT, drain).await;
    }
    if !stopped && status.success() {
        return Ok(out);
    }
    let mut message = String::from_utf8_lossy(&err_out).trim().to_owned();
    if message.is_empty() {
        message = String::from_utf8_lossy(&out).trim().to_owned();
    }
    if message.is_empty() {
        return Err(if stopped { "Tailscale command timed out".to_owned() } else { format!("Tailscale: {status}") });
    }
    Err(format!("Tailscale: {}", message.chars().take(1000).collect::<String>()))
}

async fn read_chunk<R: tokio::io::AsyncRead + Unpin>(reader: Option<&mut R>, buf: &mut [u8]) -> std::io::Result<usize> {
    match reader {
        Some(reader) => tokio::io::AsyncReadExt::read(reader, buf).await,
        None => std::future::pending().await,
    }
}

/// Appends a finished read; returns false once the stream is closed or failed.
fn append(target: &mut Vec<u8>, chunk: &[u8], read: std::io::Result<usize>) -> bool {
    match read {
        Ok(0) | Err(_) => false,
        Ok(n) => {
            target.extend_from_slice(&chunk[..n]);
            true
        }
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

async fn json(args: &[&str]) -> Result<Value, String> {
    let bytes = command(args).await?;
    serde_json::from_slice(&bytes).map_err(|err| format!("Invalid Tailscale status: {err}"))
}

fn host_name(status: &Value) -> Result<String, String> {
    if status["BackendState"].as_str() != Some("Running") {
        return Err("Tailscale is not connected; sign in and connect first".into());
    }
    let host = status["Self"]["DNSName"].as_str().unwrap_or_default().trim_end_matches('.').to_ascii_lowercase();
    if !host.ends_with(".ts.net") || !host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')) {
        return Err("Tailscale HTTPS hostname is unavailable".into());
    }
    Ok(host)
}

/// Only manage an otherwise unused HTTPS port or a single root proxy to this daemon.
fn inspect(config: &Value, host: &str, target: &str) -> Result<TailscaleMode, String> {
    if !config.is_null() && !config.is_object() {
        return Err("Invalid Tailscale Serve configuration".into());
    }
    let key = format!("{host}:{HTTPS_PORT}");
    let has_foreground = config["Foreground"]
        .as_object()
        .is_some_and(|fg| fg.values().any(|cfg| !cfg["TCP"][HTTPS_PORT].is_null() || !cfg["Web"][&key].is_null()));
    let web = &config["Web"][&key];
    let other_web =
        config["Web"].as_object().is_some_and(|web| web.keys().any(|name| name.ends_with(":443") && name != &key));
    if has_foreground || other_web {
        return Err("Tailscale HTTPS port 443 is already in use".into());
    }
    if web.is_null() && config["TCP"][HTTPS_PORT].is_null() && config["AllowFunnel"][&key].is_null() {
        return Ok(TailscaleMode::Off);
    }
    let handlers = web["Handlers"].as_object();
    let owns_root = handlers.is_some_and(|handlers| {
        handlers.len() == 1
            && handlers
                .get("/")
                .and_then(|handler| handler["Proxy"].as_str())
                .is_some_and(|proxy| proxy.trim_end_matches('/') == target.trim_end_matches('/'))
    });
    if !owns_root || config["TCP"][HTTPS_PORT]["HTTPS"].as_bool() != Some(true) {
        return Err("Tailscale HTTPS port 443 is already in use".into());
    }
    Ok(if config["AllowFunnel"][&key].as_bool() == Some(true) { TailscaleMode::Funnel } else { TailscaleMode::Serve })
}

pub(crate) async fn status(target: &str) -> TailscaleStatus {
    let result = async {
        let host = host_name(&json(&["status", "--json"]).await?)?;
        let config = json(&["serve", "status", "--json"]).await?;
        let mode = inspect(&config, &host, target)?;
        let url = (mode != TailscaleMode::Off).then(|| format!("https://{host}"));
        Ok::<_, String>(TailscaleStatus { available: true, mode, url, error: None })
    }
    .await;
    result.unwrap_or_else(|error| TailscaleStatus { error: Some(error), ..Default::default() })
}

pub(crate) async fn set_mode(target: &str, wanted: TailscaleMode) -> Result<TailscaleStatus, String> {
    let before = status(target).await;
    if !before.available {
        return Err(before.error.unwrap_or_else(|| "Tailscale is unavailable".into()));
    }
    if before.mode == wanted {
        return Ok(before);
    }
    match wanted {
        TailscaleMode::Off => {
            let subcommand = if before.mode == TailscaleMode::Funnel { "funnel" } else { "serve" };
            command(&[subcommand, "--https=443", "off"]).await?;
        }
        TailscaleMode::Serve => {
            command(&["serve", "--bg", "--https=443", target]).await?;
        }
        TailscaleMode::Funnel => {
            command(&["funnel", "--bg", "--https=443", target]).await?;
        }
    }
    let after = status(target).await;
    if after.available && after.mode == wanted {
        Ok(after)
    } else {
        Err(after.error.unwrap_or_else(|| "Tailscale did not apply the requested mode".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn recognizes_only_kith_root_proxy() {
        let host = "node.example.ts.net";
        let target = "http://127.0.0.1:9495";
        assert_eq!(inspect(&json!({}), host, target).unwrap(), TailscaleMode::Off);
        let mut config = json!({
            "TCP": {"443": {"HTTPS": true}},
            "Web": {"node.example.ts.net:443": {"Handlers": {"/": {"Proxy": target}}}}
        });
        assert_eq!(inspect(&config, host, target).unwrap(), TailscaleMode::Serve);
        config["AllowFunnel"] = json!({"node.example.ts.net:443": true});
        assert_eq!(inspect(&config, host, target).unwrap(), TailscaleMode::Funnel);
        config["Web"]["node.example.ts.net:443"]["Handlers"]["/other"] = json!({"Proxy": "http://127.0.0.1:4000"});
        assert!(inspect(&config, host, target).is_err());
        assert!(inspect(&json!({"TCP": {"443": {"TCPForward": "127.0.0.1:4000"}}}), host, target).is_err());
    }
}
