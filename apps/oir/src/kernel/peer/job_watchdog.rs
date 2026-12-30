//! Per-job timeout watcher for peer jobs (OIR-180 Steps 3 + 10):
//! sleeps to the registry deadline, marks the entry timed out, clears
//! queued steers and cancels the current turn token.

use tokio_util::sync::CancellationToken;

use super::job::lock_registry;

/// Arm the watcher for a job, cancelling/replacing any previous handle
/// instead of silently keeping a stale watcher (B2).
pub(super) fn arm(job_id: &str) {
    let done = CancellationToken::new();
    let old = {
        let mut reg = lock_registry();
        let Some(entry) = reg.jobs.get_mut(job_id) else {
            return;
        };
        entry.watcher_done.replace(done.clone())
    };
    if let Some(old) = old {
        old.cancel();
    }
    spawn_deadline_watcher(job_id.to_owned(), done);
}

/// Cancel and clear the job's watcher task handle.
pub(super) fn disarm(job_id: &str) {
    let done = lock_registry()
        .jobs
        .get_mut(job_id)
        .and_then(|e| e.watcher_done.take());
    if let Some(done) = done {
        done.cancel();
    }
}

fn spawn_deadline_watcher(job_id: String, watcher_done: CancellationToken) {
    let Some(deadline) = crate::kernel::jobs::deadline_of(&job_id) else {
        return;
    };
    let watch_generation = lock_registry().generation;
    tokio::spawn(async move {
        tokio::select! {
            () = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)) => {}
            () = watcher_done.cancelled() => return,
        }
        if crate::kernel::jobs::deadline_of(&job_id) != Some(deadline) {
            return;
        }
        if !matches!(
            crate::kernel::jobs::get(&job_id).map(|d| d.state),
            Some(crate::kernel::jobs::JobState::Queued | crate::kernel::jobs::JobState::Running)
        ) {
            return;
        }
        let mut reg = lock_registry();
        if reg.generation != watch_generation {
            return;
        }
        let Some(entry) = reg.jobs.get_mut(&job_id) else {
            return;
        };
        if entry.generation != watch_generation
            || !entry.running
            || entry.settling
            || entry.timed_out
        {
            return;
        }
        if entry
            .cancel
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            return;
        }
        entry.timed_out = true;
        entry.queue.clear();
        if let Some(token) = &entry.cancel {
            token.cancel();
        }
    });
}
