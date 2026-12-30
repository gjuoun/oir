//! Pending-wake accounting (OIR-179 P3a Step 1): the single sampling
//! surface for "would a finished result wake the owner runner?"
//! across agent (jobs queue), bash (shell mirror) and peer queues.
//!
//! Lock order (never inverted): Sessions -> jobs; peer/shell may
//! only *record into* jobs (peer->jobs, shell->jobs). Code holding
//! the jobs lock must never take peer/shell/Sessions locks.
//! This module only touches the jobs registry lock.

use super::registry::{COMPLETED_PER_PARENT, Registry, is_live, lock};
use super::types::{CompletedAgent, WakeCheck};

pub(super) fn note_locked(reg: &mut Registry, job_id: &str, owner: &str) {
    let e = reg
        .pending_wake
        .entry(job_id.to_owned())
        .or_insert_with(|| (owner.to_owned(), 0));
    e.0 = owner.to_owned();
    e.1 = e.1.saturating_add(1);
}

pub(super) fn taken_locked(reg: &mut Registry, job_id: &str) {
    let Some(e) = reg.pending_wake.get_mut(job_id) else {
        return;
    };
    e.1 = e.1.saturating_sub(1);
    if e.1 == 0 {
        reg.pending_wake.remove(job_id);
    }
}

pub(super) fn drop_locked(reg: &mut Registry, job_id: &str) {
    reg.pending_wake.remove(job_id);
}

pub(super) fn drop_owner_locked(reg: &mut Registry, owner: &str) {
    reg.pending_wake.retain(|_, (o, _)| o != owner);
}

pub(super) fn push_capped(reg: &mut Registry, done: CompletedAgent) {
    let same = reg
        .completed
        .iter()
        .filter(|c| c.parent_sid == done.parent_sid)
        .count();
    if same >= COMPLETED_PER_PARENT
        && let Some(pos) = reg
            .completed
            .iter()
            .position(|c| c.parent_sid == done.parent_sid)
    {
        let evicted = reg.completed.remove(pos);
        if evicted.wake {
            taken_locked(reg, &evicted.job_id);
        }
    }
    if done.wake {
        note_locked(reg, &done.job_id, &done.parent_sid);
    }
    reg.completed.push(done);
}

/// Record one uninjected wake-report for `job_id` owned by `owner`.
/// `wake == false` (e.g. owner itself was stopped) records nothing.
pub fn note_pending_wake(job_id: &str, owner: &str, wake: bool) {
    if !wake || owner.is_empty() {
        return;
    }
    note_locked(&mut lock(), job_id, owner);
}

/// One wake-report was taken (injected); decrement its counter.
pub fn note_wake_taken(job_id: &str) {
    taken_locked(&mut lock(), job_id);
}

/// Drop all pending-wake accounting for a job row being removed.
pub fn drop_pending_wake(job_id: &str) {
    drop_locked(&mut lock(), job_id);
}

pub fn has_pending_wake(owner: &str) -> bool {
    lock()
        .pending_wake
        .values()
        .any(|(o, n)| o == owner && *n > 0)
}

/// Owners with at least one pending wake report (deduped, sorted).
///
/// Invariant (OIR-184): a pending wake's owner always has a live
/// runner holding it (waiting in place or injecting at the next
/// step boundary). "Pending wake but no runner" is a bug, not a
/// state to recover from: nothing resurrects a runner for it; the
/// result is injected when the owner next resumes with oir -s.
pub fn pending_wake_owners() -> Vec<String> {
    let reg = lock();
    let mut owners: Vec<String> = reg
        .pending_wake
        .values()
        .filter(|(_, n)| *n > 0)
        .map(|(o, _)| o.clone())
        .collect();
    owners.sort();
    owners.dedup();
    owners
}

/// Live wake-capable job for owner: queued/running and notify != false.
pub fn has_live_wake_job(owner: &str) -> bool {
    lock()
        .jobs
        .values()
        .any(|e| e.owner_sid == owner && e.notify && is_live(e.state))
}

/// One-lock sampling: pending wake first, then live jobs, else quiescent.
pub fn wake_state(owner: &str) -> WakeCheck {
    let reg = lock();
    if reg.pending_wake.values().any(|(o, n)| o == owner && *n > 0) {
        return WakeCheck::PendingWake;
    }
    if reg
        .jobs
        .values()
        .any(|e| e.owner_sid == owner && e.notify && is_live(e.state))
    {
        return WakeCheck::LiveJobs;
    }
    WakeCheck::Quiescent
}

#[cfg(test)]
mod tests {
    use super::super::registry::{register, remove, transition};
    use super::super::settle::{prepend_completed, settle_agent, take_completed};
    use super::super::types::{CompletedAgent, JobKind, JobOutcome, JobSpec, JobState};
    use super::*;
    use crate::kernel::llm::Usage;
    fn spec(id: &str, owner: &str, notify: bool) -> JobSpec {
        JobSpec {
            id: id.to_owned(),
            kind: JobKind::Agent,
            state: JobState::Queued,
            name: String::new(),
            notify,
            owner_sid: owner.to_owned(),
            timeout_ms: None,
        }
    }
    fn done(parent: &str, job: &str, wake: bool) -> CompletedAgent {
        CompletedAgent {
            parent_sid: parent.to_owned(),
            job_id: job.to_owned(),
            template_name: String::new(),
            template_description: String::new(),
            status: "stop".to_owned(),
            name: String::new(),
            outcome: JobOutcome::Ok,
            content: "R".to_owned(),
            report_path: String::new(),
            usage: Usage::default(),
            wake,
        }
    }
    #[test]
    fn pending_wake_lifecycle() {
        let owner = "owner-wake-1";
        let _ = take_completed(owner);
        let id = "jobs-wake-1";
        drop_pending_wake(id);
        remove(id);
        assert!(register(spec(id, owner, true)));
        assert_eq!(wake_state(owner), WakeCheck::LiveJobs);
        assert!(settle_agent(
            id,
            JobState::Done,
            JobOutcome::Ok,
            "t".to_owned(),
            done(owner, id, true)
        ));
        assert_eq!(wake_state(owner), WakeCheck::PendingWake);
        assert!(has_pending_wake(owner));
        assert!(pending_wake_owners().iter().any(|o| o == owner));
        let taken = take_completed(owner);
        assert_eq!(taken.len(), 1);
        assert_eq!(
            wake_state(owner),
            WakeCheck::Quiescent,
            "take clears pending"
        );
        prepend_completed(taken);
        assert_eq!(
            wake_state(owner),
            WakeCheck::PendingWake,
            "prepend re-notes"
        );
        assert_eq!(take_completed(owner).len(), 1);
        assert_eq!(wake_state(owner), WakeCheck::Quiescent);
        remove(id);
    }
    #[test]
    fn wake_false_and_missing_row_and_remove() {
        let owner = "owner-wake-2";
        let _ = take_completed(owner);
        let id = "jobs-wake-2";
        remove(id);
        assert!(register(spec(id, owner, true)));
        assert!(transition(id, JobState::Running));
        assert!(settle_agent(
            id,
            JobState::Done,
            JobOutcome::Ok,
            "t".to_owned(),
            done(owner, id, false)
        ));
        assert_eq!(
            wake_state(owner),
            WakeCheck::Quiescent,
            "wake=false no pending"
        );
        let _ = take_completed(owner);
        // Missing row still enqueues + notes.
        let miss = "jobs-wake-missing";
        drop_pending_wake(miss);
        settle_agent(
            miss,
            JobState::Done,
            JobOutcome::Ok,
            "t".to_owned(),
            done(owner, miss, true),
        );
        assert_eq!(wake_state(owner), WakeCheck::PendingWake);
        drop_pending_wake(miss);
        let _ = take_completed(owner);
        // remove() drops pending.
        let id2 = "jobs-wake-3";
        remove(id2);
        assert!(register(spec(id2, owner, true)));
        note_pending_wake(id2, owner, true);
        assert_eq!(wake_state(owner), WakeCheck::PendingWake);
        remove(id2);
        assert_eq!(
            wake_state(owner),
            WakeCheck::Quiescent,
            "remove drops pending"
        );
        // Live notify=false row does not count as live wake job.
        let id3 = "jobs-wake-4";
        remove(id3);
        assert!(register(spec(id3, owner, false)));
        assert!(!has_live_wake_job(owner));
        assert_eq!(wake_state(owner), WakeCheck::Quiescent);
        remove(id3);
        remove(id);
    }
}
