//! Unified job registry (OIR-176 P1): one process-wide registry for
//! bash, agent and peer jobs. Lifecycle nodes of each producer write
//! here; the agent completion-report queue also lives here.
//!
//! The registry is memory-only: a daemon restart drops every job row.
//! The job_* tools only ever see the owner session's jobs (list,
//! status and kill are owner-filtered; a foreign id returns the same
//! unknown-job error as a missing one). Poll accounting is 5-in-10
//! via the single `is_job_query` predicate; the outer codemode call
//! is not counted in the window.
//! State transitions: queued -> running -> {done, cancelled},
//! queued -> {done, cancelled} (settle paths that never ran), and
//! terminal -> queued only via an atomic continue claim. Terminal
//! states never transition back directly.
//!
//! Wake sampling (OIR-179): `pending_wake` is the single
//! cross-registry sampling surface (`wake_state`); peer/shell
//! queues stay in their registries and only record into jobs.
//! Lock order: Sessions -> jobs; peer/shell -> jobs only. Never
//! take peer/shell/Sessions locks holding the jobs lock.

mod registry;
pub mod wake;
pub use wake::{
    drop_pending_wake, has_live_wake_job, has_pending_wake, note_pending_wake, note_wake_taken,
    pending_wake_owners, wake_state,
};
mod result;
mod settle;
#[cfg(test)]
mod tests;
mod types;

pub use registry::{
    ClaimOutcome, CompletedAgent, JobDetail, JobKind, JobOutcome, JobRow, JobSpec, JobState,
    WaitState, WakeCheck, cancel_token, clear_steer, enqueue_completed, get, get_for_owner,
    list_for_owner, push_steer, register, remove, set_cancel, set_exit_code, set_outcome,
    set_steer_handle, set_tail, set_transcript, steer_handle, transition,
};
pub use result::{escape_body, outcome_str, result_text, valid_name};
pub use settle::{
    claim, completion_notified, has_live_notify, notify_completion, prepend_completed,
    release_claim, settle_agent, settle_bash, take_claim, take_completed, wait_state,
};
