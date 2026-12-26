use serde::{Deserialize, Serialize};

use super::{CostLine, UsageLine};
use crate::kernel::stats::SessionStats;

/// One session summary as serialized in list/show lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionLine {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub cwd: String,
    pub created_ns: i64,
    #[serde(default)]
    pub updated_ns: i64,
    #[serde(default)]
    pub events: i64,
    /// `running` or `idle`.
    pub state: String,
    #[serde(default)]
    pub stop_reason: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub usage: UsageLine,
    #[serde(default)]
    pub cost: Option<CostLine>,
    /// Stats derived from the session head event path.
    #[serde(default)]
    pub stats: SessionStats,
}
