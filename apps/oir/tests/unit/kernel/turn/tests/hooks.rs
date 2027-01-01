use super::*;
#[tokio::test]
async fn turn_hooks_session_and_prompt_context_reaches_model() {
    let mut fx = fixture("turn-hooks-ctx");
    let session_marker = fx.dir.join("session-marker");
    let session_cmd = hook_script(
        &fx.dir,
        "session.sh",
        &format!(
            "cat >/dev/null; echo x >> '{}'; printf '{{\"context\":\"session-ctx-xyz\"}}'",
            session_marker.display()
        ),
    );
    let __a0 = "cat >/dev/null; printf '{\"context\":\"prompt-ctx-abc\"}'";
    let prompt_cmd = hook_script(&fx.dir, "prompt.sh", __a0);
    let mut p = params();
    p.hooks = Arc::new(vec![
        hook(HookEvent::SessionStart, session_cmd),
        hook(HookEvent::UserPrompt, prompt_cmd),
    ]);
    let (base, bodies, server) = text_mock("ok");
    let cancel = CancellationToken::new();
    let outcome = run_turn_ok(&mut fx, "hello", &base, &p, &cancel).await;
    assert_stop(&outcome, "end_turn");
    {
        let logged = bodies.lock().expect("bodies");
        assert_eq!(logged.len(), 1);
        let body = &logged[0];
        has(body, "session-ctx-xyz");
        has(body, "prompt-ctx-abc");
        has(body, "hook-context source=");
    }
    let marker_lines = || {
        std::fs::read_to_string(&session_marker)
            .expect("marker")
            .lines()
            .count()
    };
    assert_eq!(marker_lines(), 1);
    let outcome = run_turn_ok(&mut fx, "again", &base, &p, &cancel).await;
    assert_stop(&outcome, "end_turn");
    assert_eq!(marker_lines(), 1);
    assert_eq!(bodies.lock().expect("bodies").len(), 2);
    server.abort();
}
#[tokio::test]
async fn turn_hooks_session_and_prompt_block() {
    let mut fx = fixture("turn-hooks-block");
    let __a0 = "cat >/dev/null; printf 'blocked-now' >&2; exit 2";
    let cmd = hook_script(&fx.dir, "block.sh", __a0);
    let mut p = params();
    p.hooks = Arc::new(vec![hook(HookEvent::UserPrompt, cmd)]);
    let (base, bodies, server) = text_mock("never");
    let cancel = CancellationToken::new();
    let mut events = Vec::new();
    let res = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            TurnRun::new(
                &fx.sid,
                Some("blocked prompt"),
                &p,
                &tool_ctx(&fx.dir),
                &opts_for(&base),
                &cancel,
            ),
            &mut |_t: &str| {},
            &mut |e: TurnEvent| events.push(e),
        ),
    )
    .await
    .expect("turn timeout")
    .expect("turn ok");
    assert_stop(&res, "blocked");
    assert_eq!(res.steps, 0);
    assert_eq!(bodies.lock().expect("bodies").len(), 0);
    assert_eq!(kinds(&fx.store, &fx.sid).len(), 0);
    assert!(events.iter().any(|e| matches!(
        e,
        TurnEvent::TurnEnd {
            stop_reason: Some(reason),
            ..
        } if reason == "blocked"
    )));
    server.abort();
}
/// Merged: former turn_hooks_stop_and_notify_continue_once and
/// hooks_e2e_stop_continue_then_finish; all assertions run per case.
#[tokio::test]
async fn turn_hooks_stop_and_notify_continue_once() {
    for (tag, script_name, marker_name, continue_text, first, second) in [
        (
            "turn-hooks-stop-once",
            "stop.sh",
            "stop-marker",
            "keep going",
            "answer",
            "answer",
        ),
        (
            "hooks-e2e-stop",
            "stop.sh",
            "stop-marker",
            "one more thing",
            "first answer",
            "done final",
        ),
    ] {
        set_case(tag);
        let mut fx = fixture(tag);
        let marker = fx.dir.join(marker_name);
        let cmd = hook_script(&fx.dir, script_name,
        &format!("cat >/dev/null\nif [ -f '{}' ]; then printf '{{}}'; else touch '{}'; printf '{{\"continue\":\"{continue_text}\"}}';
        fi", marker.display(), marker.display()),);
        let mut p = params();
        p.hooks = Arc::new(vec![hook(HookEvent::Stop, cmd)]);
        let (base, bodies, server) = sse_mock(vec![text_sse(first), text_sse(second)]);
        let cancel = CancellationToken::new();
        let __g0 = run_turn_quiet(&mut fx, "finish this", base, &p, &cancel).await;
        let outcome = __g0.expect("turn timeout").expect("turn ok");
        assert_stop(&outcome, "end_turn");
        assert_eq!(outcome.steps, 2);
        assert!(marker.exists());
        let logged = bodies.lock().expect("bodies");
        assert_eq!(logged.len(), 2, "{tag}");
        has(&logged[1], "stop-hook-feedback");
        has(&logged[1], continue_text);
        server.abort();
    }
}
