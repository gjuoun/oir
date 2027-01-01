use super::*;
#[tokio::test]
async fn notify_job_completed_during_last_step_is_injected() {
    let mut fx = fixture("bg-notify-race");
    let (dir, sid) = (fx.dir.clone(), fx.sid.clone());
    let final_resp = tr("Waiting for the TOC measurement.");
    let after_resp = tr("all done");
    let (base, bodies, server) = start_mock_async(move |body| {
        let (dir, sid) = (dir.clone(), sid.clone());
        let (final_resp, after_resp) = (final_resp.clone(), after_resp.clone());
        Box::pin(async move {
            if body.contains("completed (exit 0)") {
                return after_resp;
            }
            shell::spawn_background("sleep 0.2; printf done", &dir, Some(sid), true)
                .expect("spawn");
            tokio::time::sleep(Duration::from_millis(500)).await;
            final_resp
        })
    });
    let cancel = CancellationToken::new();
    let ctx = session_ctx(&fx);
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            TurnRun::new(
                &fx.sid,
                Some("run bg"),
                &params(),
                &ctx,
                &opts_for(&base),
                &cancel,
            ),
            &mut |_t: &str| {},
            &mut |_e: TurnEvent| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();
    let seen = bodies.lock().expect("bodies").clone();
    assert_eq!(seen.len(), 2);
    assert!(
        seen[1].contains(r#"<bash-result job-id=\"j"#) && seen[1].contains("completed (exit 0)")
    );
    assert_eq!(outcome.steps, 2);
    assert_stop(&outcome, "end_turn");
    let events = events_of(&fx);
    assert!(
        events
            .iter()
            .any(|e| e.kind == "context" && e.payload.contains(r#"<bash-result job-id=\"j"#))
    );
}
