use super::hooks_support::{hook, hook_script};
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
    let prompt_cmd = hook_script(
        &fx.dir,
        "prompt.sh",
        "cat >/dev/null; printf '{\"context\":\"prompt-ctx-abc\"}'",
    );
    let mut p = params(3);
    p.hooks = Arc::new(vec![
        hook(HookEvent::SessionStart, session_cmd),
        hook(HookEvent::UserPrompt, prompt_cmd),
    ]);
    let (base, bodies, server) = start_mock(move |_n| {
        http_response(
            "200 OK",
            "content-type: text/event-stream\r\n",
            &text_sse("ok"),
        )
    });
    let gate = GateCtx::new(&fx.dir, PermissionMode::Ask);
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "hello",
            &p,
            &gate,
            &tool_ctx(&fx.dir),
            &opts_for(base.clone()),
            &cancel,
            &mut |_t: &str| {},
        ),
    )
    .await
    .expect("turn timeout")
    .expect("turn ok");
    assert_eq!(outcome.stop_reason.as_deref(), Some("end_turn"));
    {
        let logged = bodies.lock().expect("bodies");
        assert_eq!(logged.len(), 1);
        let body = &logged[0];
        assert!(body.contains("session-ctx-xyz"), "{body}");
        assert!(body.contains("prompt-ctx-abc"), "{body}");
        assert!(body.contains("hook-context source="), "{body}");
    }
    assert_eq!(
        std::fs::read_to_string(&session_marker)
            .expect("marker")
            .lines()
            .count(),
        1
    );

    // A second turn on the same sid in this process does not re-fire
    // session_start.
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "again",
            &p,
            &gate,
            &tool_ctx(&fx.dir),
            &opts_for(base.clone()),
            &cancel,
            &mut |_t: &str| {},
        ),
    )
    .await
    .expect("turn timeout")
    .expect("turn ok");
    assert_eq!(outcome.stop_reason.as_deref(), Some("end_turn"));
    assert_eq!(
        std::fs::read_to_string(&session_marker)
            .expect("marker")
            .lines()
            .count(),
        1,
        "session_start must fire once per session per process"
    );
    assert_eq!(bodies.lock().expect("bodies").len(), 2);
    server.abort();
}

#[tokio::test]
async fn turn_hooks_session_and_prompt_block() {
    let mut fx = fixture("turn-hooks-block");
    let cmd = hook_script(
        &fx.dir,
        "block.sh",
        "cat >/dev/null; printf 'blocked-now' >&2; exit 2",
    );
    let mut p = params(3);
    p.hooks = Arc::new(vec![hook(HookEvent::UserPrompt, cmd)]);
    let (base, bodies, server) = start_mock(move |_n| {
        http_response(
            "200 OK",
            "content-type: text/event-stream\r\n",
            &text_sse("never"),
        )
    });
    let gate = GateCtx::new(&fx.dir, PermissionMode::Ask);
    let cancel = CancellationToken::new();
    let mut events = Vec::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_events(
            &mut fx.store,
            &fx.sid,
            "blocked prompt",
            &p,
            &gate,
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            subagent::Limits::default(),
            Subagents::On,
            &mut |_t: &str| {},
            &mut |e: TurnEvent| events.push(e),
        ),
    )
    .await
    .expect("turn timeout")
    .expect("turn ok");
    assert_eq!(outcome.stop_reason.as_deref(), Some("blocked"));
    assert_eq!(outcome.steps, 0);
    assert!(
        bodies.lock().expect("bodies").is_empty(),
        "the model must not be called for a blocked prompt"
    );
    assert!(
        kinds(&fx.store, &fx.sid).is_empty(),
        "the blocked user event must be rewound off the head path"
    );
    assert!(
        events.iter().any(|e| matches!(
            e,
            TurnEvent::TurnEnd {
                stop_reason: Some(reason),
                ..
            } if reason == "blocked"
        )),
        "{events:?}"
    );
    server.abort();
}

#[tokio::test]
async fn turn_hooks_stop_and_notify_continue_once() {
    let mut fx = fixture("turn-hooks-stop-once");
    let marker = fx.dir.join("stop-marker");
    let cmd = hook_script(
        &fx.dir,
        "stop.sh",
        &format!(
            "cat >/dev/null\nif [ -f '{}' ]; then printf '{{}}'; else touch '{}'; printf '{{\"continue\":\"keep going\"}}'; fi",
            marker.display(),
            marker.display()
        ),
    );
    let mut p = params(10);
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
            "finish this",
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
    let logged = bodies.lock().expect("bodies");
    assert_eq!(
        logged.len(),
        2,
        "stop continue must trigger a second request"
    );
    assert!(logged[1].contains("stop-hook-feedback"), "{}", logged[1]);
    assert!(logged[1].contains("keep going"), "{}", logged[1]);
    server.abort();
}
