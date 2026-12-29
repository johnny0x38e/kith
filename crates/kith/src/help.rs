//! Render help locally so it also works before kithd is running.
use super::Cli;
use clap::{Command, CommandFactory as _, FromArgMatches as _};

pub(super) fn parse() -> Cli {
    let args: Vec<_> = std::env::args_os().collect();
    let explicit = args.iter().enumerate().skip(1).take_while(|(_, arg)| *arg != "--").find_map(|(index, arg)| {
        if arg == "--locale" { args.get(index + 1)?.to_str() } else { arg.to_str()?.strip_prefix("--locale=") }
    });
    let locale = kith::resolve_cli_locale(explicit);
    let mut matches = command(Cli::command(), "", locale).get_matches_from(args);
    Cli::from_arg_matches_mut(&mut matches).unwrap_or_else(|err| err.exit())
}

fn command(mut cmd: Command, path: &str, locale: &str) -> Command {
    let t = |key: &str| kith_i18n::I18n::global().t(locale, key);
    {
        let id = if path.is_empty() { "root" } else { path };
        let key = format!("cli-help-{id}");
        let description = t(&key);
        if description != key {
            cmd = cmd.about(description);
        }
    }
    if locale == "zh-CN" {
        cmd = cmd
            .subcommand_help_heading("命令")
            .help_template("{about-with-newline}\n用法  {usage}\n\n{all-args}{after-help}")
            .mut_args(|arg| {
                let id = arg.get_id().as_str();
                let key = if path.starts_with("memory-") && id == "project" {
                    "cli-opt-current-project".to_owned()
                } else {
                    format!("cli-opt-{}", id.replace('_', "-"))
                };
                let label = t(&key);
                let arg = if arg.is_positional() { arg.help_heading("参数") } else { arg.help_heading("选项") };
                if label == key { arg } else { arg.help(label) }
            });
    }
    let examples = match path {
        "" => &[
            "kith status",
            "kith chat",
            "kith run \"Explain this project\"",
            "kith service --help",
            "kith device add --help",
        ][..],
        "service" => &[
            "kith service install --enable --now",
            "kith service status",
            "kith service logs -f",
            "kith service install --help",
        ],
        "service-install" => &[
            "kith service install",
            "kith service install --enable --now",
            "kith service install --listen 127.0.0.1:9495 --now",
        ],
        "service-run" => &["kith service run --listen 127.0.0.1:9495"],
        "service-status" => &["kith service status", "kith service status --json"],
        "service-logs" => &["kith service logs -n 100", "kith service logs --follow"],
        "device" => {
            &["kith device add MacBook --expires-in 90d", "kith device list --active", "kith device revoke MacBook"]
        }
        "device-add" => {
            &["kith device add \"Office laptop\" --expires-in 90d", "kith device add test --expires-in 24h --quiet"]
        }
        "device-list" => &["kith device ls --active", "kith device list --json"],
        "device-revoke" => &["kith device list", "kith device revoke \"Office laptop\""],
        "status" => &["kith status --json", "kith --url https://kith.example.com status"],
        "auth" => &["kith auth login", "kith auth login --no-browser", "kith auth status"],
        "password" => &["kith password set", "kith password clear"],
        "plugin" => &["kith plugin list", "kith plugin enable example --project PROJECT_ID"],
        "session" => &[
            "kith session list --archived",
            "kith session pin SESSION_ID",
            "kith session rename SESSION_ID \"Review\"",
        ],
        "project" => &["kith project list", "kith project pin PROJECT_ID", "kith project sandbox PROJECT_ID on"],
        "memory" => &["kith memory on", "kith memory off --project"],
        "sandbox" => &["kith sandbox", "kith sandbox set on", "kith sandbox network restricted"],
        "paths" => &["kith paths", "kith --home ./kith-dev paths --json"],
        "doctor" => &["kith doctor", "kith doctor --json"],
        "upgrade" => &["kith upgrade --check", "kith upgrade --yes", "kith upgrade --channel stable --json"],
        "chat" => &["kith chat", "kith chat --session SESSION_ID"],
        "run" => &["kith run \"Explain this project\"", "kith run --mode ask \"Review the changes\""],
        "usage" => &["kith usage", "kith usage --project PROJECT_ID"],
        _ => &[],
    };
    let mut footer = String::new();
    if !examples.is_empty() {
        footer = format!("{}\n  {}", t("cli-info-examples"), examples.join("\n  "));
    }
    let hint = match path {
        "" => Some("cli-info-more-help"),
        "service" | "service-install" => Some("cli-info-service-hint"),
        "service-status" if cfg!(target_os = "linux") => Some("cli-info-systemd-hint"),
        "device-add" => Some("cli-info-save-token"),
        _ => None,
    };
    if let Some(hint) = hint {
        footer.push_str("\n\n");
        footer.push_str(&t(hint));
    }
    if !footer.is_empty() {
        cmd = cmd.after_help(footer);
    }
    cmd.mut_subcommands(|sub| {
        let name = if path.is_empty() { sub.get_name().to_owned() } else { format!("{path}-{}", sub.get_name()) };
        command(sub, &name, locale)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::error::ErrorKind;

    #[test]
    fn help_works_at_each_level_in_both_languages() {
        for locale in ["en", "zh-CN"] {
            let root = command(Cli::command(), "", locale);
            root.clone().debug_assert();
            for (args, expected) in [
                ("kith --help", "kith service --help"),
                ("kith service --help", "kith service install --enable --now"),
                ("kith service install --help", "--allow-remote"),
                ("kith help service logs", "--follow"),
                ("kith device add -h", "--expires-in"),
            ] {
                let result = root.clone().try_get_matches_from(args.split_whitespace()).unwrap_err();
                assert_eq!(result.kind(), ErrorKind::DisplayHelp);
                assert!(result.to_string().contains(expected));
            }
        }
    }
}
