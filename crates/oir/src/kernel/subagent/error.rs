use std::fmt;

use super::profile::profile_names;

/// Why a spawn was rejected. Messages mirror oi's wording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubagentError {
    Disabled,
    DepthReached,
    NotAllowedToSpawn,
    UnknownProfile { found: String },
    InvalidContext(String),
    InvalidIsolation(String),
    EmptyTask,
    Worktree(String),
    Store(String),
}

impl fmt::Display for SubagentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SubagentError::Disabled => {
                write!(f, "sub-agents are turned off (config: subagents)")
            }
            SubagentError::DepthReached => write!(
                f,
                "this agent may not start sub-agents (subagent_max_depth reached)"
            ),
            SubagentError::NotAllowedToSpawn => {
                write!(f, "this agent's profile does not allow starting sub-agents")
            }
            SubagentError::UnknownProfile { found } => write!(
                f,
                "unknown agent type {found:?} (known: {})",
                profile_names().join(", ")
            ),
            SubagentError::InvalidContext(s) => {
                if s.is_empty() {
                    write!(f, "context must be fresh or fork")
                } else {
                    write!(f, "context must be fresh or fork (got {s:?})")
                }
            }
            SubagentError::InvalidIsolation(s) => {
                write!(f, "isolation must be none or worktree (got {s:?})")
            }
            SubagentError::EmptyTask => write!(f, "task is required"),
            SubagentError::Worktree(m) => write!(f, "isolation \"worktree\" failed: {m}"),
            SubagentError::Store(m) => write!(f, "store error: {m}"),
        }
    }
}

impl std::error::Error for SubagentError {}

impl From<crate::kernel::store::StoreError> for SubagentError {
    fn from(e: crate::kernel::store::StoreError) -> Self {
        SubagentError::Store(e.to_string())
    }
}
