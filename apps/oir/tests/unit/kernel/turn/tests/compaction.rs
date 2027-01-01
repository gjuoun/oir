use super::*;
use crate::kernel::config::CacheRetention;
fn long_opts(base: &str) -> StreamOptions {
    let mut opts = opts_for(base);
    opts.cache_retention = CacheRetention::Long;
    opts.cache_key = "sess-compact-long".to_owned();
    if let Some(spec) = &mut opts.spec {
        spec.caps.compat.send_session_affinity_headers = true;
    }
    opts
}
fn assert_cached_wire(raw: &str) {
    assert!(raw.contains("prompt_cache_key") && raw.contains("sess-compact-long"));
    has(raw, "prompt_cache_retention");
    has(raw, "session_id: sess-compact-long");
}
fn assert_condensed_wire(raw: &str) {
    assert!(!raw.contains("prompt_cache_key") && !raw.contains("prompt_cache_retention"));
    assert!(!raw.contains("sess-compact-long") && !raw.contains("session_id:"));
}
#[tokio::test]
async fn turn_compacts_over_threshold() {
    let mut fx = fixture("compacts");
    let seed = fx.dir.join("seed.txt");
    std::fs::write(&seed, "seed content\n").expect("seed file");
    let final_assistant = seed_compaction_history(
        &mut fx,
        "start the task",
        "seed.txt",
        &"LARGE-TOOL-RESULT-MARKER ".repeat(400),
    );
    let args = json!({ "path": seed.to_string_lossy() }).to_string();
    let summary = text_sse("SUMMARY-OF-HISTORY");
    let tool_call = tool_call_sse("call_next", "read", &args);
    let final_text = text_sse("final after compaction");
    let (base, bodies, server) = sse_mock(vec![summary, tool_call, final_text]);
    let cancel = CancellationToken::new();
    let p = TurnParams {
        context_window: 1024,
        max_tokens: 0,
        ..params()
    };
    let (res, _texts) = run_turn_collect(&mut fx, "continue", long_opts(&base), &p, &cancel).await;
    let outcome = res.expect("no hang").expect("turn ok");
    server.abort();
    assert_stop(&outcome, "end_turn");
    assert_eq!(outcome.steps, 2);
    let requests = bodies.lock().expect("bodies");
    assert_eq!(requests.len(), 3);
    has(&requests[0], "Summarize this conversation so far");
    assert_cached_wire(&requests[0]);
    has(&requests[1], "<conversation-summary>");
    has(&requests[1], "SUMMARY-OF-HISTORY");
    lacks(&requests[1], "LARGE-TOOL-RESULT-MARKER");
    drop(requests);
    let events = events_of(&fx);
    let __c1 = events.iter().filter(|e| e.kind == kind::COMPACTION);
    let compactions: Vec<_> = __c1.collect();
    assert_eq!(compactions.len(), 1);
    let payload = parse_json(&compactions[0].payload);
    assert_eq!(payload["mode"], "cached");
    let keep_from = payload["keep_from"].as_i64().expect("keep_from integer");
    assert!(keep_from != 0);
    assert!(events.iter().any(|e| e.id == keep_from));
    assert_eq!(keep_from, final_assistant.id);
    assert!(payload["replaced_tokens"].as_i64().unwrap_or(0) > 0);
}
#[tokio::test]
async fn turn_compaction_falls_back_to_condensed() {
    let mut fx = fixture("condensed-fallback");
    let __a0 = "start the task SEEDED-HISTORY-MARKER";
    seed_compaction_history(&mut fx, __a0, "a.txt", &"x".repeat(8000));
    let summary = text_sse("CONDENSED-SUMMARY");
    let final_text = text_sse("done after condensed");
    let (base, bodies, server) = seq_mock(vec![
        payload_too_large(),
        sse_resp(&summary),
        sse_resp(&final_text),
    ]);
    let cancel = CancellationToken::new();
    let p = TurnParams {
        context_window: 1024,
        max_tokens: 0,
        ..params()
    };
    let (res, _texts) = run_turn_collect(&mut fx, "continue", long_opts(&base), &p, &cancel).await;
    let outcome = res.expect("no hang").expect("turn ok");
    server.abort();
    assert_stop(&outcome, "end_turn");
    let requests = bodies_len(&bodies, 3, "413, condensed summary, model").expect("bodies");
    has(&requests[0], "Summarize this conversation so far");
    has(&requests[0], "SEEDED-HISTORY-MARKER");
    assert_cached_wire(&requests[0]);
    has(&requests[1], "<transcript>");
    has(&requests[1], "You summarize the transcript");
    assert_condensed_wire(&requests[1]);
    drop(requests);
    let events = events_of(&fx);
    let __c2 = events.iter().filter(|e| e.kind == kind::COMPACTION);
    let compactions: Vec<_> = __c2.collect();
    assert_eq!(compactions.len(), 1);
    let payload = parse_json(&compactions[0].payload);
    assert_eq!(payload["mode"], "condensed");
}
