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

#[cfg(test)]
mod tests;

pub(crate) use blocking::{BlockingResult, run_blocking};
pub use jobs::{
    CompletedJob, JobHandle, has_running_notify, spawn_background, take_completed, wait_completed,
};
pub(crate) use poll::{poll_limit_hit, record_tool_call, reset_poll_count};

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
pub use process::process;
