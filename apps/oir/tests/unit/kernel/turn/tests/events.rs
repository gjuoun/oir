use super::*;
type EventSink = std::rc::Rc<std::cell::RefCell<Vec<TurnEvent>>>;
async fn run_events_ok(
    fx: &mut Fixture,
    prompt: &str,
    responses: Vec<String>,
    steps: usize,
) -> EventSink {
    let (base, _bodies, server) = sse_mock(responses);
    let cancel = CancellationToken::new();
    let events: EventSink = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let ev_sink = events.clone();
    let res = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            TurnRun::new(
                &fx.sid,
                Some(prompt),
                &params(),
                &tool_ctx(&fx.dir),
                &opts_for(&base),
                &cancel,
            ),
            &mut |_t: &str| {},
            &mut move |ev: TurnEvent| ev_sink.borrow_mut().push(ev),
        ),
    )
    .await;
    ok(&server, res, steps);
    events
}
#[tokio::test]
async fn turn_events_tool_and_text_sequence() {
    let mut fx = fixture("events");
    std::fs::write(fx.dir.join("seed.txt"), "hello events seed\n").expect("seed file");
    let first = tool_call_sse("call_ev", "read", r#"{"path":"seed.txt"}"#);
    let __a0 = "read seed.txt";
    let events = run_events_ok(&mut fx, __a0, vec![first, text_sse("done events")], 2).await;
    let events = events.borrow();
    assert_eq!(events.len(), 4);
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
            has(content, "hello events seed");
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
    let code = concat!(
        "const h = await tools.bash({command: \"printf bg-notify; sleep 0.1\", background: true}); ",
        "await tools.bash({command: \"sleep 0.5\"}); return h;"
    );
    let args = json!({ "code": code }).to_string();
    let (base, bodies, server) = sse_mock(vec![
        tool_call_sse("call_bg", "codemode", &args),
        text_sse("noted"),
    ]);
    let cancel = CancellationToken::new();
    let mut ctx = tool_ctx(&fx.dir);
    ctx.session = Some(fx.sid.clone());
    let __a0 = &mut fx;
    let __a1 = "start a background job";
    let __a2 = opts_for(&base);
    let res = run_turn_collect_t(__a0, __a1, __a2, &params(), &cancel, &ctx)
        .await
        .0;
    ok(&server, res, 2);
    let seen = bodies_len(&bodies, 2, "two model requests").expect("bodies");
    assert!(seen[1].contains(r#"<bash-result job-id=\"j"#));
    has(&seen[1], "exit 0");
    drop(seen);
    let events = events_of(&fx);
    assert!(
        events.iter().any(|e| {
            e.kind == kind::CONTEXT && e.payload.contains(r#"<bash-result job-id=\"j"#)
        })
    );
}
#[tokio::test]
async fn turn_codemode_emits_inner_tool_call_event_unstored() {
    let mut fx = fixture("events-inner");
    std::fs::write(fx.dir.join("seed.txt"), "hello events seed\n").expect("seed file");
    let args = r#"{"code":"const ok = await tools.read({ path: \"seed.txt\" }); const bad = await tools.read({ path: \"missing.txt\" }); return { ok, bad };"}"#;
    let first = tool_call_sse("call_ev2", "codemode", args);
    let __a0 = "read seed.txt via codemode";
    let events = run_events_ok(&mut fx, __a0, vec![first, text_sse("done inner")], 2).await;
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
    assert_eq!(inner.len(), 2);
    let result = events
        .iter()
        .position(|e| matches!(e, TurnEvent::ToolResult { .. }))
        .expect("tool result");
    assert!(outer < inner[0] && inner[1] < result);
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
    assert_eq!(seen, vec![("read", true, false), ("read", false, true)]);
    drop(events);
    let __a = kinds(&fx.store, &fx.sid);
    assert_eq!(__a, ["user", "assistant", "tool_result", "assistant"]);
}
