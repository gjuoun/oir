use super::agent_support::*;
use super::*;
use crate::kernel::turn::agent_control::kill_agent;
use crate::kernel::turn::turn_subagent::prepare_agent_call;
use std::time::Instant;
use tokio_util::sync::CancellationToken;

/// Child script: req0 starts a long background bash job, req1 ends
/// turn 1 (executor then waits on LiveJobs), req2+ is a wake round.
async fn submit_wait_child(
    fx: &mut Fixture,
) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    let counter = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let bash_args =
        serde_json::to_string(&json!({"command": "sleep 3; printf done", "background": true}))
            .unwrap();
    let (base, bodies, server) = start_mock_async(move |_body: String| {
        let counter = counter.clone();
        let bash_args = bash_args.clone();
        Box::pin(async move {
            match counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
                0 => sse_resp(&tool_call_sse("call_bash", "bash", &bash_args)),
                1 => sse_resp(&text_sse("turn1 done")),
                _ => sse_resp(&text_sse("FINAL REPORT")),
            }
        })
    });
    let mut setup = TurnSetup::root(Limits::default(), Subagents::On, None, None, &fx.dir);
    setup.set_templates(test_templates(), false);
    let cancel = CancellationToken::new();
    let prep = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_wait",
        subagent::PROMPT_NAME,
        &json!({"preset": "worker", "task": "wait work"}),
        &tool_ctx(&fx.dir),
        &params(),
        &cancel,
        &setup,
    )
    .await
    .expect("prepare");
    let child_id = prep.plan.job_id.clone();
    let permit = crate::kernel::turn::agent_executor::acquire_slot(20, &cancel)
        .await
        .expect("slot");
    assert!(crate::kernel::turn::agent_executor::submit(
        fx.store.clone(),
        &fx.sid,
        prep,
        &opts_for(base),
        &cancel,
        permit
    ));
    (child_id, bodies, server)
}

fn child_request_count(bodies: &Arc<Mutex<Vec<String>>>) -> usize {
    bodies
        .lock()
        .expect("bodies")
        .iter()
        .filter(|b| b.contains("<active_agent"))
        .count()
}

async fn wait_for_child_requests(bodies: &Arc<Mutex<Vec<String>>>, n: usize, secs: u64) {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        if child_request_count(bodies) >= n {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "child requests never reached {n}"
        );
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}

async fn poll_report(sid: &str, job_id: &str) -> crate::kernel::jobs::CompletedAgent {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let done = crate::kernel::jobs::take_completed(sid);
        if let Some(r) = done.into_iter().find(|r| r.job_id == job_id) {
            return r;
        }
        assert!(Instant::now() < deadline, "report never landed");
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}

fn cleanup(child_id: &str) {
    crate::kernel::jobs::drop_pending_wake(child_id);
    crate::kernel::jobs::remove(child_id);
}

#[tokio::test]
async fn executor_wait_cancel_settles_cancelled_killed() {
    let mut fx = fixture("agent-executor-wait-cancel");
    let (child_id, bodies, server) = submit_wait_child(&mut fx).await;
    wait_for_child_requests(&bodies, 2, 10).await;
    // Let the executor finish turn 1 and enter the LiveJobs wait
    // (the 3s bash job is still running).
    tokio::time::sleep(Duration::from_millis(200)).await;
    let started = Instant::now();
    let msg = kill_agent(&mut fx.store, &fx.sid, &child_id).expect("kill waiting child");
    assert!(
        msg.contains("cancelled") || msg.contains("Kill sent"),
        "{msg}"
    );
    let report = poll_report(&fx.sid, &child_id).await;
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "cancel interrupted the wait instead of riding out the bash job"
    );
    assert_eq!(report.status, "cancelled", "{}", report.content);
    assert!(report.wake, "agent_kill during wait still wakes parent");
    let row = crate::kernel::jobs::get(&child_id).expect("row");
    assert_eq!(row.state, crate::kernel::jobs::JobState::Cancelled);
    assert_eq!(row.outcome, Some(crate::kernel::jobs::JobOutcome::Killed));
    assert_eq!(child_request_count(&bodies), 2, "no extra wake round");
    cleanup(&child_id);
    server.abort();
}

#[tokio::test]
async fn executor_wait_steer_wakes_child_before_bash_done() {
    let mut fx = fixture("agent-executor-wait-steer");
    let (child_id, bodies, server) = submit_wait_child(&mut fx).await;
    wait_for_child_requests(&bodies, 2, 10).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        crate::kernel::jobs::push_steer(&child_id, "WAIT-STEER-MARKER".to_owned()),
        "waiting child has a steer handle"
    );
    // The steer wake round must arrive well before the 3s bash
    // job ends (a lost steer would only wake it at bash completion).
    let deadline = Instant::now() + Duration::from_millis(1500);
    loop {
        if child_request_count(&bodies) >= 3 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "steer never woke the waiting child"
        );
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    let seen = bodies.lock().expect("bodies").clone();
    let child_bodies: Vec<&String> = seen
        .iter()
        .filter(|b| b.contains("<active_agent"))
        .collect();
    assert!(
        child_bodies[2].contains("WAIT-STEER-MARKER"),
        "wake round carries the steer text"
    );
    // Cleanup: kill in the renewed wait, expect a cancelled report.
    let msg = kill_agent(&mut fx.store, &fx.sid, &child_id).expect("kill after steer");
    assert!(
        msg.contains("cancelled") || msg.contains("Kill sent"),
        "{msg}"
    );
    let report = poll_report(&fx.sid, &child_id).await;
    assert_eq!(report.status, "cancelled", "{}", report.content);
    cleanup(&child_id);
    server.abort();
}

#[tokio::test]
async fn executor_timeout_cancels_running_child_and_reports_timeout() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let mut fx = fixture("agent-executor-timeout");
    let gate = Arc::new(tokio::sync::Notify::new());
    let arrived = Arc::new(AtomicUsize::new(0));
    let gate_m = gate.clone();
    let arrived_m = arrived.clone();
    let (base, _bodies, server) = start_mock_async(move |_body: String| {
        let gate = gate_m.clone();
        let arrived = arrived_m.clone();
        Box::pin(async move {
            arrived.fetch_add(1, Ordering::SeqCst);
            gate.notified().await;
            sse_resp(&text_sse("LATE"))
        })
    });
    let mut setup = TurnSetup::root(Limits::default(), Subagents::On, None, None, &fx.dir);
    setup.set_templates(test_templates(), false);
    let cancel = CancellationToken::new();
    let prep = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_timeout",
        subagent::PROMPT_NAME,
        &json!({"preset": "worker", "task": "slow work", "timeout_ms": 250}),
        &tool_ctx(&fx.dir),
        &params(),
        &cancel,
        &setup,
    )
    .await
    .expect("prepare");
    let child_id = prep.plan.job_id.clone();
    let permit = crate::kernel::turn::agent_executor::acquire_slot(20, &cancel)
        .await
        .expect("slot");
    assert!(crate::kernel::turn::agent_executor::submit(
        fx.store.clone(),
        &fx.sid,
        prep,
        &opts_for(base),
        &cancel,
        permit
    ));
    let deadline = Instant::now() + Duration::from_secs(5);
    while arrived.load(Ordering::SeqCst) == 0 {
        assert!(Instant::now() < deadline, "child request never arrived");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let report = poll_report(&fx.sid, &child_id).await;
    assert_eq!(report.status, "timeout", "{}", report.content);
    assert_eq!(report.outcome, crate::kernel::jobs::JobOutcome::Timeout);
    assert!(report.wake, "timeout report wakes the parent");
    let row = crate::kernel::jobs::get(&child_id).expect("row");
    assert_eq!(row.state, crate::kernel::jobs::JobState::Cancelled);
    assert_eq!(row.outcome, Some(crate::kernel::jobs::JobOutcome::Timeout));
    assert!(
        crate::kernel::jobs::take_completed(&fx.sid).is_empty(),
        "exactly one report"
    );
    cleanup(&child_id);
    gate.notify_waiters();
    server.abort();
}

#[tokio::test]
async fn executor_queued_timeout_stamps_timeout_before_run() {
    use std::sync::atomic::AtomicBool;
    let mut fx = fixture("agent-executor-queued-timeout");
    let (base, _bodies, server) =
        start_mock_async(|_body: String| Box::pin(async move { sse_resp(&text_sse("NEVER")) }));
    let mut setup = TurnSetup::root(Limits::default(), Subagents::On, None, None, &fx.dir);
    setup.set_templates(test_templates(), false);
    let cancel = CancellationToken::new();
    let prep = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_queued_timeout",
        subagent::PROMPT_NAME,
        &json!({"preset": "worker", "task": "queued work", "timeout_ms": 100}),
        &tool_ctx(&fx.dir),
        &params(),
        &cancel,
        &setup,
    )
    .await
    .expect("prepare");
    let child_id = prep.plan.job_id.clone();
    let token = CancellationToken::new();
    token.cancel();
    let flag = Arc::new(AtomicBool::new(true));
    let store = fx.store.clone();
    let opts = opts_for(base);
    let outcome = std::thread::spawn(move || {
        crate::kernel::turn::agent_executor::run_blocking(store, prep, opts, token, flag)
    })
    .join()
    .expect("run_blocking thread");
    assert_eq!(outcome.status, "timeout");
    assert!(outcome.content.contains("timed out"), "{}", outcome.content);
    cleanup(&child_id);
    server.abort();
}

#[path = "agent_cleanup.rs"]
mod agent_cleanup;
