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
mod finish;
mod jobs;
mod poll;
mod process;
mod tail;

#[cfg(test)]
#[path = "../../../tests/unit/tools/shell/eviction_tests.rs"]
mod eviction_tests;
#[cfg(test)]
#[path = "../../../tests/unit/tools/shell/poll_tests.rs"]
mod poll_tests;
#[cfg(test)]
#[path = "../../../tests/unit/tools/shell/tests.rs"]
mod tests;
#[cfg(test)]
#[path = "../../../tests/unit/tools/shell/timeout_tests.rs"]
mod timeout_tests;

pub(crate) use blocking::{BlockingResult, run_blocking};
pub use jobs::{CompletedJob, JobHandle, spawn_background, spawn_background_with_timeout};
pub(crate) use poll::{
    POLL_LIMIT_TEXT, has_live_notify_job, is_job_query, is_job_tool_name, poll_gate,
    poll_limit_hit, record_tool_call, reset_poll_count,
};
pub use tail::{
    discard_for_owner, discard_job, has_running_notify, tail_lines, take_completed, wait_completed,
};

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
pub use process::{
    bash_tail_for_owner, kill_all_live_bash, kill_bash_for_owner, kill_for_owner, process,
};

/// Kill the whole process group rooted at `pid` (Unix `kill -s KILL`;
/// Windows `taskkill /T`). False when no signal could be delivered.
pub(crate) async fn kill_process_group(pid: u32) -> bool {
    #[cfg(unix)]
    {
        let target = format!("-{pid}");
        tokio::process::Command::new("kill")
            .args(["-s", "KILL", "--", &target])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .await
            .is_ok_and(|status| status.success())
    }
    #[cfg(windows)]
    {
        tokio::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .await
            .is_ok_and(|status| status.success())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        false
    }
}

/// Mirror a bash job lifecycle node into the unified kernel jobs registry.
pub(super) fn mirror_job_registered(
    id: &str,
    owner: Option<&str>,
    command: &str,
    notify: bool,
    timeout_ms: Option<u64>,
) -> bool {
    let owner_sid = owner.unwrap_or_default();
    crate::kernel::jobs::register(crate::kernel::jobs::JobSpec {
        id: id.to_owned(),
        kind: crate::kernel::jobs::JobKind::Bash,
        state: crate::kernel::jobs::JobState::Running,
        name: jobs::first_line(command).to_owned(),
        notify,
        owner_sid: owner_sid.to_owned(),
        timeout_ms,
    })
}

pub(super) fn mirror_job_removed(id: &str) {
    crate::kernel::jobs::remove(id);
}
