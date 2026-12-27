use std::fmt;

/// Why an agent-tool call was rejected. Wording follows the ACP-aligned
/// subagent API design (`unknown job` / `unknown preset`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubagentError {
    Disabled,
    NoSubagents,
    DepthReached,
    NotAllowedToSpawn,
    UnknownPreset { found: String, known: String },
    InvalidContext(String),
    InvalidAction(String),
    EmptyTask,
    MissingJobId,
    UnknownJob { found: String },
    NotAJob { found: String },
    Store(String),
}

impl fmt::Display for SubagentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SubagentError::Disabled => {
                write!(f, "subagent jobs are turned off (config: subagents)")
            }
            SubagentError::NoSubagents => write!(
                f,
                "no subagent jobs are available (no presets loaded and the built-in general preset is disabled via config: subagent_general)"
            ),
            SubagentError::DepthReached => write!(
                f,
                "this agent may not start subagent jobs (subagent_max_depth reached)"
            ),
            SubagentError::NotAllowedToSpawn => {
                write!(
                    f,
                    "this agent's profile does not allow starting subagent jobs"
                )
            }
            SubagentError::UnknownPreset { found, known } => {
                write!(f, "unknown preset {found:?} (available: {known})")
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
            SubagentError::UnknownJob { found } | SubagentError::NotAJob { found } => {
                write!(f, "unknown job {found:?}")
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
