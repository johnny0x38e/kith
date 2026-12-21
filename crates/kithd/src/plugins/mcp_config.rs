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

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Server {
    #[serde(rename = "type")]
    kind: Option<String>,
    command: Option<String>,
    args: Vec<String>,
    env: BTreeMap<String, String>,
    url: Option<String>,
    headers: BTreeMap<String, String>,
    #[serde(rename = "staticHeaders")]
    static_headers: BTreeMap<String, String>,
    load: PluginLoad,
    description: String,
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
}
