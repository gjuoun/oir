use super::*;
use crate::kernel::turn::agent_control::kill_agent;
use std::time::Instant;
async fn submit_wait_child(
    fx: &mut Fixture,
) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    let bash_args = json!({"command": "sleep 3; printf done", "background": true}).to_string();
    let (base, bodies, server) = counted_mock(vec![
        tc("call_bash", "bash", &bash_args),
        tr("turn1 done"),
        tr("FINAL REPORT"),
    ]);
    let cancel = CancellationToken::new();
    let (child_id, submitted) = prep_and_submit_default(
        fx,
        "call_wait",
        &json!({"preset":
    "worker", "task": "wait work"}),
        &cancel,
        &opts_for(&base),
    )
    .await
    .expect("prepare");
    assert!(submitted);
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
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}
fn cleanup(child_id: &str) {
    jobs::drop_pending_wake(child_id);
    jobs::remove(child_id);
}
#[tokio::test]
async fn executor_wait_cancel_settles_cancelled_killed() {
    let mut fx = fixture("agent-executor-wait-cancel");
    let (child_id, bodies, server) = submit_wait_child(&mut fx).await;
    wait_for_child_requests(&bodies, 2, 10).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let started = Instant::now();
    let msg = kill_agent(&mut fx.store, &fx.sid, &child_id).expect("kill waiting child");
    assert!(msg.contains("cancelled") || msg.contains("Kill sent"));
    let report = poll_report(&fx.sid, &child_id).await;
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(report.status, "cancelled");
    assert!(report.wake);
    let row = jobs::get(&child_id).expect("row");
    assert_eq!(row.state, jobs::JobState::Cancelled);
    assert_eq!(row.outcome, Some(jobs::JobOutcome::Killed));
    assert_eq!(child_request_count(&bodies), 2);
    cleanup(&child_id);
    server.abort();
}
#[tokio::test]
async fn executor_wait_steer_wakes_child_before_bash_done() {
    let mut fx = fixture("agent-executor-wait-steer");
    let (child_id, bodies, server) = submit_wait_child(&mut fx).await;
    wait_for_child_requests(&bodies, 2, 10).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(jobs::push_steer(&child_id, "WAIT-STEER-MARKER".to_owned()));
    let deadline = Instant::now() + Duration::from_millis(1500);
    loop {
        if child_request_count(&bodies) >= 3 {
            break;
        }
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    let seen = bodies.lock().expect("bodies").clone();
    let __c1 = seen.iter().filter(|b| b.contains("<active_agent"));
    let child_bodies: Vec<&String> = __c1.collect();
    has(child_bodies[2], "WAIT-STEER-MARKER");
    let msg = kill_agent(&mut fx.store, &fx.sid, &child_id).expect("kill after steer");
    assert!(msg.contains("cancelled") || msg.contains("Kill sent"));
    let report = poll_report(&fx.sid, &child_id).await;
    assert_eq!(report.status, "cancelled");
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
            tr("LATE")
        })
    });
    let cancel = CancellationToken::new();
    let (child_id, submitted) = prep_and_submit_default(
        &mut fx,
        "call_timeout",
        &json!({"preset":
    "worker", "task": "slow work", "timeout_ms": 250}),
        &cancel,
        &opts_for(&base),
    )
    .await
    .expect("prepare");
    assert!(submitted);
    let deadline = Instant::now() + Duration::from_secs(5);
    while arrived.load(Ordering::SeqCst) == 0 {
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let report = poll_report(&fx.sid, &child_id).await;
    assert_eq!(report.status, "timeout");
    assert_eq!(report.outcome, jobs::JobOutcome::Timeout);
    assert!(report.wake);
    let row = jobs::get(&child_id).expect("row");
    assert_eq!(row.state, jobs::JobState::Cancelled);
    assert_eq!(row.outcome, Some(jobs::JobOutcome::Timeout));
    assert_eq!(jobs::take_completed(&fx.sid).len(), 0);
    cleanup(&child_id);
    gate.notify_waiters();
    server.abort();
}
#[tokio::test]
async fn executor_queued_timeout_stamps_timeout_before_run() {
    use std::sync::atomic::AtomicBool;
    let mut fx = fixture("agent-executor-queued-timeout");
    let (base, _bodies, server) = fixed_mock(tr("NEVER"));
    let mut setup = TurnSetup::root(Limits::default(), Subagents::On, None, None, &fx.dir);
    setup.set_templates(test_templates(), false);
    let cancel = CancellationToken::new();
    let prep = prep_agent(
        &mut fx.store,
        &fx.sid,
        "call_queued_timeout",
        &json!({"preset":
    "worker", "task": "queued work", "timeout_ms": 100}),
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
    let opts = opts_for(&base);
    let outcome = std::thread::spawn(move || {
        crate::kernel::turn::agent_executor::run_blocking(store, prep, opts, token, flag)
    })
    .join()
    .expect("run_blocking thread");
    assert_eq!(outcome.status, "timeout");
    has(&outcome.content, "timed out");
    cleanup(&child_id);
    server.abort();
}
#[path = "agent_cleanup.rs"]
mod agent_cleanup;
