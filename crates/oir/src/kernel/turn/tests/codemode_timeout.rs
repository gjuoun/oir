use std::future::Future;
use std::pin::Pin;
use std::time::{Duration, Instant};

use super::agent_support::*;
use super::*;
use crate::kernel::turn::agent_slots::AgentSlots;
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
) -> (dispatch::ToolResultPayload, Duration, usize)
where
    F: Fn(String) -> MockFuture + Send + Sync + 'static,
{
    let fx = fixture(tag);
    let (base, bodies, server) = start_mock_async(handler);
    let tctx = tool_ctx(&fx.dir);
    let p = params(10);
    let setup = TurnSetup::root(
        Limits::default(),
        Subagents::On,
        None,
        None,
        Path::new("/work"),
    );
    let opts = opts_for(base);
    let slots = AgentSlots::new(1);
    let mut pending = Vec::new();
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
        &mut pending,
        &slots,
        &limits,
    )
    .await;
    let elapsed = started.elapsed();
    server.abort();
    let n = bodies.lock().expect("bodies").len();
    (payload, elapsed, n)
}

#[tokio::test]
async fn codemode_timeout_slow_child_extends_deadline() {
    let (payload, elapsed, requests) = run_script(
        "cm-timeout-slow",
        "return await tools.agent({ task: 'slow child', background: false });",
        50,
        |_body| {
            Box::pin(async {
                tokio::time::sleep(Duration::from_millis(150)).await;
                sse_resp(&text_sse("SLOW CHILD REPORT"))
            })
        },
        CancellationToken::new(),
    )
    .await;
    assert!(
        !payload.is_error,
        "50 ms script budget must not kill a 150 ms child wait: {}",
        payload.content
    );
    assert!(
        payload.content.contains("SLOW CHILD REPORT"),
        "{}",
        payload.content
    );
    assert!(elapsed >= Duration::from_millis(150), "elapsed {elapsed:?}");
    assert_eq!(requests, 1, "one child model request");
}

#[tokio::test]
async fn codemode_timeout_cpu_spin_after_child_still_times_out() {
    let (payload, elapsed, _requests) = run_script(
        "cm-timeout-spin",
        "await tools.agent({ task: 'job', background: false }); while (true) {}",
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
}

#[tokio::test]
async fn codemode_timeout_cancel_during_child_returns_cancelled() {
    let cancel = CancellationToken::new();
    let handler_cancel = cancel.clone();
    let (payload, elapsed, requests) = run_script(
        "cm-timeout-cancel",
        "return await tools.agent({ task: 'slow child', background: false });",
        5_000,
        move |_body| {
            let c = handler_cancel.clone();
            Box::pin(async move {
                // The parent turn is cancelled while the child is running.
                c.cancel();
                tokio::time::sleep(Duration::from_millis(1_500)).await;
                sse_resp(&text_sse("NEVER"))
            })
        },
        cancel,
    )
    .await;
    assert!(!payload.is_error, "{}", payload.content);
    assert!(
        payload.content.contains("error: cancelled"),
        "cancel surfaces as an error string: {}",
        payload.content
    );
    assert!(
        elapsed < Duration::from_millis(1_000),
        "child future dropped promptly, elapsed {elapsed:?}"
    );
    assert_eq!(requests, 1, "no extra child requests after cancel");
}
