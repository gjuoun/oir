use super::super::registry::{register, remove, transition};
use super::super::settle::{prepend_completed, settle_agent, take_completed};
use super::super::tests::{job_spec, settle_done};
use super::super::types::{CompletedAgent, JobKind, JobOutcome, JobSpec, JobState};
use super::*;
fn spec(id: &str, owner: &str, notify: bool) -> JobSpec {
    job_spec(id, JobKind::Agent, JobState::Queued, owner, notify, None)
}
fn done(parent: &str, job: &str, wake: bool) -> CompletedAgent {
    let mut c = crate::kernel::mcp::tests::fixtures::completed_agent(parent, job, "R");
    c.template_name = String::new();
    c.template_description = String::new();
    c.status = "stop".to_owned();
    c.outcome = JobOutcome::Ok;
    c.wake = wake;
    c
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
    assert!(settle_done(id, JobOutcome::Ok, "t", done(owner, id, true)));
    assert_eq!(wake_state(owner), WakeCheck::PendingWake);
    assert!(has_pending_wake(owner));
    assert!(pending_wake_owners().iter().any(|o| o == owner));
    let taken = take_completed(owner);
    assert_eq!(taken.len(), 1);
    let __a = wake_state(owner);
    assert_eq!(__a, WakeCheck::Quiescent, "take clears pending");
    prepend_completed(taken);
    let __a = wake_state(owner);
    assert_eq!(__a, WakeCheck::PendingWake, "prepend re-notes");
    assert_eq!(take_completed(owner).len(), 1);
    assert_eq!(wake_state(owner), WakeCheck::Quiescent);
    remove(id);
    let owner = "owner-wake-2";
    let _ = take_completed(owner);
    let id = "jobs-wake-2";
    remove(id);
    assert!(register(spec(id, owner, true)));
    assert!(transition(id, JobState::Running));
    assert!(settle_done(id, JobOutcome::Ok, "t", done(owner, id, false)));
    let __a = wake_state(owner);
    assert_eq!(__a, WakeCheck::Quiescent, "wake=false no pending");
    let _ = take_completed(owner);
    // Missing row still enqueues + notes.
    let miss = "jobs-wake-missing";
    drop_pending_wake(miss);
    let __a0 = JobState::Done;
    let __a1 = JobOutcome::Ok;
    settle_agent(miss, __a0, __a1, "t".to_owned(), done(owner, miss, true));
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
    let __a = wake_state(owner);
    assert_eq!(__a, WakeCheck::Quiescent, "remove drops pending");
    // Live notify=false row does not count as live wake job.
    let id3 = "jobs-wake-4";
    remove(id3);
    assert!(register(spec(id3, owner, false)));
    assert!(!has_live_wake_job(owner));
    assert_eq!(wake_state(owner), WakeCheck::Quiescent);
    remove(id3);
    remove(id);
}
