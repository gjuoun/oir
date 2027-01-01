use super::*;
#[tokio::test]
async fn turn_hooks_stop_and_notify_bounds_continues() {
    let mut fx = fixture("turn-hooks-stop-bound");
    let __a0 = "cat >/dev/null; printf '{\"continue\":\"again\"}'";
    let cmd = hook_script(&fx.dir, "always.sh", __a0);
    let mut p = params();
    p.hooks = Arc::new(vec![hook(HookEvent::Stop, cmd)]);
    let (base, bodies, server) = sse_mock(vec![text_sse("answer")]);
    let cancel = CancellationToken::new();
    let __g0 = run_turn_quiet(&mut fx, "loop forever", base, &p, &cancel).await;
    let outcome = __g0.expect("turn timeout").expect("turn ok");
    assert_stop(&outcome, "end_turn");
    assert_eq!(outcome.steps, 9);
    assert_eq!(bodies.lock().expect("bodies").len(), 9);
    server.abort();
}
#[tokio::test]
async fn turn_hooks_notification_marker_kind_message_session() {
    for (tag, prompt, expect_session) in [
        ("turn-hooks-notify", "hi", true),
        ("hooks-e2e-notification", "hi", false),
    ] {
        set_case(tag);
        let mut fx = fixture(tag);
        let capture = fx.dir.join("notify.json");
        let __a0 = &fx.dir;
        let cmd = hook_script(__a0, "notify.sh", &format!("cat > '{}'", capture.display()));
        let mut p = params();
        p.hooks = Arc::new(vec![hook(HookEvent::Notification, cmd)]);
        let (base, bodies, server) = sse_mock(vec![text_sse("done")]);
        let cancel = CancellationToken::new();
        let __g0 = run_turn_quiet(&mut fx, prompt, base, &p, &cancel).await;
        let outcome = __g0.expect("turn timeout").expect("turn ok");
        assert_stop(&outcome, "end_turn");
        let payload: Value =
            serde_json::from_str(&std::fs::read_to_string(&capture).expect("notification marker"))
                .expect("notify json");
        assert_eq!(payload["kind"], "turn_end", "{tag}");
        assert_eq!(payload["message"], "end_turn", "{tag}");
        if expect_session {
            assert_eq!(payload["session_id"], fx.sid.as_str(), "{tag}");
        }
        assert_eq!(bodies.lock().expect("bodies").len(), 1, "{tag}");
        server.abort();
    }
}
