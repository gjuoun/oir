//! Shell job settlement: background record_finished, the foreground
//! consumed-completion path (B4/S1), and the single-lock kill finish
//! dispatch (fix3 L3), split for the 300-line gate.

use std::sync::atomic::Ordering;

use super::jobs::{Job, JobStatus, registry};

fn apply_finish(
    job: &mut Job,
    id: &str,
    code: i32,
    killed_hint: bool,
    foreground: bool,
) -> ((bool, bool), bool, bool) {
    // L4: an already-terminal row is authoritative; late waiters must not
    // overwrite it.
    if job.status.is_finished() {
        let flags = (
            matches!(job.status, JobStatus::Killed { .. }),
            matches!(job.status, JobStatus::TimedOut { .. }),
        );
        return (flags, false, false);
    }
    let killed = killed_hint || job.kill_requested.load(Ordering::SeqCst);
    let timed_out = job.timed_out;
    let flags = (killed, timed_out);
    job.status = if timed_out {
        JobStatus::TimedOut { exit_code: code }
    } else if killed {
        JobStatus::Killed { exit_code: code }
    } else {
        JobStatus::Completed { exit_code: code }
    };
    let (state, outcome) = if timed_out {
        (
            crate::kernel::jobs::JobState::Cancelled,
            crate::kernel::jobs::JobOutcome::Timeout,
        )
    } else if killed {
        (
            crate::kernel::jobs::JobState::Cancelled,
            crate::kernel::jobs::JobOutcome::Killed,
        )
    } else {
        (
            crate::kernel::jobs::JobState::Done,
            crate::kernel::jobs::JobOutcome::Ok,
        )
    };
    if foreground {
        job.notified = true;
        crate::kernel::jobs::settle_bash(id, state, outcome, code, false, None);
        return (flags, true, false);
    }
    let notify_waiter = job.notify;
    let owner = job.owner.clone();
    // B1: settle under the shell lock (shell -> jobs order) so
    // `take_completed` cannot interleave between finished and note.
    crate::kernel::jobs::settle_bash(id, state, outcome, code, notify_waiter, owner.as_deref());
    (flags, true, notify_waiter)
}

pub(super) fn record_finished(id: &str, code: i32, killed: bool) -> (bool, bool) {
    let mut flags = (false, false);
    let mut changed = false;
    let mut notify_waiter = false;
    if let Ok(mut reg) = registry().lock()
        && let Some(job) = reg.jobs.iter_mut().find(|j| j.id == id)
    {
        (flags, changed, notify_waiter) = apply_finish(job, id, code, killed, false);
    }
    if changed {
        crate::kernel::jobs::notify_completion();
        if notify_waiter {
            super::tail::completion_notify().notify_waiters();
        }
    }
    flags
}

/// Foreground completion (B4/S1): under the same shell lock, mark the
/// row consumed (notified=true) and settle with notify=false (no
/// pending_wake, no broadcast), returning the authoritative flags.
pub(super) fn record_finished_foreground(id: &str, code: i32) -> (bool, bool) {
    let Ok(mut reg) = registry().lock() else {
        return (false, false);
    };
    let Some(job) = reg.jobs.iter_mut().find(|j| j.id == id) else {
        return (false, false);
    };
    let fg = job.foreground;
    apply_finish(job, id, code, false, fg).0
}

/// L3: after SIGKILL, dispatch in ONE shell lock using the CURRENT
/// job.foreground flag (a promote racing kill_group_sync now wins).
pub(super) fn finish_after_kill(id: &str, code: i32) -> (bool, bool) {
    let mut flags = (false, false);
    let mut changed = false;
    let mut notify_waiter = false;
    if let Ok(mut reg) = registry().lock()
        && let Some(job) = reg.jobs.iter_mut().find(|j| j.id == id)
    {
        let foreground = job.foreground;
        (flags, changed, notify_waiter) = apply_finish(job, id, code, true, foreground);
    }
    if changed {
        crate::kernel::jobs::notify_completion();
        if notify_waiter {
            super::tail::completion_notify().notify_waiters();
        }
    }
    flags
}
