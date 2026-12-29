use std::sync::Arc;

use crate::kernel::llm::Usage;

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitState {
    Ready,
    Running,
    Idle,
}

/// Registration input for a new job row.
pub struct JobSpec {
    pub id: String,
    pub kind: JobKind,
    pub state: JobState,
    pub name: String,
    pub notify: bool,
    pub owner_sid: String,
}

/// One finished agent turn whose report awaits injection into the parent.
#[derive(Debug, Clone)]
pub struct CompletedAgent {
    pub parent_sid: String,
    pub job_id: String,
    pub template_name: String,
    pub template_description: String,
    pub status: String,
    pub content: String,
    pub report_path: String,
    pub usage: Usage,
}

pub type SteerHandle = Arc<dyn Fn(String) + Send + Sync>;
