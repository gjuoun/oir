use super::*;
use crate::kernel::turn::compact::codemode_result;
use std::future::Future;
use std::pin::Pin;
use std::time::{Duration, Instant};
type MockFuture = Pin<Box<dyn Future<Output = Vec<u8>> + Send>>;
fn work_setup() -> TurnSetup {
    let __a0 = Limits::default();
    let mut setup = TurnSetup::root(__a0, Subagents::On, None, None, Path::new("/work"));
    setup.set_templates(test_templates(), true);
    setup
}
#[allow(clippy::too_many_arguments)]
async fn run_cm(
    store: &Store,
    sid: &str,
    input: &serde_json::Value,
    tctx: &ToolCtx,
    p: &TurnParams,
    setup: &TurnSetup,
    opts: &StreamOptions,
    cancel: &CancellationToken,
    limits: &crate::kernel::codemode::Limits,
) -> dispatch::ToolResultPayload {
    codemode_result(
        store,
        sid,
        "call_cm",
        input,
        tctx,
        p,
        setup,
        opts,
        cancel,
        limits,
        &mut |_event| {},
    )
    .await
}
async fn run_script<F>(
    tag: &str,
    script: &str,
    timeout_ms: u64,
    handler: F,
    cancel: CancellationToken,
) -> (
    dispatch::ToolResultPayload,
    Duration,
    Arc<Mutex<Vec<String>>>,
    tokio::task::JoinHandle<()>,
)
where
    F: Fn(String) -> MockFuture + Send + Sync + 'static,
{
    let fx = fixture(tag);
    let (base, bodies, server) = start_mock_async(handler);
    let tctx = tool_ctx(&fx.dir);
    let p = params();
    let setup = work_setup();
    let opts = opts_for(&base);
    let input = json!({ "code": script });
    let limits = crate::kernel::codemode::Limits {
        timeout_ms: Some(timeout_ms),
        ..crate::kernel::codemode::Limits::default()
    };
    let started = Instant::now();
    let payload = run_cm(
        &fx.store, &fx.sid, &input, &tctx, &p, &setup, &opts, &cancel, &limits,
    )
    .await;
    (payload, started.elapsed(), bodies, server)
}
#[tokio::test]
async fn codemode_timeout_slow_child_no_longer_blocks_script() {
    let (payload, elapsed, bodies, server) = run_script(
        "cm-timeout-slow",
        "return await tools.agent_prompt({ preset: 'worker', task: 'slow child' });",
        50,
        |_body| {
            Box::pin(async {
                tokio::time::sleep(Duration::from_millis(600)).await;
                tr("SLOW CHILD REPORT")
            })
        },
        CancellationToken::new(),
    )
    .await;
    assert!(!payload.is_error);
    has(&payload.content, "Started background subagent job");
    assert!(elapsed < Duration::from_millis(600));
    let __a0 = "child request never started";
    wait_until(|| !bodies.lock().expect("bodies").is_empty(), __a0).await;
    assert_eq!(bodies.lock().expect("bodies").len(), 1);
    server.abort();
}
#[tokio::test]
async fn codemode_timeout_cpu_spin_after_child_still_times_out() {
    let (payload, elapsed, _bodies, server) = run_script(
        "cm-timeout-spin",
        "await tools.agent_prompt({ preset: 'worker', task: 'job' }); while (true) {}",
        50,
        |_body| Box::pin(async { tr("CHILD OK") }),
        CancellationToken::new(),
    )
    .await;
    assert!(payload.is_error);
    has(&payload.content, "timed out after 50 ms");
    assert!(elapsed < Duration::from_secs(2));
    server.abort();
}
#[tokio::test]
async fn codemode_timeout_cancelled_before_child_returns_cancelled() {
    let cancel = CancellationToken::new();
    cancel.cancel();
    let (payload, elapsed, bodies, server) = run_script(
        "cm-timeout-cancel",
        "return await tools.agent_prompt({ preset: 'worker', task: 'slow child' });",
        5_000,
        |_body| Box::pin(async { tr("NEVER") }),
        cancel,
    )
    .await;
    has(&payload.content, "cancelled");
    assert!(elapsed < Duration::from_millis(1_000));
    assert_eq!(bodies.lock().expect("bodies").len(), 0);
    server.abort();
}
#[tokio::test]
async fn codemode_concurrent_continue_same_job_settles() {
    let fx = fixture("cm-continue-race");
    let (base, _bodies, server) =
        start_mock_async(|_body: String| Box::pin(async { tr("CHILD REPORT") }));
    let tctx = tool_ctx(&fx.dir);
    let p = params();
    let setup = work_setup();
    let opts = opts_for(&base);
    let cancel = CancellationToken::new();
    let sid = fx.sid.clone();
    let run = |code: String| {
        let input = json!({ "code": code });
        let (store, sid, tctx, p, setup, opts, cancel) = (
            fx.store.clone(),
            sid.clone(),
            tctx.clone(),
            p.clone(),
            setup.clone(),
            opts.clone(),
            cancel.clone(),
        );
        async move {
            run_cm(
                &store,
                &sid,
                &input,
                &tctx,
                &p,
                &setup,
                &opts,
                &cancel,
                &crate::kernel::codemode::Limits::default(),
            )
            .await
        }
    };
    let first = tokio::time::timeout(
        Duration::from_secs(10),
        run("return await tools.agent_prompt({ preset: 'worker', task: 'first' });".to_owned()),
    )
    .await
    .expect("first script hung");
    assert!(!first.is_error);
    let __c1 = first.content.split("job ").nth(1);
    let __g0 = __c1.and_then(|s| s.split_whitespace().next());
    let job_id = __g0.expect("job id in ack").to_owned();
    wait_until(
        || {
            matches!(
                jobs::get(&job_id),
                Some(row) if matches!(
                    row.state,
                    jobs::JobState::Done | jobs::JobState::Cancelled
                )
            )
        },
        "first run never settled",
    )
    .await;
    let _ = jobs::take_completed(&fx.sid);
    let script = format!(
        "return await Promise.all([tools.agent_prompt({{ job_id: '{job_id}', task: 'again' }}), tools.agent_prompt({{ job_id: '{job_id}', task: 'again' }})]);"
    );
    let __g0 = tokio::time::timeout(Duration::from_secs(10), run(script)).await;
    let second = __g0.expect("concurrent continue hung (B1)");
    assert_eq!(
        second
            .content
            .matches("Started background subagent job")
            .count(),
        1
    );
    assert_eq!(second.content.matches("is running or queued").count(), 1);
    let deadline = Instant::now() + Duration::from_secs(10);
    let reports = loop {
        let __c1 = jobs::take_completed(&fx.sid).into_iter();
        let done: Vec<_> = __c1.filter(|r| r.job_id == job_id).collect();
        if !done.is_empty() {
            break done;
        }
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(15)).await;
    };
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].status, "end_turn");
    let __a = jobs::wait_state(&fx.sid, jobs::JobKind::Agent);
    assert_eq!(__a, jobs::WaitState::Idle);
    assert_eq!(jobs::get(&job_id).expect("row").state, jobs::JobState::Done);
    jobs::remove(&job_id);
    server.abort();
}
