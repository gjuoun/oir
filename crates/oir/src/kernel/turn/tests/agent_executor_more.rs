use super::agent_support::*;
use super::*;
use crate::kernel::turn::turn_subagent::prepare_agent_call;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

async fn poll_report(sid: &str, job_id: &str) -> crate::kernel::jobs::CompletedAgent {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let done = crate::kernel::jobs::take_completed(sid);
        if let Some(r) = done.into_iter().find(|r| r.job_id == job_id) {
            return r;
        }
        assert!(
            Instant::now() < deadline,
            "report for {job_id} never landed"
        );
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}

fn executor_setup(
    fx: &Fixture,
    base: String,
    session_run: Option<SessionRunFactory>,
) -> (TurnSetup, TurnParams, ToolCtx, StreamOptions) {
    let mut setup = TurnSetup::root(Limits::default(), Subagents::On, None, None, &fx.dir);
    setup.set_templates(test_templates(), false);
    let mut p = params();
    p.session_run = session_run;
    (setup, p, tool_ctx(&fx.dir), opts_for(base))
}

#[tokio::test]
async fn agent_executor_parent_cancel_cascades_to_child_job() {
    let mut fx = fixture("agent-executor-parent-cancel");
    let (base, _b, server) = start_mock_async(|_body: String| {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            sse_resp(&text_sse("SLOW"))
        })
    });
    let (setup, p, tctx, opts) = executor_setup(&fx, base, None);
    let cancel = CancellationToken::new();
    let prep = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_pc",
        subagent::PROMPT_NAME,
        &json!({"preset": "worker", "task": "slow work"}),
        &tctx,
        &p,
        &cancel,
        &setup,
    )
    .await
    .expect("prepare");
    let child_id = prep.plan.job_id.clone();
    let parent = CancellationToken::new();
    let permit = crate::kernel::turn::agent_executor::acquire_slot(20, &cancel)
        .await
        .expect("slot");
    assert!(crate::kernel::turn::agent_executor::submit(
        fx.store.clone(),
        &fx.sid,
        prep,
        &opts,
        &parent,
        permit
    ));
    parent.cancel();
    let report = poll_report(&fx.sid, &child_id).await;
    assert_eq!(report.status, "cancelled", "{}", report.content);
    assert_eq!(
        crate::kernel::jobs::get(&child_id).expect("row").state,
        crate::kernel::jobs::JobState::Cancelled
    );
    crate::kernel::jobs::remove(&child_id);
    server.abort();
}

#[tokio::test]
async fn agent_executor_lease_failure_settles_error_report() {
    let mut fx = fixture("agent-executor-lease-fail");
    let (base, _b, server) =
        start_mock_async(|_body: String| Box::pin(async { sse_resp(&text_sse("UNREACHABLE")) }));
    let factory: SessionRunFactory =
        Arc::new(|_sid: &str, _p: &CancellationToken| Err("lease denied by test".to_owned()));
    let (setup, p, tctx, opts) = executor_setup(&fx, base, Some(factory));
    let cancel = CancellationToken::new();
    let prep = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_lf",
        subagent::PROMPT_NAME,
        &json!({"preset": "worker", "task": "lease work"}),
        &tctx,
        &p,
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
        &opts,
        &cancel,
        permit
    ));
    let report = poll_report(&fx.sid, &child_id).await;
    assert_eq!(report.status, "error", "{}", report.content);
    assert!(
        report.content.contains("lease denied by test"),
        "{}",
        report.content
    );
    let row = crate::kernel::jobs::get(&child_id).expect("row");
    assert_eq!(row.state, crate::kernel::jobs::JobState::Done);
    assert_eq!(row.outcome, Some(crate::kernel::jobs::JobOutcome::Error));
    crate::kernel::jobs::remove(&child_id);
    server.abort();
}

#[tokio::test]
async fn agent_executor_double_submit_same_job_refused() {
    let mut fx = fixture("agent-executor-double-submit");
    let (base, _b, server) =
        start_mock_async(|_body: String| Box::pin(async { sse_resp(&text_sse("DONE")) }));
    let (setup, p, tctx, opts) = executor_setup(&fx, base, None);
    let cancel = CancellationToken::new();
    let prep = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_d1",
        subagent::PROMPT_NAME,
        &json!({"preset": "worker", "task": "first"}),
        &tctx,
        &p,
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
        &opts,
        &cancel,
        permit
    ));
    let _ = poll_report(&fx.sid, &child_id).await;
    // Two continues prepared back to back: only the first submit may
    // take the row; the second is refused instead of covering it (B1).
    let prep_a = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_d2",
        subagent::PROMPT_NAME,
        &json!({"task": "again a", "child": child_id}),
        &tctx,
        &p,
        &cancel,
        &setup,
    )
    .await
    .expect("prepare a");
    let prep_b = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_d3",
        subagent::PROMPT_NAME,
        &json!({"task": "again b", "child": child_id}),
        &tctx,
        &p,
        &cancel,
        &setup,
    )
    .await
    .expect("prepare b");
    let permit_a = crate::kernel::turn::agent_executor::acquire_slot(20, &cancel)
        .await
        .expect("slot a");
    let permit_b = crate::kernel::turn::agent_executor::acquire_slot(20, &cancel)
        .await
        .expect("slot b");
    assert!(crate::kernel::turn::agent_executor::submit(
        fx.store.clone(),
        &fx.sid,
        prep_a,
        &opts,
        &cancel,
        permit_a
    ));
    assert!(!crate::kernel::turn::agent_executor::submit(
        fx.store.clone(),
        &fx.sid,
        prep_b,
        &opts,
        &cancel,
        permit_b
    ));
    let report = poll_report(&fx.sid, &child_id).await;
    assert_eq!(report.status, "end_turn", "{}", report.content);
    assert!(
        crate::kernel::jobs::take_completed(&fx.sid).is_empty(),
        "exactly one continue report"
    );
    assert_eq!(
        crate::kernel::jobs::get(&child_id).expect("row").state,
        crate::kernel::jobs::JobState::Done
    );
    crate::kernel::jobs::remove(&child_id);
    server.abort();
}

#[tokio::test]
async fn agent_slot_pool_global_count_fifo_and_wait_cancel() {
    use crate::kernel::turn::agent_executor::acquire_slot;
    // Retry-acquire the single global slot (limit 1) until the daemon
    // pool drains between parallel tests.
    let deadline = Instant::now() + Duration::from_secs(15);
    let first = loop {
        let tok = CancellationToken::new();
        if let Ok(Some(p)) =
            tokio::time::timeout(Duration::from_millis(200), acquire_slot(1, &tok)).await
        {
            break p;
        }
        assert!(Instant::now() < deadline, "global slot never freed");
    };
    // A second waiter at limit 1 blocks (global count), then cancels.
    let tok = CancellationToken::new();
    let waiter_tok = tok.clone();
    let waiting = tokio::spawn(async move { acquire_slot(1, &waiter_tok).await.is_some() });
    tokio::time::sleep(Duration::from_millis(150)).await;
    tok.cancel();
    let got = tokio::time::timeout(Duration::from_secs(3), waiting)
        .await
        .expect("waiter finished")
        .expect("join");
    assert!(!got, "cancelled slot wait returns no permit");
    // S5: a limit-100 permit is admitted under the same global count,
    // after which a limit-2 caller must wait (active = 2 globally) -
    // the old per-limit pools would have admitted it immediately.
    let hi_deadline = Instant::now() + Duration::from_secs(10);
    let hi = loop {
        let tok = CancellationToken::new();
        if let Ok(Some(p)) =
            tokio::time::timeout(Duration::from_millis(300), acquire_slot(100, &tok)).await
        {
            break p;
        }
        assert!(Instant::now() < hi_deadline, "limit-100 slot never granted");
    };
    let started = Instant::now();
    let tok = CancellationToken::new();
    let blocked = tokio::time::timeout(Duration::from_millis(300), acquire_slot(2, &tok)).await;
    assert!(
        blocked.is_err(),
        "limit-2 caller admitted at global active=2"
    );
    assert!(started.elapsed() >= Duration::from_millis(250));
    drop(hi);
    drop(first);
}
