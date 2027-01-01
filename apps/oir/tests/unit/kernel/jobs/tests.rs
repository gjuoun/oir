use super::*;
use JobKind::*;
use JobState::*;
pub(super) fn job_spec(
    id: &str,
    kind: JobKind,
    state: JobState,
    owner: &str,
    notify: bool,
    timeout_ms: Option<u64>,
) -> JobSpec {
    JobSpec {
        id: id.to_owned(),
        kind,
        state,
        name: String::new(),
        notify,
        owner_sid: owner.to_owned(),
        timeout_ms,
    }
}
fn spec(id: &str, kind: JobKind, owner: &str) -> JobSpec {
    job_spec(id, kind, Queued, owner, true, None)
}
pub(super) fn settle(
    id: &str,
    state: JobState,
    outcome: JobOutcome,
    transcript: &str,
    done: CompletedAgent,
) -> bool {
    settle_agent(id, state, outcome, transcript.to_owned(), done)
}
pub(super) fn settle_done(
    id: &str,
    outcome: JobOutcome,
    transcript: &str,
    done: CompletedAgent,
) -> bool {
    settle(id, Done, outcome, transcript, done)
}
pub(super) fn settle_cancelled(
    id: &str,
    outcome: JobOutcome,
    transcript: &str,
    done: CompletedAgent,
) -> bool {
    settle(id, Cancelled, outcome, transcript, done)
}
fn completed(parent: &str, job: &str) -> CompletedAgent {
    let mut c = crate::kernel::mcp::tests::fixtures::completed_agent(parent, job, "REPORT");
    c.status = "stop".to_owned();
    c.outcome = JobOutcome::Ok;
    c
}
#[test]
fn jobs_registry_cases() {
    let (id, owner) = ("jobs-test-life-1", "owner-life");
    remove(id);
    register(spec(id, Agent, owner));
    assert_eq!(get(id).expect("row").state, Queued);
    // Queued -> Done is the settle path for jobs that fail before Running (B1).
    let scratch = "jobs-test-life-0";
    remove(scratch);
    assert!(register(spec(scratch, Agent, owner)));
    assert!(transition(scratch, Done), "queued settle allowed");
    remove(scratch);
    assert!(transition(id, Running));
    assert!(transition(id, Done));
    for (state, why) in [
        (Running, "terminal must not re-enter"),
        (Cancelled, "terminal must not flip"),
    ] {
        assert!(!transition(id, state), "{why}");
    }
    let row = get(id).expect("row");
    assert_eq!(row.state, Done);
    set_outcome(id, JobOutcome::Ok);
    set_transcript(id, "/tmp/transcript.jsonl".to_owned());
    set_tail(id, "tail line".to_owned());
    let detail = get(id).expect("detail");
    assert_eq!(detail.outcome, Some(JobOutcome::Ok));
    assert_eq!(detail.transcript.as_deref(), Some("/tmp/transcript.jsonl"));
    assert_eq!(detail.tail, "tail line");
    assert!(remove(id));
    assert!(get(id).is_none());
    for (id, kind, run_first) in [
        ("jobs-test-cancel-q", Bash, false),
        ("jobs-test-cancel-r", Peer, true),
    ] {
        remove(id);
        register(spec(id, kind, "owner-cancel"));
        if run_first {
            assert!(transition(id, Running));
        }
        assert!(transition(id, Cancelled), "{id}");
    }
    let (bash_job, agent_job, peer_job) = (
        "jobs-test-owner-a",
        "jobs-test-owner-b",
        "jobs-test-owner-c",
    );
    for id in [bash_job, agent_job, peer_job] {
        remove(id);
    }
    register(spec(bash_job, Bash, "owner-iso-1"));
    register(spec(agent_job, Agent, "owner-iso-1"));
    register(spec(peer_job, Peer, "owner-iso-2"));
    let mine = list_for_owner("owner-iso-1");
    let ids: Vec<&str> = mine.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, vec![bash_job, agent_job]);
    assert_eq!(list_for_owner("owner-iso-2").len(), 1);
    assert_eq!(list_for_owner("owner-iso-none").len(), 0);
    for id in [bash_job, agent_job, peer_job] {
        remove(id);
    }
    let (job, owner) = ("jobs-test-wait-1", "owner-wait");
    remove(job);
    register(spec(job, Agent, owner));
    assert_eq!(wait_state(owner, Agent), WaitState::Running);
    assert_eq!(wait_state(owner, Bash), WaitState::Idle);
    assert!(transition(job, Running));
    assert!(transition(job, Done));
    let state = wait_state(owner, Agent);
    let __a = state;
    assert_eq!(__a, WaitState::Idle, "done without a queued report is idle");
    enqueue_completed(completed(owner, job));
    assert_eq!(wait_state(owner, Agent), WaitState::Ready);
    let taken = take_completed(owner);
    assert_eq!(taken.len(), 1);
    assert_eq!(taken[0].job_id, job);
    assert!(take_completed(owner).is_empty(), "taken once only");
    assert_eq!(wait_state(owner, Agent), WaitState::Idle);
    remove(job);
    let (id, owner) = ("jobs-test-claim-1", "owner-claim");
    remove(id);
    let _ = take_completed(owner);
    assert!(register(spec(id, Agent, owner)));
    // Live rows are never covered by a second register (B1).
    assert!(!register(spec(id, Agent, owner)));
    assert_eq!(get(id).expect("row").state, Queued);
    // Claim on a live row is Active; wrong owner/kind is Missing.
    for (who, kind, expected) in [
        (owner, Agent, ClaimOutcome::Active),
        ("other", Agent, ClaimOutcome::Missing),
        (owner, Bash, ClaimOutcome::Missing),
    ] {
        assert_eq!(claim(id, who, kind), expected, "{who} {kind:?}");
    }
    // Queued -> Done settle is allowed (runtime/lease failure paths).
    let done = completed(owner, id);
    assert!(settle_done(id, JobOutcome::Error, "t", done));
    assert_eq!(get(id).expect("row").state, Done);
    // B2: immediately Ready, never Idle between transition and report.
    assert_eq!(wait_state(owner, Agent), WaitState::Ready);
    // Duplicate settle does not re-report.
    assert!(!settle_done(id, JobOutcome::Ok, "t2", completed(owner, id)));
    assert_eq!(take_completed(owner).len(), 1);
    // Concurrent continue: first claim wins, second sees Active.
    assert_eq!(claim(id, owner, Agent), ClaimOutcome::Claimed(Done));
    assert_eq!(claim(id, owner, Agent), ClaimOutcome::Active);
    // Register refuses to cover the claimed (live) row; take_claim adopts.
    assert!(!register(spec(id, Agent, owner)));
    assert!(take_claim(id));
    assert!(!take_claim(id), "claim adopted exactly once");
    // Adopted row is live Queued and settles normally.
    assert_eq!(claim(id, owner, Agent), ClaimOutcome::Active);
    assert!(settle_done(id, JobOutcome::Ok, "t3", completed(owner, id)));
    remove(id);
    let (id, owner) = ("jobs-test-claim-release", "owner-rel");
    remove(id);
    assert!(register(spec(id, Agent, owner)));
    assert!(transition(id, Cancelled));
    assert_eq!(claim(id, owner, Agent), ClaimOutcome::Claimed(Cancelled));
    release_claim(id, Cancelled);
    assert_eq!(get(id).expect("row").state, Cancelled);
    remove(id);
    let parent = "owner-cap";
    let _ = take_completed(parent);
    for num in 0..70 {
        enqueue_completed(completed(parent, &format!("jobs-test-cap-{num}")));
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
    let prefix = "jobs-test-evict-";
    let mut mine = vec![];
    for num in 0..560 {
        let id = format!("{prefix}{num}");
        if register(spec(&id, Agent, "owner-evict")) {
            assert!(transition(&id, Running));
            assert!(transition(&id, Done));
            mine.push(id);
        }
    }
    let present = mine.iter().filter(|id| get(id).is_some()).count();
    assert!(present <= 512, "terminal agent rows capped: {present}");
    assert!(get(mine.last().expect("last")).is_some(), "newest kept");
    for id in &mine {
        remove(id);
    }
    let (id, owner) = ("jobs-test-s1-1", "owner-s1");
    remove(id);
    let _ = take_completed(owner);
    assert!(register(spec(id, Agent, owner)));
    assert_eq!(get(id).expect("row").timeout_ms, None);
    assert!(get_for_owner(owner, id).is_some());
    let __a = get_for_owner("foreign", id).is_none();
    assert!(__a, "foreign owner hidden");
    set_steer_handle(id, std::sync::Arc::new(|_| {}));
    assert!(push_steer(id, "hi".to_owned()));
    assert!(clear_steer(id));
    let __a = !push_steer(id, "hi".to_owned());
    assert!(__a, "push_steer dead after clear_steer");
    assert!(!clear_steer("jobs-test-s1-missing"));
    // settle clears cancel/steer handles on the row
    set_cancel(id, tokio_util::sync::CancellationToken::new());
    set_steer_handle(id, std::sync::Arc::new(|_| {}));
    assert!(settle_done(id, JobOutcome::Ok, "t", completed(owner, id)));
    assert!(steer_handle(id).is_none(), "settle clears steer");
    assert!(cancel_token(id).is_none(), "settle clears cancel");
    let _ = take_completed(owner);
    // claim resets timeout_ms to None and elapsed near 0
    set_tail(id, "old".to_owned());
    remove(id);
    let mut row_spec = spec(id, Agent, owner);
    row_spec.timeout_ms = Some(5000);
    assert!(register(row_spec));
    assert_eq!(get(id).expect("row").timeout_ms, Some(5000));
    assert!(transition(id, Done));
    assert_eq!(claim(id, owner, Agent), ClaimOutcome::Claimed(Done));
    let claimed_row = get(id).expect("claimed");
    assert_eq!(claimed_row.timeout_ms, None, "claim resets timeout");
    assert!(
        claimed_row.elapsed_ms < 1000,
        "elapsed near 0 after claim: {}",
        claimed_row.elapsed_ms
    );
    remove(id);
}
