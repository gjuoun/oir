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
    assert!(
        !transition(id, JobState::Done),
        "queued must not skip running"
    );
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
