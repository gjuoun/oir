use super::hooks_support::{hook, hook_script};
use super::*;

#[tokio::test]
async fn hooks_e2e_after_tool_append_visible() {
    let mut fx = fixture("hooks-e2e-after-tool");
    let cmd = hook_script(
        &fx.dir,
        "after.sh",
        "cat >/dev/null; printf '{\"append\":\"e2e-after-append\"}'",
    );
    let mut spec = hook(HookEvent::AfterTool, cmd);
    spec.matcher = "write".to_owned();
    let mut p = params(5);
    p.hooks = Arc::new(vec![spec]);
    let (base, bodies, server) = start_mock(move |n| {
        if n == 1 {
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &tool_call_sse(
                    "call_1",
                    "write",
                    r#"{"path":"written.txt","content":"hello"}"#,
                ),
            )
        } else {
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &text_sse("done"),
            )
        }
    });
    let gate = GateCtx::new(&fx.dir, PermissionMode::Yolo);
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "write a file",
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
    assert_eq!(
        std::fs::read_to_string(fx.dir.join("written.txt")).expect("written.txt"),
        "hello"
    );
    let logged = bodies.lock().expect("bodies");
    assert_eq!(logged.len(), 2);
    assert!(logged[1].contains("[after_tool hook]"), "{}", logged[1]);
    assert!(logged[1].contains("e2e-after-append"), "{}", logged[1]);
    server.abort();
}

#[tokio::test]
async fn hooks_e2e_stop_continue_then_finish() {
    let mut fx = fixture("hooks-e2e-stop");
    let marker = fx.dir.join("stop-marker");
    let cmd = hook_script(
        &fx.dir,
        "stop.sh",
        &format!(
            "cat >/dev/null\nif [ -f '{}' ]; then printf '{{}}'; else touch '{}'; printf '{{\"continue\":\"one more thing\"}}'; fi",
            marker.display(),
            marker.display()
        ),
    );
    let mut p = params(10);
    p.hooks = Arc::new(vec![hook(HookEvent::Stop, cmd)]);
    let (base, bodies, server) = start_mock(move |n| {
        if n == 1 {
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &text_sse("first answer"),
            )
        } else {
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &text_sse("done final"),
            )
        }
    });
    let gate = GateCtx::new(&fx.dir, PermissionMode::Ask);
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "do the task",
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
    assert_eq!(outcome.steps, 2);
    assert!(marker.exists(), "stop hook script must have run");
    let logged = bodies.lock().expect("bodies");
    assert_eq!(logged.len(), 2);
    assert!(logged[1].contains("stop-hook-feedback"), "{}", logged[1]);
    assert!(logged[1].contains("one more thing"), "{}", logged[1]);
    server.abort();
}

#[tokio::test]
async fn hooks_e2e_notification_marker() {
    let mut fx = fixture("hooks-e2e-notification");
    let marker = fx.dir.join("notify-marker.json");
    let cmd = hook_script(
        &fx.dir,
        "notify.sh",
        &format!("cat > '{}'", marker.display()),
    );
    let mut p = params(3);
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
        serde_json::from_str(&std::fs::read_to_string(&marker).expect("notification marker"))
            .expect("notification json");
    assert_eq!(payload["kind"], "turn_end");
    assert_eq!(payload["message"], "end_turn");
    assert_eq!(bodies.lock().expect("bodies").len(), 1);
    server.abort();
}
