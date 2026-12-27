use std::fmt;

/// Why a prompt/kill was rejected. Wording follows the ACP-aligned
/// subagent API design (`unknown child` / `unknown subagent`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubagentError {
    Disabled,
    NoSubagents,
    DepthReached,
    NotAllowedToSpawn,
    UnknownProfile { found: String, known: String },
    InvalidContext(String),
    InvalidAction(String),
    EmptyTask,
    MissingChild,
    UnknownChild { found: String },
    NotAChild { found: String },
    Store(String),
}

impl fmt::Display for SubagentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SubagentError::Disabled => {
                write!(f, "sub-agents are turned off (config: subagents)")
            }
            SubagentError::NoSubagents => write!(
                f,
                "no sub-agents are available (no templates loaded and the built-in general sub-agent is disabled via config: subagent_general)"
            ),
            SubagentError::DepthReached => write!(
                f,
                "this agent may not start sub-agents (subagent_max_depth reached)"
            ),
            SubagentError::NotAllowedToSpawn => {
                write!(f, "this agent's profile does not allow starting sub-agents")
            }
            SubagentError::UnknownProfile { found, known } => {
                write!(f, "unknown subagent {found:?} (available: {known})")
            }
            SubagentError::InvalidContext(s) => {
                if s.is_empty() {
                    write!(f, "context must be fresh or fork")
                } else {
                    write!(f, "context must be fresh or fork (got {s:?})")
                }
            }
            SubagentError::InvalidAction(s) => {
                write!(f, "action must be prompt or kill (got {s:?})")
            }
            SubagentError::EmptyTask => write!(f, "task is required"),
            SubagentError::MissingChild => {
                write!(f, "child is required for action kill")
            }
            SubagentError::UnknownChild { found } | SubagentError::NotAChild { found } => {
                write!(f, "unknown child {found:?}")
            }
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
