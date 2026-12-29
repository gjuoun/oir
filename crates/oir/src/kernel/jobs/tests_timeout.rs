//! Timeout plumbing (OIR-180 Step 1): deadline_of from started +
//! timeout_ms, claim clearing, and producer backfill via set_timeout_ms.

use super::*;
use std::time::{Duration, Instant};

fn spec(id: &str, owner: &str, timeout_ms: Option<u64>) -> JobSpec {
    JobSpec {
        id: id.to_owned(),
        kind: JobKind::Agent,
        state: JobState::Queued,
        name: String::new(),
        notify: true,
        owner_sid: owner.to_owned(),
        timeout_ms,
    }
}

#[test]
fn register_with_timeout_sets_deadline_from_started() {
    let id = "jobs-timeout-deadline-1";
    remove(id);
    let before = Instant::now();
    assert!(register(spec(id, "owner-to-1", Some(250))));
    let after = Instant::now();
    assert_eq!(get(id).expect("row").timeout_ms, Some(250));
    let deadline = deadline_of(id).expect("deadline");
    assert!(deadline >= before + Duration::from_millis(250));
    assert!(deadline <= after + Duration::from_millis(250));
    remove(id);
}

#[test]
fn claim_clears_and_backfill_restores_timeout() {
    let id = "jobs-timeout-claim-1";
    remove(id);
    let _ = take_completed("owner-to-2");
    assert!(register(spec(id, "owner-to-2", Some(5000))));
    assert!(transition(id, JobState::Done));
    let before = Instant::now();
    assert_eq!(
        claim(id, "owner-to-2", JobKind::Agent),
        ClaimOutcome::Claimed(JobState::Done)
    );
    let after = Instant::now();
    assert_eq!(get(id).expect("claimed").timeout_ms, None);
    assert_eq!(deadline_of(id), None, "claimed row has no deadline");
    set_timeout_ms(id, "owner-to-2", Some(300));
    let deadline = deadline_of(id).expect("backfilled deadline");
    assert!(deadline >= before + Duration::from_millis(300));
    assert!(deadline <= after + Duration::from_millis(300));
    assert_eq!(get(id).expect("backfilled").timeout_ms, Some(300));
    // Clearing via None removes the deadline again.
    set_timeout_ms(id, "owner-to-2", None);
    assert_eq!(deadline_of(id), None);
    remove(id);
}

#[test]
fn foreign_owner_and_missing_row_are_noops() {
    let id = "jobs-timeout-foreign-1";
    remove(id);
    assert!(register(spec(id, "owner-to-3", Some(1000))));
    set_timeout_ms(id, "other-owner", Some(1));
    assert_eq!(get(id).expect("row").timeout_ms, Some(1000));
    set_timeout_ms(id, "other-owner", None);
    assert_eq!(get(id).expect("row").timeout_ms, Some(1000));
    let missing = "jobs-timeout-missing-1";
    remove(missing);
    set_timeout_ms(missing, "owner-to-3", Some(1));
    assert_eq!(deadline_of(missing), None);
    remove(id);
}

fn done(parent: &str, job: &str, content: &str) -> CompletedAgent {
    CompletedAgent {
        parent_sid: parent.to_owned(),
        job_id: job.to_owned(),
        template_name: "worker".to_owned(),
        template_description: "test".to_owned(),
        status: "cancelled".to_owned(),
        name: String::new(),
        outcome: JobOutcome::Timeout,
        content: content.to_owned(),
        report_path: String::new(),
        usage: crate::kernel::llm::Usage::default(),
        wake: true,
    }
}

#[test]
fn huge_timeout_deadline_is_none() {
    let id = "jobs-timeout-huge-1";
    remove(id);
    assert!(!valid_timeout_ms(u64::MAX));
    assert!(register(spec(id, "owner-huge", Some(u64::MAX))));
    assert_eq!(deadline_of(id), None);
    remove(id);
}

#[test]
fn timeout_claim_and_external_cancel_race_atomically() {
    let id = "jobs-timeout-race-1";
    remove(id);
    assert!(register(spec(id, "owner-race", Some(1000))));
    let deadline = deadline_of(id).expect("deadline");
    set_cancel(id, tokio_util::sync::CancellationToken::new());
    let token = mark_cancelled(id).expect("live cancel token");
    token.cancel();
    let flag = std::sync::atomic::AtomicBool::new(false);
    assert!(
        !claim_timeout(id, "owner-race", deadline, &flag),
        "cancel wins"
    );
    assert!(!flag.load(std::sync::atomic::Ordering::SeqCst));
    remove(id);
    let id2 = "jobs-timeout-race-2";
    remove(id2);
    assert!(register(spec(id2, "owner-race", Some(1000))));
    let d2 = deadline_of(id2).expect("deadline");
    let flag2 = std::sync::atomic::AtomicBool::new(false);
    assert!(
        claim_timeout(id2, "owner-race", d2, &flag2),
        "first timeout claim"
    );
    assert!(flag2.load(std::sync::atomic::Ordering::SeqCst));
    assert!(
        !claim_timeout(id2, "owner-race", d2, &flag2),
        "second claim no-op"
    );
    assert!(crate::kernel::jobs::mark_cancelled(id2).is_none());
    remove(id2);
}

#[test]
fn discard_if_live_keeps_terminal_report() {
    let id = "jobs-discard-terminal-1";
    let parent = "owner-discard-parent";
    remove(id);
    let _ = take_completed(parent);
    assert!(register(spec(id, parent, None)));
    enqueue_completed(done(parent, id, "STALE"));
    assert!(has_pending_wake(parent));
    assert!(discard_completed_if_live(id), "live stale report dropped");
    assert!(!has_pending_wake(parent));
    let _ = take_completed(parent);
    assert!(settle_agent(
        id,
        JobState::Cancelled,
        JobOutcome::Timeout,
        "t".to_owned(),
        done(parent, id, "FINAL")
    ));
    assert!(!discard_completed_if_live(id), "terminal report kept");
    let taken = take_completed(parent);
    assert_eq!(taken.len(), 1);
    assert_eq!(taken[0].content, "FINAL");
    remove(id);
}

#[test]
fn discard_if_live_only_touches_agent_kind() {
    let id = "jobs-discard-peer-kind";
    let parent = "owner-discard-peer";
    remove(id);
    let _ = crate::kernel::jobs::take_completed(parent);
    assert!(register(JobSpec {
        id: id.to_owned(),
        kind: JobKind::Peer,
        state: JobState::Running,
        name: String::new(),
        notify: true,
        owner_sid: parent.to_owned(),
        timeout_ms: None,
    }));
    crate::kernel::jobs::note_pending_wake(id, parent, true);
    assert!(!discard_completed_if_live(id), "peer rows keep their wake");
    assert!(has_pending_wake(parent));
    remove(id);
}
