use super::*;
#[tokio::test]
async fn turn_output_cut_retries() {
    let mut fx = fixture("output-cut-retry");
    let cut = cutoff_sse("partial answer");
    let done = text_sse("finished answer");
    let (base, bodies, server) = sse_mock(vec![cut, done]);
    let cancel = CancellationToken::new();
    let (res, _texts) = run_turn_text(&mut fx, "hello", base, &cancel).await;
    let outcome = res.expect("no hang").expect("turn ok");
    server.abort();
    assert_stop(&outcome, "end_turn");
    let seen = bodies_len(&bodies, 2, "cutoff then retry").expect("bodies");
    has(&seen[1], "<output-cut>");
    has(&seen[1], "output token limit");
    drop(seen);
    let events = events_of(&fx);
    let contexts: Vec<_> = events.iter().filter(|e| e.kind == kind::CONTEXT).collect();
    assert_eq!(contexts.len(), 1);
    let payload = parse_json(&contexts[0].payload);
    let text = payload["text"].as_str().unwrap_or("");
    has(text, "<output-cut>");
    has(text, "output token limit");
    let __c1 = events.iter().filter(|e| e.kind == kind::ASSISTANT);
    let assistants: Vec<_> = __c1.collect();
    assert_eq!(assistants.len(), 2);
    let first = parse_json(&assistants[0].payload);
    assert_eq!(first["stop_reason"], "max_tokens");
}
#[tokio::test]
async fn turn_output_cut_stops_after_three() {
    let mut fx = fixture("output-cut-three");
    let target = fx.dir.join("must-not-exist.txt");
    let args = json!({"path":target.to_string_lossy(),"content":"should not land",}).to_string();
    let cut = cutoff_tool_call_sse("call_cut", "write", &args);
    let (base, bodies, server) = sse_mock(vec![cut]);
    let cancel = CancellationToken::new();
    let (res, _texts) = run_turn_text(&mut fx, "hello", base, &cancel).await;
    let outcome = res.expect("no hang").expect("turn ok");
    server.abort();
    assert_stop(&outcome, "max_tokens");
    assert_eq!(outcome.steps, 3);
    assert_eq!(bodies.lock().expect("bodies").len(), 3);
    assert!(!target.exists());
    let events = events_of(&fx);
    let __c2 = events.iter().filter(|e| e.kind == kind::TOOL_RESULT);
    let results: Vec<_> = __c2.collect();
    assert_eq!(results.len(), 3);
    for result in results {
        let payload = parse_json(&result.payload);
        assert_eq!(payload["is_error"], true);
        assert_eq!(payload["tool_use_id"], "call_cut");
        let content = payload["content"].as_str().unwrap_or("");
        has(content, "not executed");
        has(content, "output token limit");
    }
}
