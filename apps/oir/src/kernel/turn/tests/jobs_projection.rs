use super::agent_support::*;
use super::*;

async fn run_turn_on2(fx: &mut Fixture, responses: Vec<Vec<u8>>, prompt: &str) -> TurnOutcome {
    let responses = Arc::new(responses);
    let (base, _bodies, server) = start_mock(move |n| {
        let idx = (n - 1).min(responses.len() - 1);
        responses[idx].clone()
    });
    let cancel = CancellationToken::new();
    let ctx = ToolCtx {
        cwd: fx.dir.clone(),
        session: Some(fx.sid.clone()),
        ..ToolCtx::default()
    };
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_limits(
            &mut fx.store,
            &fx.sid,
            prompt,
            &params(),
            &ctx,
            &opts_for(base),
            &cancel,
            Limits::default(),
            Subagents::On,
            &mut |_t: &str| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();
    outcome
}

/// Subagent spawn -> completion injection: one jobs row ending done.
#[tokio::test]
async fn jobs_subagent_spawn_to_completion_done() {
    let agent_args =
        serde_json::to_string(&json!({"preset": "worker", "task": "bg work"})).unwrap();
    let (fx, _bodies, _max) = run_routed(
        "jobs-agent-bg",
        "delegate bg",
        sse_resp(&tool_call_sse("call_a", "agent_prompt", &agent_args)),
        "FINAL",
        &["BG REPORT"],
        Limits::default(),
        0,
    )
    .await;
    let jobs = fx.store.jobs_for_root(&fx.sid).expect("jobs");
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    let job = &jobs[0];
    assert_eq!(job.kind, "agent_spawn", "{job:?}");
    assert_eq!(job.status, "done", "{job:?}");
    assert!(job.ended_ns.is_some(), "{job:?}");
    assert_eq!(job.parent_session, fx.sid);
    assert_eq!(job.root_session, fx.sid);
    assert!(job.session_id.is_some(), "{job:?}");
    assert_eq!(job.agent, "worker");
}

/// Detached codemode spawn (`agent_prompt` via codemode): the child
/// job still enters the jobs projection (kind=agent_spawn) and its
/// completion lands done via the spawn_event link.
#[tokio::test]
async fn jobs_detached_codemode_spawn_to_completion_done() {
    let (fx, _bodies, _max) = run_routed(
        "jobs-codemode-agent-bg",
        "delegate bg via codemode",
        codemode_sse(
            "call_cm",
            "return await tools.agent_prompt({ preset: 'worker', task: 'bg work' });",
        ),
        "FINAL",
        &["BG REPORT"],
        Limits::default(),
        0,
    )
    .await;
    let children = child_sessions(&fx.store, &fx.sid);
    assert_eq!(children.len(), 1, "one detached child session");
    let jobs = fx.store.jobs_for_root(&fx.sid).expect("jobs");
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    let job = &jobs[0];
    assert_eq!(job.kind, "agent_spawn", "{job:?}");
    assert_eq!(job.status, "done", "{job:?}");
    assert!(job.ended_ns.is_some(), "{job:?}");
    assert_eq!(job.session_id, Some(children[0].id.clone()), "{job:?}");
    assert_eq!(
        job.spawn_event_id,
        children[0].spawn_event.expect("spawn_event linked"),
        "{job:?}"
    );
    assert_eq!(job.parent_session, fx.sid);
    assert_eq!(job.root_session, fx.sid);
    assert_eq!(job.agent, "worker");
}

/// Completed background bash: a sessionless bash_job row in terminal
/// state appears at completion injection.
#[tokio::test]
async fn jobs_completed_background_bash_sessionless() {
    let mut fx = fixture("jobs-bg-bash");
    let job = crate::tools::shell::spawn_background(
        "printf done",
        &std::env::temp_dir(),
        Some(fx.sid.clone()),
        true,
    )
    .expect("spawn");
    crate::tools::shell::wait_completed(&fx.sid).await;
    let _outcome = run_turn_on2(&mut fx, vec![sse_resp(&text_sse("all done"))], "continue").await;
    let jobs = fx.store.jobs_for_root(&fx.sid).expect("jobs");
    let row = jobs
        .iter()
        .find(|j| j.kind == "bash_job")
        .expect("bash_job row");
    assert_eq!(row.session_id, None, "{row:?}");
    assert_eq!(row.parent_session, fx.sid);
    assert_eq!(row.root_session, fx.sid);
    assert_eq!(row.agent, "bash");
    assert_eq!(row.name, "printf done");
    assert_eq!(row.status, "done", "{row:?}");
    assert!(row.ended_ns.is_some(), "{row:?}");
    assert_eq!(row.n_events, 1);
    assert_ne!(row.spawn_event_id, 0);
    let _ = job;
}
