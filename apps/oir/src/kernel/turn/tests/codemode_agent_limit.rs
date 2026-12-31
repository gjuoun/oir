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

/// Parent requests (carrying the parent prompt) get the codemode call then
/// the final answer; child requests get a delayed report tagged by the
/// task marker found in the request body, tracking active/max counters.
fn limit_mock(script: &'static str, metrics: Arc<Metrics>) -> MockServer {
    start_mock_async(
        move |body: String| -> Pin<Box<dyn Future<Output = Vec<u8>> + Send>> {
            let metrics = metrics.clone();
            Box::pin(async move {
                if body.contains("run all jobs") {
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

async fn run_limit_turn(tag: &str, base: String, max_parallel: u32) -> (Fixture, TurnOutcome) {
    let mut fx = fixture(tag);
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_events_mcp(
            &mut fx.store,
            &fx.sid,
            "run all jobs",
            &params(),
            &tool_ctx(&fx.dir),
            &opts_for(base.clone()),
            &cancel,
            Limits::from_parts(max_parallel),
            Subagents::On,
            None,
            test_templates(),
            Arc::new(Vec::new()),
            Arc::new(Vec::new()),
            4,
            &mut |_t: &str| {},
            &mut |_e: TurnEvent| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    // OIR-179: no step-boundary drain; settle then a continue turn
    // injects the reports (history still carries the parent marker).
    super::runner_support::continue_after_settle(
        &mut fx,
        base,
        &cancel,
        Limits::from_parts(max_parallel),
        &params(),
        test_templates(),
        None,
    )
    .await;
    (fx, outcome)
}

fn codemode_content(fx: &Fixture) -> String {
    let events = fx.store.head_path(&fx.sid).unwrap();
    let ack_ev = events
        .iter()
        .find(|e| e.kind == "tool_result")
        .expect("codemode ack");
    let payload: serde_json::Value = serde_json::from_str(&ack_ev.payload).unwrap();
    payload["content"].as_str().unwrap_or_default().to_owned()
}

fn report_texts(fx: &Fixture) -> Vec<String> {
    fx.store
        .head_path(&fx.sid)
        .unwrap()
        .iter()
        .filter(|e| e.kind == "context" && e.payload.contains("<agent-result"))
        .map(|e| {
            let v: serde_json::Value = serde_json::from_str(&e.payload).unwrap();
            v["text"]
                .as_str()
                .unwrap_or_default()
                .split('\n')
                .nth(1)
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

#[tokio::test]
async fn codemode_agent_limit_parallel_two_runs_four() {
    let script = "const rs = await Promise.all([0,1,2,3].map(i => tools.agent_prompt({ preset: 'worker', task: 'job' + i }))); return rs.join(',');";
    let metrics = Arc::new(Metrics::default());
    let (base, bodies, server) = limit_mock(script, metrics.clone());
    let (fx, outcome) = run_limit_turn("cm-agent-limit2", base, 2).await;
    server.abort();
    // OIR-179/S4+N3: first turn is 2 steps (acks, then final text),
    // plus up to one reacting step per child settling after step 1
    // (with max_parallel=2 the last two children can land on steps
    // 3 and 4); reports also land via the continue turn.
    assert!((2..=4).contains(&outcome.steps), "{outcome:?}");
    // S5 global pool: other parallel tests' jobs count against the
    // same daemon-wide slots, so this test's children may serialize
    // below 2 here; the limit itself (never above 2) plus progress
    // is the property. Exact-limit concurrency is proven by the
    // slot-pool unit test (agent_slot_pool_global_count...).
    let max_active = metrics.max.load(Ordering::SeqCst);
    assert!(
        (1..=2).contains(&max_active),
        "subagent_max_parallel=2 never exceeded, children ran: {max_active}"
    );
    assert_eq!(metrics.active.load(Ordering::SeqCst), 0);
    let content = codemode_content(&fx);
    assert_eq!(
        content.matches("Started background subagent job").count(),
        4,
        "script collects four acks, not reports: {content}"
    );
    // The four Promise.all calls reach the host in whatever order the JS
    // scheduler runs them, so compare the reports as a set: every job reports.
    let mut reports = report_texts(&fx);
    reports.sort();
    assert_eq!(
        reports,
        ["REPORT-job0", "REPORT-job1", "REPORT-job2", "REPORT-job3"],
        "all four jobs land as agent-result context events"
    );
    assert_eq!(
        child_sessions(&fx.store, &fx.sid).len(),
        4,
        "four child sessions created"
    );
    let seen = bodies.lock().expect("bodies");
    let child_n = seen.iter().filter(|b| b.contains("<active_agent")).count();
    assert_eq!(child_n, 4, "one request per child: {child_n}");
    let parent_n = seen.len() - child_n;
    assert!(
        (3..=5).contains(&parent_n),
        "parent requests (initial, final, continue, +reacting steps): {parent_n}"
    );
}

#[tokio::test]
async fn codemode_agent_limit_parallel_one_serializes() {
    let script = "const rs = await Promise.all([0,1].map(i => tools.agent_prompt({ preset: 'worker', task: 'job' + i }))); return rs.join(',');";
    let metrics = Arc::new(Metrics::default());
    let (base, _bodies, server) = limit_mock(script, metrics.clone());
    let (fx, outcome) = run_limit_turn("cm-agent-limit1", base, 1).await;
    server.abort();
    // OIR-179/S4: first turn is 2 steps (acks, then final text),
    // plus possibly one reacting step if a child settled before
    // the final inject point; reports land via the continue turn.
    assert!((2..=3).contains(&outcome.steps), "{outcome:?}");
    assert_eq!(
        metrics.max.load(Ordering::SeqCst),
        1,
        "subagent_max_parallel=1 runs children one at a time"
    );
    assert_eq!(metrics.active.load(Ordering::SeqCst), 0);
    let content = codemode_content(&fx);
    assert_eq!(
        content.matches("Started background subagent job").count(),
        2,
        "script collects two acks: {content}"
    );
    let mut reports = report_texts(&fx);
    reports.sort();
    assert_eq!(reports, ["REPORT-job0", "REPORT-job1"], "both jobs report");
    assert_eq!(child_sessions(&fx.store, &fx.sid).len(), 2, "two children");
}

#[tokio::test]
async fn codemode_agent_limit_error_does_not_block_queue() {
    let script = "const rs = await Promise.all([0,1,2].map(i => tools.agent_prompt(i === 1 ? { preset: 'worker', task: 'job1', context: 'bogus' } : { preset: 'worker', task: 'job' + i }))); return rs.join('|');";
    let metrics = Arc::new(Metrics::default());
    let (base, _bodies, server) = limit_mock(script, metrics.clone());
    let (fx, outcome) = run_limit_turn("cm-agent-limit-err", base, 1).await;
    server.abort();
    // OIR-179/S4: first turn is 2 steps (acks, then final text),
    // plus possibly one reacting step if a child settled before
    // the final inject point; reports land via the continue turn.
    assert!((2..=3).contains(&outcome.steps), "{outcome:?}");
    assert_eq!(metrics.max.load(Ordering::SeqCst), 1, "limit still honored");
    assert_eq!(metrics.active.load(Ordering::SeqCst), 0);
    let content = codemode_content(&fx);
    assert_eq!(
        content.matches("Started background subagent job").count(),
        2,
        "the two valid jobs ack: {content}"
    );
    assert!(
        content.contains("error:") && content.contains("fresh or fork"),
        "middle job failure is an error string: {content}"
    );
    let mut reports = report_texts(&fx);
    reports.sort();
    assert_eq!(
        reports,
        ["REPORT-job0", "REPORT-job2"],
        "later job still runs after the error path released the slot"
    );
    assert_eq!(
        child_sessions(&fx.store, &fx.sid).len(),
        2,
        "failed spawn creates no session"
    );
}
