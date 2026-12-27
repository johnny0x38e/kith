//! Translate a single MCP server map into the existing plugin runtime.
use super::*;
use kith_plugin_api::manifest::{Capability, McpHttpTransport, PLUGIN_API_VERSION, PluginLoad};

#[derive(Deserialize)]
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
    // Unlike regular Kith plugins (which default to `on_demand` with a manifest description),
    // standard `mcp.json` entries do not carry a `description` field. Leaving MCP servers on-demand
    // hides their tools behind `plugin_load` with only `(no description)`, leaving the model blind
    // to them. Default to `eager` so MCP tools are exposed directly, while still honoring an
    // explicit `"load": "on_demand"` in `mcp.json` (not exposed in the Settings UI, preserved on
    // save). Pair it with `"description"` so the model knows when to call `plugin_load`:
    // ```json
    // {
    //     "mcpServers": {
    //         "some-heavy-mcp": {
    //             "command": "...",
    //             "load": "on_demand",
    //             "description": "Short summary of what this MCP server does"
    //         }
    //     }
    // }
    // ```
    PluginLoad::Eager
}

/// Validate that a credential-backed `headers` or `env` entry holds a credential name rather than
/// a raw secret.
///
/// Unlike coding agents that embed plaintext tokens directly in `mcp.json`, Kith resolves `headers`
/// and `env` values by name from the process environment or `credentials/api-keys.toml`. Keeping
/// secrets out of `mcp.json` makes project `.kith/mcp.json` safe to commit to Git. Rejecting raw
/// tokens (such as `Bearer sk-...` or values with whitespace) at parse/save time prevents silent
/// runtime `missing MCP credential` failures.
fn validate_credential_name(server: &str, field: &str, key: &str, value: &str) -> Result<(), PluginError> {
    let valid =
        !value.is_empty() && value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'));
    if !valid {
        return Err(PluginError::Manifest(format!(
            "MCP server `{server}` {field}.`{key}` must be a credential name (env var or key in credentials/api-keys.toml, using [A-Za-z0-9_.-]), not a raw value such as `Bearer ...`"
        )));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Server {
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(rename = "staticHeaders", default)]
    static_headers: BTreeMap<String, String>,
    #[serde(default = "default_mcp_load")]
    load: PluginLoad,
    #[serde(default)]
    description: String,
    #[serde(default)]
    prompt: String,
}

fn parse(bytes: &[u8], project: Option<&ProjectId>) -> Result<BTreeMap<PluginId, PluginManifest>, PluginError> {
    let config: Config = serde_json::from_slice(bytes)
        .map_err(|e| PluginError::Manifest(format!("invalid mcp.json at line {}, column {}", e.line(), e.column())))?;
    let mut entries = BTreeMap::new();
    for (name, server) in config.servers {
        if name.is_empty() || name.starts_with("project_mcp.") || name == kith_protocol::plugins::MEMORY {
            return Err(PluginError::Manifest("invalid or reserved MCP server name".into()));
        }
        for (key, value) in &server.env {
            validate_credential_name(&name, "env", key, value)?;
        }
        for (key, value) in &server.headers {
            validate_credential_name(&name, "headers", key, value)?;
        }
        let runtime = match (server.kind.as_deref(), server.command, server.url) {
            (None | Some("stdio"), Some(command), None)
                if !command.trim().is_empty() && server.headers.is_empty() && server.static_headers.is_empty() =>
            {
                PluginRuntime::McpStdio { command, args: server.args, env: server.env }
            }
            (None | Some("http" | "sse"), None, Some(url))
                if !url.trim().is_empty() && server.args.is_empty() && server.env.is_empty() =>
            {
                let transport = if server.kind.as_deref() == Some("sse") {
                    McpHttpTransport::Sse
                } else {
                    McpHttpTransport::Streamable
                };
                PluginRuntime::McpHttp {
                    url,
                    transport,
                    headers: server.headers,
                    static_headers: server.static_headers,
                }
            }
            _ => return Err(PluginError::Manifest(format!("invalid MCP transport for {name}"))),
        };
        let id = match project {
            Some(project) => PluginId::new(format!("project_mcp.{project}.{name}")),
            None => PluginId::new(name.clone()),
        };
        let manifest = PluginManifest {
            id: id.clone(),
            name,
            version: "1".into(),
            api_version: PLUGIN_API_VERSION,
            runtime,
            capabilities: vec![Capability::ProvideTools],
            description: server.description,
            load: server.load,
            prompt: server.prompt,
        };
        manifest.validate()?;
        entries.insert(id, manifest);
    }
    Ok(entries)
}

pub(super) fn home(plugins: &Path) -> Option<&Path> {
    plugins.parent().filter(|_| plugins.ends_with("plugins"))
}

fn config_path(root: &Path, project: Option<&ProjectId>) -> PathBuf {
    if project.is_some() { root.join(".kith/mcp.json") } else { root.join("mcp.json") }
}

/// Read and validate the configuration before exposing it to an editor.
pub fn load_document(root: &Path, project: Option<&ProjectId>) -> Result<String, PluginError> {
    let path = config_path(root, project);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok("{\n  \"mcpServers\": {}\n}\n".into()),
        Err(e) => return Err(PluginError::Manifest(format!("cannot read {}: {e}", path.display()))),
    };
    parse(&bytes, project)?;
    String::from_utf8(bytes).map_err(|_| PluginError::Manifest("mcp.json must be UTF-8".into()))
}

/// Validate a replacement before atomically writing it to the selected configuration file.
pub fn save_document(root: &Path, project: Option<&ProjectId>, document: &str) -> Result<(), PluginError> {
    use std::io::Write as _;

    parse(document.as_bytes(), project)?;
    let path = config_path(root, project);
    let parent = path.parent().ok_or_else(|| PluginError::Manifest("invalid MCP configuration path".into()))?;
    std::fs::create_dir_all(parent)
        .map_err(|e| PluginError::Manifest(format!("cannot create MCP configuration directory: {e}")))?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)
        .map_err(|e| PluginError::Manifest(format!("cannot create MCP configuration file: {e}")))?;
    temp.write_all(document.as_bytes())
        .map_err(|e| PluginError::Manifest(format!("cannot write MCP configuration: {e}")))?;
    temp.persist(&path).map_err(|e| PluginError::Manifest(format!("cannot save MCP configuration: {}", e.error)))?;
    Ok(())
}

pub(super) fn read(
    root: &Path,
    project: Option<&ProjectId>,
) -> Result<BTreeMap<PluginId, PluginManifest>, PluginError> {
    let path = config_path(root, project);
    match std::fs::read(&path) {
        Ok(bytes) => parse(&bytes, project),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(PluginError::Manifest(format!("cannot read {}: {e}", path.display()))),
    }
}

pub(super) fn is_mcp(manifest: &PluginManifest) -> bool {
    matches!(manifest.runtime, PluginRuntime::McpStdio { .. } | PluginRuntime::McpHttp { .. })
}

impl PluginManagerInner {
    pub(super) fn insert_servers(
        &self,
        guard: &mut BTreeMap<PluginId, ManagedPlugin>,
        root: &Path,
        project: Option<&ProjectId>,
        servers: BTreeMap<PluginId, PluginManifest>,
    ) {
        for (id, manifest) in servers {
            if guard.contains_key(&id) {
                continue;
            }
            let Ok(plugin) = ProcessPlugin::new(manifest.clone(), root) else { continue };
            // A project MCP config lives in the project's own `.kith/` directory, which the
            // server may write. A global config lives directly in KITH_HOME: the process runs
            // there as its working directory but must not be able to write KITH_HOME itself
            // (every plugin, session, and memory file) just because `mcp.json` sits there.
            let writable_dir = if project.is_some() { Some(root.to_path_buf()) } else { None };
            let plugin = plugin.with_sandbox_policy(self.sandbox_policy(), writable_dir).with_cwd(root.to_path_buf());
            guard.insert(
                id,
                ManagedPlugin {
                    manifest,
                    plugin: Arc::new(plugin),
                    plugin_dir: Some(root.to_owned()),
                    subdir_name: None,
                    project_scope: project.cloned(),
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
                },
            );
        }
    }

    pub(super) async fn refresh_servers(self: &Arc<Self>, root: &Path, project: Option<&ProjectId>) {
        let mut guard = self.entries.lock().await;
        let servers = match read(root, project) {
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
                    && entry.project_scope.as_ref() == project
                    && (entry.plugin_dir.as_deref() != Some(root) || servers.get(*id) != Some(&entry.manifest))
            })
            .map(|(id, _)| id.clone())
            .collect();
        let mut drain = Vec::new();
        for id in changed {
            if let Some(mut entry) = guard.remove(&id) {
                entry.cancel_pending_restart();
                drain.push((entry.plugin, entry.lease_counter));
            }
        }
        self.insert_servers(&mut guard, root, project, servers);
        if !drain.is_empty() {
            self.rebuild_snapshot(&guard);
        }
        drop(guard);
        for (plugin, lease) in drain {
            let inner = Arc::clone(self);
            tokio::spawn(async move { inner.drain_and_deactivate(plugin, lease).await });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_validates_and_saves_global_and_project_documents() {
        let temp = tempfile::tempdir().unwrap();
        let project = ProjectId::new("example-project");
        let global = r#"{"mcpServers":{"local":{"command":"server","env":{"TOKEN":"secret"}}}}"#;
        let local = r#"{"mcpServers":{"remote":{"type":"sse","url":"https://example.org/sse"}}}"#;

        assert!(load_document(temp.path(), None).unwrap().contains("mcpServers"));
        save_document(temp.path(), None, global).unwrap();
        save_document(temp.path(), Some(&project), local).unwrap();
        assert_eq!(load_document(temp.path(), None).unwrap(), global);
        assert_eq!(load_document(temp.path(), Some(&project)).unwrap(), local);
        assert!(save_document(temp.path(), None, r#"{"mcpServers":{"bad":{"command":"","url":"x"}}}"#).is_err());
        assert_eq!(load_document(temp.path(), None).unwrap(), global);
        assert!(
            save_document(temp.path(), None, r#"{"mcpServers":{"x":{"command":"a"},"x":{"command":"b"}}}"#).is_err()
        );
        assert_eq!(load_document(temp.path(), None).unwrap(), global);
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

    #[test]
    fn one_file_declares_multiple_transports() {
        let bytes = br#"{"mcpServers":{"local":{"command":"server","args":["--stdio"]},"remote":{"url":"https://example.org/mcp"},"legacy":{"type":"sse","url":"https://example.org/sse"}}}"#;
        let servers = parse(bytes, None).unwrap();
        assert_eq!(servers.len(), 3);
        assert!(parse(br#"{"mcpServers":{"x":{"command":"one"},"x":{"command":"two"}}}"#, None).is_err());
        assert!(matches!(
            servers[&PluginId::new("legacy")].runtime,
            PluginRuntime::McpHttp { transport: McpHttpTransport::Sse, .. }
        ));
        let project = ProjectId::new("p");
        assert!(parse(bytes, Some(&project)).unwrap().contains_key(&PluginId::new("project_mcp.p.local")));
        assert!(parse(br#"{"mcpServers":{"x":{"url":"bad","command":"bad"}}}"#, None).is_err());
        assert!(parse(br#"{"mcpServers":{"builtin.memory":{"command":"bad"}}}"#, None).is_err());
    }

    #[test]
    fn mcp_servers_default_to_eager_load_and_honor_explicit_on_demand() {
        let bytes = br#"{"mcpServers":{"eager_default":{"command":"server"},"explicit_lazy":{"command":"server","load":"on_demand"}}}"#;
        let servers = parse(bytes, None).unwrap();
        assert_eq!(servers[&PluginId::new("eager_default")].load, PluginLoad::Eager);
        assert_eq!(servers[&PluginId::new("explicit_lazy")].load, PluginLoad::OnDemand);
    }

    #[test]
    fn rejects_plaintext_tokens_in_headers_and_env() {
        let temp = tempfile::tempdir().unwrap();
        let bad_header =
            r#"{"mcpServers":{"ctx":{"url":"https://example.org/mcp","headers":{"Authorization":"Bearer sk-123"}}}}"#;
        let err = save_document(temp.path(), None, bad_header).unwrap_err();
        assert!(err.to_string().contains("credential name"), "{err}");

        let empty_env = r#"{"mcpServers":{"local":{"command":"server","env":{"TOKEN":""}}}}"#;
        assert!(save_document(temp.path(), None, empty_env).is_err());

        let good = r#"{"mcpServers":{"ctx":{"url":"https://example.org/mcp","headers":{"Authorization":"CONTEXT7_AUTH"}},"local":{"command":"server","env":{"TOKEN":"mcp.api_key"}}}}"#;
        save_document(temp.path(), None, good).unwrap();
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
        let states = manager.toggle_states(None).await.unwrap();
        let state = states.iter().find(|s| s.summary.id == id).unwrap();
        assert_eq!((state.global, state.project, state.effective), (None, None, true));

        manager.set_global(&id, Some(false)).await.unwrap();
        assert!(!manager.effective_ids(None).await.contains(&id));
        let states = manager.toggle_states(None).await.unwrap();
        let state = states.iter().find(|s| s.summary.id == id).unwrap();
        assert_eq!((state.global, state.project, state.effective), (Some(false), None, false));
    }
}
