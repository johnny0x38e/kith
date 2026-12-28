use kith_protocol::ids::PluginId;
use serde::{Deserialize, Serialize};

/// Version of the plugin<->host contract. Plugins declare the one they were built against.
pub const PLUGIN_API_VERSION: u32 = 1;

/// An MCP environment variable or HTTP header value: either a plain string stored directly in
/// `mcp.json`, or a reference to a secret stored in `credentials/api-keys.toml` (or the daemon's
/// environment).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum McpValue {
    Plain(String),
    Secret { secret: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PluginRuntime {
    /// Compiled into kithd (first-party plugins in the MVP; same trait, zero IPC).
    Builtin,
    /// Child process speaking JSON-RPC over stdio (`kith-plugin-api` schema).
    Process { command: String, args: Vec<String> },
    /// Child process speaking the MCP stdio protocol.
    McpStdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        /// Child environment variables (plain values or credential references).
        #[serde(default)]
        env: std::collections::BTreeMap<String, McpValue>,
    },
    /// Remote MCP server using Streamable HTTP or SSE.
    McpHttp {
        url: String,
        #[serde(default)]
        transport: McpHttpTransport,
        /// HTTP headers (plain values or credential references).
        #[serde(default)]
        headers: std::collections::BTreeMap<String, McpValue>,
    },
    /// WASM component (WIT world `kith:plugin`), run in wasmtime.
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
    /// How the plugin's tools reach the model: listed in a short catalog and loaded with
    /// `plugin_load` (default), or sent in full every turn.
    #[serde(default)]
    pub load: PluginLoad,
    /// Prompt section added while the plugin is effective: in the system prompt for eager plugins,
    /// in the `plugin_load` result for on-demand ones.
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
            load: PluginLoad::default(),
            prompt: String::new(),
        };
        assert!(m.validate().is_ok());
        m.api_version = 99;
        assert!(m.validate().is_err());
    }

    #[test]
    fn manifest_defaults_are_valid() {
        let value = serde_json::json!({
            "id": "acme", "name": "Acme", "version": "0.1.0", "api_version": 1,
            "runtime": {"kind": "builtin"}, "capabilities": [], "description": ""
        });
        let m: PluginManifest = serde_json::from_value(value).unwrap();
        assert_eq!(m.load, PluginLoad::OnDemand);
    }

    #[test]
    fn mcp_value_round_trips_plain_and_secret() {
        let plain: McpValue = serde_json::from_str(r#""info""#).unwrap();
        assert_eq!(plain, McpValue::Plain("info".into()));
        assert_eq!(serde_json::to_string(&plain).unwrap(), r#""info""#);

        let secret: McpValue = serde_json::from_str(r#"{"secret":"mcp.abc"}"#).unwrap();
        assert_eq!(secret, McpValue::Secret { secret: "mcp.abc".into() });
        assert_eq!(serde_json::to_string(&secret).unwrap(), r#"{"secret":"mcp.abc"}"#);
    }
}
