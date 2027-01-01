use super::*;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
#[derive(Default)]
struct Metrics {
    active: AtomicUsize,
    max: AtomicUsize,
    parent_reqs: AtomicUsize,
}
const MARKERS: [&str; 4] = ["job0", "job1", "job2", "job3"];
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
                        tr("PARENT FINAL")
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
                tr(&format!("REPORT-{marker}"))
            })
        },
    )
}
async fn run_limit_turn(tag: &str, base: String, max_parallel: u32) -> (Fixture, TurnOutcome) {
    let mut fx = fixture(tag);
    let cancel = CancellationToken::new();
    let outcome = run_mcp_t(
        &mut fx,
        "run all jobs",
        base.clone(),
        &cancel,
        &params(),
        Limits::from_parts(max_parallel),
        None,
        test_templates(),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    let __a0 = &mut fx;
    let __a1 = base;
    let __a2 = &cancel;
    let __a3 = Limits::from_parts(max_parallel);
    continue_after_settle(__a0, __a1, __a2, __a3, &params(), test_templates(), None).await;
    (fx, outcome)
}
fn codemode_content(fx: &Fixture) -> String {
    let events = events_of(fx);
    let payload = parse_json(&events[2].payload);
    payload["content"].as_str().unwrap_or_default().to_owned()
}
fn report_texts(fx: &Fixture) -> Vec<String> {
    fx.store
        .head_path(&fx.sid)
        .unwrap()
        .iter()
        .filter(|e| e.kind == "context" && e.payload.contains("<agent-result"))
        .map(|e| {
            let v = parse_json(&e.payload);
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
    assert!((2..=4).contains(&outcome.steps));
    let max_active = metrics.max.load(Ordering::SeqCst);
    assert!((1..=2).contains(&max_active));
    assert_eq!(metrics.active.load(Ordering::SeqCst), 0);
    let content = codemode_content(&fx);
    let __a = content.matches("Started background subagent job").count();
    assert_eq!(__a, 4);
    let mut reports = report_texts(&fx);
    reports.sort();
    let __a = &reports;
    let __b = &["REPORT-job0", "REPORT-job1", "REPORT-job2", "REPORT-job3"];
    assert_eq!(__a, __b);
    assert_eq!(child_sessions(&fx.store, &fx.sid).len(), 4);
    let seen = bodies.lock().expect("bodies");
    let child_n = seen.iter().filter(|b| b.contains("<active_agent")).count();
    assert_eq!(child_n, 4);
    let parent_n = seen.len() - child_n;
    assert!((3..=5).contains(&parent_n));
}
#[tokio::test]
async fn codemode_agent_limit_parallel_one_and_error_queue() {
    let script_one = "const rs = await Promise.all([0,1].map(i => tools.agent_prompt({ preset: 'worker', task: 'job' + i }))); return rs.join(',');";
    let script_err = "const rs = await Promise.all([0,1,2].map(i => tools.agent_prompt(i === 1 ? { preset: 'worker', task: 'job1', context: 'bogus' } : { preset: 'worker', task: 'job' + i }))); return rs.join('|');";
    for (tag, script, reports, expect_err) in [
        (
            "cm-agent-limit1",
            script_one,
            ["REPORT-job0", "REPORT-job1"],
            false,
        ),
        (
            "cm-agent-limit-err",
            script_err,
            ["REPORT-job0", "REPORT-job2"],
            true,
        ),
    ] {
        set_case(tag);
        let metrics = Arc::new(Metrics::default());
        let (base, _bodies, server) = limit_mock(script, metrics.clone());
        let (fx, outcome) = run_limit_turn(tag, base, 1).await;
        server.abort();
        assert!((2..=3).contains(&outcome.steps));
        assert_eq!(metrics.max.load(Ordering::SeqCst), 1, "{tag}");
        assert_eq!(metrics.active.load(Ordering::SeqCst), 0, "{tag}");
        let content = codemode_content(&fx);
        let __a = content.matches("Started background subagent job").count();
        assert_eq!(__a, 2, "{tag}");
        if expect_err {
            assert!(content.contains("error:") && content.contains("fresh or fork"));
        }
        let mut got = report_texts(&fx);
        got.sort();
        assert_eq!(got, reports, "{tag}");
        assert_eq!(child_sessions(&fx.store, &fx.sid).len(), 2, "{tag}");
    }
}
