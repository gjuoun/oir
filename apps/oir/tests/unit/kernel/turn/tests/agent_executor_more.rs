use super::*;
use std::time::Instant;
#[tokio::test]
async fn agent_executor_parent_cancel_cascades_to_child_job() {
    let mut fx = fixture("agent-executor-parent-cancel");
    let (base, _b, server) = start_mock_async(|_body: String| {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            tr("SLOW")
        })
    });
    let (setup, p, tctx, opts) = executor_setup(&fx, &base, None);
    let cancel = CancellationToken::new();
    let input = json!({"preset": "worker", "task": "slow work"});
    let __g0 = prep_fx(&mut fx, "call_pc", &input, &tctx, &p, &cancel, &setup).await;
    let prep = __g0.expect("prepare");
    let parent = CancellationToken::new();
    let (child_id, submitted) = submit_prep(fx.store.clone(), &fx.sid, prep, &opts, &parent).await;
    assert!(submitted);
    parent.cancel();
    let report = poll_report(&fx.sid, &child_id).await;
    assert_eq!(report.status, "cancelled");
    let __a = &jobs::get(&child_id).expect("row").state;
    let __b = &jobs::JobState::Cancelled;
    assert_eq!(__a, __b);
    jobs::remove(&child_id);
    server.abort();
}
#[tokio::test]
async fn agent_executor_lease_failure_settles_error_report() {
    let mut fx = fixture("agent-executor-lease-fail");
    let (base, _b, server) = fixed_mock(tr("UNREACHABLE"));
    let factory: SessionRunFactory =
        Arc::new(|_sid: &str, _p: &CancellationToken| Err("lease denied by test".to_owned()));
    let (setup, p, tctx, opts) = executor_setup(&fx, &base, Some(factory));
    let cancel = CancellationToken::new();
    let input = json!({"preset": "worker", "task": "lease work"});
    let __g0 = prep_fx(&mut fx, "call_lf", &input, &tctx, &p, &cancel, &setup).await;
    let prep = __g0.expect("prepare");
    let (child_id, submitted) = submit_prep(fx.store.clone(), &fx.sid, prep, &opts, &cancel).await;
    assert!(submitted);
    let report = poll_report(&fx.sid, &child_id).await;
    assert_eq!(report.status, "error");
    has(&report.content, "lease denied by test");
    let row = jobs::get(&child_id).expect("row");
    assert_eq!(row.state, jobs::JobState::Done);
    assert_eq!(row.outcome, Some(jobs::JobOutcome::Error));
    jobs::remove(&child_id);
    server.abort();
}
#[tokio::test]
async fn agent_executor_double_submit_same_job_refused() {
    let mut fx = fixture("agent-executor-double-submit");
    let (base, _b, server) = fixed_mock(tr("DONE"));
    let (setup, p, tctx, opts) = executor_setup(&fx, &base, None);
    let cancel = CancellationToken::new();
    let first = json!({"preset": "worker", "task": "first"});
    let __a0 = &mut fx;
    let __t = prep_and_submit(__a0, "call_d1", &first, &tctx, &p, &cancel, &setup, &opts);
    let (child_id, submitted) = __t.await.expect("prepare");
    assert!(submitted);
    let _ = poll_report(&fx.sid, &child_id).await;
    let again_a = json!({"task": "again a", "child": child_id});
    let __g0 = prep_fx(&mut fx, "call_d2", &again_a, &tctx, &p, &cancel, &setup).await;
    let prep_a = __g0.expect("prepare a");
    let again_b = json!({"task": "again b", "child": child_id});
    let __g0 = prep_fx(&mut fx, "call_d3", &again_b, &tctx, &p, &cancel, &setup).await;
    let prep_b = __g0.expect("prepare b");
    let __g0 = crate::kernel::turn::agent_executor::acquire_slot(20, &cancel).await;
    let permit_a = __g0.expect("slot a");
    let __g0 = crate::kernel::turn::agent_executor::acquire_slot(20, &cancel).await;
    let permit_b = __g0.expect("slot b");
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
    assert_eq!(report.status, "end_turn");
    assert_eq!(jobs::take_completed(&fx.sid).len(), 0);
    let __a = &jobs::get(&child_id).expect("row").state;
    let __b = &jobs::JobState::Done;
    assert_eq!(__a, __b);
    jobs::remove(&child_id);
    server.abort();
}
#[tokio::test]
async fn agent_slot_pool_global_count_fifo_and_wait_cancel() {
    use crate::kernel::turn::agent_executor::acquire_slot;
    let deadline = Instant::now() + Duration::from_secs(15);
    let first = loop {
        let tok = CancellationToken::new();
        if let Ok(Some(p)) =
            tokio::time::timeout(Duration::from_millis(200), acquire_slot(1, &tok)).await
        {
            break p;
        }
        assert!(Instant::now() < deadline);
    };
    let tok = CancellationToken::new();
    let waiter_tok = tok.clone();
    let waiting = tokio::spawn(async move { acquire_slot(1, &waiter_tok).await.is_some() });
    tokio::time::sleep(Duration::from_millis(150)).await;
    tok.cancel();
    let __g0 = tokio::time::timeout(Duration::from_secs(3), waiting).await;
    let __g1 = __g0.expect("waiter finished");
    let got = __g1.expect("join");
    assert!(!got);
    let hi_deadline = Instant::now() + Duration::from_secs(10);
    let hi = loop {
        let tok = CancellationToken::new();
        if let Ok(Some(p)) =
            tokio::time::timeout(Duration::from_millis(300), acquire_slot(100, &tok)).await
        {
            break p;
        }
        assert!(Instant::now() < hi_deadline);
    };
    let started = Instant::now();
    let tok = CancellationToken::new();
    let blocked = tokio::time::timeout(Duration::from_millis(300), acquire_slot(2, &tok)).await;
    assert!(blocked.is_err());
    assert!(started.elapsed() >= Duration::from_millis(250));
    drop(hi);
    drop(first);
}
