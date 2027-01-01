/// Why an agent-tool call was rejected. Wording follows the ACP-aligned
/// subagent API design (`unknown job` / `unknown preset`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SubagentError {
    #[error("this agent's profile does not allow starting subagent jobs")]
    NotAllowedToSpawn,
    #[error("unknown preset {found:?} (available: {known})")]
    UnknownPreset { found: String, known: String },
    #[error("preset is required for a new job (available: {known})")]
    MissingPreset { known: String },
    #[error("{}", context_message(.0))]
    InvalidContext(String),
    #[error("action must be prompt, steer or kill (got {0:?})")]
    InvalidAction(String),
    #[error("task is required")]
    EmptyTask,
    #[error("job_id is required for agent_steer/agent_kill")]
    MissingJobId,
    #[error("{0}")]
    InvalidWorkdir(String),
    #[error("name must match [A-Za-z0-9._-]{{1,64}} (got {0:?})")]
    InvalidName(String),
    #[error("timeout_ms must be a positive integer (got {0})")]
    InvalidTimeout(String),
    #[error("template {template:?} model {model:?}: {reason}")]
    UnresolvableModel {
        template: String,
        model: String,
        reason: String,
    },
    #[error("unknown job {found:?}")]
    UnknownJob { found: String },
    #[error("unknown job {found:?}")]
    NotAJob { found: String },
    #[error("store error: {0}")]
    Store(String),
}

fn context_message(s: &str) -> String {
    if s.is_empty() {
        "context must be fresh or fork".to_owned()
    } else {
        format!("context must be fresh or fork (got {s:?})")
    }
}

impl From<crate::kernel::store::StoreError> for SubagentError {
    fn from(e: crate::kernel::store::StoreError) -> Self {
        SubagentError::Store(e.to_string())
    }
}
