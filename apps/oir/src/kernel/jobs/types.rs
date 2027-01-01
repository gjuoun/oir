use std::sync::Arc;

use crate::kernel::llm::Usage;

/// Upper bound accepted for per-job timeout_ms (10 years).
pub const MAX_TIMEOUT_MS: u64 = 10 * 365 * 24 * 60 * 60 * 1000;

/// True for a usable positive per-job timeout within the safe bound.
pub fn valid_timeout_ms(ms: u64) -> bool {
    ms > 0 && ms <= MAX_TIMEOUT_MS
}

/// Shared timeout_ms argument parse: absent/null is None, a usable
/// value is Some, anything else is Err(the raw value's Display) for
/// the caller to wrap in its own error wording.
pub fn timeout_value(input: &serde_json::Value) -> Result<Option<u64>, String> {
    match input.get("timeout_ms") {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(v) => match v.as_u64() {
            Some(ms) if valid_timeout_ms(ms) => Ok(Some(ms)),
            _ => Err(v.to_string()),
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JobKind {
    Bash,
    Agent,
    Peer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    Queued,
    Running,
    Done,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobOutcome {
    Ok,
    Error,
    MaxTokens,
    Killed,
    Timeout,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobRow {
    pub id: String,
    pub kind: JobKind,
    pub state: JobState,
    pub elapsed_ms: u64,
    pub name: String,
    pub notify: bool,
    pub owner_sid: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobDetail {
    pub id: String,
    pub kind: JobKind,
    pub state: JobState,
    pub elapsed_ms: u64,
    pub name: String,
    pub notify: bool,
    pub owner_sid: String,
    pub tail: String,
    pub outcome: Option<JobOutcome>,
    pub exit_code: Option<i32>,
    pub transcript: Option<String>,
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitState {
    Ready,
    Running,
    Idle,
}

/// Outcome of an atomic continue-claim on a finished row (B1):
/// exactly one concurrent caller wins the row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimOutcome {
    /// Row was terminal; now Queued and owned by the claimer. Carries the prior terminal state for release.
    Claimed(JobState),
    /// Row exists for this owner/kind but is queued or running.
    Active,
    /// No row for this owner/kind; caller falls through to store checks.
    Missing,
}

/// Registration input for a new job row.
pub struct JobSpec {
    pub id: String,
    pub kind: JobKind,
    pub state: JobState,
    pub name: String,
    pub notify: bool,
    pub owner_sid: String,
    pub timeout_ms: Option<u64>,
}

/// Runner sampling outcome (OIR-179): pending wake beats live jobs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeCheck {
    PendingWake,
    LiveJobs,
    Quiescent,
}

/// One finished agent turn whose report awaits injection into the parent.
#[derive(Debug, Clone)]
pub struct CompletedAgent {
    pub parent_sid: String,
    pub job_id: String,
    pub template_name: String,
    pub template_description: String,
    pub status: String,
    pub name: String,
    pub outcome: JobOutcome,
    pub content: String,
    pub report_path: String,
    pub usage: Usage,
    /// Whether this report may wake the owner runner (rule 7):
    /// false when the owner itself was stopped producing it.
    pub wake: bool,
}

pub type SteerHandle = Arc<dyn Fn(String) + Send + Sync>;
