//! Output-tail helpers for background shell jobs: last-N-lines
//! extraction, char-boundary clipping, and completed-job takeover.

use std::sync::OnceLock;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Instant;

use super::jobs::{CompletedJob, JobStatus, first_line, registry};

pub(super) fn tail_lines(text: &str, lines: usize) -> String {
    if lines == 0 {
        return String::new();
    }
    let all: Vec<&str> = text.lines().collect();
    let start = all.len().saturating_sub(lines);
    all[start..].join("\n")
}

pub(super) fn clip_chars(s: &str, max: usize) -> &str {
    match s.char_indices().nth(max) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

/// Completed-job output tail: last 50 lines, at most 6,000 chars.
pub(super) fn completed_tail(text: &str) -> String {
    let tail = tail_lines(text, 50);
    clip_chars(&tail, 6_000).to_owned()
}

pub fn take_completed(owner: Option<&str>) -> Vec<CompletedJob> {
    let mut reg = registry()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut done = Vec::new();
    for job in &mut reg.jobs {
        if job.notified || !job.notify || !job.status.is_finished() {
            continue;
        }
        let belongs = match owner {
            Some(want) => job.owner.as_deref() == Some(want),
            None => job.owner.is_none(),
        };
        if !belongs {
            continue;
        }
        job.notified = true;
        let text_bytes = job
            .output
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .text();
        let text = String::from_utf8_lossy(&text_bytes).into_owned();
        let outcome = match job.status {
            JobStatus::Killed { .. } => crate::kernel::jobs::JobOutcome::Killed,
            JobStatus::TimedOut { .. } => crate::kernel::jobs::JobOutcome::Timeout,
            JobStatus::Completed { .. } | JobStatus::Running => crate::kernel::jobs::JobOutcome::Ok,
        };
        done.push(CompletedJob {
            id: job.id.clone(),
            command: first_line(&job.command).to_string(),
            exit_code: job.status.exit_code(),
            status_label: job.status.label(),
            tail: completed_tail(&text),
            outcome,
        });
    }
    let taken_ids: Vec<String> = done.iter().map(|d| d.id.clone()).collect();
    // B1: account while still holding the shell lock (shell -> jobs), so
    // it cannot race ahead of the pending-wake note in
    // `record_finished` (which settles under the same shell lock).
    for id in &taken_ids {
        crate::kernel::jobs::note_wake_taken(id);
    }
    drop(reg);
    done
}

pub(super) fn completion_notify() -> &'static tokio::sync::Notify {
    static NOTIFY: OnceLock<tokio::sync::Notify> = OnceLock::new();
    NOTIFY.get_or_init(tokio::sync::Notify::new)
}

/// True when the session still has a running background job with notify=true.
pub fn has_running_notify(owner: &str) -> bool {
    let reg = registry()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reg.jobs
        .iter()
        .any(|job| job.notify && job.owner.as_deref() == Some(owner) && !job.status.is_finished())
}

/// Waits for any notify=true job owned by `owner` to finish.
pub async fn wait_completed(owner: &str) {
    loop {
        let notified = completion_notify().notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        let (running, ready) = {
            let reg = registry()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut running = false;
            let mut ready = false;
            for job in &reg.jobs {
                if !job.notify || job.owner.as_deref() != Some(owner) {
                    continue;
                }
                if job.status.is_finished() {
                    ready |= !job.notified;
                } else {
                    running = true;
                }
            }
            (running, ready)
        };
        if !running || ready {
            return;
        }
        notified.await;
    }
}

/// Kill the job's process group at its deadline if the row is still
/// Running, marking it timed out so the waiter settles Cancelled/Timeout.
pub(super) fn spawn_watchdog(id: String, deadline: Instant) {
    thread::spawn(move || {
        loop {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            thread::sleep((deadline - now).min(std::time::Duration::from_millis(50)));
            let running = registry().lock().is_ok_and(|reg| {
                reg.jobs
                    .iter()
                    .any(|j| j.id == id && matches!(j.status, JobStatus::Running))
            });
            if !running {
                return;
            }
        }
        timeout_job(&id);
    });
}

/// Mark a still-running job timed out and kill its process group.
/// An already-externally-killed job (kill_requested set under the shell
/// lock) loses the race so timeout never overrides kill (S1).
pub(super) fn timeout_job(id: &str) -> bool {
    let pid = {
        let Ok(mut reg) = registry().lock() else {
            return false;
        };
        let Some(job) = reg.jobs.iter_mut().find(|j| j.id == id) else {
            return false;
        };
        if !matches!(job.status, JobStatus::Running) || job.kill_requested.load(Ordering::SeqCst) {
            return false;
        }
        job.timed_out = true;
        job.kill_requested.store(true, Ordering::SeqCst);
        job.pid
    };
    super::blocking::kill_group_sync(pid);
    true
}

/// Promotion clears the foreground flag so later kills settle as background.
pub(super) fn mark_background(id: &str) {
    if let Ok(mut reg) = registry().lock()
        && let Some(job) = reg.jobs.iter_mut().find(|j| j.id == id)
    {
        job.foreground = false;
    }
}

/// Cascade teardown: discard every shell job's pending result owned by
/// owner; suppress_live also flips live rows to silent (B3).
pub fn discard_for_owner(owner: &str, suppress_live: bool) {
    let Ok(mut reg) = registry().lock() else {
        return;
    };
    for job in &mut reg.jobs {
        if job.owner.as_deref() != Some(owner) {
            continue;
        }
        if job.status.is_finished() || suppress_live {
            job.notified = true;
        }
        if suppress_live {
            job.notify = false;
        }
        crate::kernel::jobs::drop_pending_wake(&job.id);
    }
}

/// Discard one job's pending result (called for terminal rows in cascade).
pub fn discard_job(id: &str) {
    let Ok(mut reg) = registry().lock() else {
        return;
    };
    if let Some(job) = reg.jobs.iter_mut().find(|j| j.id == id) {
        job.notified = true;
        crate::kernel::jobs::drop_pending_wake(id);
    }
}

#[cfg(test)]
mod tests {
    use super::{clip_chars, tail_lines};

    #[test]
    fn tail_lines_cases() {
        assert_eq!(tail_lines("a\nb", 50), "a\nb");
        assert_eq!(tail_lines("a\nb\nc", 3), "a\nb\nc");
        assert_eq!(tail_lines("a\nb\nc", 2), "b\nc");
        assert_eq!(tail_lines("a\nb", 0), "");
        assert_eq!(tail_lines("", 5), "");
    }

    #[test]
    fn clip_chars_respects_boundaries() {
        assert_eq!(clip_chars("abc", 10), "abc");
        assert_eq!(clip_chars("abc", 2), "ab");
        // Multi-byte chars are never split: 3 chars of \u{哨}\u{兵}x clipped to 2.
        assert_eq!(clip_chars("哨兵x", 2).chars().count(), 2);
        let long = "x".repeat(7_000);
        assert_eq!(clip_chars(&long, 6_000).chars().count(), 6_000);
    }
}
