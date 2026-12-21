//! Plugin toggle preferences (K-158): three-state overrides resolved per project.

use async_trait::async_trait;
use kith_plugin_api::PluginError;
use kith_plugin_api::manifest::PluginManifest;
use kith_protocol::ids::{PluginId, ProjectId};
use kith_store::StoreHandle;
use kith_store::plugin_prefs_repo::PluginPrefsRepository;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Overrides that apply to one project: global rows plus that project's rows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginPrefsView {
    pub global: BTreeMap<PluginId, bool>,
    pub project: BTreeMap<PluginId, bool>,
}

impl PluginPrefsView {
    /// Whether plugin `id` is on under these overrides when the default is off (regular plugins).
    pub fn effective(&self, id: &PluginId) -> bool {
        self.effective_with_default(id, false)
    }

    /// Whether plugin `id` is on under these overrides, falling back to `default` when neither a
    /// project override nor a global override is set.
    ///
    /// Regular Kith plugins keep the K-255 default-off rule (`default = false`). Global MCP servers
    /// declared in `~/.kith/mcp.json` pass `default = true` so configuring an MCP server makes it
    /// active immediately (matching other coding agents), while explicit global/project `false`
    /// overrides still disable it. Project-scoped `.kith/mcp.json` servers are handled separately
    /// and still require an explicit project `true` override.
    pub fn effective_with_default(&self, id: &PluginId, default: bool) -> bool {
        effective_with_default(self.project.get(id).copied(), self.global.get(id).copied(), default)
    }
}

/// effective = project ?? global ?? false: plugins stay off until enabled (K-255).
pub fn effective(project: Option<bool>, global: Option<bool>) -> bool {
    effective_with_default(project, global, false)
}

/// effective = project ?? global ?? default.
pub fn effective_with_default(project: Option<bool>, global: Option<bool>, default: bool) -> bool {
    project.or(global).unwrap_or(default)
}

/// Storage for plugin overrides; the daemon uses SQLite, bare managers keep them in memory.
#[async_trait]
pub trait PluginPrefs: Send + Sync {
    async fn view(&self, project: Option<&ProjectId>) -> Result<PluginPrefsView, PluginError>;
    async fn set_global(&self, id: &PluginId, enabled: Option<bool>) -> Result<(), PluginError>;
    async fn set_project(&self, project: &ProjectId, id: &PluginId, enabled: Option<bool>) -> Result<(), PluginError>;
    /// Record a discovered plugin in the registry (keeps any existing override).
    async fn register(&self, manifest: &PluginManifest) -> Result<(), PluginError>;
}

/// In-memory preferences used when no store is attached (tests, bare managers).
#[derive(Default)]
pub struct MemoryPluginPrefs {
    global: Mutex<BTreeMap<PluginId, bool>>,
    project: Mutex<BTreeMap<(ProjectId, PluginId), bool>>,
}

fn set_or_clear<K: Ord>(map: &mut BTreeMap<K, bool>, key: K, enabled: Option<bool>) {
    match enabled {
        Some(value) => {
            map.insert(key, value);
        }
        None => {
            map.remove(&key);
        }
    }
}

#[async_trait]
impl PluginPrefs for MemoryPluginPrefs {
    async fn view(&self, project: Option<&ProjectId>) -> Result<PluginPrefsView, PluginError> {
        let global = self.global.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let project = match project {
            Some(pid) => self
                .project
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter()
                .filter(|((p, _), _)| p == pid)
                .map(|((_, id), v)| (id.clone(), *v))
                .collect(),
            None => BTreeMap::new(),
        };
        Ok(PluginPrefsView { global, project })
    }

    async fn set_global(&self, id: &PluginId, enabled: Option<bool>) -> Result<(), PluginError> {
        set_or_clear(&mut self.global.lock().unwrap_or_else(std::sync::PoisonError::into_inner), id.clone(), enabled);
        Ok(())
    }

    async fn set_project(&self, project: &ProjectId, id: &PluginId, enabled: Option<bool>) -> Result<(), PluginError> {
        set_or_clear(
            &mut self.project.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
            (project.clone(), id.clone()),
            enabled,
        );
        Ok(())
    }

    async fn register(&self, _manifest: &PluginManifest) -> Result<(), PluginError> {
        Ok(())
    }
}

fn store_err(err: kith_store::StoreError) -> PluginError {
    PluginError::Other(format!("plugin preferences: {err}"))
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

#[async_trait]
impl PluginPrefs for StoreHandle {
    async fn view(&self, project: Option<&ProjectId>) -> Result<PluginPrefsView, PluginError> {
        let project = project.cloned();
        self.call(move |store| {
            let repo = PluginPrefsRepository::new(&store.conn);
            let global = repo.global_overrides()?;
            let project = match &project {
                Some(pid) => repo.project_overrides(pid)?,
                None => BTreeMap::new(),
            };
            Ok(PluginPrefsView { global, project })
        })
        .await
        .map_err(store_err)
    }

    async fn set_global(&self, id: &PluginId, enabled: Option<bool>) -> Result<(), PluginError> {
        let id = id.clone();
        self.call(move |store| PluginPrefsRepository::new(&store.conn).set_global(&id, enabled, now_secs()))
            .await
            .map_err(store_err)
    }

    async fn set_project(&self, project: &ProjectId, id: &PluginId, enabled: Option<bool>) -> Result<(), PluginError> {
        let (project, id) = (project.clone(), id.clone());
        self.call(move |store| {
            PluginPrefsRepository::new(&store.conn).set_project_override(&project, &id, enabled, now_secs())
        })
        .await
        .map_err(store_err)
    }

    async fn register(&self, manifest: &PluginManifest) -> Result<(), PluginError> {
        let json = serde_json::to_string(manifest).map_err(|err| PluginError::Other(err.to_string()))?;
        let (id, version) = (manifest.id.clone(), manifest.version.clone());
        self.call(move |store| PluginPrefsRepository::new(&store.conn).register(&id, &version, &json, now_secs()))
            .await
            .map_err(store_err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_plugin_api::manifest::{PLUGIN_API_VERSION, PluginRuntime};

    fn manifest() -> PluginManifest {
        PluginManifest {
            id: PluginId::new("acme"),
            name: "Acme".into(),
            version: "0.1.0".into(),
            api_version: PLUGIN_API_VERSION,
            runtime: PluginRuntime::Builtin,
            capabilities: Vec::new(),
            description: String::new(),
            load: Default::default(),
            prompt: String::new(),
        }
    }

    #[test]
    fn project_beats_global_beats_default_off() {
        assert!(!effective(None, None));
        assert!(effective(None, Some(true)));
        assert!(!effective(None, Some(false)));
        assert!(effective(Some(true), Some(false)));
        assert!(!effective(Some(false), Some(true)));
    }

    #[test]
    fn default_on_respects_explicit_global_and_project_overrides() {
        assert!(effective_with_default(None, None, true));
        assert!(!effective_with_default(None, Some(false), true));
        assert!(effective_with_default(Some(true), Some(false), true));
        assert!(!effective_with_default(Some(false), None, true));
        assert!(!effective_with_default(Some(false), Some(true), true));
    }

    #[tokio::test]
    async fn store_prefs_round_trip_and_clear() {
        let store = StoreHandle::open_in_memory().unwrap();
        let id = PluginId::new("acme");
        let project = ProjectId::new("p1");
        let pid = project.clone();
        store
            .call(move |s| {
                kith_store::project_repo::ProjectRepository::new(&s.conn).create(&pid, "/p1", "p1", 0)?;
                Ok(())
            })
            .await
            .unwrap();
        store.register(&manifest()).await.unwrap();
        assert_eq!(store.view(Some(&project)).await.unwrap(), PluginPrefsView::default());

        store.set_global(&id, Some(false)).await.unwrap();
        store.set_project(&project, &id, Some(true)).await.unwrap();
        let view = store.view(Some(&project)).await.unwrap();
        assert_eq!(view.global.get(&id), Some(&false));
        assert_eq!(view.project.get(&id), Some(&true));
        assert!(view.effective(&id));
        assert!(store.view(None).await.unwrap().project.is_empty());

        // Re-registering keeps the override; clearing restores the default.
        store.register(&manifest()).await.unwrap();
        store.set_project(&project, &id, None).await.unwrap();
        assert!(!store.view(Some(&project)).await.unwrap().effective(&id));
        store.set_global(&id, None).await.unwrap();
        assert_eq!(store.view(Some(&project)).await.unwrap(), PluginPrefsView::default());
    }
}
