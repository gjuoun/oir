//! Timeout plumbing (OIR-180 Step 1): deadline_of from started +
//! timeout_ms, claim clearing, and producer backfill via set_timeout_ms.
use super::tests::{job_spec, settle_cancelled};
use super::*;
use std::time::{Duration, Instant};
fn spec(id: &str, owner: &str, timeout_ms: Option<u64>) -> JobSpec {
    job_spec(
        id,
        JobKind::Agent,
        JobState::Queued,
        owner,
        true,
        timeout_ms,
    )
}
fn assert_deadline(id: &str, before: Instant, after: Instant, ms: u64) {
    let deadline = deadline_of(id).expect("deadline");
    let __a = deadline >= before + Duration::from_millis(ms);
    assert!(__a, "{deadline:?}");
    let __a = deadline <= after + Duration::from_millis(ms);
    assert!(__a, "{deadline:?}");
}
#[test]
fn jobs_timeout_cases() {
    let id = "jobs-timeout-deadline-1";
    remove(id);
    let before = Instant::now();
    assert!(register(spec(id, "owner-to-1", Some(250))));
    let after = Instant::now();
    assert_eq!(get(id).expect("row").timeout_ms, Some(250));
    assert_deadline(id, before, after, 250);
    remove(id);
    let (id, owner) = ("jobs-timeout-claim-1", "owner-to-2");
    remove(id);
    let _ = take_completed(owner);
    assert!(register(spec(id, owner, Some(5000))));
    assert!(transition(id, JobState::Done));
    let before = Instant::now();
    let __a = claim(id, owner, JobKind::Agent);
    assert_eq!(__a, ClaimOutcome::Claimed(JobState::Done));
    let after = Instant::now();
    assert_eq!(get(id).expect("claimed").timeout_ms, None);
    assert_eq!(deadline_of(id), None, "claimed row has no deadline");
    set_timeout_ms(id, owner, Some(300));
    assert_deadline(id, before, after, 300);
    assert_eq!(get(id).expect("backfilled").timeout_ms, Some(300));
    // Clearing via None removes the deadline again.
    set_timeout_ms(id, owner, None);
    assert_eq!(deadline_of(id), None);
    remove(id);
    let id = "jobs-timeout-foreign-1";
    remove(id);
    assert!(register(spec(id, "owner-to-3", Some(1000))));
    for timeout in [Some(1), None] {
        set_timeout_ms(id, "other-owner", timeout);
        assert_eq!(get(id).expect("row").timeout_ms, Some(1000), "{timeout:?}");
    }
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
    let id = "jobs-timeout-race-1";
    remove(id);
    assert!(register(spec(id, "owner-race", Some(1000))));
    let deadline = deadline_of(id).expect("deadline");
    set_cancel(id, tokio_util::sync::CancellationToken::new());
    let token = mark_cancelled(id).expect("live cancel token");
    token.cancel();
    let flag = std::sync::atomic::AtomicBool::new(false);
    let __a = !claim_timeout(id, "owner-race", deadline, &flag);
    assert!(__a, "cancel wins");
    assert!(!flag.load(std::sync::atomic::Ordering::SeqCst));
    remove(id);
    let id2 = "jobs-timeout-race-2";
    remove(id2);
    assert!(register(spec(id2, "owner-race", Some(1000))));
    let d2 = deadline_of(id2).expect("deadline");
    let flag2 = std::sync::atomic::AtomicBool::new(false);
    let __a = claim_timeout(id2, "owner-race", d2, &flag2);
    assert!(__a, "first timeout claim");
    assert!(flag2.load(std::sync::atomic::Ordering::SeqCst));
    let __a = !claim_timeout(id2, "owner-race", d2, &flag2);
    assert!(__a, "second claim no-op");
    assert!(crate::kernel::jobs::mark_cancelled(id2).is_none());
    remove(id2);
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
    assert!(settle_cancelled(
        id,
        JobOutcome::Timeout,
        "t",
        done(parent, id, "FINAL")
    ));
    assert!(!discard_completed_if_live(id), "terminal report kept");
    let reports = take_completed(parent);
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].content, "FINAL");
    remove(id);
    let id = "jobs-discard-peer-kind";
    let parent = "owner-discard-peer";
    remove(id);
    let _ = crate::kernel::jobs::take_completed(parent);
    assert!(register(job_spec(
        id,
        JobKind::Peer,
        JobState::Running,
        parent,
        true,
        None
    )));
    crate::kernel::jobs::note_pending_wake(id, parent, true);
    assert!(!discard_completed_if_live(id), "peer rows keep their wake");
    assert!(has_pending_wake(parent));
    remove(id);
}
