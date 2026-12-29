//! Atomic continue-claim, single-lock agent settle, and completed
//! queue care (B1/B2/L2/L3; split from registry for the 300-line gate).

use super::registry::{COMPLETED_PER_PARENT, is_live, lock};
use super::types::{ClaimOutcome, CompletedAgent, JobKind, JobOutcome, JobState, WaitState};
use super::wake::push_capped;
use std::sync::OnceLock;
use std::time::Instant;

/// Atomically claim a terminal row for a continue run: the row goes
/// terminal -> Queued under this one lock before any await, so a
/// concurrent continue of the same job sees Active (B1). Carries
/// the prior terminal state so the caller can release_claim when
/// slot-wait or session preparation aborts before submit.
pub fn claim(id: &str, owner_sid: &str, kind: JobKind) -> ClaimOutcome {
    let mut reg = lock();
    if super::timeout::owner_stopped(owner_sid) {
        return ClaimOutcome::Missing;
    }
    let Some(entry) = reg.jobs.get_mut(id) else {
        return ClaimOutcome::Missing;
    };
    if entry.owner_sid != owner_sid || entry.kind != kind {
        return ClaimOutcome::Missing;
    }
    if is_live(entry.state) {
        return ClaimOutcome::Active;
    }
    let prior = entry.state;
    entry.state = JobState::Queued;
    entry.claimed = true;
    entry.started = Instant::now();
    entry.finished_elapsed_ms = None;
    entry.outcome = None;
    entry.transcript = None;
    entry.tail = String::new();
    entry.timeout_ms = None;
    entry.cancel = None;
    entry.steer = None;
    entry.cancelled = false;
    entry.timeout_fired = false;
    ClaimOutcome::Claimed(prior)
}

/// Undo a claim whose run never reached submit (slot wait or
/// prepare aborted): restore the prior terminal state.
pub fn release_claim(id: &str, prior: JobState) {
    let mut reg = lock();
    if let Some(entry) = reg.jobs.get_mut(id)
        && entry.claimed
        && entry.state == JobState::Queued
    {
        entry.state = prior;
        entry.claimed = false;
        entry.finished_elapsed_ms =
            Some(u64::try_from(entry.started.elapsed().as_millis()).unwrap_or(u64::MAX));
    }
}

/// Adopt a claimed row at submit time: clears the claim flag once.
/// Returns false when the row is not a claimed Queued row.
pub fn take_claim(id: &str) -> bool {
    let mut reg = lock();
    match reg.jobs.get_mut(id) {
        Some(entry) if entry.claimed && entry.state == JobState::Queued => {
            entry.claimed = false;
            true
        }
        _ => false,
    }
}

/// Settle an agent job and enqueue its report under ONE lock (B2):
/// transition to the terminal state, outcome and transcript land in
/// the same critical section as the completed-report push, so a
/// parent sampling wait_state can never observe Idle between the
/// transition and the report. Any non-terminal state settles
/// (Queued included, B1). An already-terminal row is not settled or
/// re-reported twice; a missing row still enqueues the report.
/// Returns whether the row transitioned.
pub fn settle_agent(
    id: &str,
    state: JobState,
    outcome: JobOutcome,
    transcript: String,
    mut done: CompletedAgent,
) -> bool {
    let mut reg = lock();
    match reg.jobs.get_mut(id) {
        Some(entry) if is_live(entry.state) => {
            entry.state = state;
            entry.claimed = false;
            entry.finished_elapsed_ms =
                Some(u64::try_from(entry.started.elapsed().as_millis()).unwrap_or(u64::MAX));
            entry.outcome = Some(outcome);
            entry.transcript = Some(transcript);
            entry.cancel = None;
            entry.steer = None;
            // S1: linearize the wake stamp with the stopped-owner gate in
            // the same jobs lock (None branch intentionally untouched).
            done.wake &= !super::timeout::owner_stopped(&done.parent_sid);
            push_capped(&mut reg, done);
            true
        }
        Some(_) => false,
        None => {
            push_capped(&mut reg, done);
            false
        }
    }
}

/// Settle a bash job under ONE lock (OIR-179 B1): exit code,
/// terminal transition, outcome and the pending-wake note land in
/// the same critical section, so a sampler can never observe a
/// fake Quiescent between the transition and the note, and a
/// concurrent `take_completed` holding the shell lock either runs
/// entirely before this (job not finished yet) or after it
/// (pending already noted, so its taken-decrement lands). The
/// caller holds the shell lock (shell -> jobs order) and notifies
/// after releasing it. An empty owner never records pending wake
/// (L4). Returns whether the row transitioned.
pub fn settle_bash(
    id: &str,
    state: JobState,
    outcome: JobOutcome,
    code: i32,
    notify: bool,
    owner: Option<&str>,
) -> bool {
    let mut reg = lock();
    match reg.jobs.get_mut(id) {
        Some(entry) if is_live(entry.state) => {
            entry.state = state;
            entry.claimed = false;
            entry.finished_elapsed_ms =
                Some(u64::try_from(entry.started.elapsed().as_millis()).unwrap_or(u64::MAX));
            entry.outcome = Some(outcome);
            entry.exit_code = Some(code);
            entry.cancel = None;
            entry.steer = None;
            if notify && let Some(owner) = owner.filter(|o| !o.is_empty()) {
                super::wake::note_locked(&mut reg, id, owner);
            }
            true
        }
        _ => false,
    }
}

/// True when this owner has a queued/running notify job of kind.
pub fn has_live_notify(owner_sid: &str, kind: JobKind) -> bool {
    lock()
        .jobs
        .values()
        .any(|e| e.owner_sid == owner_sid && e.kind == kind && e.notify && is_live(e.state))
}

/// Put reports back at the front of the completed queue (store-append
/// retry, L3), preserving their relative order.
pub fn prepend_completed(rest: Vec<CompletedAgent>) {
    if rest.is_empty() {
        return;
    }
    let mut reg = lock();
    for d in &rest {
        if d.wake {
            super::wake::note_locked(&mut reg, &d.job_id, &d.parent_sid);
        }
    }
    let parents: Vec<String> = rest.iter().map(|d| d.parent_sid.clone()).collect();
    reg.completed.splice(0..0, rest);
    for parent in parents {
        while reg
            .completed
            .iter()
            .filter(|c| c.parent_sid == parent)
            .count()
            > COMPLETED_PER_PARENT
            && let Some(pos) = reg.completed.iter().position(|c| c.parent_sid == parent)
        {
            let evicted = reg.completed.remove(pos);
            if evicted.wake {
                super::wake::taken_locked(&mut reg, &evicted.job_id);
            }
        }
    }
}

/// Drop stale uninjected completed reports for job_id ONLY while its row
/// is live; a terminal row's report is never deleted (B2).
pub fn discard_completed_if_live(job_id: &str) -> bool {
    let mut reg = lock();
    if !reg
        .jobs
        .get(job_id)
        .is_some_and(|e| e.kind == JobKind::Agent && is_live(e.state))
    {
        return false;
    }
    let before = reg.completed.len();
    reg.completed.retain(|c| c.job_id != job_id);
    super::wake::drop_locked(&mut reg, job_id);
    reg.completed.len() < before
}

/// Drop every uninjected report destined to a torn-down parent plus its
/// pending wake accounting (covers terminal child rows too, B3).
pub fn discard_for_parent(parent_sid: &str) -> usize {
    let mut reg = lock();
    let removed: Vec<String> = reg
        .completed
        .iter()
        .filter(|c| c.parent_sid == parent_sid)
        .map(|c| c.job_id.clone())
        .collect();
    let count = removed.len();
    reg.completed.retain(|c| c.parent_sid != parent_sid);
    for id in &removed {
        super::wake::drop_locked(&mut reg, id);
    }
    super::wake::drop_owner_locked(&mut reg, parent_sid);
    count
}

/// Take all finished agent reports for one parent (each taken once).
pub fn take_completed(owner_sid: &str) -> Vec<CompletedAgent> {
    let mut reg = lock();
    let mut taken = Vec::new();
    let mut keep = Vec::new();
    for done in reg.completed.drain(..) {
        if done.parent_sid == owner_sid {
            taken.push(done);
        } else {
            keep.push(done);
        }
    }
    reg.completed = keep;
    for done in &taken {
        if done.wake {
            super::wake::taken_locked(&mut reg, &done.job_id);
        }
    }
    taken
}

/// One-lock snapshot: a settle landing mid-check cannot be missed when the
/// caller enabled the notify first.
pub fn wait_state(owner_sid: &str, kind: JobKind) -> WaitState {
    let reg = lock();
    if kind == JobKind::Agent && reg.completed.iter().any(|c| c.parent_sid == owner_sid) {
        return WaitState::Ready;
    }
    let running = reg.jobs.values().any(|e| {
        e.owner_sid == owner_sid
            && e.kind == kind
            && e.notify
            && matches!(e.state, JobState::Queued | JobState::Running)
    });
    if running {
        WaitState::Running
    } else {
        WaitState::Idle
    }
}

fn completion_notify() -> &'static tokio::sync::Notify {
    static NOTIFY: OnceLock<tokio::sync::Notify> = OnceLock::new();
    NOTIFY.get_or_init(tokio::sync::Notify::new)
}

/// Wake every waiter after a registry settle or completed-report enqueue.
pub fn notify_completion() {
    completion_notify().notify_waiters();
}

/// Notified on any registry settle; enable before awaiting (no permit stored).
pub fn completion_notified() -> tokio::sync::futures::Notified<'static> {
    completion_notify().notified()
}
