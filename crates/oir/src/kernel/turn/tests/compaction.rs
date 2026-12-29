use super::*;
use crate::kernel::config::CacheRetention;

fn long_opts(base: String) -> StreamOptions {
    let mut opts = opts_for(base);
    opts.cache_retention = CacheRetention::Long;
    opts.cache_key = "sess-compact-long".to_owned();
    if let Some(spec) = &mut opts.spec {
        spec.caps.compat.send_session_affinity_headers = true;
    }
    opts
}

// Cached compaction (condensed=false) keeps Long retention on the wire;
// condensed keeps none. The unique sid appears in headers and body key.
fn assert_cached_wire(raw: &str) {
    assert!(
        raw.contains("prompt_cache_key") && raw.contains("sess-compact-long"),
        "{raw}"
    );
    assert!(raw.contains("prompt_cache_retention"), "{raw}");
    assert!(raw.contains("session_id: sess-compact-long"), "{raw}");
}

fn assert_condensed_wire(raw: &str) {
    assert!(
        !raw.contains("prompt_cache_key") && !raw.contains("prompt_cache_retention"),
        "{raw}"
    );
    assert!(
        !raw.contains("sess-compact-long") && !raw.contains("session_id:"),
        "{raw}"
    );
}

#[tokio::test]
async fn turn_compacts_over_threshold() {
    let mut fx = fixture("compacts");
    let seed = fx.dir.join("seed.txt");
    std::fs::write(&seed, "seed content\n").expect("seed file");

    fx.store
        .append(
            &fx.sid,
            kind::USER,
            &agent::user_payload("start the task"),
            AppendOptions::default(),
        )
        .expect("seed user");
    fx.store
        .append(
            &fx.sid,
            kind::ASSISTANT,
            r#"{"content":[{"type":"tool_use","id":"old_call","name":"read","input":{"path":"seed.txt"}}]}"#,
            AppendOptions::default(),
        )
        .expect("seed assistant");
    let large = "LARGE-TOOL-RESULT-MARKER ".repeat(400);
    let large_payload = json!({
        "tool_use_id": "old_call",
        "name": "read",
        "content": large,
        "is_error": false,
    })
    .to_string();
    fx.store
        .append(
            &fx.sid,
            kind::TOOL_RESULT,
            &large_payload,
            AppendOptions::default(),
        )
        .expect("seed tool result");
    let final_assistant = fx
        .store
        .append(
            &fx.sid,
            kind::ASSISTANT,
            r#"{"content":[{"type":"text","text":"done earlier"}],"stop_reason":"end_turn"}"#,
            AppendOptions::default(),
        )
        .expect("seed final assistant");

    let args = serde_json::to_string(&json!({ "path": seed.to_string_lossy() })).unwrap();
    let summary = text_sse("SUMMARY-OF-HISTORY");
    let tool_call = tool_call_sse("call_next", "read", &args);
    let final_text = text_sse("final after compaction");
    let (base, bodies, server) = start_mock(move |n| match n {
        1 => http_response("200 OK", "content-type: text/event-stream\r\n", &summary),
        2 => http_response("200 OK", "content-type: text/event-stream\r\n", &tool_call),
        _ => http_response("200 OK", "content-type: text/event-stream\r\n", &final_text),
    });
    let cancel = CancellationToken::new();
    let mut texts: Vec<String> = Vec::new();
    let p = TurnParams {
        // A 1024-token window derives a threshold of 870; the seeded
        // history estimates well above it, so the first step compacts.
        context_window: 1024,
        max_tokens: 0,
        ..params()
    };
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "continue",
            &p,
            &tool_ctx(&fx.dir),
            &long_opts(base),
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
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    let requests = bodies.lock().expect("bodies");
    assert_eq!(
        requests.len(),
        3,
        "three requests: summary, model tool call, final model"
    );
    assert!(
        requests[0].contains("Summarize this conversation so far"),
        "request 1 carries compaction instruction: {}",
        requests[0]
    );
    assert_cached_wire(&requests[0]);
    assert!(
        requests[1].contains("<conversation-summary>"),
        "request 2 carries summary wrapper: {}",
        requests[1]
    );
    assert!(
        requests[1].contains("SUMMARY-OF-HISTORY"),
        "request 2 carries summary text: {}",
        requests[1]
    );
    assert!(
        !requests[1].contains("LARGE-TOOL-RESULT-MARKER"),
        "request 2 must not carry the compacted large tool result"
    );
    drop(requests);

    let events = fx.store.head_path(&fx.sid).expect("head path");
    let compactions: Vec<_> = events
        .iter()
        .filter(|e| e.kind == kind::COMPACTION)
        .collect();
    assert_eq!(compactions.len(), 1, "exactly one compaction event");
    let payload: serde_json::Value =
        serde_json::from_str(&compactions[0].payload).expect("compaction payload");
    assert_eq!(payload["mode"], "cached", "{payload}");
    let keep_from = payload["keep_from"].as_str().expect("keep_from string");
    assert!(!keep_from.is_empty(), "{payload}");
    assert!(
        events.iter().any(|e| e.id == keep_from),
        "keep_from is an existing event id: {keep_from}"
    );
    assert_eq!(keep_from, final_assistant.id, "{payload}");
    assert!(
        payload["replaced_tokens"].as_i64().unwrap_or(0) > 0,
        "{payload}"
    );
}

#[tokio::test]
async fn turn_compaction_falls_back_to_condensed() {
    let mut fx = fixture("condensed-fallback");
    fx.store
        .append(
            &fx.sid,
            kind::USER,
            &agent::user_payload("start the task SEEDED-HISTORY-MARKER"),
            AppendOptions::default(),
        )
        .expect("seed user");
    fx.store
        .append(
            &fx.sid,
            kind::ASSISTANT,
            r#"{"content":[{"type":"tool_use","id":"old_call","name":"read","input":{"path":"a.txt"}}]}"#,
            AppendOptions::default(),
        )
        .expect("seed assistant");
    let large_payload = json!({
        "tool_use_id": "old_call",
        "name": "read",
        "content": "x".repeat(8000),
        "is_error": false,
    })
    .to_string();
    fx.store
        .append(
            &fx.sid,
            kind::TOOL_RESULT,
            &large_payload,
            AppendOptions::default(),
        )
        .expect("seed tool result");
    fx.store
        .append(
            &fx.sid,
            kind::ASSISTANT,
            r#"{"content":[{"type":"text","text":"done earlier"}],"stop_reason":"end_turn"}"#,
            AppendOptions::default(),
        )
        .expect("seed final assistant");

    let summary = text_sse("CONDENSED-SUMMARY");
    let final_text = text_sse("done after condensed");
    let (base, bodies, server) = start_mock(move |n| match n {
        1 => http_response(
            "413 Payload Too Large",
            "content-type: application/json\r\n",
            r#"{"error":{"message":"context length exceeded"}}"#,
        ),
        2 => http_response("200 OK", "content-type: text/event-stream\r\n", &summary),
        _ => http_response("200 OK", "content-type: text/event-stream\r\n", &final_text),
    });
    let cancel = CancellationToken::new();
    let mut texts: Vec<String> = Vec::new();
    let p = TurnParams {
        // A 1024-token window derives a threshold of 870; the seeded
        // history estimates well above it, so the first step compacts.
        context_window: 1024,
        max_tokens: 0,
        ..params()
    };
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "continue",
            &p,
            &tool_ctx(&fx.dir),
            &long_opts(base),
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
    let requests = bodies.lock().expect("bodies");
    assert_eq!(requests.len(), 3, "413, condensed summary, model");
    assert!(
        requests[0].contains("Summarize this conversation so far"),
        "request 1 is the cached compaction request: {}",
        requests[0]
    );
    assert!(
        requests[0].contains("SEEDED-HISTORY-MARKER"),
        "request 1 carries seeded history: {}",
        requests[0]
    );
    assert_cached_wire(&requests[0]);
    assert!(
        requests[1].contains("<transcript>"),
        "request 2 carries condensed transcript: {}",
        requests[1]
    );
    assert!(
        requests[1].contains("You summarize the transcript"),
        "request 2 carries condensed system wording: {}",
        requests[1]
    );
    assert_condensed_wire(&requests[1]);
    drop(requests);

    let events = fx.store.head_path(&fx.sid).expect("head path");
    let compactions: Vec<_> = events
        .iter()
        .filter(|e| e.kind == kind::COMPACTION)
        .collect();
    assert_eq!(compactions.len(), 1, "exactly one compaction event");
    let payload: serde_json::Value =
        serde_json::from_str(&compactions[0].payload).expect("compaction payload");
    assert_eq!(payload["mode"], "condensed", "{payload}");
}
