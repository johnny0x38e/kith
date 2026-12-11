//! Work modes (K-158): a per-session filter over shared capabilities. Distinct from
//! [`crate::permission::PermissionMode`], which controls approvals.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Which capability preset a session runs under. Coding is the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkMode {
    #[default]
    Coding,
    Office,
}

impl WorkMode {
    pub const ALL: [WorkMode; 2] = [WorkMode::Coding, WorkMode::Office];

    pub fn as_str(self) -> &'static str {
        match self {
            WorkMode::Coding => "coding",
            WorkMode::Office => "office",
        }
    }
}

impl fmt::Display for WorkMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Error returned when parsing an unknown work mode string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseWorkModeError(pub String);

impl fmt::Display for ParseWorkModeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown work mode `{}` (expected coding or office)", self.0)
    }
}

impl std::error::Error for ParseWorkModeError {}

impl FromStr for WorkMode {
    type Err = ParseWorkModeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "coding" => Ok(WorkMode::Coding),
            "office" => Ok(WorkMode::Office),
            other => Err(ParseWorkModeError(other.to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_mode_round_trips_as_snake_case() {
        assert_eq!(serde_json::to_value(WorkMode::Office).unwrap(), "office");
        assert_eq!(serde_json::from_value::<WorkMode>("coding".into()).unwrap(), WorkMode::Coding);
        assert_eq!(WorkMode::default(), WorkMode::Coding);
        assert_eq!("Office".parse::<WorkMode>().unwrap(), WorkMode::Office);
        assert!("plan".parse::<WorkMode>().is_err());
        assert_eq!(WorkMode::Coding.to_string(), "coding");
    }
}
