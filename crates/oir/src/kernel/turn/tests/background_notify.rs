use super::agent_support::{multi_tool_calls_sse, sse_resp};
use super::*;
fn job_id_from_body(body: &str) -> String {
    let start = body.find("[job j").expect("job handle in request body") + 5;
    let rest = &body[start..];
    rest[..rest.find(' ').expect("job id terminator")].to_string()
}
fn session_ctx(fx: &Fixture) -> ToolCtx {
    ToolCtx {
        cwd: fx.dir.clone(),
        session: Some(fx.sid.clone()),
        ..ToolCtx::default()
    }
}
async fn run_turn_on(
    fx: &mut Fixture,
    responses: Vec<Vec<u8>>,
    prompt: &str,
) -> (Arc<Mutex<Vec<String>>>, TurnOutcome, Duration) {
    let responses = Arc::new(responses);
    let (base, bodies, server) = start_mock(move |n| {
        let idx = (n - 1).min(responses.len() - 1);
        responses[idx].clone()
    });
    let cancel = CancellationToken::new();
    let ctx = session_ctx(fx);
    let started = std::time::Instant::now();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_limits(
            &mut fx.store,
            &fx.sid,
            prompt,
            &params(),
            &ctx,
            &opts_for(base),
            &cancel,
            Limits::default(),
            Subagents::On,
            &mut |_t: &str| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    let elapsed = started.elapsed();
    server.abort();
    (bodies, outcome, elapsed)
}
async fn run_bg_turn(
    tag: &str,
    responses: Vec<Vec<u8>>,
    prompt: &str,
) -> (Fixture, Arc<Mutex<Vec<String>>>, TurnOutcome, Duration) {
    let mut fx = fixture(tag);
    let (bodies, outcome, elapsed) = run_turn_on(&mut fx, responses, prompt).await;
    (fx, bodies, outcome, elapsed)
}
#[tokio::test]
async fn turn_ends_before_notify_job_and_next_turn_injects() {
    let args = serde_json::to_string(&json!({
        "command": "sleep 2; printf done",
        "background": true
    }))
    .unwrap();
    let responses = vec![
        sse_resp(&tool_call_sse("call_bash", "bash", &args)),
        sse_resp(&text_sse("waiting")),
    ];
    let (mut fx, bodies, outcome, elapsed) =
        run_bg_turn("bg-notify-wait", responses, "run bg").await;
    let seen = bodies.lock().expect("bodies").clone();
    assert_eq!(seen.len(), 2, "turn ends without waiting: {seen:?}");
    assert!(
        elapsed < Duration::from_secs(1),
        "did not wait 2s job: {elapsed:?}"
    );
    assert_eq!(outcome.stop_reason.as_deref(), Some("end_turn"));
    crate::tools::shell::wait_completed(&fx.sid).await;
    let (bodies2, outcome2, _) =
        run_turn_on(&mut fx, vec![sse_resp(&text_sse("all done"))], "continue").await;
    let seen2 = bodies2.lock().expect("bodies").clone();
    assert_eq!(seen2.len(), 1, "{seen2:?}");
    assert!(
        seen2[0].contains(r#"<bash-result job-id=\"j"#) && seen2[0].contains("completed (exit 0)"),
        "next turn first step injects bash-result: {}",
        seen2[0]
    );
    assert_eq!(outcome2.stop_reason.as_deref(), Some("end_turn"));
    let events = fx.store.head_path(&fx.sid).expect("head path");
    assert!(
        events
            .iter()
            .any(|e| e.kind == "context" && e.payload.contains(r#"<bash-result job-id=\"j"#)),
        "bash-result context event recorded"
    );
}
#[tokio::test]
async fn turn_end_skips_notify_false_job() {
    let args = serde_json::to_string(&json!({
        "command": "sleep 2; printf done",
        "background": true,
        "notify": false
    }))
    .unwrap();
    let responses = vec![
        sse_resp(&tool_call_sse("call_bash", "bash", &args)),
        sse_resp(&text_sse("waiting")),
    ];
    let (fx, bodies, outcome, elapsed) = run_bg_turn("bg-notify-false", responses, "run bg").await;
    let seen = bodies.lock().expect("bodies").clone();
    assert_eq!(seen.len(), 2, "2 model requests: {seen:?}");
    assert!(
        elapsed < Duration::from_secs(1),
        "did not wait for a notify=false job: {elapsed:?}"
    );
    assert_eq!(outcome.stop_reason.as_deref(), Some("end_turn"));
    let events = fx.store.head_path(&fx.sid).expect("head path");
    assert!(
        !events
            .iter()
            .any(|e| e.kind == "context" && e.payload.contains("<bash-result")),
        "notify=false job is silent: {events:?}"
    );
    let id = job_id_from_body(&seen[1]);
    // OIR-177: direct process path owner-filters; kill as the owning session.
    let kill_ctx = ToolCtx {
        cwd: fx.dir.clone(),
        session: Some(fx.sid.clone()),
        ..ToolCtx::default()
    };
    let killed =
        crate::tools::shell::process(&json!({"action": "kill", "job_id": id}), &kill_ctx).await;
    assert!(!killed.is_error, "{}", killed.content);
}

fn status_calls_sse(job_id: &str, n: usize) -> String {
    let args = serde_json::to_string(&json!({"action": "status", "job_id": job_id})).unwrap();
    let ids: Vec<String> = (0..n).map(|i| format!("call_s{i}")).collect();
    let calls: Vec<(&str, &str, &str)> = ids
        .iter()
        .map(|id| (id.as_str(), "process", args.as_str()))
        .collect();
    multi_tool_calls_sse(&calls)
}

fn tool_results(fx: &Fixture) -> Vec<serde_json::Value> {
    fx.store
        .head_path(&fx.sid)
        .expect("head path")
        .iter()
        .filter(|e| e.kind == "tool_result")
        .map(|e| serde_json::from_str(&e.payload).expect("tool_result payload"))
        .collect()
}

fn assert_poll_limit_results(results: &[serde_json::Value]) {
    assert_eq!(results.len(), 5, "{results:?}");
    for r in &results[..4] {
        assert_eq!(r["is_error"], json!(false), "{r}");
        assert!(
            !r["content"].as_str().unwrap_or("").contains("poll limit"),
            "{r}"
        );
    }
    let fourth = &results[4];
    assert_eq!(fourth["is_error"], json!(true), "{fourth}");
    let content = fourth["content"].as_str().unwrap_or("");
    assert!(
        content.contains("poll limit reached (5 job queries in the last 10 tool calls)"),
        "{fourth}"
    );
}

#[tokio::test]
#[rustfmt::skip]
async fn poll_limit_stop_ends_turn_without_running_notify_job() {
    let mut fx = fixture("bg-poll-stop");
    let params = params();
    let cancel = CancellationToken::new();
    let cwd = fx.dir.clone();
    let setup = TurnSetup::root(Limits::default(), Subagents::On, None, None, &cwd);
    let hook_ctx = crate::kernel::hooks::HookCtx { cwd: &cwd, session_id: &fx.sid, cancel: &cancel };
    let out = super::super::background::stop_on_poll_limit(
        &mut fx.store, &fx.sid, &params, &hook_ctx, &setup, &cancel,
        1, Usage::default(), false, &mut |_| {},
    ).await.expect("turn ok");
    let outcome = out.expect("outcome");
    assert_eq!(outcome.stop_reason.as_deref(), Some("poll_limit"));
}

#[tokio::test]
async fn repeated_status_reads_of_completed_job_do_not_trigger() {
    // OIR-177: job tools are owner-isolated (this job previously was
    // read cross-owner through the unfiltered direct path), so the
    // job belongs to the turn's own session.
    let mut fx = fixture("bg-poll-completed");
    let job = crate::tools::shell::spawn_background(
        "printf done",
        &std::env::temp_dir(),
        Some(fx.sid.clone()),
        true,
    )
    .expect("spawn");
    crate::tools::shell::wait_completed(&fx.sid).await;
    let responses = vec![
        sse_resp(&status_calls_sse(&job.id, 4)),
        sse_resp(&text_sse("still here")),
    ];
    let (bodies, outcome, _elapsed) = run_turn_on(&mut fx, responses, "poll").await;
    let seen = bodies.lock().expect("bodies").clone();
    assert_eq!(
        seen.len(),
        2,
        "4 status calls do not end the turn: {seen:?}"
    );
    assert_eq!(outcome.stop_reason.as_deref(), Some("end_turn"));
    let results = tool_results(&fx);
    assert_eq!(results.len(), 4, "{results:?}");
    for r in &results {
        assert_eq!(r["is_error"], json!(false), "{r}");
        assert!(
            !r["content"].as_str().unwrap_or("").contains("poll limit"),
            "{r}"
        );
    }
}

#[tokio::test]
async fn turn_poll_limit_ends_immediately_and_next_turn_injects() {
    let mut fx = fixture("bg-poll-wait");
    let job = crate::tools::shell::spawn_background(
        "sleep 2; printf done",
        &fx.dir,
        Some(fx.sid.clone()),
        true,
    )
    .expect("spawn");
    let responses = vec![sse_resp(&status_calls_sse(&job.id, 5))];
    let (bodies, outcome, elapsed) = run_turn_on(&mut fx, responses, "poll").await;
    let seen = bodies.lock().expect("bodies").clone();
    assert_eq!(seen.len(), 1, "only the poll batch request: {seen:?}");
    assert!(
        elapsed < Duration::from_secs(1),
        "poll_limit did not wait: {elapsed:?}"
    );
    assert_eq!(outcome.stop_reason.as_deref(), Some("poll_limit"));
    assert_poll_limit_results(&tool_results(&fx));
    crate::tools::shell::wait_completed(&fx.sid).await;
    let (bodies2, outcome2, _) =
        run_turn_on(&mut fx, vec![sse_resp(&text_sse("all done"))], "continue").await;
    let seen2 = bodies2.lock().expect("bodies").clone();
    assert!(
        seen2[0].contains(r#"<bash-result job-id=\"j"#) && seen2[0].contains("completed (exit 0)"),
        "next turn injects bash-result: {}",
        seen2[0]
    );
    assert_eq!(outcome2.stop_reason.as_deref(), Some("end_turn"));
}
#[tokio::test]
async fn bash_result_tail_carries_last_lines_escaped() {
    let args = serde_json::to_string(&json!({"command": "for i in $(seq 1 100); do echo line$i; done; echo '<tag> sentinel-marker'", "background": true})).unwrap();
    let responses = vec![
        sse_resp(&tool_call_sse("call_bash", "bash", &args)),
        sse_resp(&text_sse("waiting")),
        sse_resp(&text_sse("all done")),
    ];
    let (mut fx, _bodies, _outcome, _elapsed) = run_bg_turn("bg-tail", responses, "run bg").await;
    crate::tools::shell::wait_completed(&fx.sid).await;
    let _ = run_turn_on(&mut fx, vec![sse_resp(&text_sse("all done"))], "continue").await;
    let events = fx.store.head_path(&fx.sid).expect("head path");
    let ev = events
        .iter()
        .find(|e| e.kind == "context" && e.payload.contains("<bash-result"))
        .expect("bash-result");
    assert!(ev.tainted, "bash tail tainted");
    assert_eq!(ev.tokens_in + ev.tokens_out, 0);
    let payload: serde_json::Value = serde_json::from_str(&ev.payload).unwrap();
    let text = payload["text"].as_str().unwrap();
    assert!(text.contains("line100"), "{text}");
    assert!(text.contains("line52"), "tail keeps last 50 lines: {text}");
    assert!(!text.contains("line1\n"), "first line excluded: {text}");
    assert!(text.contains("&lt;tag&gt; sentinel-marker"), "{text}");
    // The only literal <tag> left is inside the echoed command line.
    assert_eq!(text.matches("<tag>").count(), 1, "{text}");
    assert!(
        text.chars().count() <= 6_200,
        "tail clipped: {}",
        text.chars().count()
    );
}
