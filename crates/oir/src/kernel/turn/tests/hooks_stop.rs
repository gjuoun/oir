use super::hooks_support::{hook, hook_script};
use super::*;

#[tokio::test]
async fn turn_hooks_stop_and_notify_bounds_continues() {
    let mut fx = fixture("turn-hooks-stop-bound");
    let cmd = hook_script(
        &fx.dir,
        "always.sh",
        "cat >/dev/null; printf '{\"continue\":\"again\"}'",
    );
    let mut p = params(20);
    p.hooks = Arc::new(vec![hook(HookEvent::Stop, cmd)]);
    let (base, bodies, server) = start_mock(move |_n| {
        http_response(
            "200 OK",
            "content-type: text/event-stream\r\n",
            &text_sse("answer"),
        )
    });
    let gate = GateCtx::new(&fx.dir, PermissionMode::Ask);
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "loop forever",
            &p,
            &gate,
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            &mut |_t: &str| {},
        ),
    )
    .await
    .expect("turn timeout")
    .expect("turn ok");
    assert_eq!(outcome.stop_reason.as_deref(), Some("end_turn"));
    assert_eq!(outcome.steps, 9, "eight continues then the final answer");
    assert!(outcome.steps <= p.max_steps);
    assert_eq!(bodies.lock().expect("bodies").len(), 9);
    server.abort();
}

#[tokio::test]
async fn turn_hooks_stop_and_notify_notification_marker() {
    let mut fx = fixture("turn-hooks-notify");
    let capture = fx.dir.join("notify.json");
    let cmd = hook_script(
        &fx.dir,
        "notify.sh",
        &format!("cat > '{}'", capture.display()),
    );
    let mut p = params(5);
    p.hooks = Arc::new(vec![hook(HookEvent::Notification, cmd)]);
    let (base, bodies, server) = start_mock(move |_n| {
        http_response(
            "200 OK",
            "content-type: text/event-stream\r\n",
            &text_sse("done"),
        )
    });
    let gate = GateCtx::new(&fx.dir, PermissionMode::Ask);
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "hi",
            &p,
            &gate,
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            &mut |_t: &str| {},
        ),
    )
    .await
    .expect("turn timeout")
    .expect("turn ok");
    assert_eq!(outcome.stop_reason.as_deref(), Some("end_turn"));
    let payload: Value =
        serde_json::from_str(&std::fs::read_to_string(&capture).expect("notify marker"))
            .expect("notify json");
    assert_eq!(payload["kind"], "turn_end");
    assert_eq!(payload["message"], "end_turn");
    assert_eq!(payload["session_id"], fx.sid.as_str());
    assert_eq!(bodies.lock().expect("bodies").len(), 1);
    server.abort();
}
