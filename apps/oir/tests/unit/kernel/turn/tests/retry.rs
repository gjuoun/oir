use super::*;
#[tokio::test]
async fn turn_overflow_compacts_and_retries() {
    let mut fx = fixture("overflow-retry");
    let summary = text_sse("OVERFLOW-SUMMARY");
    let final_text = text_sse("done after overflow");
    let (base, bodies, server) = seq_mock(vec![
        payload_too_large(),
        sse_resp(&summary),
        sse_resp(&final_text),
    ]);
    let cancel = CancellationToken::new();
    let (res, _texts) = run_turn_text(&mut fx, "hello", base, &cancel).await;
    let outcome = res.expect("no hang").expect("turn ok");
    server.abort();
    assert_stop(&outcome, "end_turn");
    let seen = bodies_len(&bodies, 3, "model 413, condensed summary, model retry").expect("bodies");
    has(&seen[1], "<transcript>");
    drop(seen);
    let events = events_of(&fx);
    let __c1 = events.iter().filter(|e| e.kind == kind::COMPACTION);
    let compactions: Vec<_> = __c1.collect();
    assert_eq!(compactions.len(), 1);
    let payload = parse_json(&compactions[0].payload);
    assert_eq!(payload["mode"], "condensed");
    assert!(payload["replaced_tokens"].as_i64().unwrap_or(0) > 0);
}
#[tokio::test]
async fn turn_overflow_gives_up_after_two() {
    let mut fx = fixture("overflow-gives-up");
    let (base, bodies, server) = mock_http::start(move |n| {
        if n % 2 == 1 {
            payload_too_large()
        } else {
            tr("STILL-OVERFLOW-SUMMARY")
        }
    });
    let cancel = CancellationToken::new();
    let mut texts: Vec<String> = Vec::new();
    let err = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            TurnRun::new(
                &fx.sid,
                Some("hello"),
                &params(),
                &tool_ctx(&fx.dir),
                &opts_for(&base),
                &cancel,
            ),
            &mut |t: &str| texts.push(t.to_owned()),
            &mut |_e: TurnEvent| {},
        ),
    )
    .await
    .expect("no hang")
    .expect_err("must give up after two overflow retries");
    server.abort();
    match err {
        TurnError::Llm(e) => {
            let msg = e.to_string();
            has(&msg, "does not fit after compacting");
        }
        other => panic!("expected TurnError::Llm, got {other:?}"),
    }
    let seen = bodies.lock().expect("bodies");
    assert_eq!(seen.len(), 5);
    let __c2 = seen.iter().filter(|body| body.contains("<transcript>"));
    let transcript_requests = __c2.count();
    assert_eq!(transcript_requests, 2);
    drop(seen);
    let events = events_of(&fx);
    let compactions = events.iter().filter(|e| e.kind == kind::COMPACTION).count();
    assert_eq!(compactions, 2);
}
