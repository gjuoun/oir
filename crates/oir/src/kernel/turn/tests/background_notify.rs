use super::agent_support::sse_resp;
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

async fn run_bg_turn(
    tag: &str,
    responses: Vec<Vec<u8>>,
    prompt: &str,
) -> (Fixture, Arc<Mutex<Vec<String>>>, TurnOutcome, Duration) {
    let mut fx = fixture(tag);
    let responses = Arc::new(responses);
    let (base, bodies, server) = start_mock(move |n| {
        let idx = (n - 1).min(responses.len() - 1);
        responses[idx].clone()
    });
    let cancel = CancellationToken::new();
    let ctx = session_ctx(&fx);
    let started = std::time::Instant::now();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_limits(
            &mut fx.store,
            &fx.sid,
            prompt,
            &params(10),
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
    (fx, bodies, outcome, elapsed)
}

#[tokio::test]
async fn turn_end_waits_for_notify_job_and_continues() {
    let args = serde_json::to_string(&json!({
        "command": "sleep 0.5; printf done",
        "background": true
    }))
    .unwrap();
    let responses = vec![
        sse_resp(&tool_call_sse("call_bash", "bash", &args)),
        sse_resp(&text_sse("waiting")),
        sse_resp(&text_sse("all done")),
    ];
    let (fx, bodies, outcome, elapsed) = run_bg_turn("bg-notify-wait", responses, "run bg").await;
    let seen = bodies.lock().expect("bodies").clone();
    assert_eq!(seen.len(), 3, "3 model requests: {seen:?}");
    assert!(
        seen[2].contains("<harness-note>")
            && seen[2].contains("background job j")
            && seen[2].contains("completed (exit 0)"),
        "third request carries the harness-note: {}",
        seen[2]
    );
    assert!(
        elapsed >= Duration::from_millis(400) && elapsed < Duration::from_secs(5),
        "waited for the notify job: {elapsed:?}"
    );
    assert_eq!(outcome.stop_reason.as_deref(), Some("end_turn"));
    let events = fx.store.head_path(&fx.sid).expect("head path");
    let notes: Vec<&str> = events
        .iter()
        .filter(|e| e.kind == "context" && e.payload.contains("<harness-note>"))
        .map(|e| e.payload.as_str())
        .collect();
    assert!(!notes.is_empty(), "harness-note context event recorded");
    assert!(
        notes.iter().any(|p| p.contains("background job j")),
        "{notes:?}"
    );
    for ev in &events {
        if ev.kind == "tool_result" {
            let payload: serde_json::Value = serde_json::from_str(&ev.payload).unwrap();
            assert_ne!(
                payload["name"], "process",
                "model never called process: {payload}"
            );
        }
    }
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
            .any(|e| e.kind == "context" && e.payload.contains("<harness-note>")),
        "notify=false job is silent: {events:?}"
    );
    let id = job_id_from_body(&seen[1]);
    let killed = crate::tools::shell::process(
        &json!({"action": "kill", "job_id": id}),
        &ToolCtx::default(),
    )
    .await;
    assert!(!killed.is_error, "{}", killed.content);
}
