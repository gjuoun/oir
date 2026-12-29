use std::future::Future;
use std::pin::Pin;
use std::time::{Duration, Instant};

use super::agent_support::*;
use super::*;
use crate::kernel::turn::compact::codemode_result;

type MockFuture = Pin<Box<dyn Future<Output = Vec<u8>> + Send>>;

/// Run one codemode `tools.agent` script with a tight script budget through
/// the real turn-loop `codemode_result` (no parent model turn needed: the
/// mock serves the child's model requests).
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
    let mut setup = TurnSetup::root(
        Limits::default(),
        Subagents::On,
        None,
        None,
        Path::new("/work"),
    );
    setup.set_templates(test_templates(), true);
    let opts = opts_for(base);
    let input = json!({ "code": script });
    let limits = crate::kernel::codemode::Limits {
        timeout_ms: Some(timeout_ms),
        ..crate::kernel::codemode::Limits::default()
    };
    let started = Instant::now();
    let payload = codemode_result(
        &fx.store,
        &fx.sid,
        "call_cm",
        &input,
        &tctx,
        &p,
        &setup,
        &opts,
        &cancel,
        &limits,
        &mut |_event| {},
    )
    .await;
    let elapsed = started.elapsed();
    (payload, elapsed, bodies, server)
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
                sse_resp(&text_sse("SLOW CHILD REPORT"))
            })
        },
        CancellationToken::new(),
    )
    .await;
    assert!(
        !payload.is_error,
        "ack returns inside the 50 ms budget: {}",
        payload.content
    );
    assert!(
        payload.content.contains("Started background subagent job"),
        "{}",
        payload.content
    );
    // Bound tracks the child delay (600ms): waiting for the child
    // would take at least that long; the ack must return well
    // before it, with slack for loaded CI timers.
    assert!(
        elapsed < Duration::from_millis(600),
        "script did not wait for the slow job: elapsed {elapsed:?}"
    );
    // The independent executor starts the child even though the
    // script already returned: exactly one child request lands.
    let deadline = Instant::now() + Duration::from_secs(2);
    let n = loop {
        let n = bodies.lock().expect("bodies").len();
        if n >= 1 {
            break n;
        }
        assert!(Instant::now() < deadline, "child request never started");
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    assert_eq!(n, 1, "exactly one child request");
    server.abort();
}

#[tokio::test]
async fn codemode_timeout_cpu_spin_after_child_still_times_out() {
    let (payload, elapsed, _bodies, server) = run_script(
        "cm-timeout-spin",
        "await tools.agent_prompt({ preset: 'worker', task: 'job' }); while (true) {}",
        50,
        |_body| Box::pin(async { sse_resp(&text_sse("CHILD OK")) }),
        CancellationToken::new(),
    )
    .await;
    assert!(payload.is_error, "{}", payload.content);
    assert!(
        payload.content.contains("timed out after 50 ms"),
        "CPU spin after the child still hits the script deadline: {}",
        payload.content
    );
    assert!(elapsed < Duration::from_secs(2), "elapsed {elapsed:?}");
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
        |_body| Box::pin(async { sse_resp(&text_sse("NEVER")) }),
        cancel,
    )
    .await;
    assert!(
        payload.content.contains("cancelled"),
        "cancel surfaces: {}",
        payload.content
    );
    assert!(
        elapsed < Duration::from_millis(1_000),
        "returns promptly, elapsed {elapsed:?}"
    );
    assert_eq!(
        bodies.lock().expect("bodies").len(),
        0,
        "no child request after cancel"
    );
    server.abort();
}

#[tokio::test]
async fn codemode_concurrent_continue_same_job_settles() {
    // B1 regression: Promise.all with two continues of the same
    // finished job. Exactly one may run; the row must settle to a
    // terminal state with exactly one report (never stuck Queued).
    let fx = fixture("cm-continue-race");
    let (base, _bodies, server) =
        start_mock_async(|_body: String| Box::pin(async { sse_resp(&text_sse("CHILD REPORT")) }));
    let tctx = tool_ctx(&fx.dir);
    let p = params();
    let mut setup = TurnSetup::root(
        Limits::default(),
        Subagents::On,
        None,
        None,
        Path::new("/work"),
    );
    setup.set_templates(test_templates(), true);
    let opts = opts_for(base);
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
            codemode_result(
                &store,
                &sid,
                "call_cm",
                &input,
                &tctx,
                &p,
                &setup,
                &opts,
                &cancel,
                &crate::kernel::codemode::Limits::default(),
                &mut |_e| {},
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
    assert!(!first.is_error, "{}", first.content);
    let job_id = first
        .content
        .split("job ")
        .nth(1)
        .and_then(|s| s.split_whitespace().next())
        .expect("job id in ack")
        .to_owned();
    // Wait for the first run to settle, then drain its report.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match crate::kernel::jobs::get(&job_id) {
            Some(row)
                if matches!(
                    row.state,
                    crate::kernel::jobs::JobState::Done | crate::kernel::jobs::JobState::Cancelled
                ) =>
            {
                break;
            }
            _ => assert!(Instant::now() < deadline, "first run never settled"),
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    let _ = crate::kernel::jobs::take_completed(&fx.sid);
    let script = format!(
        "return await Promise.all([tools.agent_prompt({{ job_id: '{job_id}', task: 'again' }}), tools.agent_prompt({{ job_id: '{job_id}', task: 'again' }})]);"
    );
    let second = tokio::time::timeout(Duration::from_secs(10), run(script))
        .await
        .expect("concurrent continue hung (B1)");
    assert_eq!(
        second
            .content
            .matches("Started background subagent job")
            .count(),
        1,
        "exactly one continue starts: {}",
        second.content
    );
    assert_eq!(
        second.content.matches("is running or queued").count(),
        1,
        "the other continue is refused: {}",
        second.content
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let reports = loop {
        let done: Vec<_> = crate::kernel::jobs::take_completed(&fx.sid)
            .into_iter()
            .filter(|r| r.job_id == job_id)
            .collect();
        if !done.is_empty() {
            break done;
        }
        assert!(Instant::now() < deadline, "continue report never landed");
        tokio::time::sleep(Duration::from_millis(15)).await;
    };
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].status, "end_turn", "{}", reports[0].content);
    assert_eq!(
        crate::kernel::jobs::wait_state(&fx.sid, crate::kernel::jobs::JobKind::Agent),
        crate::kernel::jobs::WaitState::Idle,
        "row must not stay live"
    );
    assert_eq!(
        crate::kernel::jobs::get(&job_id).expect("row").state,
        crate::kernel::jobs::JobState::Done
    );
    crate::kernel::jobs::remove(&job_id);
    server.abort();
}
