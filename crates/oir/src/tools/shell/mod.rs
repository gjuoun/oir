//! Background shell jobs + the 'process' tool (OIR-26 / M2-T8).
//!
//! A process-level registry (max 64 jobs) of background 'bash' jobs: each
//! job is spawned in its own process group with stdout/stderr merged into a
//! bounded capture fed by a reader thread; a waiter thread owns the child,
//! reaps it, and records running / completed (exit N) / killed.
//! 'process kill' signals the whole process group (kill -s KILL -- -<pid>).
//!
//! A blocking bash call that is still running at its deadline is handed to
//! the same registry as a notify=true job instead of being killed.

mod blocking;
mod jobs;
mod poll;
mod process;
mod tail;

#[cfg(test)]
mod eviction_tests;
#[cfg(test)]
mod poll_tests;
#[cfg(test)]
mod tests;

pub(crate) use blocking::{BlockingResult, run_blocking};
pub use jobs::{CompletedJob, JobHandle, has_running_notify, spawn_background, wait_completed};
pub(crate) use poll::{
    POLL_LIMIT_TEXT, has_live_notify_job, is_job_query, is_job_tool_name, poll_gate,
    poll_limit_hit, record_tool_call, reset_poll_count,
};
pub use tail::take_completed;

/// Puts a shell child in its own process group so job kill owns the
/// whole tree: Unix `process_group(0)`, Windows `CREATE_NEW_PROCESS_GROUP`
/// (job kill there is `taskkill /T`, see process::kill_job).
pub(super) fn new_process_group(cmd: &mut std::process::Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0000_0200);
    }
}
pub use process::{bash_tail_for_owner, kill_bash_for_owner, process};

/// Mirror a bash job lifecycle node into the unified kernel jobs registry.
pub(super) fn mirror_job_registered(id: &str, owner: Option<&str>, command: &str, notify: bool) {
    crate::kernel::jobs::register(crate::kernel::jobs::JobSpec {
        id: id.to_owned(),
        kind: crate::kernel::jobs::JobKind::Bash,
        state: crate::kernel::jobs::JobState::Running,
        name: jobs::first_line(command).to_owned(),
        notify,
        owner_sid: owner.unwrap_or_default().to_owned(),
        timeout_ms: None,
    });
}

pub(super) fn mirror_job_finished(id: &str, code: i32, killed: bool) {
    crate::kernel::jobs::set_exit_code(id, code);
    if killed {
        if crate::kernel::jobs::transition(id, crate::kernel::jobs::JobState::Cancelled) {
            crate::kernel::jobs::set_outcome(id, crate::kernel::jobs::JobOutcome::Killed);
        }
    } else if crate::kernel::jobs::transition(id, crate::kernel::jobs::JobState::Done) {
        crate::kernel::jobs::set_outcome(id, crate::kernel::jobs::JobOutcome::Ok);
    }
    crate::kernel::jobs::notify_completion();
}

pub(super) fn mirror_job_removed(id: &str) {
    crate::kernel::jobs::remove(id);
}
