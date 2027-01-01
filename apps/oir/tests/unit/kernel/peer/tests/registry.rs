//! Registry bounds: per-parent completed cap and LRU idle eviction.
use super::super::job::{
    CompletedPeer, JobEntry, Registry, evict_idle, lock_registry, mirror_cancelled,
    mirror_registered, mirror_settled, peer_outcome, push_completed,
};
use super::super::job_ops::PeerCtx;
use super::super::job_report::{inject_completed_peer, take_completed};
use super::super::job_start::reserve_job;
use super::{completed_peer, record_path};
use crate::kernel::jobs::{
    JobKind, JobOutcome, JobSpec, JobState, WakeCheck, drop_pending_wake, get, get_for_owner,
    note_wake_taken, register, remove, wake_state,
};
use crate::kernel::store::Store;
fn done(parent: &str, job: &str) -> CompletedPeer {
    completed_peer(parent, job, "deep", "", "")
}
fn entry(parent: &str, running: bool, touched: u64) -> JobEntry {
    JobEntry {
        peer: "deep".to_owned(),
        name: String::new(),
        parent_sid: parent.to_owned(),
        session: None,
        steer: None,
        running,
        cancel: None,
        queue: Vec::new(),
        touched,
        generation: 0,
        timed_out: false,
        watcher_done: None,
        settling: false,
    }
}
#[test]
fn completed_cap_is_per_parent_session() {
    let mut reg = Registry::default();
    for i in 0..70 {
        push_completed(&mut reg, done("p1", &format!("j{i}")));
    }
    push_completed(&mut reg, done("p2", "keep"));
    let __c1 = reg.completed.iter().filter(|c| c.parent_sid == "p1");
    let p1: Vec<_> = __c1.collect();
    assert_eq!(p1.len(), 64);
    assert_eq!(p1.first().unwrap().job_id, "j6");
    assert!(
        reg.completed
            .iter()
            .any(|c| c.parent_sid == "p2" && c.job_id == "keep")
    );
    let mut reg = Registry::default();
    for i in 0..511u64 {
        reg.jobs.insert(format!("j{i}"), entry("p", false, i));
    }
    reg.jobs.insert("live".to_owned(), entry("p", true, 0));
    let evicted = evict_idle(&mut reg);
    assert_eq!(evicted.len(), 1);
    assert_eq!(reg.jobs.len(), 511);
    assert!(!reg.jobs.contains_key("j0"), "oldest idle entry evicted");
    assert!(reg.jobs.contains_key("live"), "running entry kept");
    assert!(reg.jobs.contains_key("j510"));
    for (status, expected) in [
        ("completed", JobOutcome::Ok),
        ("", JobOutcome::Ok),
        ("end_turn", JobOutcome::Ok),
        ("max_tokens", JobOutcome::MaxTokens),
        ("cancelled", JobOutcome::Killed),
        ("error", JobOutcome::Error),
        ("max_turn_requests", JobOutcome::Error),
        ("refusal", JobOutcome::Error),
    ] {
        assert_eq!(peer_outcome(status), expected, "status {status:?}");
    }
    let job = "peer-mirror-row-1";
    remove(job);
    mirror_registered(job, "parent-mirror", "");
    let detail = get(job).expect("mirrored row");
    assert_eq!(detail.kind, JobKind::Peer);
    assert_eq!(detail.state, JobState::Running);
    assert_eq!(detail.owner_sid, "parent-mirror");
    let has_transcript = detail
        .transcript
        .as_deref()
        .is_some_and(|t| t.contains("transcript"));
    assert!(has_transcript);
    mirror_settled(job, "completed");
    let detail = get(job).expect("settled row");
    assert_eq!(detail.state, JobState::Done);
    assert_eq!(detail.outcome, Some(JobOutcome::Ok));
    // Continue re-enters running with a fresh row; a cancelled turn settles cancelled.
    mirror_registered(job, "parent-mirror", "");
    mirror_settled(job, "cancelled");
    let detail = get(job).expect("cancelled row");
    assert_eq!(detail.state, JobState::Cancelled);
    assert_eq!(detail.outcome, Some(JobOutcome::Killed));
    mirror_cancelled(job, JobOutcome::Error);
    let detail = get(job).expect("row after late cancel");
    let __m = "terminal outcome not overwritten";
    assert_eq!(detail.outcome, Some(JobOutcome::Killed), "{__m}");
    remove(job);
    let store = Store::open(record_path("peer-queued-db")).expect("store");
    let ctx = PeerCtx {
        store,
        parent_sid: "parent-queued".to_owned(),
        cwd: std::path::PathBuf::from("/tmp"),
        templates: std::sync::Arc::new(Vec::new()),
        errors: std::sync::Arc::new(Vec::new()),
        max_parallel: 4,
    };
    let job = "peer-queued-row-1";
    remove(job);
    let cancel = tokio_util::sync::CancellationToken::new();
    reserve_job(&ctx, job, "agy", "", &cancel, None).expect("reserve");
    let row = get(job).expect("queued row");
    assert_eq!(row.state, JobState::Queued);
    mirror_registered(job, "parent-queued", "");
    let row = get(job).expect("running row");
    assert_eq!(row.state, JobState::Running);
    let has_transcript = row
        .transcript
        .as_deref()
        .is_some_and(|t| t.contains("transcript"));
    assert!(has_transcript, "{row:?}");
    lock_registry().jobs.remove(job);
    remove(job);
    let job = "peer-mirror-queued-1";
    remove(job);
    let queued = || {
        register(JobSpec {
            id: job.to_owned(),
            kind: JobKind::Peer,
            state: JobState::Queued,
            name: String::new(),
            notify: true,
            owner_sid: "parent-q".to_owned(),
            timeout_ms: None,
        })
    };
    queued();
    let d = get_for_owner("parent-q", job).expect("queued row");
    assert_eq!(d.state, JobState::Queued);
    assert!(get_for_owner("other", job).is_none());
    mirror_registered(job, "parent-q", "");
    let d = get(job).expect("running row");
    assert_eq!(d.state, JobState::Running, "queued raises to running");
    mirror_settled(job, "max_tokens");
    let d = get(job).expect("settled row");
    assert_eq!(d.outcome, Some(JobOutcome::MaxTokens));
    // failed start: Queued -> Cancelled/Error, no zombie Queued
    queued();
    mirror_cancelled(job, JobOutcome::Error);
    let d = get(job).expect("failed row");
    assert_eq!(d.state, JobState::Cancelled);
    assert_eq!(d.outcome, Some(JobOutcome::Error));
    remove(job);
}
#[test]
fn peer_kill_by_id_clears_queue_before_cancel() {
    let job = "peer-kill-clear-1";
    let token = tokio_util::sync::CancellationToken::new();
    {
        let mut reg = lock_registry();
        reg.jobs.remove(job);
        let mut e = entry("parent-kill", true, 1);
        e.queue = vec!["queued-steer".to_owned()];
        e.cancel = Some(token.clone());
        reg.jobs.insert(job.to_owned(), e);
    }
    let ack = crate::kernel::peer::kill_by_id("parent-kill", job).expect("kill");
    assert!(ack.contains("cancelled"), "{ack}");
    assert!(token.is_cancelled(), "token cancelled");
    let reg = lock_registry();
    let e = reg.jobs.get(job).expect("entry kept");
    assert!(e.queue.is_empty(), "fallback queue cleared on kill");
    assert!(e.steer.is_none(), "steer handle cleared on kill");
    drop(reg);
    lock_registry().jobs.remove(job);
    let parent = "parent-wake-peer-1";
    let job = "peer-wake-job-1";
    drop_pending_wake(job);
    let _ = take_completed(parent);
    push_wake(parent, job);
    assert_eq!(wake_state(parent), WakeCheck::PendingWake);
    let rounds = take_completed(parent);
    assert_eq!(rounds.len(), 1);
    assert_eq!(wake_state(parent), WakeCheck::Quiescent, "take clears");
    // Failed inject (parent session missing in store) requeues + re-notes.
    push_wake(parent, job);
    assert_eq!(wake_state(parent), WakeCheck::PendingWake);
    let store = Store::open(record_path("peer-wake-db")).expect("store");
    let res = inject_completed_peer(&store, parent);
    let __a = res.is_err();
    assert!(__a, "missing parent session inject must fail: {res:?}");
    let __a = wake_state(parent);
    assert_eq!(__a, WakeCheck::PendingWake, "requeue re-notes");
    let _ = take_completed(parent);
    assert_eq!(wake_state(parent), WakeCheck::Quiescent);
    // Logged (r2/B2): several rounds of the SAME job_id requeued by
    // one failed inject must re-note every round (count conserved),
    // not just the first.
    for _ in 0..3 {
        push_wake(parent, job);
    }
    assert_eq!(wake_state(parent), WakeCheck::PendingWake);
    let __a = inject_completed_peer(&store, parent).is_err();
    assert!(__a, "still fails");
    let __a = wake_state(parent);
    assert_eq!(__a, WakeCheck::PendingWake, "requeue re-notes");
    note_wake_taken(job);
    let __m = "count is 3 rounds, one take leaves 2";
    assert_eq!(wake_state(parent), WakeCheck::PendingWake, "{__m}");
    assert_eq!(take_completed(parent).len(), 3, "all rounds requeued");
    drop_pending_wake(job);
    assert_eq!(wake_state(parent), WakeCheck::Quiescent);
}
fn push_wake(parent: &str, job: &str) {
    let mut d = done(parent, job);
    d.wake = true;
    push_completed(&mut lock_registry(), d);
}
