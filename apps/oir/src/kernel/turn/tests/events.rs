use super::*;

#[tokio::test]
async fn turn_events_tool_and_text_sequence() {
    let mut fx = fixture("events");
    std::fs::write(fx.dir.join("seed.txt"), "hello events seed\n").expect("seed file");
    let args = r#"{"path":"seed.txt"}"#;
    let first = tool_call_sse("call_ev", "read", args);
    let (base, _bodies, server) = start_mock(move |n| {
        if n == 1 {
            http_response("200 OK", "content-type: text/event-stream\r\n", &first)
        } else {
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &text_sse("done events"),
            )
        }
    });
    let cancel = CancellationToken::new();
    let events: std::rc::Rc<std::cell::RefCell<Vec<TurnEvent>>> =
        std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let ev_sink = events.clone();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_events(
            &mut fx.store,
            &fx.sid,
            "read seed.txt",
            &params(),
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            Limits::default(),
            Subagents::On,
            &mut |_t: &str| {},
            &mut move |ev: TurnEvent| ev_sink.borrow_mut().push(ev),
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    let events = events.borrow();
    assert_eq!(events.len(), 4, "{events:?}");
    match &events[0] {
        TurnEvent::ToolCall { id, name, input } => {
            assert_eq!(id, "call_ev");
            assert_eq!(name, "read");
            assert_eq!(input["path"], "seed.txt");
        }
        other => panic!("expected ToolCall, got {other:?}"),
    }
    match &events[1] {
        TurnEvent::ToolResult {
            id,
            name,
            content,
            is_error,
        } => {
            assert_eq!(id, "call_ev");
            assert_eq!(name, "read");
            assert!(!is_error);
            assert!(content.contains("hello events seed"), "{content}");
        }
        other => panic!("expected ToolResult, got {other:?}"),
    }
    assert_eq!(events[2], TurnEvent::TextDelta("done events".to_string()));
    match &events[3] {
        TurnEvent::TurnEnd { steps, .. } => assert_eq!(*steps, 2),
        other => panic!("expected TurnEnd, got {other:?}"),
    }
}

#[tokio::test]
async fn turn_background_bash_completion_notifies_next_step() {
    let mut fx = fixture("bg-notify");
    // Step 1 runs a codemode script that starts a background bash job and
    // then blocks briefly in the foreground, so the job deterministically
    // completes before the step boundary that precedes step 2.
    let code = concat!(
        "const h = await tools.bash({command: \"printf bg-notify; sleep 0.1\", background: true}); ",
        "await tools.bash({command: \"sleep 0.5\"}); return h;"
    );
    let args = json!({ "code": code }).to_string();
    let first = tool_call_sse("call_bg", "codemode", &args);
    let (base, bodies, server) = start_mock(move |n| {
        if n == 1 {
            http_response("200 OK", "content-type: text/event-stream\r\n", &first)
        } else {
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &text_sse("noted"),
            )
        }
    });
    let cancel = CancellationToken::new();
    let mut ctx = tool_ctx(&fx.dir);
    ctx.session = Some(fx.sid.clone());
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "start a background job",
            &params(),
            &ctx,
            &opts_for(base),
            &cancel,
            &mut |_t: &str| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    let seen = bodies.lock().expect("bodies");
    assert_eq!(seen.len(), 2, "two model requests");
    assert!(
        seen[1].contains(r#"<bash-result job-id=\"j"#),
        "2nd request carries completion notice: {}",
        seen[1]
    );
    assert!(
        seen[1].contains("exit 0"),
        "2nd request carries exit code: {}",
        seen[1]
    );
    drop(seen);
    let events = fx.store.head_path(&fx.sid).expect("head path");
    assert!(
        events.iter().any(|e| {
            e.kind == kind::CONTEXT && e.payload.contains(r#"<bash-result job-id=\"j"#)
        }),
        "expected CONTEXT completion notice in events"
    );
}

#[tokio::test]
async fn turn_codemode_emits_inner_tool_call_event_unstored() {
    let mut fx = fixture("events-inner");
    std::fs::write(fx.dir.join("seed.txt"), "hello events seed\n").expect("seed file");
    let args = r#"{"code":"const ok = await tools.read({ path: \"seed.txt\" }); const bad = await tools.read({ path: \"missing.txt\" }); return { ok, bad };"}"#;
    let first = tool_call_sse("call_ev2", "codemode", args);
    let (base, _bodies, server) = start_mock(move |n| {
        if n == 1 {
            http_response("200 OK", "content-type: text/event-stream\r\n", &first)
        } else {
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &text_sse("done inner"),
            )
        }
    });
    let cancel = CancellationToken::new();
    let events: std::rc::Rc<std::cell::RefCell<Vec<TurnEvent>>> =
        std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let ev_sink = events.clone();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_events(
            &mut fx.store,
            &fx.sid,
            "read seed.txt via codemode",
            &params(),
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            Limits::default(),
            Subagents::On,
            &mut |_t: &str| {},
            &mut move |ev: TurnEvent| ev_sink.borrow_mut().push(ev),
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    let events = events.borrow();
    let outer = events
        .iter()
        .position(|e| matches!(e, TurnEvent::ToolCall { name, .. } if name == "codemode"))
        .expect("outer codemode ToolCall");
    let inner: Vec<usize> = events
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e, TurnEvent::InnerToolCall { name, .. } if name == "read"))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(inner.len(), 2, "two inner reads: {events:?}");
    let result = events
        .iter()
        .position(|e| matches!(e, TurnEvent::ToolResult { .. }))
        .expect("tool result");
    assert!(
        outer < inner[0] && inner[1] < result,
        "order outer<inner<result: {events:?}"
    );
    let seen: Vec<(&str, bool, bool)> = inner
        .iter()
        .map(|&i| match &events[i] {
            TurnEvent::InnerToolCall {
                name,
                input,
                is_error,
            } => (name.as_str(), input["path"] == "seed.txt", *is_error),
            other => panic!("expected InnerToolCall, got {other:?}"),
        })
        .collect();
    assert_eq!(
        seen,
        vec![("read", true, false), ("read", false, true)],
        "call order kept, is_error backfilled per call"
    );
    drop(events);
    assert_eq!(
        kinds(&fx.store, &fx.sid),
        ["user", "assistant", "tool_result", "assistant"],
        "inner call is streaming-only, never stored"
    );
}
