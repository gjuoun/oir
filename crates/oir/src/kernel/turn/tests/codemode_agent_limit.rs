use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::agent_support::*;
use super::*;

#[derive(Default)]
struct Metrics {
    active: AtomicUsize,
    max: AtomicUsize,
    parent_reqs: AtomicUsize,
}

const MARKERS: [&str; 4] = ["job0", "job1", "job2", "job3"];

type MockServer = (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>);

/// Parent requests (`agent` in the tool list) get the codemode call then
/// the final answer; child requests get a delayed report tagged by the
/// task marker found in the request body, tracking active/max counters.
fn limit_mock(script: &'static str, metrics: Arc<Metrics>) -> MockServer {
    start_mock_async(
        move |body: String| -> Pin<Box<dyn Future<Output = Vec<u8>> + Send>> {
            let metrics = metrics.clone();
            Box::pin(async move {
                if body.contains("\"name\":\"agent\"") {
                    let n = metrics.parent_reqs.fetch_add(1, Ordering::SeqCst);
                    return if n == 0 {
                        codemode_sse("call_cm_lim", script)
                    } else {
                        sse_resp(&text_sse("PARENT FINAL"))
                    };
                }
                let marker = MARKERS
                    .iter()
                    .find(|m| body.contains(**m))
                    .copied()
                    .unwrap_or("job?");
                let cur = metrics.active.fetch_add(1, Ordering::SeqCst) + 1;
                metrics.max.fetch_max(cur, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(90)).await;
                metrics.active.fetch_sub(1, Ordering::SeqCst);
                sse_resp(&text_sse(&format!("REPORT-{marker}")))
            })
        },
    )
}

async fn run_limit_turn(
    tag: &str,
    base: String,
    max_parallel: u32,
    max_depth: u8,
) -> (Fixture, TurnOutcome) {
    let mut fx = fixture(tag);
    let gate = GateCtx::new(&fx.dir, PermissionMode::Ask);
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_limits(
            &mut fx.store,
            &fx.sid,
            "run all jobs",
            &params(10),
            &gate,
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            Limits::from_parts(max_parallel, max_depth),
            Subagents::On,
            &mut |_t: &str| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    (fx, outcome)
}

fn codemode_content(fx: &Fixture) -> String {
    let events = fx.store.head_path(&fx.sid).unwrap();
    let payload: serde_json::Value = serde_json::from_str(&events[2].payload).unwrap();
    payload["content"].as_str().unwrap_or_default().to_owned()
}

#[tokio::test]
async fn codemode_agent_limit_parallel_two_queues_fifo() {
    let script = "const rs = await Promise.all([0,1,2,3].map(i => tools.agent({ task: 'job' + i }))); return rs.join(',');";
    let metrics = Arc::new(Metrics::default());
    let (base, bodies, server) = limit_mock(script, metrics.clone());
    let (fx, outcome) = run_limit_turn("cm-agent-limit2", base, 2, 1).await;
    server.abort();
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    assert_eq!(
        metrics.max.load(Ordering::SeqCst),
        2,
        "subagent_max_parallel=2 bounds concurrent children"
    );
    assert_eq!(metrics.active.load(Ordering::SeqCst), 0);
    let content = codemode_content(&fx);
    assert!(
        content.contains("REPORT-job0,REPORT-job1,REPORT-job2,REPORT-job3"),
        "all four reports return in index order: {content}"
    );
    assert_eq!(
        child_sessions(&fx.store, &fx.sid).len(),
        4,
        "four child sessions created"
    );
    assert_eq!(
        bodies.lock().expect("bodies").len(),
        6,
        "2 parent + 4 child requests"
    );
}

#[tokio::test]
async fn codemode_agent_limit_parallel_one_serializes() {
    let script = "const rs = await Promise.all([0,1].map(i => tools.agent({ task: 'job' + i }))); return rs.join(',');";
    let metrics = Arc::new(Metrics::default());
    let (base, _bodies, server) = limit_mock(script, metrics.clone());
    let (fx, outcome) = run_limit_turn("cm-agent-limit1", base, 1, 1).await;
    server.abort();
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    assert_eq!(
        metrics.max.load(Ordering::SeqCst),
        1,
        "subagent_max_parallel=1 runs children one at a time"
    );
    assert_eq!(metrics.active.load(Ordering::SeqCst), 0);
    let content = codemode_content(&fx);
    assert!(
        content.contains("REPORT-job0,REPORT-job1"),
        "both reports return in index order: {content}"
    );
    assert_eq!(child_sessions(&fx.store, &fx.sid).len(), 2, "two children");
}

#[tokio::test]
async fn codemode_agent_limit_error_releases_slot() {
    let script = "const rs = await Promise.allSettled([0,1,2].map(i => tools.agent(i === 1 ? { task: 'job1', isolation: 'worktree' } : { task: 'job' + i }))); return rs.map(r => r.status + ':' + (r.status === 'fulfilled' ? r.value : r.reason.message)).join('|');";
    let metrics = Arc::new(Metrics::default());
    let (base, _bodies, server) = limit_mock(script, metrics.clone());
    let (fx, outcome) = run_limit_turn("cm-agent-limit-err", base, 1, 1).await;
    server.abort();
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    assert_eq!(metrics.max.load(Ordering::SeqCst), 1, "limit still honored");
    assert_eq!(metrics.active.load(Ordering::SeqCst), 0);
    let content = codemode_content(&fx);
    assert!(
        content.contains("fulfilled:REPORT-job0"),
        "first job succeeds: {content}"
    );
    assert!(
        content.contains("rejected:") && content.contains("worktree"),
        "middle job fails after taking the slot: {content}"
    );
    assert!(
        content.contains("fulfilled:REPORT-job2"),
        "later job still runs after the error path released the slot: {content}"
    );
    assert_eq!(
        child_sessions(&fx.store, &fx.sid).len(),
        2,
        "failed worktree spawn creates no session"
    );
}
