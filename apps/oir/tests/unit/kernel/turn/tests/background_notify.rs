use super::*;
fn job_id_from_body(body: &str) -> String {
    let start = body.find("[job j").expect("job handle in request body") + 5;
    let rest = &body[start..];
    rest[..rest.find(' ').expect("job id terminator")].to_string()
}
async fn run_bg_turn(
    tag: &str,
    responses: Vec<Vec<u8>>,
    prompt: &str,
) -> (Fixture, Arc<Mutex<Vec<String>>>, TurnOutcome, Duration) {
    let mut fx = fixture(tag);
    let (bodies, outcome, elapsed) = run_turn_seq_limits(&mut fx, responses, prompt).await;
    (fx, bodies, outcome, elapsed)
}
fn status_calls_sse(job_id: &str, n: usize) -> String {
    let args = json!({"action": "status", "job_id": job_id}).to_string();
    let ids: Vec<String> = (0..n).map(|i| format!("call_s{i}")).collect();
    let __g0 = ids.iter();
    let __g1 = __g0.map(|id| (id.as_str(), "process", args.as_str()));
    let calls: Vec<(&str, &str, &str)> = __g1.collect();
    multi_tool_calls_sse(&calls)
}
fn tool_results(fx: &Fixture) -> Vec<serde_json::Value> {
    fx.store
        .head_path(&fx.sid)
        .expect("head path")
        .iter()
        .filter(|e| e.kind == "tool_result")
        .map(|e| parse_json(&e.payload))
        .collect()
}
fn assert_poll_limit_results(results: &[serde_json::Value]) {
    assert_eq!(results.len(), 5);
    for r in &results[..4] {
        assert_eq!(r["is_error"], json!(false));
        lacks(r["content"].as_str().unwrap_or(""), "poll limit");
    }
    let fourth = &results[4];
    assert_eq!(fourth["is_error"], json!(true));
    let content = fourth["content"].as_str().unwrap_or("");
    has(
        content,
        "poll limit reached (5 job queries in the last 10 tool calls)",
    );
}
#[tokio::test]
async fn turn_ends_before_notify_job_and_next_turn_injects() {
    let args = json!({"command":"sleep 2; printf done","background":true}).to_string();
    let responses = vec![tc("call_bash", "bash", &args), tr("waiting")];
    let (mut fx, bodies, outcome, elapsed) =
        run_bg_turn("bg-notify-wait", responses, "run bg").await;
    let seen = bodies.lock().expect("bodies").clone();
    assert_eq!(seen.len(), 2);
    assert!(elapsed < Duration::from_secs(1));
    assert_stop(&outcome, "end_turn");
    shell::wait_completed(&fx.sid).await;
    let (bodies2, outcome2, _) =
        run_turn_seq_limits(&mut fx, vec![tr("all done")], "continue").await;
    let seen2 = bodies2.lock().expect("bodies").clone();
    assert_eq!(seen2.len(), 1);
    assert!(
        seen2[0].contains(r#"<bash-result job-id=\"j"#) && seen2[0].contains("completed (exit 0)")
    );
    assert_stop(&outcome2, "end_turn");
    let events = events_of(&fx);
    assert!(
        events
            .iter()
            .any(|e| e.kind == "context" && e.payload.contains(r#"<bash-result job-id=\"j"#))
    );
}
#[tokio::test]
async fn turn_end_skips_notify_false_job() {
    let args =
        json!({"command":"sleep 2; printf done","background":true,"notify":false}).to_string();
    let responses = vec![tc("call_bash", "bash", &args), tr("waiting")];
    let (fx, bodies, outcome, elapsed) = run_bg_turn("bg-notify-false", responses, "run bg").await;
    let seen = bodies.lock().expect("bodies").clone();
    assert_eq!(seen.len(), 2);
    assert!(elapsed < Duration::from_secs(1));
    assert_stop(&outcome, "end_turn");
    let events = events_of(&fx);
    assert!(
        !events
            .iter()
            .any(|e| e.kind == "context" && e.payload.contains("<bash-result"))
    );
    let id = job_id_from_body(&seen[1]);
    let kill_ctx = session_ctx(&fx);
    let killed = shell::process(&json!({"action": "kill", "job_id": id}), &kill_ctx).await;
    assert!(!killed.is_error);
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
    let out = super::super::background::stop_on_poll_limit(&mut fx.store, &fx.sid, &params,
    &hook_ctx, &setup, &cancel, 1, Usage::default(), false, &mut |_| {},).await.expect("turn ok");
    let outcome = out.expect("outcome");
    assert_eq!(outcome.stop_reason.as_deref(), Some("poll_limit"));
}
#[tokio::test]
async fn repeated_status_reads_of_completed_job_do_not_trigger() {
    let mut fx = fixture("bg-poll-completed");
    let __a0 = "printf done";
    let __a1 = &std::env::temp_dir();
    let job = shell::spawn_background(__a0, __a1, Some(fx.sid.clone()), true).expect("spawn");
    shell::wait_completed(&fx.sid).await;
    let responses = vec![sse_resp(&status_calls_sse(&job.id, 4)), tr("still here")];
    let (bodies, outcome, _elapsed) = run_turn_seq_limits(&mut fx, responses, "poll").await;
    let seen = bodies.lock().expect("bodies").clone();
    assert_eq!(seen.len(), 2);
    assert_stop(&outcome, "end_turn");
    let results = tool_results(&fx);
    assert_eq!(results.len(), 4);
    for r in &results {
        assert_eq!(r["is_error"], json!(false));
        lacks(r["content"].as_str().unwrap_or(""), "poll limit");
    }
}
#[tokio::test]
async fn turn_poll_limit_ends_immediately_and_next_turn_injects() {
    let mut fx = fixture("bg-poll-wait");
    let job = shell::spawn_background("sleep 2; printf done", &fx.dir, Some(fx.sid.clone()), true)
        .expect("spawn");
    let responses = vec![sse_resp(&status_calls_sse(&job.id, 5))];
    let (bodies, outcome, elapsed) = run_turn_seq_limits(&mut fx, responses, "poll").await;
    let seen = bodies.lock().expect("bodies").clone();
    assert_eq!(seen.len(), 1);
    assert!(elapsed < Duration::from_secs(1));
    assert_stop(&outcome, "poll_limit");
    assert_poll_limit_results(&tool_results(&fx));
    shell::wait_completed(&fx.sid).await;
    let (bodies2, outcome2, _) =
        run_turn_seq_limits(&mut fx, vec![tr("all done")], "continue").await;
    let seen2 = bodies2.lock().expect("bodies").clone();
    assert!(
        seen2[0].contains(r#"<bash-result job-id=\"j"#) && seen2[0].contains("completed (exit 0)")
    );
    assert_stop(&outcome2, "end_turn");
}
#[tokio::test]
async fn bash_result_tail_carries_last_lines_escaped() {
    let args = json!({"command": "for i in $(seq 1 100); do echo line$i; done; echo '<tag> sentinel-marker'", "background": true}).to_string();
    let responses = vec![
        tc("call_bash", "bash", &args),
        tr("waiting"),
        tr("all done"),
    ];
    let (mut fx, _bodies, _outcome, _elapsed) = run_bg_turn("bg-tail", responses, "run bg").await;
    shell::wait_completed(&fx.sid).await;
    let _ = run_turn_seq_limits(&mut fx, vec![tr("all done")], "continue").await;
    let events = events_of(&fx);
    let ev = events
        .iter()
        .find(|e| e.kind == "context" && e.payload.contains("<bash-result"))
        .expect("bash-result");
    assert!(ev.tainted);
    assert_eq!(ev.tokens_in + ev.tokens_out, 0);
    let payload = parse_json(&ev.payload);
    let text = payload["text"].as_str().unwrap();
    has(text, "line100");
    has(text, "line52");
    lacks(text, "line1\n");
    has(text, "&lt;tag&gt; sentinel-marker");
    assert_eq!(text.matches("<tag>").count(), 1);
    assert!(text.chars().count() <= 6_200);
}
