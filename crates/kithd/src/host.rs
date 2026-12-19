//! Host OS name reported by `GET /v1/version`.

/// `(id, pretty name)` for the machine running `kithd`.
pub fn host_os() -> (String, String) {
    #[cfg(target_os = "linux")]
    {
        linux_os()
    }
    #[cfg(target_os = "macos")]
    {
        macos_os()
    }
    #[cfg(windows)]
    {
        ("windows".into(), "Windows".into())
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let id = std::env::consts::OS.to_owned();
        (id.clone(), id)
    }
}

#[cfg(target_os = "linux")]
fn linux_os() -> (String, String) {
    let text = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let mut id = String::new();
    let mut pretty = String::new();
    for line in text.lines() {
        if let Some(value) = line.strip_prefix("ID=") {
            id = unquote(value);
        } else if let Some(value) = line.strip_prefix("PRETTY_NAME=") {
            pretty = unquote(value);
        }
    }
    if id.is_empty() {
        id = "linux".into();
    }
    if pretty.is_empty() {
        pretty = "Linux".into();
    }
    (id, pretty)
}

#[cfg(target_os = "macos")]
fn macos_os() -> (String, String) {
    let text = std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist").unwrap_or_default();
    let name = plist_string(&text, "ProductName").unwrap_or_else(|| "macOS".into());
    let version = plist_string(&text, "ProductVersion");
    let pretty = match version {
        Some(version) => format!("{name} {version}"),
        None => name,
    };
    ("macos".into(), pretty)
}

#[cfg(target_os = "linux")]
fn unquote(value: &str) -> String {
    value.trim().trim_matches('"').to_owned()
}

#[cfg(target_os = "macos")]
fn plist_string(text: &str, key: &str) -> Option<String> {
    let marker = format!("<key>{key}</key>");
    let rest = text.split_once(&marker)?.1;
    let start = rest.find("<string>")? + "<string>".len();
    let end = rest[start..].find("</string>")?;
    Some(rest[start..start + end].trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::host_os;

    #[test]
    fn host_os_reports_an_id_and_name() {
        let (id, name) = host_os();
        assert!(!id.is_empty());
        assert!(!name.is_empty());
    }
}
