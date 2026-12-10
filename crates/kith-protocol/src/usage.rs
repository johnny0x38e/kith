//! Cumulative token and cost totals.

use crate::event::Usage;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageSummary {
    pub usage: Usage,
    pub cost_usd: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageReport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<UsageSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<UsageSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overall: Option<UsageSummary>,
}
