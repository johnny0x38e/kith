//! Scheduled tasks: owned by one profile, changeable only by an admin.

use crate::ids::{ProfileId, UserId, WorkspaceId};
use crate::permission::PermissionMode;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Schedule {
    /// Standard 5-field cron expression evaluated in `tz` (IANA name, e.g. `Asia/Singapore`).
    Cron { expr: String, tz: String },
    /// Fire once at a unix-millis instant.
    Once { at: i64 },
    /// Fixed interval, anchored at creation.
    Every { seconds: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledTask {
    pub id: String,
    pub workspace_id: WorkspaceId,
    /// Owner (the profile's user): the task runs *as* this user/profile, with their isolation and
    /// permissions, never with more.
    pub user_id: UserId,
    pub profile_id: ProfileId,
    pub name: String,
    /// Message sent to a fresh session of the profile when the task fires.
    pub prompt: String,
    pub schedule: Schedule,
    pub enabled: bool,
    /// Headless runs cannot ask a human; default `dont_ask` (anything not explicitly allowed is denied).
    pub permission_mode: PermissionMode,
    /// Admin who created/last edited it.
    pub updated_by: UserId,
    pub next_run_at: Option<i64>,
    pub last_run_at: Option<i64>,
}
