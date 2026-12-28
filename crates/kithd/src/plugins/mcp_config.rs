//! Translate the global `<KITH_HOME>/mcp.json` server map into the plugin runtime and manage
//! secret-backed env vars and HTTP headers stored in `credentials/api-keys.toml`.
use super::*;
use kith_plugin_api::manifest::{Capability, McpHttpTransport, McpValue, PLUGIN_API_VERSION, PluginLoad};
use kith_protocol::mcp::{McpConfig, McpEntryInput, McpEntryView, McpServerView, McpTransportKind, SaveMcpConfig};
use reqwest_mcp::header::HeaderValue;
use std::collections::BTreeSet;

const MCP_SECRET_PREFIX: &str = "mcp.";

#[derive(Debug)]
pub enum SaveMcpError {
    Conflict,
    Plugin(PluginError),
}

impl From<PluginError> for SaveMcpError {
    fn from(err: PluginError) -> Self {
        Self::Plugin(err)
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    #[serde(rename = "mcpServers", deserialize_with = "server_map")]
    servers: BTreeMap<String, Server>,
}

fn server_map<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<BTreeMap<String, Server>, D::Error> {
    struct Servers;
    impl<'de> serde::de::Visitor<'de> for Servers {
        type Value = BTreeMap<String, Server>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an object with distinct MCP server names")
        }

        fn visit_map<M: serde::de::MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
            let mut servers = BTreeMap::new();
            while let Some((id, server)) = map.next_entry::<String, Server>()? {
                if servers.insert(id, server).is_some() {
                    return Err(serde::de::Error::custom("duplicate MCP server name"));
                }
            }
            Ok(servers)
        }
    }
    deserializer.deserialize_map(Servers)
}

fn default_mcp_load() -> PluginLoad {
    // Standard `mcp.json` entries do not carry a description field; default to `eager` so MCP
    // tools are exposed directly unless `"load": "on_demand"` is explicitly set.
    PluginLoad::Eager
}

fn is_default_mcp_load(load: &PluginLoad) -> bool {
    *load == PluginLoad::Eager
}

fn validate_server_name(name: &str) -> Result<(), PluginError> {
    if name.is_empty()
        || name.starts_with("project_mcp.")
        || name == kith_protocol::plugins::MEMORY
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(PluginError::Manifest(format!("invalid or reserved MCP server name `{name}`")));
    }
    Ok(())
}

fn validate_env_name(server: &str, key: &str) -> Result<(), PluginError> {
    let valid = !key.is_empty()
        && !key.as_bytes()[0].is_ascii_digit()
        && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if !valid {
        return Err(PluginError::Manifest(format!(
            "MCP server `{server}` env variable name `{key}` must match [A-Za-z_][A-Za-z0-9_]*"
        )));
    }
    Ok(())
}

fn validate_secret_ref(server: &str, field: &str, key: &str, secret: &str) -> Result<(), PluginError> {
    let valid =
        !secret.is_empty() && secret.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'));
    if !valid {
        return Err(PluginError::Manifest(format!(
            "MCP server `{server}` {field}.`{key}` secret reference must use [A-Za-z0-9_.-]"
        )));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Server {
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    command: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    args: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    env: BTreeMap<String, McpValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    headers: BTreeMap<String, McpValue>,
    #[serde(default = "default_mcp_load", skip_serializing_if = "is_default_mcp_load")]
    load: PluginLoad,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    prompt: String,
}

impl Server {
    fn transport_kind(&self) -> Result<McpTransportKind, PluginError> {
        match (self.kind.as_deref(), self.command.as_deref(), self.url.as_deref()) {
            (None | Some("stdio"), Some(command), None) if !command.trim().is_empty() && self.headers.is_empty() => {
                Ok(McpTransportKind::Stdio)
            }
            (None | Some("http"), None, Some(url))
                if !url.trim().is_empty() && self.args.is_empty() && self.env.is_empty() =>
            {
                Ok(McpTransportKind::Http)
            }
            (Some("sse"), None, Some(url)) if !url.trim().is_empty() && self.args.is_empty() && self.env.is_empty() => {
                Ok(McpTransportKind::Sse)
            }
            _ => Err(PluginError::Manifest("invalid MCP transport configuration".into())),
        }
    }

    fn collect_secret_refs(&self, out: &mut BTreeSet<String>) {
        for value in self.env.values().chain(self.headers.values()) {
            if let McpValue::Secret { secret } = value {
                out.insert(secret.clone());
            }
        }
    }
}

fn validate_config(config: &Config) -> Result<BTreeMap<PluginId, PluginManifest>, PluginError> {
    let mut entries = BTreeMap::new();
    for (name, server) in &config.servers {
        validate_server_name(name)?;
        for (key, value) in &server.env {
            validate_env_name(name, key)?;
            if let McpValue::Secret { secret } = value {
                validate_secret_ref(name, "env", key, secret)?;
            }
        }
        let mut seen_headers = BTreeSet::new();
        for (key, value) in &server.headers {
            let header = super::mcp_http::validate_header_name(key)?;
            if !seen_headers.insert(header.as_str().to_owned()) {
                return Err(PluginError::Manifest(format!("MCP server `{name}` header `{key}` is duplicated")));
            }
            match value {
                McpValue::Plain(v) => {
                    HeaderValue::from_str(v).map_err(|_| {
                        PluginError::Manifest(format!("MCP server `{name}` header `{key}` has an invalid value"))
                    })?;
                }
                McpValue::Secret { secret } => validate_secret_ref(name, "headers", key, secret)?,
            }
        }
        let transport = server
            .transport_kind()
            .map_err(|_| PluginError::Manifest(format!("invalid MCP transport for `{name}`")))?;
        let runtime = match transport {
            McpTransportKind::Stdio => PluginRuntime::McpStdio {
                command: server.command.clone().unwrap_or_default(),
                args: server.args.clone(),
                env: server.env.clone(),
            },
            McpTransportKind::Http => PluginRuntime::McpHttp {
                url: server.url.clone().unwrap_or_default(),
                transport: McpHttpTransport::Streamable,
                headers: server.headers.clone(),
            },
            McpTransportKind::Sse => PluginRuntime::McpHttp {
                url: server.url.clone().unwrap_or_default(),
                transport: McpHttpTransport::Sse,
                headers: server.headers.clone(),
            },
        };
        let id = PluginId::new(name.clone());
        let manifest = PluginManifest {
            id: id.clone(),
            name: name.clone(),
            version: "1".into(),
            api_version: PLUGIN_API_VERSION,
            runtime,
            capabilities: vec![Capability::ProvideTools],
            description: server.description.clone(),
            load: server.load,
            prompt: server.prompt.clone(),
        };
        manifest.validate()?;
        entries.insert(id, manifest);
    }
    Ok(entries)
}

fn parse_config(bytes: &[u8]) -> Result<Config, PluginError> {
    let config: Config = serde_json::from_slice(bytes)
        .map_err(|e| PluginError::Manifest(format!("invalid mcp.json at line {}, column {}", e.line(), e.column())))?;
    validate_config(&config)?;
    Ok(config)
}

fn parse(bytes: &[u8]) -> Result<BTreeMap<PluginId, PluginManifest>, PluginError> {
    let config: Config = serde_json::from_slice(bytes)
        .map_err(|e| PluginError::Manifest(format!("invalid mcp.json at line {}, column {}", e.line(), e.column())))?;
    validate_config(&config)
}

fn revision_for(bytes: Option<&[u8]>) -> String {
    let Some(bytes) = bytes else {
        return "empty".into();
    };
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

fn format_config_json(config: &Config) -> Result<Vec<u8>, PluginError> {
    let mut buf = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut serializer = serde_json::Serializer::with_formatter(&mut buf, formatter);
    config.serialize(&mut serializer).map_err(|e| PluginError::Manifest(format!("cannot serialize mcp.json: {e}")))?;
    buf.push(b'\n');
    Ok(buf)
}

fn config_to_view(config: &Config, revision: String, keys: &BTreeMap<String, String>) -> McpConfig {
    let entry_view = |value: &McpValue| match value {
        McpValue::Plain(v) => McpEntryView::Plain { value: v.clone() },
        McpValue::Secret { secret } => {
            let configured = keys.contains_key(secret) || std::env::var(secret).is_ok();
            McpEntryView::Secret { configured }
        }
    };
    let mut servers = BTreeMap::new();
    for (name, server) in &config.servers {
        let transport = server.transport_kind().unwrap_or(McpTransportKind::Stdio);
        let load = match server.load {
            PluginLoad::Eager => None,
            PluginLoad::OnDemand => Some("on_demand".into()),
        };
        servers.insert(
            name.clone(),
            McpServerView {
                transport,
                command: server.command.clone(),
                args: server.args.clone(),
                url: server.url.clone(),
                env: server.env.iter().map(|(k, v)| (k.clone(), entry_view(v))).collect(),
                headers: server.headers.iter().map(|(k, v)| (k.clone(), entry_view(v))).collect(),
                load,
                description: server.description.clone(),
                prompt: server.prompt.clone(),
            },
        );
    }
    McpConfig { revision, servers }
}

pub(super) fn home(plugins: &Path) -> Option<&Path> {
    plugins.parent().filter(|_| plugins.ends_with("plugins"))
}

fn config_path(home: &Path) -> PathBuf {
    home.join("mcp.json")
}

fn read_raw(home: &Path) -> Result<Option<Vec<u8>>, PluginError> {
    let path = config_path(home);
    match std::fs::read(&path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(PluginError::Manifest(format!("cannot read {}: {e}", path.display()))),
    }
}

/// Read and validate `<KITH_HOME>/mcp.json` into a client-safe view (no secret plaintext).
pub fn load_config(home: &Path) -> Result<McpConfig, PluginError> {
    let raw = read_raw(home)?;
    let revision = revision_for(raw.as_deref());
    let config = match raw {
        Some(bytes) => parse_config(&bytes)?,
        None => Config::default(),
    };
    let keys = crate::provider_config::load_api_keys(home).unwrap_or_default();
    Ok(config_to_view(&config, revision, &keys))
}

/// Shared save state threaded through env and header resolution.
struct EntryResolveState<'a> {
    old_config: &'a Config,
    api_keys: &'a mut BTreeMap<String, String>,
    keys_changed: &'a mut bool,
    new_refs: &'a mut BTreeSet<String>,
}

fn resolve_entry_input(
    server_name: &str,
    field: &str,
    key: &str,
    input: McpEntryInput,
    is_header: bool,
    state: &mut EntryResolveState<'_>,
) -> Result<McpValue, PluginError> {
    match input {
        McpEntryInput::Plain { value } => {
            if is_header {
                HeaderValue::from_str(&value).map_err(|_| {
                    PluginError::Manifest(format!("MCP server `{server_name}` header `{key}` has an invalid value"))
                })?;
            }
            Ok(McpValue::Plain(value))
        }
        McpEntryInput::SetSecret { value } => {
            let value = value.trim().to_owned();
            if value.is_empty() {
                return Err(PluginError::Manifest(format!(
                    "MCP server `{server_name}` {field}.`{key}` secret value cannot be empty"
                )));
            }
            if is_header {
                HeaderValue::from_str(&value).map_err(|_| {
                    PluginError::Manifest(format!("MCP server `{server_name}` header `{key}` has an invalid value"))
                })?;
            }
            let secret = format!("{MCP_SECRET_PREFIX}{}", uuid::Uuid::new_v4().simple());
            state.api_keys.insert(secret.clone(), value);
            *state.keys_changed = true;
            state.new_refs.insert(secret.clone());
            Ok(McpValue::Secret { secret })
        }
        McpEntryInput::KeepSecret { from_server, from_key } => {
            let lookup_server = from_server.as_deref().unwrap_or(server_name);
            let lookup_key = from_key.as_deref().unwrap_or(key);
            let existing = state
                .old_config
                .servers
                .get(lookup_server)
                .and_then(|srv| if is_header { srv.headers.get(lookup_key) } else { srv.env.get(lookup_key) });
            match existing {
                Some(McpValue::Secret { secret }) => {
                    state.new_refs.insert(secret.clone());
                    Ok(McpValue::Secret { secret: secret.clone() })
                }
                _ => Err(PluginError::Manifest(format!(
                    "MCP server `{server_name}` {field}.`{key}` has no existing secret to keep"
                ))),
            }
        }
    }
}

/// Validate and atomically save `<KITH_HOME>/mcp.json` and any managed secret entries in
/// `credentials/api-keys.toml` under the per-home config lock.
pub fn save_config(home: &Path, request: SaveMcpConfig) -> Result<McpConfig, SaveMcpError> {
    use std::io::Write as _;

    crate::with_config_lock(home, || {
        let raw = read_raw(home)?;
        let current_revision = revision_for(raw.as_deref());
        if current_revision != request.previous_revision {
            return Err(SaveMcpError::Conflict);
        }
        let old_config = match raw {
            Some(bytes) => parse_config(&bytes)?,
            None => Config::default(),
        };
        let mut old_refs = BTreeSet::new();
        for server in old_config.servers.values() {
            server.collect_secret_refs(&mut old_refs);
        }

        let mut api_keys = crate::provider_config::load_api_keys(home)
            .map_err(|e| PluginError::Manifest(format!("cannot read API keys: {e}")))?;
        let mut keys_changed = false;
        let mut new_refs = BTreeSet::new();
        let mut new_servers = BTreeMap::new();

        for (raw_name, input) in request.servers {
            let name = raw_name.trim().to_owned();
            validate_server_name(&name)?;
            if new_servers.contains_key(&name) {
                return Err(PluginError::Manifest(format!("duplicate MCP server name `{name}`")).into());
            }
            let load = match input.load.as_deref() {
                None | Some("eager") => PluginLoad::Eager,
                Some("on_demand") => PluginLoad::OnDemand,
                Some(other) => {
                    return Err(PluginError::Manifest(format!("invalid MCP load mode `{other}`")).into());
                }
            };
            let server = match input.transport {
                McpTransportKind::Stdio => {
                    let command = input.command.as_deref().map(str::trim).unwrap_or("").to_owned();
                    if command.is_empty() {
                        return Err(PluginError::Manifest(format!("MCP server `{name}` requires a command")).into());
                    }
                    if !input.headers.is_empty() {
                        return Err(PluginError::Manifest(format!(
                            "stdio MCP server `{name}` cannot define HTTP headers"
                        ))
                        .into());
                    }
                    let mut env = BTreeMap::new();
                    for (raw_key, entry) in input.env {
                        let key = raw_key.trim().to_owned();
                        validate_env_name(&name, &key)?;
                        if env.contains_key(&key) {
                            return Err(PluginError::Manifest(format!(
                                "MCP server `{name}` env variable `{key}` is duplicated"
                            ))
                            .into());
                        }
                        let resolved = resolve_entry_input(
                            &name,
                            "env",
                            &key,
                            entry,
                            false,
                            &mut EntryResolveState {
                                old_config: &old_config,
                                api_keys: &mut api_keys,
                                keys_changed: &mut keys_changed,
                                new_refs: &mut new_refs,
                            },
                        )?;
                        env.insert(key, resolved);
                    }
                    Server {
                        kind: Some("stdio".into()),
                        command: Some(command),
                        args: input.args,
                        env,
                        url: None,
                        headers: BTreeMap::new(),
                        load,
                        description: input.description,
                        prompt: input.prompt,
                    }
                }
                McpTransportKind::Http | McpTransportKind::Sse => {
                    let url = input.url.as_deref().map(str::trim).unwrap_or("").to_owned();
                    if url.is_empty() {
                        return Err(PluginError::Manifest(format!("MCP server `{name}` requires a URL")).into());
                    }
                    if !input.env.is_empty() || !input.args.is_empty() {
                        return Err(PluginError::Manifest(format!(
                            "HTTP MCP server `{name}` cannot define args or env"
                        ))
                        .into());
                    }
                    let mut headers = BTreeMap::new();
                    let mut seen_headers = BTreeSet::new();
                    for (raw_key, entry) in input.headers {
                        let key = raw_key.trim().to_owned();
                        let parsed_name = super::mcp_http::validate_header_name(&key)?;
                        if !seen_headers.insert(parsed_name.as_str().to_owned()) {
                            return Err(PluginError::Manifest(format!(
                                "MCP server `{name}` header `{key}` is duplicated"
                            ))
                            .into());
                        }
                        let resolved = resolve_entry_input(
                            &name,
                            "headers",
                            &key,
                            entry,
                            true,
                            &mut EntryResolveState {
                                old_config: &old_config,
                                api_keys: &mut api_keys,
                                keys_changed: &mut keys_changed,
                                new_refs: &mut new_refs,
                            },
                        )?;
                        headers.insert(key, resolved);
                    }
                    Server {
                        kind: Some(if input.transport == McpTransportKind::Sse { "sse" } else { "http" }.into()),
                        command: None,
                        args: Vec::new(),
                        env: BTreeMap::new(),
                        url: Some(url),
                        headers,
                        load,
                        description: input.description,
                        prompt: input.prompt,
                    }
                }
            };
            new_servers.insert(name, server);
        }

        let new_config = Config { servers: new_servers };
        validate_config(&new_config)?;

        for stale in old_refs.difference(&new_refs) {
            if stale.starts_with(MCP_SECRET_PREFIX) && api_keys.remove(stale).is_some() {
                keys_changed = true;
            }
        }

        if keys_changed {
            crate::provider_config::write_api_keys(home, &api_keys)
                .map_err(|e| PluginError::Manifest(format!("cannot save MCP credentials: {e}")))?;
        }

        let bytes = format_config_json(&new_config)?;
        let path = config_path(home);
        let parent = path.parent().ok_or_else(|| PluginError::Manifest("invalid MCP configuration path".into()))?;
        std::fs::create_dir_all(parent)
            .map_err(|e| PluginError::Manifest(format!("cannot create MCP configuration directory: {e}")))?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)
            .map_err(|e| PluginError::Manifest(format!("cannot create MCP configuration file: {e}")))?;
        temp.write_all(&bytes).map_err(|e| PluginError::Manifest(format!("cannot write MCP configuration: {e}")))?;
        temp.persist(&path)
            .map_err(|e| PluginError::Manifest(format!("cannot save MCP configuration: {}", e.error)))?;

        let new_revision = revision_for(Some(&bytes));
        Ok(config_to_view(&new_config, new_revision, &api_keys))
    })
}

pub(super) fn read(home: &Path) -> Result<BTreeMap<PluginId, PluginManifest>, PluginError> {
    match read_raw(home)? {
        Some(bytes) => parse(&bytes),
        None => Ok(BTreeMap::new()),
    }
}

pub(super) fn is_mcp(manifest: &PluginManifest) -> bool {
    matches!(manifest.runtime, PluginRuntime::McpStdio { .. } | PluginRuntime::McpHttp { .. })
}

pub(super) fn is_mcp_stdio(manifest: &PluginManifest) -> bool {
    matches!(manifest.runtime, PluginRuntime::McpStdio { .. })
}

impl PluginManagerInner {
    pub(super) fn insert_servers(
        &self,
        guard: &mut BTreeMap<PluginId, ManagedPlugin>,
        home: &Path,
        servers: BTreeMap<PluginId, PluginManifest>,
    ) {
        for (id, manifest) in servers {
            if guard.contains_key(&id) {
                continue;
            }
            let Ok(plugin) = ProcessPlugin::new(manifest.clone(), home) else { continue };
            // Global MCP configs live in KITH_HOME; never grant write access to KITH_HOME itself.
            let plugin = plugin
                .with_data_home(Some(home.to_path_buf()))
                .with_sandbox_policy(self.sandbox_policy(), None)
                .with_cwd(home.to_path_buf());
            guard.insert(
                id,
                ManagedPlugin {
                    manifest,
                    plugin: Arc::new(plugin),
                    plugin_dir: Some(home.to_owned()),
                    subdir_name: None,
                    state: PluginState::Installed,
                    contributions: None,
                    last_error: None,
                    instance_id: 0,
                    lease_counter: None,
                    last_fingerprint: None,
                    activated_at: None,
                    consecutive_restarts: 0,
                    restart_cancel: None,
                    op_gen: self.alloc_instance_id(),
                    stdio_instances: BTreeMap::new(),
                },
            );
        }
    }

    pub(super) async fn refresh_servers(self: &Arc<Self>, home: &Path) {
        let mut guard = self.entries.lock().await;
        let servers = match read(home) {
            Ok(servers) => servers,
            Err(err) => {
                tracing::warn!(error = %err, "ignoring invalid MCP configuration");
                return;
            }
        };
        let changed: Vec<_> = guard
            .iter()
            .filter(|(id, entry)| {
                is_mcp(&entry.manifest)
                    && (entry.plugin_dir.as_deref() != Some(home) || servers.get(*id) != Some(&entry.manifest))
            })
            .map(|(id, _)| id.clone())
            .collect();
        let mut drain = Vec::new();
        for id in changed {
            if let Some(mut entry) = guard.remove(&id) {
                entry.cancel_pending_restart();
                for (_, mut inst) in entry.stdio_instances {
                    inst.cancel_pending_restart();
                    drain.push(super::DrainTarget { plugin: inst.plugin, lease: inst.lease_counter });
                }
                if entry.state == PluginState::Active || entry.lease_counter.is_some() {
                    drain.push(super::DrainTarget { plugin: entry.plugin, lease: entry.lease_counter });
                }
            }
        }
        self.insert_servers(&mut guard, home, servers);
        if !drain.is_empty() {
            self.rebuild_snapshot(&guard);
        }
        drop(guard);
        for super::DrainTarget { plugin, lease } in drain {
            let inner = Arc::clone(self);
            tokio::spawn(async move { inner.drain_and_deactivate(plugin, lease).await });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::mcp::McpServerInput;

    #[test]
    fn save_and_load_config_manages_plain_and_secret_entries_with_cleanup() {
        let temp = tempfile::tempdir().unwrap();
        let initial = load_config(temp.path()).unwrap();
        assert_eq!(initial.revision, "empty");
        assert!(initial.servers.is_empty());

        let mut servers = BTreeMap::new();
        servers.insert(
            "local".into(),
            McpServerInput {
                transport: McpTransportKind::Stdio,
                command: Some("npx".into()),
                args: vec!["-y".into(), "demo".into()],
                url: None,
                env: BTreeMap::from([
                    ("LOG_LEVEL".into(), McpEntryInput::Plain { value: "info".into() }),
                    ("API_KEY".into(), McpEntryInput::SetSecret { value: "sk-secret-1".into() }),
                ]),
                headers: BTreeMap::new(),
                load: None,
                description: String::new(),
                prompt: String::new(),
            },
        );
        servers.insert(
            "remote".into(),
            McpServerInput {
                transport: McpTransportKind::Http,
                command: None,
                args: Vec::new(),
                url: Some("https://example.org/mcp".into()),
                env: BTreeMap::new(),
                headers: BTreeMap::from([
                    ("X-Client".into(), McpEntryInput::Plain { value: "kith".into() }),
                    ("Authorization".into(), McpEntryInput::SetSecret { value: "Bearer tok-1".into() }),
                ]),
                load: None,
                description: String::new(),
                prompt: String::new(),
            },
        );
        let saved = save_config(temp.path(), SaveMcpConfig { previous_revision: initial.revision, servers }).unwrap();
        assert_eq!(saved.servers["local"].env["LOG_LEVEL"], McpEntryView::Plain { value: "info".into() });
        assert_eq!(saved.servers["local"].env["API_KEY"], McpEntryView::Secret { configured: true });
        assert_eq!(saved.servers["remote"].headers["Authorization"], McpEntryView::Secret { configured: true });

        // Secret plaintext never appears in mcp.json.
        let disk = std::fs::read_to_string(temp.path().join("mcp.json")).unwrap();
        assert!(!disk.contains("sk-secret-1"));
        assert!(!disk.contains("Bearer tok-1"));
        assert!(disk.contains(r#"    "mcpServers""#));

        // Two secrets stored in api-keys.toml.
        let keys = crate::provider_config::load_api_keys(temp.path()).unwrap();
        assert_eq!(keys.len(), 2);

        // Stale revision conflicts.
        assert!(matches!(
            save_config(temp.path(), SaveMcpConfig { previous_revision: "empty".into(), servers: BTreeMap::new() }),
            Err(SaveMcpError::Conflict)
        ));

        // Rename `local` -> `renamed` keeping its secret, and drop `remote`.
        let mut next = BTreeMap::new();
        next.insert(
            "renamed".into(),
            McpServerInput {
                transport: McpTransportKind::Stdio,
                command: Some("npx".into()),
                args: vec!["-y".into(), "demo".into()],
                url: None,
                env: BTreeMap::from([
                    ("LOG_LEVEL".into(), McpEntryInput::Plain { value: "debug".into() }),
                    ("API_KEY".into(), McpEntryInput::KeepSecret { from_server: Some("local".into()), from_key: None }),
                ]),
                headers: BTreeMap::new(),
                load: None,
                description: String::new(),
                prompt: String::new(),
            },
        );
        let saved2 =
            save_config(temp.path(), SaveMcpConfig { previous_revision: saved.revision, servers: next }).unwrap();
        assert_eq!(saved2.servers["renamed"].env["API_KEY"], McpEntryView::Secret { configured: true });
        let keys2 = crate::provider_config::load_api_keys(temp.path()).unwrap();
        assert_eq!(keys2.len(), 1);
        assert_eq!(keys2.values().next().map(String::as_str), Some("sk-secret-1"));

        // Removing all servers cleans up remaining secrets.
        save_config(temp.path(), SaveMcpConfig { previous_revision: saved2.revision, servers: BTreeMap::new() })
            .unwrap();
        assert!(crate::provider_config::load_api_keys(temp.path()).unwrap().is_empty());
    }

    #[test]
    fn rejects_invalid_env_and_header_names() {
        let temp = tempfile::tempdir().unwrap();
        let initial = load_config(temp.path()).unwrap();
        let bad_env = BTreeMap::from([(
            "s".into(),
            McpServerInput {
                transport: McpTransportKind::Stdio,
                command: Some("cmd".into()),
                args: Vec::new(),
                url: None,
                env: BTreeMap::from([("1BAD".into(), McpEntryInput::Plain { value: "x".into() })]),
                headers: BTreeMap::new(),
                load: None,
                description: String::new(),
                prompt: String::new(),
            },
        )]);
        assert!(
            save_config(temp.path(), SaveMcpConfig { previous_revision: initial.revision.clone(), servers: bad_env })
                .is_err()
        );

        let bad_header = BTreeMap::from([(
            "h".into(),
            McpServerInput {
                transport: McpTransportKind::Http,
                command: None,
                args: Vec::new(),
                url: Some("https://example.org/mcp".into()),
                env: BTreeMap::new(),
                headers: BTreeMap::from([("Host".into(), McpEntryInput::Plain { value: "evil".into() })]),
                load: None,
                description: String::new(),
                prompt: String::new(),
            },
        )]);
        assert!(
            save_config(temp.path(), SaveMcpConfig { previous_revision: initial.revision, servers: bad_header })
                .is_err()
        );
    }

    #[tokio::test]
    async fn refresh_replaces_only_changed_servers_and_preserves_valid_config_on_parse_error() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("mcp.json");
        let manager = PluginManager::new(Some(temp.path().join("plugins")));
        std::fs::write(&path, r#"{"mcpServers":{"a":{"command":"one"},"b":{"url":"https://example.org"}}}"#).unwrap();
        manager.discover_sync();
        let a = PluginId::new("a");
        let b = PluginId::new("b");
        let original = manager.inner.entries.lock().await[&a].op_gen;
        std::fs::write(&path, "{").unwrap();
        manager.refresh_from_dir().await;
        assert!(manager.summary(&b).await.is_some());
        std::fs::write(&path, r#"{"mcpServers":{"a":{"command":"one"}}}"#).unwrap();
        manager.refresh_from_dir().await;
        assert!(manager.summary(&b).await.is_none());
        assert_eq!(manager.inner.entries.lock().await[&a].op_gen, original);
        std::fs::remove_file(path).unwrap();
        manager.refresh_from_dir().await;
        assert!(manager.summary(&a).await.is_none());
    }

    #[tokio::test]
    async fn global_mcp_servers_default_to_enabled_and_respect_explicit_disable() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(
            temp.path().join("mcp.json"),
            r#"{"mcpServers":{"context7":{"url":"https://example.org/mcp"}}}"#,
        )
        .unwrap();
        let manager = PluginManager::new(Some(temp.path().join("plugins")));
        manager.discover_sync();
        let id = PluginId::new("context7");

        assert!(manager.effective_ids(None).await.contains(&id));
        let states = manager.toggle_states(None, None).await.unwrap();
        let state = states.iter().find(|s| s.summary.id == id).unwrap();
        assert_eq!((state.global, state.project, state.effective), (None, None, true));

        manager.set_global(&id, Some(false)).await.unwrap();
        assert!(!manager.effective_ids(None).await.contains(&id));
        let states = manager.toggle_states(None, None).await.unwrap();
        let state = states.iter().find(|s| s.summary.id == id).unwrap();
        assert_eq!((state.global, state.project, state.effective), (Some(false), None, false));
    }
}
