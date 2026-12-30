use std::fmt;

/// Why an agent-tool call was rejected. Wording follows the ACP-aligned
/// subagent API design (`unknown job` / `unknown preset`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubagentError {
    NotAllowedToSpawn,
    UnknownPreset {
        found: String,
        known: String,
    },
    MissingPreset {
        known: String,
    },
    InvalidContext(String),
    InvalidAction(String),
    EmptyTask,
    MissingJobId,
    InvalidWorkdir(String),
    InvalidName(String),
    InvalidTimeout(String),
    UnresolvableModel {
        template: String,
        model: String,
        reason: String,
    },
    UnknownJob {
        found: String,
    },
    NotAJob {
        found: String,
    },
    Store(String),
}

impl fmt::Display for SubagentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SubagentError::NotAllowedToSpawn => {
                write!(
                    f,
                    "this agent's profile does not allow starting subagent jobs"
                )
            }
            SubagentError::UnknownPreset { found, known } => {
                write!(f, "unknown preset {found:?} (available: {known})")
            }
            SubagentError::MissingPreset { known } => {
                write!(f, "preset is required for a new job (available: {known})")
            }
            SubagentError::InvalidContext(s) => {
                if s.is_empty() {
                    write!(f, "context must be fresh or fork")
                } else {
                    write!(f, "context must be fresh or fork (got {s:?})")
                }
            }
            SubagentError::InvalidAction(s) => {
                write!(f, "action must be prompt, steer or kill (got {s:?})")
            }
            SubagentError::EmptyTask => write!(f, "task is required"),
            SubagentError::MissingJobId => {
                write!(f, "job_id is required for agent_steer/agent_kill")
            }
            SubagentError::UnresolvableModel {
                template,
                model,
                reason,
            } => write!(f, "template {template:?} model {model:?}: {reason}"),
            SubagentError::UnknownJob { found } | SubagentError::NotAJob { found } => {
                write!(f, "unknown job {found:?}")
            }
            SubagentError::InvalidWorkdir(m) => write!(f, "{m}"),
            SubagentError::InvalidName(s) => {
                write!(f, "name must match [A-Za-z0-9._-]{{1,64}} (got {s:?})")
            }
            SubagentError::InvalidTimeout(s) => {
                write!(f, "timeout_ms must be a positive integer (got {s})")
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
