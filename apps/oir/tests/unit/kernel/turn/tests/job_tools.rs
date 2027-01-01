use super::*;
use crate::kernel::jobs::{JobKind, JobOutcome, JobState};
use crate::kernel::turn::job_control::{job_kill, job_list, job_status};
use crate::tools::shell::reset_poll_count;
fn reg_row(id: &str, kind: JobKind, state: JobState, owner: &str) {
    jobs::remove(id);
    assert!(jobs::register(job_spec(id, kind, state, owner)));
}
fn child(fx: &mut Fixture, job_id: &str) {
    fx.store
        .create_session(
            "/tmp",
            SessionOptions {
                id: Some(job_id.to_owned()),
                parent_session: fx.sid.clone(),
                ..SessionOptions::default()
            },
        )
        .expect("child session");
}
fn append(fx: &mut Fixture, job_id: &str, kind: &str, payload: &str) {
    fx.store
        .append(job_id, kind, payload, AppendOptions::default())
        .expect("append");
}
#[test]
fn job_list_format_and_owner_isolation() {
    let mut fx = fixture("jobctl-isolation");
    let foreign = [
        (JobKind::Bash, "jobctl-foreign-bash"),
        (JobKind::Agent, "jobctl-foreign-agent"),
        (JobKind::Peer, "jobctl-foreign-peer"),
    ];
    for (kind, id) in foreign {
        reg_row(id, kind, JobState::Running, "foreign-owner");
    }
    reg_row(
        "jobctl-own-agent",
        JobKind::Agent,
        JobState::Running,
        &fx.sid,
    );
    child(&mut fx, "jobctl-own-agent");
    reset_poll_count(&fx.sid);
    let list = job_list(&fx.sid).expect("list");
    has(&list, "jobctl-own-agent\tagent\trunning");
    for (_, id) in foreign {
        assert!(!list.contains(id));
        reset_poll_count(&fx.sid);
        let err = job_status(&fx.store, &fx.sid, id, 50).unwrap_err();
        assert_eq!(err, format!("unknown job \"{id}\""));
        jobs::remove(id);
    }
    jobs::remove("jobctl-own-agent");
}
#[tokio::test]
async fn job_kill_foreign_unknown_for_all_kinds() {
    let fx = fixture("jobctl-kill-foreign");
    for (kind, id) in [
        (JobKind::Bash, "jobctl-kf-bash"),
        (JobKind::Agent, "jobctl-kf-agent"),
        (JobKind::Peer, "jobctl-kf-peer"),
    ] {
        reg_row(id, kind, JobState::Running, "foreign-owner");
        let mut store = fx.store.clone();
        let err = job_kill(&mut store, &fx.sid, id).await.unwrap_err();
        assert_eq!(err, format!("unknown job \"{id}\""));
        jobs::remove(id);
    }
}
#[tokio::test(flavor = "current_thread")]
async fn bash_tail_lines_and_clamp() {
    let fx = fixture("jobctl-bash-tail");
    let __a0 = "seq 1 1005";
    let __a1 = &std::env::temp_dir();
    let __a2 = Some(fx.sid.clone());
    let handle = shell::spawn_background(__a0, __a1, __a2, true).expect("spawn");
    shell::wait_completed(&fx.sid).await;
    reset_poll_count(&fx.sid);
    let out = job_status(&fx.store, &fx.sid, &handle.id, 2).expect("status");
    assert!(out.contains("1004") && out.contains("1005") && !out.contains("1003"));
    reset_poll_count(&fx.sid);
    let out = job_status(&fx.store, &fx.sid, &handle.id, 2000).expect("status clamped");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 1004);
    assert!(!lines.contains(&"5") && lines.contains(&"6"));
    jobs::remove(&handle.id);
}
#[tokio::test(flavor = "current_thread")]
async fn agent_tail_kill_clears_steer_and_finished_noop() {
    let mut fx = fixture("jobctl-agent");
    let id = "jobctl-agent-1";
    reg_row(id, JobKind::Agent, JobState::Running, &fx.sid.clone());
    child(&mut fx, id);
    let __a0 = &mut fx;
    let __a1 = kind::USER;
    append(__a0, id, __a1, &json!({"text": "alpha\nbeta"}).to_string());
    append(
        &mut fx,
        id,
        kind::ASSISTANT,
        &json!({"content": [{"type": "text", "text": "gamma\ndelta\nepsilon"}]}).to_string(),
    );
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen2 = seen.clone();
    jobs::set_steer_handle(id, Arc::new(move |t: String| seen2.lock().unwrap().push(t)));
    assert!(jobs::push_steer(id, "before".to_owned()));
    reset_poll_count(&fx.sid);
    let out = job_status(&fx.store, &fx.sid, id, 2).expect("agent status");
    assert!(
        out.contains("delta")
            && out.contains("epsilon")
            && !out.contains("gamma")
            && !out.contains("alpha")
    );
    has(&out, "do not poll");
    seen.lock().unwrap().clear();
    let __c1 = job_kill(&mut fx.store, &fx.sid, id).await;
    let msg = __c1.expect("kill agent");
    has(&msg, "Kill sent");
    assert!(jobs::steer_handle(id).is_none());
    assert!(!jobs::push_steer(id, "after".to_owned()));
    assert_eq!(seen.lock().unwrap().len(), 0);
    jobs::remove(id);
    let done_id = "jobctl-agent-done";
    reg_row(done_id, JobKind::Agent, JobState::Done, &fx.sid.clone());
    child(&mut fx, done_id);
    let __c2 = job_kill(&mut fx.store, &fx.sid, done_id).await;
    let msg = __c2.expect("kill finished");
    assert!(msg.contains("already idle") && !msg.contains("Kill sent") && !msg.contains("Killed"));
    jobs::remove(done_id);
}
#[test]
fn peer_status_outcome_and_tail() {
    let mut fx = fixture("jobctl-peer");
    let id = "jobctl-peer-1";
    reg_row(id, JobKind::Peer, JobState::Done, &fx.sid.clone());
    jobs::set_outcome(id, JobOutcome::MaxTokens);
    jobs::set_transcript(id, "/tmp/peer-transcript.jsonl".to_owned());
    child(&mut fx, id);
    append(
        &mut fx,
        id,
        kind::PEER_TURN,
        &json!({"task": "t1", "report": "r1\nr2\nr3"}).to_string(),
    );
    reset_poll_count(&fx.sid);
    let out = job_status(&fx.store, &fx.sid, id, 2).expect("peer status");
    has(&out, "outcome MaxTokens");
    has(&out, "transcript /tmp/peer-transcript.jsonl");
    assert!(out.contains("r2") && out.contains("r3") && !out.contains("r1"));
    jobs::remove(id);
}
#[test]
fn job_list_poll_rejects_fifth_query() {
    let fx = fixture("jobctl-poll");
    let __a0 = "jobctl-poll-1";
    reg_row(__a0, JobKind::Agent, JobState::Running, &fx.sid.clone());
    reset_poll_count(&fx.sid);
    for _ in 0..4 {
        assert!(job_list(&fx.sid).is_ok());
    }
    let err = job_list(&fx.sid).unwrap_err();
    has(&err, "poll limit reached (5 job queries");
    jobs::remove("jobctl-poll-1");
    reset_poll_count(&fx.sid);
}
