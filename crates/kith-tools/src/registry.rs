use crate::tool::{Tool, ToolSpec};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Name -> tool map. The agent loop takes an immutable [`ToolRegistry::snapshot`] at the start of each
/// turn so hot-plugging a plugin never changes the tool set under a running turn.
#[derive(Default, Clone)]
pub struct ToolRegistry {
    tools: BTreeMap<String, Arc<dyn Tool>>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_builtin() -> Self {
        let mut r = Self::new();
        for t in crate::builtin::all() {
            r.register(t);
        }
        r
    }

    pub fn register(&mut self, tool: Arc<dyn Tool>) {
        self.tools.insert(tool.spec().name, tool);
    }

    pub fn unregister(&mut self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.remove(name)
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.get(name).cloned()
    }

    pub fn specs(&self) -> Vec<ToolSpec> {
        self.tools.values().map(|t| t.spec()).collect()
    }

    pub fn snapshot(&self) -> Self {
        self.clone()
    }
}
