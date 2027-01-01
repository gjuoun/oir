use super::*;
#[tokio::test]
async fn jobs_subagent_spawn_to_completion_done() {
    let agent_args = json!({"preset": "worker", "task": "bg work"}).to_string();
    let __a0 = "jobs-agent-bg";
    let __a1 = "delegate bg";
    let __a2 = sse_resp(&tool_call_sse("call_a", "agent_prompt", &agent_args));
    let __a3 = "FINAL";
    let __a4 = &["BG REPORT"];
    let __a5 = Limits::default();
    let (fx, _bodies, _max) = run_routed(__a0, __a1, __a2, __a3, __a4, __a5, 0).await;
    let jobs = fx.store.jobs_for_root(&fx.sid).expect("jobs");
    assert_eq!(jobs.len(), 1);
    let job = &jobs[0];
    assert_eq!(job.kind, "agent_spawn");
    assert_eq!(job.status, "done");
    assert!(job.ended_ns.is_some());
    assert_eq!(job.parent_session, fx.sid);
    assert_eq!(job.root_session, fx.sid);
    assert!(job.session_id.is_some());
    assert_eq!(job.agent, "worker");
}
#[tokio::test]
async fn jobs_completed_background_bash_sessionless() {
    let mut fx = fixture("jobs-bg-bash");
    let __a0 = "printf done";
    let __a1 = &std::env::temp_dir();
    let job = shell::spawn_background(__a0, __a1, Some(fx.sid.clone()), true).expect("spawn");
    shell::wait_completed(&fx.sid).await;
    let (_bodies, _outcome, _elapsed) =
        run_turn_seq_limits(&mut fx, vec![tr("all done")], "continue").await;
    let jobs = fx.store.jobs_for_root(&fx.sid).expect("jobs");
    let row = jobs
        .iter()
        .find(|j| j.kind == "bash_job")
        .expect("bash_job row");
    assert_eq!(row.session_id, None);
    assert_eq!(row.parent_session, fx.sid);
    assert_eq!(row.root_session, fx.sid);
    assert_eq!(row.agent, "bash");
    assert_eq!(row.name, "printf done");
    assert_eq!(row.status, "done");
    assert!(row.ended_ns.is_some());
    assert_eq!(row.n_events, 1);
    assert_ne!(row.spawn_event_id, 0);
    let _ = job;
}
