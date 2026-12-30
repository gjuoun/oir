//! Rule 8 reclaim on child settle (OIR-180 Step 10): a notify=false
//! long-running bash job owned by the child is killed before the parent
//! report is enqueued.

use super::*;
use crate::kernel::jobs::{JobKind, JobOutcome, JobState};
use std::time::{Duration, Instant};

#[tokio::test]
async fn agent_settle_kills_notify_false_child_jobs_before_report() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let fx = fixture("agent-cleanup-notify-false");
    let bash_args = serde_json::to_string(
        &json!({"command": "printf bg; sleep 30", "background": true, "notify": false}),
    )
    .unwrap();
    let counter = Arc::new(AtomicUsize::new(0));
    let (base, _bodies, server) = start_mock_async(move |_body: String| {
        let counter = counter.clone();
        let bash_args = bash_args.clone();
        Box::pin(async move {
            match counter.fetch_add(1, Ordering::SeqCst) {
                0 => sse_resp(&tool_call_sse("call_bg", "bash", &bash_args)),
                _ => sse_resp(&text_sse("CHILD DONE")),
            }
        })
    });
    let mut setup = TurnSetup::root(Limits::default(), Subagents::On, None, None, &fx.dir);
    setup.set_templates(test_templates(), false);
    let cancel = CancellationToken::new();
    let mut store = fx.store.clone();
    let prep = prepare_agent_call(
        &mut store,
        &fx.sid,
        "call_cleanup",
        subagent::PROMPT_NAME,
        &json!({"preset": "worker", "task": "background work"}),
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
    let deadline = Instant::now() + Duration::from_secs(10);
    let report = loop {
        let done = crate::kernel::jobs::take_completed(&fx.sid);
        if let Some(r) = done.into_iter().find(|r| r.job_id == child_id) {
            break r;
        }
        assert!(Instant::now() < deadline, "report never landed");
        tokio::time::sleep(Duration::from_millis(15)).await;
    };
    assert!(report.content.contains("CHILD DONE"), "{}", report.content);
    let rows: Vec<_> = crate::kernel::jobs::list_for_owner(&child_id);
    let child_bash = rows
        .iter()
        .find(|r| r.kind == JobKind::Bash)
        .expect("child bash row");
    assert_eq!(child_bash.state, JobState::Cancelled);
    let d = crate::kernel::jobs::get(&child_bash.id).expect("detail");
    assert_eq!(d.outcome, Some(JobOutcome::Killed));
    assert!(
        crate::kernel::jobs::take_completed(&fx.sid).is_empty(),
        "exactly one parent report"
    );
    crate::kernel::jobs::remove(&child_id);
    server.abort();
}

#[tokio::test]
async fn agent_timeout_kills_foreground_bash_child_quickly() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let fx = fixture("agent-timeout-fg-bash");
    let bash_args = serde_json::to_string(&json!({"command": "printf hi; sleep 30"})).unwrap();
    let counter = Arc::new(AtomicUsize::new(0));
    let (base, _bodies, server) = start_mock_async(move |_body: String| {
        let counter = counter.clone();
        let bash_args = bash_args.clone();
        Box::pin(async move {
            match counter.fetch_add(1, Ordering::SeqCst) {
                0 => sse_resp(&tool_call_sse("call_fg", "bash", &bash_args)),
                _ => sse_resp(&text_sse("NEVER")),
            }
        })
    });
    let mut setup = TurnSetup::root(Limits::default(), Subagents::On, None, None, &fx.dir);
    setup.set_templates(test_templates(), false);
    let cancel = CancellationToken::new();
    let mut store = fx.store.clone();
    let prep = prepare_agent_call(
        &mut store,
        &fx.sid,
        "call_fg_timeout",
        subagent::PROMPT_NAME,
        &json!({"preset": "worker", "task": "fg work", "timeout_ms": 250}),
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
    let started = Instant::now();
    assert!(crate::kernel::turn::agent_executor::submit(
        fx.store.clone(),
        &fx.sid,
        prep,
        &opts_for(base),
        &cancel,
        permit
    ));
    let deadline = Instant::now() + Duration::from_secs(8);
    let report = loop {
        let done = crate::kernel::jobs::take_completed(&fx.sid);
        if let Some(r) = done.into_iter().find(|r| r.job_id == child_id) {
            break r;
        }
        assert!(Instant::now() < deadline, "timeout report never landed");
        tokio::time::sleep(Duration::from_millis(15)).await;
    };
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "foreground bash stalled timeout: {:?}",
        started.elapsed()
    );
    assert_eq!(report.status, "timeout", "{}", report.content);
    assert_eq!(report.outcome, JobOutcome::Timeout);
    let rows = crate::kernel::jobs::list_for_owner(&child_id);
    let fg_row = rows
        .iter()
        .find(|r| r.kind == JobKind::Bash)
        .expect("child bash row");
    assert_eq!(
        fg_row.state,
        JobState::Cancelled,
        "fg bash killed with child"
    );
    crate::kernel::jobs::remove(&child_id);
    server.abort();
}

#[test]
fn agent_rejects_huge_timeout_ms() {
    let templates = test_templates();
    let err = subagent::parse_agent_request_for(
        subagent::PROMPT_NAME,
        &json!({"preset": "worker", "task": "x", "timeout_ms": u64::MAX}),
        templates.as_slice(),
    )
    .expect_err("huge timeout must be rejected");
    assert!(err.to_string().contains("timeout_ms"), "{err}");
}
