use super::*;
use crate::kernel::llm::Usage;

fn spec(id: &str, kind: JobKind, owner: &str) -> JobSpec {
    JobSpec {
        id: id.to_owned(),
        kind,
        state: JobState::Queued,
        name: String::new(),
        notify: true,
        owner_sid: owner.to_owned(),
        timeout_ms: None,
    }
}

fn completed(parent: &str, job: &str) -> CompletedAgent {
    CompletedAgent {
        parent_sid: parent.to_owned(),
        job_id: job.to_owned(),
        template_name: "worker".to_owned(),
        template_description: "test worker".to_owned(),
        status: "stop".to_owned(),
        content: "REPORT".to_owned(),
        report_path: String::new(),
        usage: Usage::default(),
    }
}

#[test]
fn lifecycle_transitions_and_terminal_lock() {
    let id = "jobs-test-life-1";
    remove(id);
    register(spec(id, JobKind::Agent, "owner-life"));
    assert_eq!(get(id).expect("row").state, JobState::Queued);
    // Queued -> Done is the settle path for jobs that fail before
    // Running (B1); exercise it on a scratch row.
    let scratch = "jobs-test-life-0";
    remove(scratch);
    assert!(register(spec(scratch, JobKind::Agent, "owner-life")));
    assert!(transition(scratch, JobState::Done), "queued settle allowed");
    remove(scratch);
    assert!(transition(id, JobState::Running));
    assert!(transition(id, JobState::Done));
    assert!(
        !transition(id, JobState::Running),
        "terminal must not re-enter"
    );
    assert!(
        !transition(id, JobState::Cancelled),
        "terminal must not flip"
    );
    let row = get(id).expect("row");
    assert_eq!(row.state, JobState::Done);
    set_outcome(id, JobOutcome::Ok);
    set_transcript(id, "/tmp/transcript.jsonl".to_owned());
    set_tail(id, "tail line".to_owned());
    let detail = get(id).expect("detail");
    assert_eq!(detail.outcome, Some(JobOutcome::Ok));
    assert_eq!(detail.transcript.as_deref(), Some("/tmp/transcript.jsonl"));
    assert_eq!(detail.tail, "tail line");
    assert!(remove(id));
    assert!(get(id).is_none());
}

#[test]
fn cancelled_from_queued_and_running() {
    let q = "jobs-test-cancel-q";
    let r = "jobs-test-cancel-r";
    remove(q);
    remove(r);
    register(spec(q, JobKind::Bash, "owner-cancel"));
    assert!(transition(q, JobState::Cancelled));
    register(spec(r, JobKind::Peer, "owner-cancel"));
    assert!(transition(r, JobState::Running));
    assert!(transition(r, JobState::Cancelled));
}

#[test]
fn owner_isolation_and_list_order() {
    let a = "jobs-test-owner-a";
    let b = "jobs-test-owner-b";
    let c = "jobs-test-owner-c";
    for id in [a, b, c] {
        remove(id);
    }
    register(spec(a, JobKind::Bash, "owner-iso-1"));
    register(spec(b, JobKind::Agent, "owner-iso-1"));
    register(spec(c, JobKind::Peer, "owner-iso-2"));
    let mine = list_for_owner("owner-iso-1");
    assert_eq!(
        mine.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        vec![a, b]
    );
    assert_eq!(list_for_owner("owner-iso-2").len(), 1);
    assert_eq!(list_for_owner("owner-iso-none").len(), 0);
    for id in [a, b, c] {
        remove(id);
    }
}

#[test]
fn completed_take_once_and_wait_state() {
    let job = "jobs-test-wait-1";
    remove(job);
    register(spec(job, JobKind::Agent, "owner-wait"));
    assert_eq!(wait_state("owner-wait", JobKind::Agent), WaitState::Running);
    assert_eq!(wait_state("owner-wait", JobKind::Bash), WaitState::Idle);
    assert!(transition(job, JobState::Running));
    assert!(transition(job, JobState::Done));
    assert_eq!(
        wait_state("owner-wait", JobKind::Agent),
        WaitState::Idle,
        "done without a queued report is idle"
    );
    enqueue_completed(completed("owner-wait", job));
    assert_eq!(wait_state("owner-wait", JobKind::Agent), WaitState::Ready);
    let taken = take_completed("owner-wait");
    assert_eq!(taken.len(), 1);
    assert_eq!(taken[0].job_id, job);
    assert!(take_completed("owner-wait").is_empty(), "taken once only");
    assert_eq!(wait_state("owner-wait", JobKind::Agent), WaitState::Idle);
    remove(job);
}

#[test]
fn queued_settle_and_claim_and_register_refusal() {
    let id = "jobs-test-claim-1";
    remove(id);
    let _ = take_completed("owner-claim");
    assert!(register(spec(id, JobKind::Agent, "owner-claim")));
    // Live rows are never covered by a second register (B1).
    assert!(!register(spec(id, JobKind::Agent, "owner-claim")));
    assert_eq!(get(id).expect("row").state, JobState::Queued);
    // Claim on a live row is Active; second claim after settle races:
    // exactly one caller claims a terminal row.
    assert_eq!(
        claim(id, "owner-claim", JobKind::Agent),
        ClaimOutcome::Active
    );
    assert_eq!(claim(id, "other", JobKind::Agent), ClaimOutcome::Missing);
    assert_eq!(
        claim(id, "owner-claim", JobKind::Bash),
        ClaimOutcome::Missing
    );
    // Queued -> Done settle is allowed (runtime/lease failure paths).
    assert!(settle_agent(
        id,
        JobState::Done,
        JobOutcome::Error,
        "t".to_owned(),
        completed("owner-claim", id),
    ));
    assert_eq!(get(id).expect("row").state, JobState::Done);
    // B2: immediately Ready, never Idle between transition and report.
    assert_eq!(wait_state("owner-claim", JobKind::Agent), WaitState::Ready);
    // Duplicate settle does not re-report.
    assert!(!settle_agent(
        id,
        JobState::Done,
        JobOutcome::Ok,
        "t2".to_owned(),
        completed("owner-claim", id),
    ));
    assert_eq!(take_completed("owner-claim").len(), 1);
    // Concurrent continue: first claim wins, second sees Active.
    assert_eq!(
        claim(id, "owner-claim", JobKind::Agent),
        ClaimOutcome::Claimed(JobState::Done)
    );
    assert_eq!(
        claim(id, "owner-claim", JobKind::Agent),
        ClaimOutcome::Active
    );
    // Register refuses to cover the claimed (live) row; take_claim adopts.
    assert!(!register(spec(id, JobKind::Agent, "owner-claim")));
    assert!(take_claim(id));
    assert!(!take_claim(id), "claim adopted exactly once");
    // Adopted row is live Queued and settles normally.
    assert_eq!(
        claim(id, "owner-claim", JobKind::Agent),
        ClaimOutcome::Active
    );
    assert!(settle_agent(
        id,
        JobState::Done,
        JobOutcome::Ok,
        "t3".to_owned(),
        completed("owner-claim", id),
    ));
    remove(id);
}

#[test]
fn release_claim_restores_terminal() {
    let id = "jobs-test-claim-release";
    remove(id);
    assert!(register(spec(id, JobKind::Agent, "owner-rel")));
    assert!(transition(id, JobState::Cancelled));
    assert_eq!(
        claim(id, "owner-rel", JobKind::Agent),
        ClaimOutcome::Claimed(JobState::Cancelled)
    );
    release_claim(id, JobState::Cancelled);
    assert_eq!(get(id).expect("row").state, JobState::Cancelled);
    remove(id);
}

#[test]
fn completed_reports_capped_per_parent() {
    let parent = "owner-cap";
    let _ = take_completed(parent);
    for i in 0..70 {
        enqueue_completed(completed(parent, &format!("jobs-test-cap-{i}")));
    }
    let taken = take_completed(parent);
    assert_eq!(taken.len(), 64, "oldest dropped at the per-parent cap");
    assert_eq!(taken[0].job_id, "jobs-test-cap-6");
    // Prepend (L3 retry) restores order at the front.
    enqueue_completed(completed(parent, "jobs-test-cap-x"));
    prepend_completed(vec![completed(parent, "jobs-test-cap-first")]);
    let taken = take_completed(parent);
    assert_eq!(taken[0].job_id, "jobs-test-cap-first");
    assert_eq!(taken[1].job_id, "jobs-test-cap-x");
}

#[test]
fn terminal_agent_rows_evicted_oldest_first() {
    let prefix = "jobs-test-evict-";
    let mut mine = vec![];
    for i in 0..560 {
        let id = format!("{prefix}{i}");
        if register(spec(&id, JobKind::Agent, "owner-evict")) {
            assert!(transition(&id, JobState::Running));
            assert!(transition(&id, JobState::Done));
            mine.push(id);
        }
    }
    let present = mine.iter().filter(|id| get(id).is_some()).count();
    assert!(present <= 512, "terminal agent rows capped: {present}");
    assert!(get(mine.last().expect("last")).is_some(), "newest kept");
    for id in &mine {
        remove(id);
    }
}

#[test]
fn timeout_clear_steer_owner_get_and_settle_handles() {
    let id = "jobs-test-s1-1";
    remove(id);
    let _ = take_completed("owner-s1");
    assert!(register(spec(id, JobKind::Agent, "owner-s1")));
    assert_eq!(get(id).expect("row").timeout_ms, None);
    assert!(get_for_owner("owner-s1", id).is_some());
    assert!(
        get_for_owner("foreign", id).is_none(),
        "foreign owner hidden"
    );
    set_steer_handle(id, std::sync::Arc::new(|_| {}));
    assert!(push_steer(id, "hi".to_owned()));
    assert!(clear_steer(id));
    assert!(
        !push_steer(id, "hi".to_owned()),
        "push_steer dead after clear_steer"
    );
    assert!(!clear_steer("jobs-test-s1-missing"));
    // settle clears cancel/steer handles on the row
    set_cancel(id, tokio_util::sync::CancellationToken::new());
    set_steer_handle(id, std::sync::Arc::new(|_| {}));
    assert!(settle_agent(
        id,
        JobState::Done,
        JobOutcome::Ok,
        "t".to_owned(),
        completed("owner-s1", id)
    ));
    assert!(steer_handle(id).is_none(), "settle clears steer");
    assert!(cancel_token(id).is_none(), "settle clears cancel");
    let _ = take_completed("owner-s1");
    // claim resets timeout_ms to None and elapsed near 0
    set_tail(id, "old".to_owned());
    // simulate a stored timeout via a fresh spec carrying one
    remove(id);
    let mut s = spec(id, JobKind::Agent, "owner-s1");
    s.timeout_ms = Some(5000);
    assert!(register(s));
    assert_eq!(get(id).expect("row").timeout_ms, Some(5000));
    assert!(transition(id, JobState::Done));
    assert_eq!(
        claim(id, "owner-s1", JobKind::Agent),
        ClaimOutcome::Claimed(JobState::Done)
    );
    let d = get(id).expect("claimed");
    assert_eq!(d.timeout_ms, None, "claim resets timeout");
    assert!(
        d.elapsed_ms < 1000,
        "elapsed near 0 after claim: {}",
        d.elapsed_ms
    );
    remove(id);
}
