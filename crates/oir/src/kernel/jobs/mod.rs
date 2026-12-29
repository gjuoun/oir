//! Unified job registry (OIR-176 P1): one process-wide registry for
//! bash, agent and peer jobs. Lifecycle nodes of each producer write
//! here; the agent completion-report queue also lives here.
//!
//! The registry is memory-only: a daemon restart drops every job row.
//! State transitions: queued -> running -> {done, cancelled}, and
//! queued -> cancelled. Terminal states never transition back.

mod registry;
#[cfg(test)]
mod tests;
mod types;

pub use registry::{
    CompletedAgent, JobDetail, JobKind, JobOutcome, JobRow, JobSpec, JobState, WaitState,
    cancel_token, completion_notified, enqueue_completed, get, list_for_owner, notify_completion,
    push_steer, register, remove, set_cancel, set_exit_code, set_outcome, set_steer_handle,
    set_tail, set_transcript, steer_handle, take_completed, transition, wait_state,
};
