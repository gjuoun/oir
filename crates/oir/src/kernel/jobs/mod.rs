//! Unified job registry (OIR-176 P1): one process-wide registry for
//! bash, agent and peer jobs. Lifecycle nodes of each producer write
//! here; the agent completion-report queue also lives here.
//!
//! The registry is memory-only: a daemon restart drops every job row.
//! State transitions: queued -> running -> {done, cancelled},
//! queued -> {done, cancelled} (settle paths that never ran), and
//! terminal -> queued only via an atomic continue claim. Terminal
//! states never transition back directly.

mod registry;
mod result;
mod settle;
#[cfg(test)]
mod tests;
mod types;

pub use registry::{
    ClaimOutcome, CompletedAgent, JobDetail, JobKind, JobOutcome, JobRow, JobSpec, JobState,
    WaitState, cancel_token, enqueue_completed, get, list_for_owner, push_steer, register, remove,
    set_cancel, set_exit_code, set_outcome, set_steer_handle, set_tail, set_transcript,
    steer_handle, transition,
};
pub use result::{escape_body, outcome_str, result_text, valid_name};
pub use settle::{
    claim, completion_notified, has_live_notify, notify_completion, prepend_completed,
    release_claim, settle_agent, take_claim, take_completed, wait_state,
};
