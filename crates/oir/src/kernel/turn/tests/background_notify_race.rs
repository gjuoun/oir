use super::agent_support::sse_resp;
use super::*;

fn session_ctx(fx: &Fixture) -> ToolCtx {
    ToolCtx {
        cwd: fx.dir.clone(),
        session: Some(fx.sid.clone()),
        ..ToolCtx::default()
    }
}

/// A notify job that completes during the last model step (after the step-top
/// injection but before the end-of-turn check) must still be injected: the
/// turn continues and calls the model again instead of ending silently.
#[tokio::test]
async fn notify_job_completed_during_last_step_is_injected() {
    let mut fx = fixture("bg-notify-race");
    let dir = fx.dir.clone();
    let sid = fx.sid.clone();
    let final_resp = sse_resp(&text_sse("Waiting for the TOC measurement."));
    let after_resp = sse_resp(&text_sse("all done"));
    let (base, bodies, server) = start_mock_async(move |body| {
        let dir = dir.clone();
        let sid = sid.clone();
        let final_resp = final_resp.clone();
        let after_resp = after_resp.clone();
        Box::pin(async move {
            if body.contains("completed (exit 0)") {
                return after_resp;
            }
            crate::tools::shell::spawn_background("sleep 0.2; printf done", &dir, Some(sid), true)
                .expect("spawn");
            // The final response arrives after the job has already completed.
            tokio::time::sleep(Duration::from_millis(500)).await;
            final_resp
        })
    });
    let cancel = CancellationToken::new();
    let ctx = session_ctx(&fx);
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_limits(
            &mut fx.store,
            &fx.sid,
            "run bg",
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
    server.abort();
    let seen = bodies.lock().expect("bodies").clone();
    assert_eq!(
        seen.len(),
        2,
        "model called again after injection: {seen:?}"
    );
    assert!(
        seen[1].contains(r#"<bash-result job-id=\"j"#) && seen[1].contains("completed (exit 0)"),
        "second request carries the bash-result: {}",
        seen[1]
    );
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    assert_eq!(outcome.stop_reason.as_deref(), Some("end_turn"));
    let events = fx.store.head_path(&fx.sid).expect("head path");
    assert!(
        events
            .iter()
            .any(|e| e.kind == "context" && e.payload.contains(r#"<bash-result job-id=\"j"#)),
        "bash-result context event recorded: {events:?}"
    );
}
