use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpDocument {
    pub document: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveMcpDocument {
    pub previous: String,
    pub document: String,
}
