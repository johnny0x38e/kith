use kith_protocol::ids::PluginId;
use kith_protocol::work_mode::WorkMode;
use serde::{Deserialize, Serialize};

/// Version of the plugin<->host contract. Plugins declare the one they were built against.
pub const PLUGIN_API_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PluginRuntime {
    /// Compiled into kithd (first-party plugins in the MVP; same trait, zero IPC).
    Builtin,
    /// Child process speaking JSON-RPC over stdio (`kith-plugin-api` schema; MCP adapter planned).
    Process { command: String, args: Vec<String> },
    /// Child process speaking the MCP stdio protocol.
    McpStdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        /// Child environment variable names mapped to names in the daemon's environment.
        #[serde(default)]
        env: std::collections::BTreeMap<String, String>,
    },
    /// Remote MCP server using Streamable HTTP.
    McpHttp {
        url: String,
        #[serde(default)]
        transport: McpHttpTransport,
        /// HTTP header names mapped to credential names in the environment or api_keys.toml.
        #[serde(default)]
        headers: std::collections::BTreeMap<String, String>,
        /// Non-secret fixed header values.
        #[serde(default)]
        static_headers: std::collections::BTreeMap<String, String>,
    },
    /// WASM component (WIT world `kith:plugin`), run in wasmtime. Planned for M3.
    Wasm { component: String },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpHttpTransport {
    #[default]
    Streamable,
    Sse,
}

/// Least-privilege permissions requested by a plugin; the workspace admin/user grants a subset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cap", rename_all = "snake_case")]
pub enum Capability {
    ProvideTools,
    ProvideMemory,
    Hooks,
    /// May start agent sessions on a timer / trigger.
    SpawnSessions,
    FsRead {
        paths: Vec<String>,
    },
    FsWrite {
        paths: Vec<String>,
    },
    Network {
        hosts: Vec<String>,
    },
    /// Use OS-level automation (browser/desktop control). Always R3-gated per action.
    DesktopControl,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: PluginId,
    pub name: String,
    pub version: String,
    pub api_version: u32,
    pub runtime: PluginRuntime,
    pub capabilities: Vec<Capability>,
    pub description: String,
    /// Work modes this plugin is enabled in by default; empty means every mode (K-158).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub work_modes: Vec<WorkMode>,
    /// How the plugin's tools reach the model: listed in a short catalog and loaded with
    /// `plugin_load` (default), or sent in full every turn (K-158 D5).
    #[serde(default)]
    pub load: PluginLoad,
    /// Prompt section added while the plugin is effective: in the system prompt for eager plugins,
    /// in the `plugin_load` result for on-demand ones (K-158).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prompt: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginLoad {
    Eager,
    #[default]
    OnDemand,
}

impl PluginManifest {
    /// Whether the plugin is on by default in `mode` when no override is set.
    pub fn default_enabled_in(&self, mode: WorkMode) -> bool {
        self.work_modes.is_empty() || self.work_modes.contains(&mode)
    }

    pub fn validate(&self) -> Result<(), crate::PluginError> {
        if self.api_version != PLUGIN_API_VERSION {
            return Err(crate::PluginError::Manifest(format!(
                "api_version {} unsupported (host speaks {PLUGIN_API_VERSION})",
                self.api_version
            )));
        }
        if self.id.as_str().is_empty()
            || !self.id.as_str().chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        {
            return Err(crate::PluginError::Manifest("id must be [A-Za-z0-9._-]+".into()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_api_version() {
        let mut m = PluginManifest {
            id: PluginId::new("memory"),
            name: "Memory".into(),
            version: "0.1.0".into(),
            api_version: PLUGIN_API_VERSION,
            runtime: PluginRuntime::Builtin,
            capabilities: vec![Capability::ProvideMemory],
            description: String::new(),
            work_modes: Vec::new(),
            load: PluginLoad::default(),
            prompt: String::new(),
        };
        assert!(m.validate().is_ok());
        m.api_version = 99;
        assert!(m.validate().is_err());
    }

    #[test]
    fn work_modes_default_to_every_mode() {
        let value = serde_json::json!({
            "id": "acme", "name": "Acme", "version": "0.1.0", "api_version": 1,
            "runtime": {"kind": "builtin"}, "capabilities": [], "description": ""
        });
        let mut m: PluginManifest = serde_json::from_value(value).unwrap();
        assert!(m.work_modes.is_empty());
        assert_eq!(m.load, PluginLoad::OnDemand);
        assert!(m.default_enabled_in(WorkMode::Coding) && m.default_enabled_in(WorkMode::Office));
        m.work_modes = vec![WorkMode::Office];
        assert!(!m.default_enabled_in(WorkMode::Coding) && m.default_enabled_in(WorkMode::Office));
    }
}
