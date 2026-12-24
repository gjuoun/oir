use super::*;

#[tokio::test]
async fn turn_output_cut_retries() {
    let mut fx = fixture("output-cut-retry");
    let cut = cutoff_sse("partial answer");
    let done = text_sse("finished answer");
    let (base, bodies, server) = start_mock(move |n| {
        if n == 1 {
            http_response("200 OK", "content-type: text/event-stream\r\n", &cut)
        } else {
            http_response("200 OK", "content-type: text/event-stream\r\n", &done)
        }
    });
    let gate = GateCtx::new(&fx.dir, PermissionMode::Ask);
    let cancel = CancellationToken::new();
    let mut texts: Vec<String> = Vec::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "hello",
            &params(10),
            &gate,
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            &mut |t: &str| texts.push(t.to_owned()),
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();

    assert_eq!(
        outcome.stop_reason.as_deref(),
        Some("end_turn"),
        "{outcome:?}"
    );
    let seen = bodies.lock().expect("bodies");
    assert_eq!(seen.len(), 2, "cutoff then retry");
    assert!(
        seen[1].contains("<harness-note>"),
        "second request carries the harness note: {}",
        seen[1]
    );
    assert!(
        seen[1].contains("output token limit"),
        "second request note mentions the output limit: {}",
        seen[1]
    );
    drop(seen);

    let events = fx.store.head_path(&fx.sid).expect("head path");
    let contexts: Vec<_> = events.iter().filter(|e| e.kind == kind::CONTEXT).collect();
    assert_eq!(contexts.len(), 1, "one harness context note");
    let payload: serde_json::Value =
        serde_json::from_str(&contexts[0].payload).expect("context payload");
    let text = payload["text"].as_str().unwrap_or("");
    assert!(text.contains("<harness-note>"), "{payload}");
    assert!(text.contains("output token limit"), "{payload}");

    let assistants: Vec<_> = events
        .iter()
        .filter(|e| e.kind == kind::ASSISTANT)
        .collect();
    assert_eq!(assistants.len(), 2, "cut assistant then final assistant");
    let first: serde_json::Value =
        serde_json::from_str(&assistants[0].payload).expect("first assistant payload");
    assert_eq!(first["stop_reason"], "max_tokens", "{first}");
}

#[tokio::test]
async fn turn_output_cut_stops_after_three() {
    let mut fx = fixture("output-cut-three");
    let target = fx.dir.join("must-not-exist.txt");
    let args = serde_json::to_string(&json!({
        "path": target.to_string_lossy(),
        "content": "should not land",
    }))
    .unwrap();
    let cut = cutoff_tool_call_sse("call_cut", "write", &args);
    let (base, bodies, server) =
        start_mock(move |_n| http_response("200 OK", "content-type: text/event-stream\r\n", &cut));
    let gate = GateCtx::new(&fx.dir, PermissionMode::Yolo);
    let cancel = CancellationToken::new();
    let mut texts: Vec<String> = Vec::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "hello",
            &params(10),
            &gate,
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            &mut |t: &str| texts.push(t.to_owned()),
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();

    assert_eq!(
        outcome.stop_reason.as_deref(),
        Some("max_tokens"),
        "{outcome:?}"
    );
    assert_eq!(outcome.steps, 3, "{outcome:?}");
    assert_eq!(
        bodies.lock().expect("bodies").len(),
        3,
        "three cutoff requests then stop"
    );
    assert!(
        !target.exists(),
        "cut tool call must never execute and create {}",
        target.display()
    );

    let events = fx.store.head_path(&fx.sid).expect("head path");
    let results: Vec<_> = events
        .iter()
        .filter(|e| e.kind == kind::TOOL_RESULT)
        .collect();
    assert_eq!(results.len(), 3, "one synthetic error result per cut call");
    for result in results {
        let payload: serde_json::Value =
            serde_json::from_str(&result.payload).expect("tool_result payload");
        assert_eq!(payload["is_error"], true, "{payload}");
        assert_eq!(payload["tool_use_id"], "call_cut", "{payload}");
        let content = payload["content"].as_str().unwrap_or("");
        assert!(content.contains("not executed"), "{payload}");
        assert!(content.contains("output token limit"), "{payload}");
    }
}
