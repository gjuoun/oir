use super::*;

#[tokio::test]
async fn turn_overflow_compacts_and_retries() {
    let mut fx = fixture("overflow-retry");
    let summary = text_sse("OVERFLOW-SUMMARY");
    let final_text = text_sse("done after overflow");
    let (base, bodies, server) = start_mock(move |n| match n {
        1 => http_response(
            "413 Payload Too Large",
            "content-type: application/json\r\n",
            r#"{"error":{"message":"context length exceeded"}}"#,
        ),
        2 => http_response("200 OK", "content-type: text/event-stream\r\n", &summary),
        _ => http_response("200 OK", "content-type: text/event-stream\r\n", &final_text),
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
    assert_eq!(seen.len(), 3, "model 413, condensed summary, model retry");
    assert!(
        seen[1].contains("<transcript>"),
        "summary request is condensed: {}",
        seen[1]
    );
    drop(seen);

    let events = fx.store.head_path(&fx.sid).expect("head path");
    let compactions: Vec<_> = events
        .iter()
        .filter(|e| e.kind == kind::COMPACTION)
        .collect();
    assert_eq!(compactions.len(), 1, "exactly one compaction event");
    let payload: serde_json::Value =
        serde_json::from_str(&compactions[0].payload).expect("compaction payload");
    assert_eq!(payload["mode"], "condensed", "{payload}");
    assert!(
        payload["replaced_tokens"].as_i64().unwrap_or(0) > 0,
        "{payload}"
    );
}

#[tokio::test]
async fn turn_overflow_gives_up_after_two() {
    let mut fx = fixture("overflow-gives-up");
    let summary = text_sse("STILL-OVERFLOW-SUMMARY");
    let (base, bodies, server) = start_mock(move |n| {
        if n % 2 == 1 {
            http_response(
                "413 Payload Too Large",
                "content-type: application/json\r\n",
                r#"{"error":{"message":"context length exceeded"}}"#,
            )
        } else {
            http_response("200 OK", "content-type: text/event-stream\r\n", &summary)
        }
    });
    let gate = GateCtx::new(&fx.dir, PermissionMode::Ask);
    let cancel = CancellationToken::new();
    let mut texts: Vec<String> = Vec::new();
    let err = tokio::time::timeout(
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
    .expect_err("must give up after two overflow retries");
    server.abort();

    match err {
        TurnError::Llm(e) => {
            let msg = e.to_string();
            assert!(
                msg.contains("does not fit after compacting"),
                "unexpected error: {msg}"
            );
        }
        other => panic!("expected TurnError::Llm, got {other:?}"),
    }
    let seen = bodies.lock().expect("bodies");
    assert_eq!(
        seen.len(),
        5,
        "3 model requests and 2 condensed summary attempts"
    );
    let transcript_requests = seen
        .iter()
        .filter(|body| body.contains("<transcript>"))
        .count();
    assert_eq!(
        transcript_requests, 2,
        "one condensed summary request per overflow retry"
    );
    drop(seen);
    let events = fx.store.head_path(&fx.sid).expect("head path");
    let compactions = events.iter().filter(|e| e.kind == kind::COMPACTION).count();
    assert_eq!(compactions, 2, "two overflow compactions attempted");
}
